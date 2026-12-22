#![cfg(unix)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

use kanban_core::hooks::{Agent, HookHome};
use kanban_core::instructions::{
    self, ChangeKind, InstallRequest, InstructionsReport, InstructionsState, WarningKind, TEMPLATE,
    TEMPLATE_REVISION,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const TIME: u64 = 1_709_210_096_000;
const BEGIN: &str = "<!-- kanban:begin -->";
const END: &str = "<!-- kanban:end -->";

struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: HookHome,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        Self {
            home: HookHome {
                home: root.clone(),
                claude_config_dir: None,
                codex_home: None,
            },
            _dir: dir,
            root,
        }
    }

    /// The same home with Codex in `directory`.
    fn codex_profile(&self, directory: &str) -> HookHome {
        HookHome {
            home: self.root.clone(),
            claude_config_dir: None,
            codex_home: Some(self.root.join(directory)),
        }
    }

    fn with_agents() -> Self {
        let setup = Self::new();
        fs::create_dir(setup.root.join(".claude")).unwrap();
        fs::create_dir(setup.root.join(".codex")).unwrap();
        setup
    }

    /// A Codex home whose `AGENTS.md` holds `bytes`.
    fn with_codex_file(bytes: &[u8]) -> Self {
        let setup = Self::with_agents();
        fs::write(setup.file(Agent::Codex), bytes).unwrap();
        setup
    }

    fn file(&self, agent: Agent) -> PathBuf {
        self.root.join(match agent {
            Agent::Claude => ".claude/rules/kanban.md",
            Agent::Codex => ".codex/AGENTS.md",
        })
    }

    fn bytes(&self, agent: Agent) -> Vec<u8> {
        fs::read(self.file(agent)).unwrap()
    }

    fn record_path(&self) -> PathBuf {
        self.root.join(".kanban/instructions.json")
    }

    fn record(&self) -> Value {
        serde_json::from_slice(&fs::read(self.record_path()).unwrap()).unwrap()
    }

    fn write_record(&self, record: &Value) {
        fs::write(self.record_path(), record.to_string()).unwrap();
    }

    fn status(&self, agent: Agent) -> InstructionsReport {
        instructions::status(&self.home, agent)
    }

    fn state(&self, agent: Agent) -> InstructionsState {
        self.status(agent).state
    }

    fn plan(&self, agent: Agent, adopt: bool) -> InstructionsReport {
        instructions::plan_install(&self.home, request(agent, adopt))
    }

    fn try_install(&self, agent: Agent, adopt: bool) -> InstructionsReport {
        let token = self.plan(agent, adopt).token.unwrap_or_default();
        instructions::install(&self.home, request(agent, adopt), &token)
    }

    fn install(&self, agent: Agent) -> InstructionsReport {
        let report = self.try_install(agent, false);
        assert_eq!(report.error, None);
        assert_eq!(report.state, InstructionsState::Added);
        report
    }

    fn uninstall(&self, agent: Agent) -> InstructionsReport {
        instructions::uninstall(&self.home, agent, TIME)
    }

    fn uninstall_all(&self) -> Vec<InstructionsReport> {
        instructions::uninstall_all(&self.home, TIME).unwrap()
    }

    /// Turns the installed copy into an untouched one from an older revision, and returns that text.
    fn make_older(&self, agent: Agent) -> String {
        let mut file = self.bytes(agent);
        let current = match agent {
            Agent::Claude => String::from_utf8(file.clone()).unwrap(),
            Agent::Codex => {
                let start = position(&file, BEGIN);
                let end = position(&file, END) + END.len();
                String::from_utf8(file[start..end].to_vec()).unwrap()
            }
        };
        let older = current.replace("ask before writing", "ask first");
        assert_ne!(older, current);
        let start = position(&file, &current);
        file.splice(start..start + current.len(), older.bytes());
        fs::write(self.file(agent), file).unwrap();
        let mut record = self.record();
        for entry in record["entries"].as_array_mut().unwrap() {
            if entry["agent"] == agent.as_str() {
                entry["sha256"] = json!(sha256(&older));
                entry["revision"] = json!(TEMPLATE_REVISION - 1);
            }
        }
        self.write_record(&record);
        older
    }

    fn files_in(&self, directory: &str) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.root.join(directory))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn request(agent: Agent, adopt: bool) -> InstallRequest {
    InstallRequest {
        agent,
        adopt,
        timestamp_ms: TIME,
    }
}

fn position(bytes: &[u8], text: &str) -> usize {
    let mut windows = bytes.windows(text.len());
    windows
        .position(|window| window == text.as_bytes())
        .unwrap()
}

fn codex_block() -> String {
    format!("{BEGIN}\n{TEMPLATE}{END}")
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn assert_nothing_changed(report: &InstructionsReport) {
    assert!(!report.changed);
    assert_eq!(report.backup_path, None);
}

#[test]
fn installing_one_agent_skips_the_other() {
    for (agent, skipped) in [(Agent::Claude, Agent::Codex), (Agent::Codex, Agent::Claude)] {
        let setup = Setup::with_agents();
        setup.install(agent);
        assert_eq!(setup.state(agent), InstructionsState::Added);
        assert_eq!(setup.state(skipped), InstructionsState::NotAdded);
        assert!(!setup.file(skipped).exists());
    }
}

#[test]
fn a_fresh_install_writes_the_template_and_a_second_one_changes_nothing() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        let first = setup.install(agent);
        assert!(first.changed);
        assert_eq!(first.backup_path, None);
        let expected = match agent {
            Agent::Claude => TEMPLATE.to_owned(),
            Agent::Codex => format!("{}\n", codex_block()),
        };
        assert_eq!(setup.bytes(agent), expected.as_bytes());

        let record = fs::read(setup.record_path()).unwrap();
        let second = setup.install(agent);
        assert_nothing_changed(&second);
        assert_eq!(second.change, None);
        assert_eq!(setup.bytes(agent), expected.as_bytes());
        assert_eq!(fs::read(setup.record_path()).unwrap(), record);
    }
}

#[test]
fn a_missing_config_directory_is_reported_and_not_created() {
    let setup = Setup::new();
    for agent in Agent::ALL {
        assert_eq!(setup.state(agent), InstructionsState::NotFound);
        let plan = setup.plan(agent, false);
        assert_eq!(plan.state, InstructionsState::NotFound);
        assert_eq!(plan.error, None);
        let installed = setup.try_install(agent, false);
        assert_eq!(installed.state, InstructionsState::NotFound);
        assert!(installed.error.unwrap().contains("not found"));
        assert_eq!(setup.uninstall(agent).error, None);
    }
    assert_eq!(fs::read_dir(&setup.root).unwrap().count(), 0);
}

