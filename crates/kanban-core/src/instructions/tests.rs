//! Stops a command between two of its steps, then checks that the next command can carry on.

use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;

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
    store.save(entries).unwrap();
    fs::write(file, bytes).unwrap();
}

/// A crash while a file is staged leaves the staged copy behind.
fn leave_staged_files(home: &HookHome, file: &Path) {
    for path in [file.to_owned(), record::path(&home.home)] {
        fs::write(sidecar(&path, STAGED_SUFFIX), "unfinished").unwrap();
    }
}

fn assert_no_staged_files(home: &HookHome, file: &Path) {
    for path in [file.to_owned(), record::path(&home.home)] {
        assert!(!sidecar(&path, STAGED_SUFFIX).exists());
    }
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
                leave_staged_files(&home, &file);
                assert_eq!(status(&home, agent).state, state);

                if undo {
                    assert_eq!(uninstall(&home, agent, TIME).error, None);
                    assert_no_staged_files(&home, &file);
                } else {
                    assert_eq!(install_now(&home, agent).error, None);
                    assert_installed(&home, agent, &file);
                    uninstall(&home, agent, TIME);
                }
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
                leave_staged_files(&home, &file);
                assert_eq!(status(&home, agent).state, state);

                if undo {
                    assert!(uninstall(&home, agent, TIME).changed);
                    assert_no_staged_files(&home, &file);
                } else {
                    assert_eq!(install_now(&home, agent).error, None);
                    assert_installed(&home, agent, &file);
                    uninstall(&home, agent, TIME);
                }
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
}

#[test]
fn a_crash_before_the_first_record_leaves_nothing_after_an_uninstall() {
    let (_dir, home, _) = setup(Agent::Claude);
    let staged = sidecar(&record::path(&home.home), STAGED_SUFFIX);
    fs::create_dir(staged.parent().unwrap()).unwrap();
    fs::write(&staged, "unfinished").unwrap();
    assert!(uninstall_all(&home, TIME).unwrap().is_empty());
    assert_eq!(fs::read_dir(staged.parent().unwrap()).unwrap().count(), 0);
}
