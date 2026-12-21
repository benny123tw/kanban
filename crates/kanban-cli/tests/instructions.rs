#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kanban_core::instructions::TEMPLATE;
use kanban_core::{IssueKey, Kanban, TaskCommand};
use serde_json::Value;

struct Setup {
    _dir: tempfile::TempDir,
    home: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir(home.join(".claude")).unwrap();
        fs::create_dir(home.join(".codex")).unwrap();
        Self { _dir: dir, home }
    }

    fn claude(&self) -> PathBuf {
        self.home.join(".claude/rules/kanban.md")
    }

    fn codex(&self) -> PathBuf {
        self.home.join(".codex/AGENTS.md")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kan"));
        command
            .env("HOME", &self.home)
            .env("KANBAN_HOME", self.home.join("board"))
            .current_dir(&self.home);
        for name in [
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "KANBAN_SESSION",
            "CLAUDE_CODE_SESSION_ID",
            "CODEX_SESSION_ID",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn kan(&self, args: &str) -> Output {
        self.command()
            .arg("instructions")
            .args(args.split_whitespace())
            .output()
            .unwrap()
    }

    fn text(&self, args: &str, code: i32) -> String {
        let output = self.kan(args);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, args: &str) -> Value {
        let output = self.kan(&format!("{args} --json"));
        let json: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), json["ok"] == true);
        json
    }
}

fn state_line(agent: &str, state: &str, path: &Path) -> String {
    format!("{agent} {state}  {}", path.display())
}

fn assert_has_line(text: &str, line: &str) {
    assert!(text.lines().any(|printed| printed == line), "{text}");
}

#[test]
fn a_dry_run_prints_the_plan_and_an_install_carries_it_out() {
    let setup = Setup::new();
    fs::write(setup.codex(), "mine\n").unwrap();
    let agents = "--agent claude --agent codex";

    let plan = setup.text(&format!("install {agents} --dry-run"), 0);
    assert_has_line(&plan, &state_line("claude", "not_added", &setup.claude()));
    assert_has_line(&plan, &state_line("codex", "not_added", &setup.codex()));
    assert_eq!(plan.matches("would add, for all your projects").count(), 2);
    assert_has_line(&plan, "    --- /dev/null");
    assert_has_line(&plan, "    +<!-- kanban:begin -->");
    assert_eq!(plan.matches("would back up to").count(), 1);
    assert!(!setup.claude().exists());
    assert_eq!(fs::read_to_string(setup.codex()).unwrap(), "mine\n");
    assert!(!setup.home.join(".kanban").exists());

    let installed = setup.json(&format!("install {agents}"));
    assert_eq!(installed["agents"][0]["state"], "added");
    assert_eq!(installed["agents"][0]["change"]["kind"], "add");
    assert_eq!(installed["agents"][0]["change"]["text"], TEMPLATE);
    assert!(installed["agents"][0]["backup_path"].is_null());
    let backup = installed["agents"][1]["backup_path"].as_str().unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), "mine\n");
    assert_eq!(fs::read_to_string(setup.claude()).unwrap(), TEMPLATE);

    let repeat = setup.json(&format!("install {agents}"));
    for report in repeat["agents"].as_array().unwrap() {
        assert_eq!(report["state"], "added");
        assert_eq!(report["changed"], false);
        assert!(report["change"].is_null());
    }
    let status = setup.text("status", 0);
    assert_has_line(&status, &state_line("claude", "added", &setup.claude()));
    assert_has_line(&status, &state_line("codex", "added", &setup.codex()));

    let removed = setup.text(&format!("uninstall {agents}"), 0);
    assert_has_line(
        &removed,
        &state_line("claude", "not_added", &setup.claude()),
    );
    assert!(!setup.claude().exists());
    assert_eq!(fs::read_to_string(setup.codex()).unwrap(), "mine\n");
    assert_eq!(
        setup.text("uninstall --all", 0),
        "Kanban has no record of adding instructions; nothing changed.\n"
    );
}

#[test]
fn a_missing_agent_fails_an_install_and_not_a_dry_run() {
    let setup = Setup::new();
    fs::remove_dir(setup.home.join(".codex")).unwrap();
    let args = "install --agent codex --agent claude";
    let dry_run = setup.text(&format!("{args} --dry-run"), 0);
    assert_has_line(&dry_run, &state_line("codex", "not_found", &setup.codex()));
    let installed = setup.text(args, 1);
    assert!(installed.contains("error not found: "), "{installed}");
    assert!(!setup.home.join(".codex").exists());
    assert!(setup.claude().exists());
}

#[test]
fn edited_text_fails_an_install_and_not_an_uninstall() {
    let setup = Setup::new();
    setup.text("install --agent claude", 0);
    fs::write(setup.claude(), "my version\n").unwrap();

    let status = setup.text("status", 0);
    assert_has_line(&status, &state_line("claude", "edited", &setup.claude()));
    for args in ["install --agent claude", "install --agent claude --dry-run"] {
        assert!(setup.text(args, 1).contains("  error You changed"));
    }
    let kept = setup.text("uninstall --all", 0);
    assert_has_line(&kept, &state_line("claude", "edited", &setup.claude()));
    assert!(kept.contains("stays there"));
    assert_eq!(fs::read_to_string(setup.claude()).unwrap(), "my version\n");
    assert!(!setup.home.join(".kanban/instructions.json").exists());
}

#[test]
fn an_unowned_copy_needs_adopt() {
    let setup = Setup::new();
    fs::create_dir(setup.home.join(".claude/rules")).unwrap();
    fs::write(setup.claude(), TEMPLATE).unwrap();
    let refused = setup.text("install --agent claude", 1);
    assert!(refused.contains("kan instructions install --agent claude --adopt"));
    let adopted = setup.text("install --agent claude --adopt", 0);
    assert_has_line(&adopted, &state_line("claude", "added", &setup.claude()));
    assert_has_line(&adopted, "  adopted the text as it is");
}