#[test]
fn the_preview_shows_what_the_install_writes_and_writes_nothing() {
    let setup = Setup::with_codex_file(b"one\ntwo\nthree\nfour\n");
    let plan = setup.plan(Agent::Codex, false);
    assert_eq!(setup.bytes(Agent::Codex), b"one\ntwo\nthree\nfour\n");
    assert!(!setup.root.join(".kanban").exists());

    let change = plan.change.clone().unwrap();
    assert_eq!(change.kind, ChangeKind::Add);
    assert_eq!(change.text, codex_block());
    let path = setup.file(Agent::Codex);
    let added = format!("\n{}\n", codex_block());
    let expected = format!(
        "--- {0}\n+++ {0}\n@@ -2,3 +2,{1} @@\n two\n three\n four\n{2}",
        path.display(),
        3 + added.lines().count(),
        added
            .lines()
            .map(|line| format!("+{line}\n"))
            .collect::<String>()
    );
    assert_eq!(change.diff, expected);

    let installed = setup.install(Agent::Codex);
    assert_eq!(installed.change, Some(change));
    assert_eq!(installed.backup_path, plan.backup_path);
    assert_eq!(
        fs::read(installed.backup_path.unwrap()).unwrap(),
        b"one\ntwo\nthree\nfour\n"
    );
}

#[test]
fn an_install_refuses_a_preview_that_no_longer_matches() {
    let change_the_file = |setup: &Setup| {
        fs::write(setup.file(Agent::Codex), "changed\n").unwrap();
    };
    let change_the_record = |setup: &Setup| {
        fs::write(setup.file(Agent::Codex), codex_block()).unwrap();
        assert_eq!(setup.try_install(Agent::Codex, true).error, None);
        fs::write(setup.file(Agent::Codex), "mine\n").unwrap();
    };
    let change_the_link = |setup: &Setup| {
        fs::rename(setup.file(Agent::Codex), setup.root.join("other.md")).unwrap();
        symlink(setup.root.join("other.md"), setup.file(Agent::Codex)).unwrap();
    };
    let changes: [&dyn Fn(&Setup); 3] = [&change_the_file, &change_the_record, &change_the_link];
    for change in changes {
        let setup = Setup::with_codex_file(b"mine\n");
        let token = setup.plan(Agent::Codex, false).token.unwrap();
        change(&setup);
        let before = setup.bytes(Agent::Codex);
        let stale = instructions::install(&setup.home, request(Agent::Codex, false), &token);
        assert!(stale.error.unwrap().contains("changed since the preview"));
        assert!(!stale.changed);
        assert_eq!(setup.bytes(Agent::Codex), before);
    }
}

#[test]
fn a_preview_holds_only_for_the_profile_it_was_read_from() {
    let setup = Setup::new();
    let shared = setup.root.join("shared.md");
    fs::write(&shared, "mine\n").unwrap();
    let [first, second] = ["first", "second"].map(|directory| {
        fs::create_dir(setup.root.join(directory)).unwrap();
        symlink(&shared, setup.root.join(directory).join("AGENTS.md")).unwrap();
        setup.codex_profile(directory)
    });
    let request = request(Agent::Codex, false);
    let plan = instructions::plan_install(&first, request);
    let token = plan.token.unwrap();

    let refused = instructions::install(&second, request, &token);
    assert!(refused.error.unwrap().contains("changed since the preview"));
    assert_eq!(fs::read(&shared).unwrap(), b"mine\n");
    assert_eq!(setup.files_in("second"), ["AGENTS.md"]);

    let installed = instructions::install(&first, request, &token);
    assert_eq!(installed.error, None);
    assert_eq!(installed.backup_path, plan.backup_path);
    assert!(installed
        .backup_path
        .unwrap()
        .starts_with(setup.root.join("first")));

    let added = instructions::plan_install(&first, request).token.unwrap();
    let refused = instructions::uninstall_confirmed(&second, request, &added);
    assert!(refused.error.unwrap().contains("changed since the preview"));
    assert!(instructions::uninstall_confirmed(&first, request, &added).changed);
}

#[test]
fn a_confirmed_uninstall_removes_only_what_was_shown() {
    let add_a_line = |setup: &Setup| {
        let edited = [&setup.bytes(Agent::Codex)[..], b"more\n"].concat();
        fs::write(setup.file(Agent::Codex), edited).unwrap();
    };
    let record_another_copy = |setup: &Setup| {
        setup.make_older(Agent::Codex);
    };
    let forget_the_block = |setup: &Setup| fs::remove_file(setup.record_path()).unwrap();
    let changes: [&dyn Fn(&Setup); 3] = [&add_a_line, &record_another_copy, &forget_the_block];
    for change in changes {
        let setup = Setup::with_codex_file(b"mine\n");
        setup.install(Agent::Codex);
        let token = setup.plan(Agent::Codex, true).token.unwrap();
        change(&setup);
        let before = (
            setup.bytes(Agent::Codex),
            fs::read(setup.record_path()).ok(),
        );

        let confirmed = |token: &str| {
            instructions::uninstall_confirmed(&setup.home, request(Agent::Codex, true), token)
        };
        let refused = confirmed(&token);
        assert_nothing_changed(&refused);
        assert!(refused.error.unwrap().contains("changed since the preview"));
        let after = (
            setup.bytes(Agent::Codex),
            fs::read(setup.record_path()).ok(),
        );
        assert_eq!(after, before);

        let fresh = setup.plan(Agent::Codex, true).token.unwrap();
        let removed = confirmed(&fresh);
        assert_eq!(removed.error, None);
        assert_eq!(removed.changed, before.1.is_some());
    }
}

#[test]
fn a_confirmed_uninstall_leaves_another_profile_alone() {
    let setup = Setup::new();
    let [shown, other] = ["shown", "other"].map(|directory| {
        fs::create_dir(setup.root.join(directory)).unwrap();
        let home = setup.codex_profile(directory);
        let request = request(Agent::Codex, true);
        let token = instructions::plan_install(&home, request).token.unwrap();
        assert!(instructions::install(&home, request, &token).changed);
        home
    });
    let request = request(Agent::Codex, true);
    let token = instructions::plan_install(&shown, request).token.unwrap();

    let refused = instructions::uninstall_confirmed(&other, request, &token);
    assert_nothing_changed(&refused);
    assert!(refused.error.unwrap().contains("changed since the preview"));
    assert!(setup.root.join("other/AGENTS.md").exists());

    assert!(instructions::uninstall_confirmed(&shown, request, &token).changed);
    assert!(!setup.root.join("shown/AGENTS.md").exists());
    assert!(setup.root.join("other/AGENTS.md").exists());
}

#[test]
fn a_plain_preview_does_not_permit_an_adoption() {
    let setup = Setup::with_codex_file(b"");
    fs::write(setup.file(Agent::Codex), codex_block()).unwrap();
    let token = setup.plan(Agent::Codex, false).token.unwrap();
    let report = instructions::install(&setup.home, request(Agent::Codex, true), &token);
    assert!(report.error.unwrap().contains("changed since the preview"));
    assert!(!setup.record_path().exists());
}

