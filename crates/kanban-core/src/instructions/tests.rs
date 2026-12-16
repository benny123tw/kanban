//! Stops a command between two of its steps, then checks that the next command can carry on.

use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;
use crate::config_file::{sidecar, STAGED_SUFFIX};

const MINE: &str = "mine\n";
const TIME: u64 = 1_709_210_096_000;

fn setup(agent: Agent) -> (tempfile::TempDir, HookHome, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = HookHome {
        home: dir.path().to_owned(),
        claude_config_dir: None,
        codex_home: None,
    };
    let file = file_path(&home, agent);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    if agent == Agent::Codex {
        fs::write(&file, MINE).unwrap();
    }
    (dir, home, file)
}

fn install_now(home: &HookHome, agent: Agent) -> InstructionsReport {
    let request = InstallRequest {
        agent,
        adopt: false,
        timestamp_ms: TIME,
    };
    let token = plan_install(home, request).token.unwrap();
    install(home, request, &token)
}

fn crash_at(step: Step, command: impl FnOnce() -> InstructionsReport) {
    CRASH_AT.set(Some(step));
    let crashed = catch_unwind(AssertUnwindSafe(command));
    CRASH_AT.set(None);
    assert!(crashed.is_err(), "the command never reached {step:?}");
}

fn make_older(home: &HookHome, agent: Agent, file: &Path) {
    let bytes = String::from_utf8(fs::read(file).unwrap()).unwrap();
    let bytes = bytes.replace("ask before writing", "ask first");
    let Found::Text(range) = text::find(agent, bytes.as_bytes()) else {
        panic!("no text to age");
    };
    let mut store = Store::open(&home.home).unwrap();
    let mut entries = store.entries.clone();
    entries[0].installed.sha256 = sha256_hex(&bytes.as_bytes()[range]);
    entries[0].installed.revision = TEMPLATE_REVISION - 1;
    assert_eq!(entries[0].staged, None);
    store.save(entries).unwrap();
    fs::write(file, bytes).unwrap();
}

fn staged_record(home: &HookHome) -> PathBuf {
    sidecar(&record::path(&home.home), STAGED_SUFFIX)
}

/// A crash while a file is staged leaves the staged copy behind. Returns the copy of the agent's file.
fn leave_staged_files(home: &HookHome) -> PathBuf {
    let staged = record::read(&home.home).unwrap()[0].staged_path().unwrap();
    assert!(staged.extension().is_none_or(|extension| extension != "md"));
    for path in [&staged, &staged_record(home)] {
        fs::write(path, "unfinished").unwrap();
    }
    staged
}

fn assert_installed(home: &HookHome, agent: Agent, file: &Path) {
    assert_eq!(status(home, agent).state, InstructionsState::Added);
    let bytes = String::from_utf8(fs::read(file).unwrap()).unwrap();
    match agent {
        Agent::Claude => assert_eq!(bytes, TEMPLATE),
        Agent::Codex => {
            assert!(bytes.starts_with(MINE));
            assert_eq!(bytes.matches(TEMPLATE).count(), 1);
        }
    }
    let entries = record::read(&home.home).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].replacing, None);
    assert_eq!(entries[0].staged, None);
}

fn assert_removed(home: &HookHome, agent: Agent, file: &Path) {
    match agent {
        Agent::Claude => assert!(!file.exists()),
        Agent::Codex => assert_eq!(fs::read_to_string(file).unwrap(), MINE),
    }
    assert!(!record::path(&home.home).exists());
}

#[test]
fn an_interrupted_first_install_can_be_finished_or_undone() {
    for agent in Agent::ALL {
        for (step, state) in [
            (Step::Recorded, InstructionsState::NotAdded),
            (Step::Written, InstructionsState::Added),
        ] {
            for undo in [false, true] {
                let (_dir, home, file) = setup(agent);
                crash_at(step, || install_now(&home, agent));
                let staged = leave_staged_files(&home);
                assert_eq!(status(&home, agent).state, state);

                if undo {
                    assert_eq!(uninstall(&home, agent, TIME).error, None);
                } else {
                    assert_eq!(install_now(&home, agent).error, None);
                    assert_installed(&home, agent, &file);
                    assert!(!staged.exists() && !staged_record(&home).exists());
                    uninstall(&home, agent, TIME);
                }
                assert!(!staged.exists() && !staged_record(&home).exists());
                assert_removed(&home, agent, &file);
            }
        }
    }
}

#[test]
fn an_interrupted_update_can_be_finished_or_undone() {
    for agent in Agent::ALL {
        for (step, state) in [
            (Step::Recorded, InstructionsState::UpdateAvailable),
            (Step::Written, InstructionsState::Added),
        ] {
            for undo in [false, true] {
                let (_dir, home, file) = setup(agent);
                install_now(&home, agent);
                make_older(&home, agent, &file);
                crash_at(step, || install_now(&home, agent));
                let staged = leave_staged_files(&home);
                assert_eq!(status(&home, agent).state, state);

                if undo {
                    assert!(uninstall(&home, agent, TIME).changed);
                } else {
                    assert_eq!(install_now(&home, agent).error, None);
                    assert_installed(&home, agent, &file);
                    assert!(!staged.exists() && !staged_record(&home).exists());
                    uninstall(&home, agent, TIME);
                }
                assert!(!staged.exists() && !staged_record(&home).exists());
                assert_removed(&home, agent, &file);
            }
        }
    }
}

#[test]
fn an_interrupted_uninstall_can_be_finished() {
    for agent in Agent::ALL {
        let (_dir, home, file) = setup(agent);
        install_now(&home, agent);
        crash_at(Step::Written, || uninstall(&home, agent, TIME));
        assert_eq!(status(&home, agent).state, InstructionsState::NotAdded);
        assert!(record::path(&home.home).exists());

        assert_eq!(uninstall(&home, agent, TIME).error, None);
        assert_removed(&home, agent, &file);
    }

    let (_dir, home, file) = setup(Agent::Codex);
    install_now(&home, Agent::Codex);
    crash_at(Step::Recorded, || uninstall(&home, Agent::Codex, TIME));
    let staged = leave_staged_files(&home);
    assert_eq!(status(&home, Agent::Codex).state, InstructionsState::Added);
    assert!(uninstall(&home, Agent::Codex, TIME).changed);
    assert!(!staged.exists());
    assert_removed(&home, Agent::Codex, &file);
}

#[test]
fn an_interrupted_write_goes_even_if_the_user_changed_the_text_since() {
    let (_dir, home, file) = setup(Agent::Codex);
    install_now(&home, Agent::Codex);
    make_older(&home, Agent::Codex, &file);
    crash_at(Step::Recorded, || install_now(&home, Agent::Codex));
    let staged = leave_staged_files(&home);
    let edited = fs::read_to_string(&file)
        .unwrap()
        .replace("Kanban", "Board");
    fs::write(&file, &edited).unwrap();

    let kept = uninstall(&home, Agent::Codex, TIME);
    assert_eq!((kept.error, kept.changed), (None, false));
    assert!(!staged.exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), edited);
    assert!(!record::path(&home.home).exists());
}

#[test]
fn a_crash_before_the_first_record_leaves_nothing_after_an_uninstall() {
    let (_dir, home, _) = setup(Agent::Claude);
    let staged = staged_record(&home);
    fs::create_dir(staged.parent().unwrap()).unwrap();
    fs::write(&staged, "unfinished").unwrap();
    assert!(uninstall_all(&home, TIME).unwrap().is_empty());
    assert_eq!(fs::read_dir(staged.parent().unwrap()).unwrap().count(), 0);
}