#[test]
fn a_link_is_shown_with_the_file_it_leads_to() {
    let setup = Setup::new();
    let target = setup.home.join("dotfiles.md");
    fs::write(&target, "mine\n").unwrap();
    symlink(&target, setup.codex()).unwrap();
    let text = setup.text("install --agent codex --dry-run", 0);
    assert_has_line(&text, &format!("  leads to {}", target.display()));
    let json = setup.json("status");
    assert_eq!(
        json["agents"][1]["file_path"],
        setup.codex().to_str().unwrap()
    );
    assert_eq!(json["agents"][1]["resolved_path"], target.to_str().unwrap());
}

#[test]
fn a_user_file_cannot_drive_the_terminal_through_the_preview() {
    let setup = Setup::new();
    fs::write(setup.codex(), "\u{1b}[2Jmine\n").unwrap();
    let text = setup.text("install --agent codex --dry-run", 0);
    assert!(!text.contains('\u{1b}'));
    assert!(text.contains("\\u{1b}[2Jmine"));
}

#[test]
fn file_names_and_messages_cannot_drive_the_terminal() {
    const CLEAR: &str = "\u{1b}[2J";
    let mut setup = Setup::new();
    let home = setup.home.join(CLEAR);
    fs::create_dir(&home).unwrap();
    setup.home = home;
    fs::create_dir_all(setup.home.join(".claude/rules")).unwrap();
    fs::create_dir(setup.home.join(".codex")).unwrap();
    fs::write(setup.home.join(".claude/rules/other.md"), "kan claim").unwrap();
    let target = setup.home.join("target.md");
    fs::write(&target, "mine\n").unwrap();
    symlink(&target, setup.codex()).unwrap();

    let assert_escaped = |args: &str, labels: &[&str]| {
        let output = setup.kan(args);
        for text in [output.stdout, output.stderr] {
            let text = String::from_utf8(text).unwrap();
            assert!(!text.contains('\u{1b}'), "{args}: {text:?}");
        }
        let text = String::from_utf8(setup.kan(args).stdout).unwrap();
        for label in labels {
            let line = text.lines().find(|line| line.starts_with(label));
            let line = line.unwrap_or_else(|| panic!("{args}: no {label} in {text}"));
            assert!(line.contains("\\u{1b}[2J"), "{line}");
        }
    };
    assert_escaped("status", &["claude", "  leads to", "  warning"]);
    assert_escaped(
        "install --agent codex --dry-run",
        &["codex", "  would back up to"],
    );
    setup.text("install --agent claude --agent codex", 0);
    fs::write(setup.claude(), "my version\n").unwrap();
    assert_escaped("status", &["  note"]);
    assert_escaped("install --agent claude", &["  error"]);
    let status = setup.json("status");
    assert_eq!(
        status["agents"][1]["resolved_path"],
        target.to_str().unwrap()
    );

    let record = setup.home.join(".kanban/instructions.json");
    fs::write(record, "{").unwrap();
    assert_escaped("uninstall --all", &[]);
}

#[test]
fn a_damaged_record_fails_every_command() {
    let setup = Setup::new();
    setup.text("install --agent claude", 0);
    fs::write(setup.home.join(".kanban/instructions.json"), "{").unwrap();
    for args in [
        "status",
        "install --agent claude",
        "uninstall --agent claude",
        "uninstall --all",
    ] {
        let json = setup.json(args);
        assert_eq!(json["ok"], false, "{args}");
        assert!(json.to_string().contains("instructions.json"), "{args}");
    }
    assert!(setup.claude().exists());
}

#[test]
fn the_agents_must_be_named() {
    let setup = Setup::new();
    for args in [
        "install",
        "install --agent cursor",
        "uninstall",
        "uninstall --all --agent claude",
    ] {
        assert_eq!(setup.kan(args).status.code(), Some(2), "{args}");
    }
}

/// The code spans of the template that start with `kan`, split into arguments as a shell would.
fn template_commands() -> Vec<Vec<String>> {
    TEMPLATE
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| span.strip_prefix("kan "))
        .map(|command| {
            command
                .split('"')
                .enumerate()
                .flat_map(|(index, part)| match index % 2 {
                    0 => part.split_whitespace().map(str::to_owned).collect(),
                    _ => vec![part.to_owned()],
                })
                .collect()
        })
        .collect()
}

#[test]
fn every_command_in_the_template_works() {
    let setup = Setup::new();
    let created = setup
        .command()
        .args(["new", "a task", "--json"])
        .output()
        .unwrap();
    let created: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["task"].as_str().unwrap();
    // An issue that a task has is claimed without a server.
    let board = Kanban::open(setup.home.join("board"));
    let linked = board.create_task("an issue", "user", None, None, 1);
    let issue = IssueKey::jira("AUTH-123").unwrap();
    board
        .task_op(TaskCommand::Link(&issue), &linked.unwrap(), None, "user", 2)
        .unwrap();

    let commands = template_commands();
    for args in &commands {
        let args: Vec<_> = args
            .iter()
            .map(|arg| arg.replace("<ID>", id).replace("<KEY>", "AUTH-123"))
            .collect();
        let output = setup
            .command()
            .env("CLAUDE_CODE_SESSION_ID", "template-test")
            .args(&args)
            .output()
            .unwrap();
        assert!(output.status.success(), "kan {args:?}: {output:?}");
    }
    let names: Vec<_> = commands.iter().map(|args| args[0].as_str()).collect();
    assert_eq!(
        names,
        ["whoami", "show", "claim", "claim", "claim", "new", "note", "block", "unblock", "done"]
    );
}