#[test]
fn an_untouched_older_copy_is_updated_in_place() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        if agent == Agent::Codex {
            fs::write(setup.file(agent), "before\n").unwrap();
        }
        setup.install(agent);
        let older = setup.make_older(agent);
        if agent == Agent::Codex {
            let file = String::from_utf8(setup.bytes(agent)).unwrap();
            fs::write(setup.file(agent), format!("{file}after\n")).unwrap();
        }
        let before = setup.bytes(agent);
        assert_eq!(setup.state(agent), InstructionsState::UpdateAvailable);

        let diff = setup.plan(agent, false).change.unwrap().diff;
        let removed: Vec<_> = diff
            .lines()
            .filter(|line| line.starts_with("- ") || line.starts_with("-- "))
            .collect();
        assert_eq!(removed.len(), 1, "{diff}");
        assert!(removed[0].contains("ask first"));

        let updated = setup.install(agent);
        assert_eq!(updated.change.unwrap().kind, ChangeKind::Update);
        assert_eq!(fs::read(updated.backup_path.unwrap()).unwrap(), before);
        let file = String::from_utf8(setup.bytes(agent)).unwrap();
        match agent {
            Agent::Claude => assert_eq!(file, TEMPLATE),
            Agent::Codex => {
                assert_eq!(file, format!("before\n\n{}\nafter\n", codex_block()));
            }
        }
        assert!(!file.contains(&older));

        let removed = setup.uninstall(agent);
        assert!(removed.changed);
        if agent == Agent::Codex {
            assert_eq!(setup.bytes(agent), b"before\nafter\n");
        }
    }
}

#[test]
fn a_newer_copy_is_left_for_the_newer_kanban() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        setup.make_older(agent);
        let mut record = setup.record();
        record["entries"][0]["revision"] = json!(TEMPLATE_REVISION + 1);
        setup.write_record(&record);
        let newer = setup.bytes(agent);

        let shown = setup.status(agent).installed_text.unwrap();
        assert!(shown.contains("ask first"));
        assert!(String::from_utf8(newer.clone()).unwrap().contains(&shown));
        assert_nothing_changed(&setup.install(agent));
        assert_eq!(setup.bytes(agent), newer);
        assert!(setup.uninstall(agent).changed);
    }
}

#[test]
fn edited_text_is_never_replaced() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        setup.make_older(agent);
        let edited = String::from_utf8(setup.bytes(agent))
            .unwrap()
            .replace("ask first", "never ask");
        fs::write(setup.file(agent), &edited).unwrap();

        assert_eq!(setup.state(agent), InstructionsState::Edited);
        assert_eq!(setup.status(agent).installed_text, None);
        for adopt in [false, true] {
            let refused = setup.try_install(agent, adopt);
            assert_eq!(refused.state, InstructionsState::Edited);
            assert_nothing_changed(&refused);
            assert!(refused.error.unwrap().contains("You changed"));
        }
        assert_eq!(setup.bytes(agent), edited.as_bytes());
        assert_eq!(setup.status(agent).error, None);

        fs::remove_file(setup.file(agent)).unwrap();
        assert!(setup.install(agent).changed);
    }
}

#[test]
fn an_uninstall_keeps_edited_text_and_forgets_it() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        let edited = String::from_utf8(setup.bytes(agent))
            .unwrap()
            .replace("Kanban", "Board");
        fs::write(setup.file(agent), &edited).unwrap();

        let kept = setup.uninstall(agent);
        assert_eq!(kept.error, None);
        assert_eq!(kept.state, InstructionsState::Edited);
        assert_nothing_changed(&kept);
        let path = setup.file(agent).display().to_string();
        assert!(kept.reason.unwrap().contains(&path));
        assert_eq!(setup.bytes(agent), edited.as_bytes());
        assert!(!setup.record_path().exists());
        assert_eq!(setup.state(agent), InstructionsState::Conflict);
    }
}

#[test]
fn an_uninstall_of_untouched_text_restores_the_original() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);

        let removed = setup.uninstall(agent);
        assert_eq!(removed.error, None);
        assert_eq!(removed.state, InstructionsState::NotAdded);
        assert!(removed.changed);
        assert!(!setup.file(agent).exists());
        assert!(!setup.record_path().exists());
        assert_eq!(setup.files_in(".kanban"), [""; 0]);

        let repeat = setup.uninstall(agent);
        assert_eq!(repeat.error, None);
        assert_nothing_changed(&repeat);
    }
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    setup.uninstall(Agent::Claude);
    assert!(setup.root.join(".claude/rules").is_dir());
}

#[test]
fn an_uninstall_backs_up_a_file_only_if_it_holds_text_of_the_user() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        assert_eq!(setup.uninstall(agent).backup_path, None);
        let directory = setup.file(agent).parent().unwrap().to_owned();
        assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
    }

    let setup = Setup::with_agents();
    fs::create_dir(setup.root.join(".claude/rules")).unwrap();
    fs::write(setup.file(Agent::Claude), TEMPLATE).unwrap();
    assert_eq!(setup.try_install(Agent::Claude, true).error, None);
    assert_eq!(setup.uninstall(Agent::Claude).backup_path, None);
    assert_eq!(setup.files_in(".claude/rules"), [""; 0]);

    let setup = Setup::with_agents();
    setup.install(Agent::Codex);
    let mut file = setup.bytes(Agent::Codex);
    file.extend(b"mine\n");
    fs::write(setup.file(Agent::Codex), &file).unwrap();
    let removed = setup.uninstall(Agent::Codex);
    assert_eq!(fs::read(removed.backup_path.unwrap()).unwrap(), file);
    assert_eq!(setup.bytes(Agent::Codex), b"mine\n");
}

#[test]
fn a_file_in_place_of_the_config_directory_is_an_error_and_stays() {
    for (agent, name) in [(Agent::Claude, ".claude"), (Agent::Codex, ".codex")] {
        let setup = Setup::new();
        let directory = setup.root.join(name);
        fs::write(&directory, "mine").unwrap();
        for failed in [
            setup.status(agent),
            setup.plan(agent, false),
            setup.try_install(agent, false),
            setup.uninstall(agent),
        ] {
            assert_eq!(failed.state, InstructionsState::Invalid);
            assert!(failed.error.unwrap().contains(directory.to_str().unwrap()));
            assert!(!failed.changed);
        }
        assert_eq!(fs::read_to_string(&directory).unwrap(), "mine");
    }
}

#[test]
fn text_that_is_gone_is_neither_restored_nor_an_error() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        fs::remove_file(setup.file(agent)).unwrap();
        assert_eq!(setup.state(agent), InstructionsState::NotAdded);
        assert!(!setup.file(agent).exists());

        let removed = setup.uninstall(agent);
        assert_eq!(removed.error, None);
        assert_nothing_changed(&removed);
        assert!(!setup.record_path().exists());
    }
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    fs::remove_dir_all(setup.root.join(".claude")).unwrap();
    assert_eq!(setup.uninstall_all()[0].error, None);
    assert!(!setup.record_path().exists());
}

#[test]
fn an_unowned_copy_changes_hands_only_through_adoption() {
    let crlf = TEMPLATE.replace('\n', "\r\n");
    let inputs = [
        (Agent::Claude, TEMPLATE.to_owned()),
        (Agent::Claude, crlf.clone()),
        (Agent::Claude, TEMPLATE.trim_end().to_owned()),
        (Agent::Claude, format!("{TEMPLATE}\n")),
        (Agent::Claude, format!("{TEMPLATE}\r\n")),
        (Agent::Claude, format!("{crlf}\n")),
        (Agent::Claude, format!("{crlf}\r\n")),
        (Agent::Claude, TEMPLATE.trim_end().replace('\n', "\r\n")),
        (Agent::Codex, format!("mine\n\n{}\n", codex_block())),
        (
            Agent::Codex,
            format!("mine\n\n{}\n", codex_block()).replace('\n', "\r\n"),
        ),
    ];
    for (agent, original) in inputs {
        let setup = Setup::with_agents();
        fs::create_dir_all(setup.file(agent).parent().unwrap()).unwrap();
        fs::write(setup.file(agent), &original).unwrap();
        let files = fs::read_dir(setup.file(agent).parent().unwrap())
            .unwrap()
            .count();

        let status = setup.status(agent);
        assert_eq!(status.state, InstructionsState::Conflict);
        assert!(status.adoptable);
        assert!(status.reason.unwrap().contains("no record"));
        let refused = setup.try_install(agent, false);
        assert!(refused.error.is_some());
        assert_nothing_changed(&setup.uninstall(agent));
        assert!(!setup.record_path().exists());

        let adopted = setup.try_install(agent, true);
        assert_eq!(adopted.error, None);
        assert_eq!(adopted.state, InstructionsState::Added);
        assert_eq!(adopted.change.as_ref().unwrap().kind, ChangeKind::Adopt);
        assert_nothing_changed(&adopted);
        assert_eq!(setup.bytes(agent), original.as_bytes());
        assert_eq!(
            fs::read_dir(setup.file(agent).parent().unwrap())
                .unwrap()
                .count(),
            files
        );
        assert_eq!(setup.state(agent), InstructionsState::Added);

        assert!(setup.uninstall(agent).changed);
        match agent {
            Agent::Claude => assert!(!setup.file(agent).exists()),
            Agent::Codex => {
                let (before, after) = original.split_once(BEGIN).unwrap();
                let after = after.split_once(END).unwrap().1;
                assert_eq!(setup.bytes(agent), format!("{before}{after}").as_bytes());
            }
        }
    }
}

#[test]
fn text_that_the_user_brought_up_to_date_can_be_adopted() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        setup.install(agent);
        let current = setup.bytes(agent);
        setup.make_older(agent);
        fs::write(setup.file(agent), &current).unwrap();

        let status = setup.status(agent);
        assert_eq!(status.state, InstructionsState::Edited);
        assert!(status.adoptable);
        assert!(setup.try_install(agent, false).error.is_some());
        assert_eq!(setup.try_install(agent, true).error, None);
        assert_eq!(setup.state(agent), InstructionsState::Added);
        assert_eq!(setup.bytes(agent), current);
        assert_eq!(setup.record()["entries"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn an_adopted_copy_without_its_final_line_break_is_updated_whole() {
    let setup = Setup::with_agents();
    let rule = setup.file(Agent::Claude);
    fs::create_dir_all(rule.parent().unwrap()).unwrap();
    fs::write(&rule, TEMPLATE.trim_end()).unwrap();
    assert_eq!(setup.try_install(Agent::Claude, true).error, None);
    assert_nothing_changed(&setup.install(Agent::Claude));

    setup.make_older(Agent::Claude);
    assert_eq!(
        setup.state(Agent::Claude),
        InstructionsState::UpdateAvailable
    );
    assert!(setup.install(Agent::Claude).changed);
    assert_eq!(setup.bytes(Agent::Claude), TEMPLATE.as_bytes());
}

#[test]
fn a_different_unowned_copy_is_a_conflict_even_with_adopt() {
    let crlf = TEMPLATE.replace('\n', "\r\n");
    let copies = [
        (Agent::Claude, "my own rule\n".to_owned()),
        (Agent::Claude, String::new()),
        (Agent::Claude, format!("{TEMPLATE}\n\n")),
        (Agent::Claude, format!("{TEMPLATE}\n\r\n")),
        (Agent::Claude, format!("{crlf}\r")),
        (Agent::Claude, crlf.strip_suffix('\n').unwrap().to_owned()),
        (Agent::Claude, crlf.replacen("\r\n\r\n", "\r\n\n", 1)),
        (Agent::Claude, format!("{TEMPLATE} ")),
        (Agent::Codex, format!("{BEGIN}\nmy own rule\n{END}\n")),
        (Agent::Codex, format!("{BEGIN}\n{TEMPLATE}\n{END}\n")),
    ];
    for (agent, theirs) in copies {
        let setup = Setup::with_agents();
        fs::create_dir_all(setup.file(agent).parent().unwrap()).unwrap();
        fs::write(setup.file(agent), &theirs).unwrap();
        for adopt in [false, true] {
            let refused = setup.try_install(agent, adopt);
            assert_eq!(refused.state, InstructionsState::Conflict);
            assert!(!refused.adoptable);
            assert!(refused.error.unwrap().contains("no record"));
        }
        let kept = setup.uninstall(agent);
        assert_eq!(kept.error, None);
        assert_nothing_changed(&kept);
        assert_eq!(setup.bytes(agent), theirs.as_bytes());
        assert!(!setup.record_path().exists());
    }
}

#[test]
fn installing_and_uninstalling_gives_back_every_byte() {
    let originals: [&[u8]; 14] = [
        b"",
        b"\n",
        b"mine\n",
        b"mine",
        b"mine\n\n",
        b"mine\n\n\n",
        b"mine\r\n",
        b"mine\r\ntwo",
        b"mine\r\n\r\n",
        b"\xef\xbb\xbfmine\n",
        b"\xef\xbb\xbf",
        b"\xef\xbb\xbfmine\r\nno newline",
        b"caf\xe9 \xff\xfe\nmine\n",
        b"mixed\r\nendings\n",
    ];
    for original in originals {
        let setup = Setup::with_codex_file(original);
        setup.install(Agent::Codex);
        let installed = setup.bytes(Agent::Codex);
        assert!(installed.starts_with(original));
        let added = String::from_utf8(installed[original.len()..].to_vec()).unwrap();
        let has_crlf = original.windows(2).any(|pair| pair == b"\r\n");
        assert_eq!(
            added.matches("\r\n").count(),
            if has_crlf {
                added.matches('\n').count()
            } else {
                0
            }
        );

        setup.make_older(Agent::Codex);
        setup.install(Agent::Codex);
        assert_eq!(setup.bytes(Agent::Codex), installed);

        assert!(setup.uninstall(Agent::Codex).changed);
        assert_eq!(setup.bytes(Agent::Codex), original, "{original:?}");
    }
}

#[test]
fn text_added_around_the_block_later_survives_an_uninstall() {
    let block = codex_block();
    let cases = [
        (
            "mine\n",
            format!("mine\n\n{block}\nlater\n"),
            "mine\nlater\n",
        ),
        (
            "mine\n",
            format!("mine\n\n{block}\n\nlater\n"),
            "mine\n\nlater\n",
        ),
        ("mine", format!("mine\n\n{block}\nlater\n"), "mine\nlater\n"),
        ("mine", format!("mine\n\n{block}later"), "mine\nlater"),
        (
            "mine\n",
            format!("mine\n\nbetween\n{block}\nlater\n"),
            "mine\n\nbetween\nlater\n",
        ),
        (
            "mine\n",
            format!("mine\n\nbetween {block}\nlater\n"),
            "mine\n\nbetween \nlater\n",
        ),
        (
            "mine\n",
            format!("mine\n\nbetween\n{block}\n"),
            "mine\n\nbetween\n",
        ),
        ("", format!("first\n{block}\n"), "first\n"),
        ("", format!("{block}\nlater\n"), "later\n"),
        ("mine\n", block.clone(), ""),
    ];
    for (original, edited, expected) in cases {
        let setup = Setup::with_codex_file(original.as_bytes());
        setup.install(Agent::Codex);
        fs::write(setup.file(Agent::Codex), &edited).unwrap();
        assert_eq!(setup.state(Agent::Codex), InstructionsState::Added);
        assert!(setup.uninstall(Agent::Codex).changed);
        let left = String::from_utf8(setup.bytes(Agent::Codex)).unwrap();
        assert_eq!(left, expected, "{edited:?}");
    }
}

#[test]
fn a_codex_file_that_kanban_created_goes_only_when_nothing_else_is_in_it() {
    let setup = Setup::with_agents();
    setup.install(Agent::Codex);
    let mut file = setup.bytes(Agent::Codex);
    file.extend_from_slice(b"mine\n");
    fs::write(setup.file(Agent::Codex), file).unwrap();
    setup.uninstall(Agent::Codex);
    assert_eq!(setup.bytes(Agent::Codex), b"mine\n");
}

#[test]
fn ambiguous_markers_are_a_conflict_and_an_uninstall_leaves_them() {
    let block = codex_block();
    let files = [
        format!("{block}\n{block}\n"),
        format!("{END}\n{BEGIN}\n"),
        format!("{BEGIN}\n"),
        format!("{END}\n"),
        format!("{block}\n{END}\n"),
        format!("```\n{BEGIN}\n```\n{block}\n"),
    ];
    for file in &files {
        let setup = Setup::with_codex_file(file.as_bytes());
        for adopt in [false, true] {
            let refused = setup.try_install(Agent::Codex, adopt);
            assert_eq!(refused.state, InstructionsState::Conflict);
            assert!(refused.error.unwrap().contains("marker"));
        }
        assert_eq!(setup.bytes(Agent::Codex), file.as_bytes());
    }
    let setup = Setup::with_agents();
    setup.install(Agent::Codex);
    fs::write(setup.file(Agent::Codex), &files[0]).unwrap();
    let kept = setup.uninstall(Agent::Codex);
    assert_eq!(kept.error, None);
    assert!(kept.reason.unwrap().contains("stays"));
    assert_eq!(setup.bytes(Agent::Codex), files[0].as_bytes());
    assert!(!setup.record_path().exists());
}

#[test]
fn a_codex_override_is_a_warning_next_to_the_state() {
    let setup = Setup::with_agents();
    let override_file = setup.root.join(".codex/AGENTS.override.md");
    let kinds = || -> Vec<_> {
        let warnings = setup.status(Agent::Codex).warnings;
        warnings.into_iter().map(|warning| warning.kind).collect()
    };
    setup.install(Agent::Codex);
    for (contents, expected) in [(" \n\t\n", vec![]), ("mine", vec![WarningKind::NotLoaded])] {
        fs::write(&override_file, contents).unwrap();
        assert_eq!(kinds(), expected);
        assert_eq!(setup.state(Agent::Codex), InstructionsState::Added);
    }
    fs::set_permissions(&override_file, Permissions::from_mode(0o000)).unwrap();
    assert_eq!(kinds(), [WarningKind::NotChecked]);
    fs::set_permissions(&override_file, Permissions::from_mode(0o600)).unwrap();

    fs::remove_file(setup.file(Agent::Codex)).unwrap();
    let installed = setup.install(Agent::Codex);
    assert_eq!(installed.warnings[0].kind, WarningKind::NotLoaded);
    assert_eq!(installed.warnings[0].path, override_file);
    assert_eq!(fs::read_to_string(&override_file).unwrap(), "mine");
}

#[test]
fn instructions_pasted_by_hand_are_named_and_never_changed() {
    let pasted = "- Run `kan claim KAN-1`\n";
    let setup = Setup::with_agents();
    let rules = setup.root.join(".claude/rules");
    fs::create_dir(&rules).unwrap();
    let files = [
        setup.root.join(".claude/CLAUDE.md"),
        rules.join("mine.md"),
        setup.file(Agent::Codex),
    ];
    for file in &files {
        fs::write(file, pasted).unwrap();
    }
    fs::write(rules.join("notes.txt"), pasted).unwrap();
    fs::write(rules.join("other.md"), "unrelated").unwrap();

    for _ in 0..2 {
        let named: Vec<_> = Agent::ALL
            .into_iter()
            .flat_map(|agent| setup.install(agent).warnings)
            .map(|warning| {
                assert_eq!(warning.kind, WarningKind::OtherInstructions);
                assert!(warning
                    .message
                    .starts_with(&warning.path.display().to_string()));
                warning.path
            })
            .collect();
        assert_eq!(named, files);
    }
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), pasted);
    assert_eq!(fs::read_to_string(&files[1]).unwrap(), pasted);

    fs::write(setup.file(Agent::Codex), codex_block()).unwrap();
    assert!(setup.status(Agent::Codex).warnings.is_empty());
}

#[test]
fn a_linked_agents_file_is_edited_through_its_link() {
    let setup = Setup::with_agents();
    let dotfiles = setup.root.join("dotfiles.md");
    fs::write(&dotfiles, "mine\n").unwrap();
    symlink(&dotfiles, setup.file(Agent::Codex)).unwrap();

    let installed = setup.install(Agent::Codex);
    assert_eq!(installed.file_path, setup.file(Agent::Codex));
    assert_eq!(installed.resolved_path, Some(dotfiles.clone()));
    assert!(setup.file(Agent::Codex).is_symlink());
    assert!(fs::read_to_string(&dotfiles).unwrap().contains(BEGIN));

    assert!(setup.uninstall(Agent::Codex).changed);
    assert!(setup.file(Agent::Codex).is_symlink());
    assert_eq!(fs::read(&dotfiles).unwrap(), b"mine\n");
}

#[test]
fn a_linked_directory_on_the_way_to_the_rule_is_followed() {
    for link in [".claude", ".claude/rules"] {
        let setup = Setup::new();
        fs::create_dir(setup.root.join("real")).unwrap();
        if link == ".claude/rules" {
            fs::create_dir(setup.root.join(".claude")).unwrap();
        }
        symlink(setup.root.join("real"), setup.root.join(link)).unwrap();
        let resolved = match link {
            ".claude" => setup.root.join("real/rules/kanban.md"),
            _ => setup.root.join("real/kanban.md"),
        };

        let plan = setup.plan(Agent::Claude, false);
        assert_eq!(plan.resolved_path.as_ref(), Some(&resolved));
        assert_eq!(
            setup.install(Agent::Claude).resolved_path,
            Some(resolved.clone())
        );
        assert_eq!(fs::read_to_string(&resolved).unwrap(), TEMPLATE);
        assert_eq!(setup.state(Agent::Claude), InstructionsState::Added);
        assert!(setup.uninstall(Agent::Claude).changed);
        assert!(!resolved.exists());
    }
}

#[test]
fn a_rule_file_that_is_a_link_is_a_conflict() {
    let setup = Setup::with_agents();
    let target = setup.root.join("target.md");
    fs::write(&target, TEMPLATE).unwrap();
    fs::create_dir(setup.root.join(".claude/rules")).unwrap();
    symlink(&target, setup.file(Agent::Claude)).unwrap();
    let refused = setup.try_install(Agent::Claude, true);
    assert_eq!(refused.state, InstructionsState::Conflict);
    assert!(refused.error.unwrap().contains("is a link"));
    assert_eq!(setup.uninstall(Agent::Claude).error, None);

    fs::remove_file(setup.file(Agent::Claude)).unwrap();
    setup.install(Agent::Claude);
    fs::rename(setup.file(Agent::Claude), setup.root.join("moved.md")).unwrap();
    symlink(setup.root.join("moved.md"), setup.file(Agent::Claude)).unwrap();
    assert!(setup.uninstall(Agent::Claude).error.is_some());
    assert!(setup.record_path().exists());
    assert_eq!(
        fs::read_to_string(setup.root.join("moved.md")).unwrap(),
        TEMPLATE
    );
}

#[test]
fn a_dangling_link_stops_every_command() {
    for (agent, link) in [
        (Agent::Claude, ".claude"),
        (Agent::Claude, ".claude/rules"),
        (Agent::Claude, ".claude/rules/kanban.md"),
        (Agent::Codex, ".codex"),
        (Agent::Codex, ".codex/AGENTS.md"),
    ] {
        let setup = Setup::with_agents();
        setup.install(agent);
        let record = setup.record();
        let link = setup.root.join(link);
        fs::rename(&link, setup.root.join("away")).unwrap();
        symlink(setup.root.join("missing"), &link).unwrap();

        for report in [setup.try_install(agent, false), setup.uninstall(agent)] {
            assert_eq!(report.state, InstructionsState::Conflict);
            assert_nothing_changed(&report);
            let error = report.error.unwrap();
            assert!(error.starts_with(&link.display().to_string()), "{error}");
        }
        assert!(setup.uninstall_all()[0].error.is_some());
        assert_eq!(setup.record(), record);
        assert!(!setup.root.join("missing").exists());
    }
}

#[test]
fn a_link_that_leads_elsewhere_stops_every_command() {
    let retarget = |setup: &Setup| {
        fs::write(setup.root.join("second.md"), "second\n").unwrap();
        fs::remove_file(setup.file(Agent::Codex)).unwrap();
        symlink(setup.root.join("second.md"), setup.file(Agent::Codex)).unwrap();
    };
    let replace_with_a_file = |setup: &Setup| {
        fs::remove_file(setup.file(Agent::Codex)).unwrap();
        fs::copy(setup.root.join("first.md"), setup.file(Agent::Codex)).unwrap();
    };
    let remove_the_link = |setup: &Setup| fs::remove_file(setup.file(Agent::Codex)).unwrap();
    let remove_the_directory =
        |setup: &Setup| fs::remove_dir_all(setup.root.join(".codex")).unwrap();
    let moves: [&dyn Fn(&Setup); 4] = [
        &retarget,
        &replace_with_a_file,
        &remove_the_link,
        &remove_the_directory,
    ];
    for change in moves {
        let setup = Setup::with_agents();
        let first = setup.root.join("first.md");
        fs::write(&first, "first\n").unwrap();
        symlink(&first, setup.file(Agent::Codex)).unwrap();
        setup.install(Agent::Codex);
        let installed = fs::read(&first).unwrap();
        change(&setup);
        let before = fs::read(setup.file(Agent::Codex)).ok();

        for report in [
            setup.try_install(Agent::Codex, false),
            setup.uninstall(Agent::Codex),
            setup.uninstall_all().remove(0),
        ] {
            assert_eq!(report.state, InstructionsState::Conflict);
            assert_nothing_changed(&report);
            assert!(report.error.unwrap().contains("first.md"));
        }
        assert!(setup.record_path().exists());
        assert_eq!(fs::read(&first).unwrap(), installed);
        assert_eq!(fs::read(setup.file(Agent::Codex)).ok(), before);
    }
}

#[test]
fn a_recorded_file_that_cannot_be_checked_stays_recorded() {
    let remove_the_link = |setup: &Setup| fs::remove_file(setup.file(Agent::Codex)).unwrap();
    let remove_the_directory =
        |setup: &Setup| fs::remove_dir_all(setup.root.join(".codex")).unwrap();
    let keep_the_link = |_: &Setup| {};
    let changes: [&dyn Fn(&Setup); 3] = [&remove_the_link, &remove_the_directory, &keep_the_link];
    for change in changes {
        let setup = Setup::with_agents();
        let locked = setup.root.join("locked");
        let target = locked.join("AGENTS.md");
        fs::create_dir(&locked).unwrap();
        fs::write(&target, "mine\n").unwrap();
        symlink(&target, setup.file(Agent::Codex)).unwrap();
        setup.install(Agent::Codex);
        let (installed, record) = (fs::read(&target).unwrap(), setup.record());
        change(&setup);

        fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();
        let reports = [
            setup.status(Agent::Codex),
            setup.try_install(Agent::Codex, false),
            setup.uninstall(Agent::Codex),
            setup.uninstall_all().remove(0),
        ];
        fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();

        for report in reports {
            assert_eq!(report.state, InstructionsState::Invalid);
            assert_nothing_changed(&report);
            let error = report.error.unwrap();
            assert!(error.contains("ermission denied"), "{error}");
        }
        assert_eq!(setup.record(), record);
        assert_eq!(fs::read(&target).unwrap(), installed);
    }
}

#[test]
fn rules_that_cannot_be_listed_are_a_warning() {
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    let rules = setup.root.join(".claude/rules");
    fs::set_permissions(&rules, Permissions::from_mode(0o300)).unwrap();
    let report = setup.status(Agent::Claude);
    fs::set_permissions(&rules, Permissions::from_mode(0o700)).unwrap();
    assert_eq!(report.state, InstructionsState::Added);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, WarningKind::NotChecked);
    assert_eq!(report.warnings[0].path, rules);
}

#[test]
fn staged_files_of_another_process_are_left_alone() {
    for agent in Agent::ALL {
        let setup = Setup::with_agents();
        let file = setup.file(agent);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let name = file.file_name().unwrap().to_str().unwrap();
        let others = [
            format!("{name}.kanban-tmp"),
            ".kanban-tmp".into(),
            ".kanban-tmp-1".into(),
        ]
        .map(|other| file.with_file_name(other));
        for other in &others {
            fs::write(other, "theirs").unwrap();
        }
        let assert_kept = || {
            for other in &others {
                assert_eq!(fs::read_to_string(other).unwrap(), "theirs");
            }
        };

        setup.install(agent);
        assert_kept();
        setup.make_older(agent);
        setup.install(agent);
        assert_kept();
        assert!(setup.uninstall(agent).changed);
        assert_kept();

        setup.install(agent);
        let edited = String::from_utf8(setup.bytes(agent)).unwrap();
        fs::write(&file, edited.replace("Kanban", "Board")).unwrap();
        assert_eq!(setup.uninstall(agent).error, None);
        assert_kept();
    }
}

#[test]
fn a_linked_file_can_have_the_longest_name_the_file_system_allows() {
    let setup = Setup::with_agents();
    let target = setup.root.join(format!("{}.md", "a".repeat(252)));
    fs::write(&target, "mine\n").unwrap();
    symlink(&target, setup.file(Agent::Codex)).unwrap();
    setup.install(Agent::Codex);
    setup.make_older(Agent::Codex);
    setup.install(Agent::Codex);
    assert_eq!(setup.uninstall(Agent::Codex).error, None);
    assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");
}

#[test]
fn an_install_that_cannot_save_the_record_reports_no_change() {
    for adopt in [false, true] {
        let setup = Setup::with_agents();
        if adopt {
            fs::create_dir(setup.root.join(".claude/rules")).unwrap();
            fs::write(setup.file(Agent::Claude), TEMPLATE).unwrap();
        }
        fs::create_dir_all(setup.root.join(".kanban/instructions.json.kanban-tmp")).unwrap();
        let failed = setup.try_install(Agent::Claude, adopt);
        assert!(failed.error.is_some());
        assert!(!failed.changed);
        let now = setup.status(Agent::Claude);
        assert_eq!(
            (failed.state, failed.adoptable, failed.reason),
            (now.state, now.adoptable, now.reason)
        );
        assert_eq!(failed.adoptable, adopt);
    }
}

#[test]
fn a_failure_after_the_change_still_reports_the_new_state() {
    for agent in Agent::ALL {
        let setup = Setup::with_codex_file(b"mine\n");
        let directory = setup.file(agent).parent().unwrap().to_owned();
        fs::create_dir_all(&directory).unwrap();
        // Files in the folder can change, but the folder itself cannot be opened to sync it.
        let without_sync = |command: &dyn Fn() -> InstructionsReport| {
            fs::set_permissions(&directory, Permissions::from_mode(0o300)).unwrap();
            let report = command();
            fs::set_permissions(&directory, Permissions::from_mode(0o700)).unwrap();
            report
        };

        let install = || setup.try_install(agent, false);
        let uninstall = || setup.uninstall(agent);
        let commands: [(&dyn Fn() -> _, _); 2] = [
            (&install, InstructionsState::Added),
            (&uninstall, InstructionsState::NotAdded),
        ];
        for (command, state) in commands {
            let report = without_sync(command);
            assert!(report.error.is_some());
            assert!(report.changed);
            assert_eq!(report.state, state);
            assert_eq!(setup.state(agent), state);
            assert!(setup.record_path().exists());

            let repeat = command();
            assert_eq!((repeat.error, repeat.changed), (None, false));
            assert_eq!(repeat.state, state);
        }
        assert!(!setup.record_path().exists());
    }
}

#[test]
fn a_record_that_cannot_be_cleaned_up_stops_an_uninstall() {
    for recorded in [false, true] {
        let setup = Setup::with_agents();
        if recorded {
            setup.install(Agent::Claude);
        }
        let blocked = setup.root.join(".kanban/instructions.json.kanban-tmp");
        fs::create_dir_all(&blocked).unwrap();

        let all = instructions::uninstall_all(&setup.home, TIME).unwrap_err();
        let one = setup.uninstall(Agent::Claude).error.unwrap();
        for error in [all.to_string(), one] {
            assert!(error.contains(blocked.to_str().unwrap()), "{error}");
        }
        assert_eq!(setup.file(Agent::Claude).exists(), recorded);

        fs::remove_dir(&blocked).unwrap();
        assert_eq!(setup.uninstall_all().len(), usize::from(recorded));
        assert_eq!(setup.files_in(".kanban"), [""; 0]);
    }
}

#[test]
fn one_file_under_two_paths_is_one_destination() {
    let setup = Setup::with_agents();
    setup.install(Agent::Codex);
    symlink(setup.root.join(".codex"), setup.root.join("link")).unwrap();
    let linked = setup.codex_profile("link");
    let request = request(Agent::Codex, false);
    let token = instructions::plan_install(&linked, request).token.unwrap();
    let repeat = instructions::install(&linked, request, &token);
    assert_eq!(repeat.error, None);
    assert_eq!(repeat.state, InstructionsState::Added);
    assert_nothing_changed(&repeat);
    assert_eq!(setup.record()["entries"].as_array().unwrap().len(), 1);

    assert!(instructions::uninstall(&linked, Agent::Codex, TIME).changed);
    assert!(!setup.record_path().exists());
    assert!(!setup.file(Agent::Codex).exists());
}

#[test]
fn both_agents_cannot_share_one_file() {
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    symlink(setup.file(Agent::Claude), setup.file(Agent::Codex)).unwrap();
    let refused = setup.try_install(Agent::Codex, false);
    assert_eq!(refused.state, InstructionsState::Conflict);
    assert!(refused.error.unwrap().contains("Claude Code"));
    assert_eq!(setup.state(Agent::Claude), InstructionsState::Added);
}

#[test]
fn uninstall_all_removes_recorded_files_that_the_environment_does_not_name() {
    let setup = Setup::with_agents();
    let elsewhere = setup.root.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let other = setup.codex_profile("elsewhere");
    let request = request(Agent::Codex, false);
    let token = instructions::plan_install(&other, request).token.unwrap();
    assert!(instructions::install(&other, request, &token).changed);
    setup.install(Agent::Claude);
    setup.install(Agent::Codex);
    assert_eq!(setup.record()["entries"].as_array().unwrap().len(), 3);

    let reports = setup.uninstall_all();
    assert_eq!(reports.len(), 3);
    assert!(reports.iter().all(|report| report.changed));
    assert!(!elsewhere.join("AGENTS.md").exists());
    assert!(!setup.record_path().exists());
    assert!(setup.uninstall_all().is_empty());
}

#[test]
fn a_failure_at_one_file_keeps_only_its_record() {
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    setup.install(Agent::Codex);
    let codex = setup.root.join(".codex");
    fs::set_permissions(&codex, Permissions::from_mode(0o500)).unwrap();
    let reports = setup.uninstall_all();
    fs::set_permissions(&codex, Permissions::from_mode(0o700)).unwrap();

    assert!(reports[0].changed);
    assert!(reports[1].error.is_some());
    assert!(!setup.file(Agent::Claude).exists());
    assert!(setup.file(Agent::Codex).exists());
    let entries = setup.record()["entries"].clone();
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["agent"], "codex");
    assert!(setup.uninstall(Agent::Codex).changed);
}

#[test]
fn a_failed_install_leaves_the_file_and_the_record_as_they_were() {
    let setup = Setup::with_codex_file(b"mine\n");
    let codex = setup.root.join(".codex");
    for older in [false, true] {
        if older {
            setup.install(Agent::Codex);
            setup.make_older(Agent::Codex);
        }
        let file = setup.bytes(Agent::Codex);
        let record = older.then(|| setup.record());
        fs::set_permissions(&codex, Permissions::from_mode(0o500)).unwrap();
        let failed = setup.try_install(Agent::Codex, false);
        fs::set_permissions(&codex, Permissions::from_mode(0o700)).unwrap();
        assert!(failed.error.is_some());
        assert!(!failed.changed);
        assert_eq!(setup.bytes(Agent::Codex), file);
        assert_eq!(setup.record_path().exists(), older);
        assert_eq!(older.then(|| setup.record()), record);
    }
}

#[test]
fn an_unreadable_record_is_an_error_and_never_an_empty_one() {
    let records = [
        "",
        "{",
        "[]",
        "{\"version\":1}",
        "{\"version\":2,\"entries\":[]}",
        "{\"version\":1,\"entries\":[{\"agent\":\"codex\",\"path\":\"/x/AGENTS.md\",\"resolved_path\":\"x/AGENTS.md\",\"sha256\":\"\",\"revision\":1,\"separator_before\":\"\",\"separator_after\":\"\",\"created_file\":true,\"staged\":1}]}",
        "{\"version\":1,\"entries\":[{\"agent\":\"codex\",\"path\":\"/etc/passwd\",\"resolved_path\":\"/etc/passwd\",\"sha256\":\"\",\"revision\":1,\"separator_before\":\"\",\"separator_after\":\"\",\"created_file\":true}]}",
    ];
    for record in records {
        let setup = Setup::with_agents();
        setup.install(Agent::Codex);
        fs::write(setup.record_path(), record).unwrap();
        let before = setup.bytes(Agent::Codex);
        for agent in Agent::ALL {
            for report in [
                setup.status(agent),
                setup.plan(agent, true),
                setup.try_install(agent, true),
                setup.uninstall(agent),
            ] {
                assert_eq!(report.state, InstructionsState::Invalid);
                assert!(report.error.unwrap().contains("instructions.json"));
            }
        }
        let error = instructions::uninstall_all(&setup.home, TIME).unwrap_err();
        assert!(error.to_string().contains("instructions.json"));
        assert_eq!(setup.bytes(Agent::Codex), before);
        assert!(!setup.file(Agent::Claude).exists());
        assert_eq!(fs::read_to_string(setup.record_path()).unwrap(), record);
    }
}

#[test]
fn a_file_that_cannot_be_read_is_invalid_and_stays_recorded() {
    let setup = Setup::with_agents();
    setup.install(Agent::Codex);
    fs::remove_file(setup.file(Agent::Codex)).unwrap();
    fs::create_dir(setup.file(Agent::Codex)).unwrap();
    for report in [
        setup.status(Agent::Codex),
        setup.try_install(Agent::Codex, false),
        setup.uninstall(Agent::Codex),
    ] {
        assert_eq!(report.state, InstructionsState::Invalid);
        assert!(report.error.is_some());
    }
    assert!(setup.record_path().exists());
}

#[test]
fn a_backup_next_to_the_rule_is_not_a_rule() {
    let setup = Setup::with_agents();
    setup.install(Agent::Claude);
    setup.make_older(Agent::Claude);
    let updated = setup.install(Agent::Claude);
    let backup = updated.backup_path.unwrap();
    assert_eq!(backup.parent(), setup.file(Agent::Claude).parent());
    let rules: Vec<_> = setup
        .files_in(".claude/rules")
        .into_iter()
        .filter(|name| Path::new(name).extension().unwrap() == "md")
        .collect();
    assert_eq!(rules, ["kanban.md"]);
}

#[test]
fn a_rewritten_file_keeps_its_permissions() {
    let setup = Setup::with_codex_file(b"mine\n");
    fs::set_permissions(setup.file(Agent::Codex), Permissions::from_mode(0o640)).unwrap();
    setup.install(Agent::Codex);
    setup.uninstall(Agent::Codex);
    let mode = fs::metadata(setup.file(Agent::Codex))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn concurrent_installs_and_uninstalls_leave_one_block_or_none() {
    let setup = Setup::with_codex_file(b"mine\n");
    std::thread::scope(|scope| {
        for worker in 0..4 {
            let setup = &setup;
            scope.spawn(move || {
                for _ in 0..10 {
                    if worker % 2 == 0 {
                        setup.try_install(Agent::Codex, false);
                    } else {
                        setup.uninstall(Agent::Codex);
                    }
                }
            });
        }
    });
    let state = setup.state(Agent::Codex);
    assert!(
        matches!(
            state,
            InstructionsState::Added | InstructionsState::NotAdded
        ),
        "{state:?}"
    );
    setup.uninstall(Agent::Codex);
    assert_eq!(setup.bytes(Agent::Codex), b"mine\n");
    assert!(!setup.record_path().exists());
}
