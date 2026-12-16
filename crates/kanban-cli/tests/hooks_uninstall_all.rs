#![cfg(unix)]

use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};

const FAKE_SHELL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../kanban-core/tests/fixtures/login_shell.sh"
);

struct Setup {
    dir: tempfile::TempDir,
}

impl Setup {
    fn new(startup: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("startup"), startup).unwrap();
        symlink(FAKE_SHELL, dir.path().join("sh")).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn kan(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kan"));
        command
            .arg("hooks")
            .env("HOME", self.dir.path())
            .env("KANBAN_LOGIN_SHELL", self.path("sh"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME");
        command
    }

    fn uninstall_all(&self) -> Output {
        self.kan().args(["uninstall", "--all"]).output().unwrap()
    }

    fn uninstall_all_json(&self) -> Value {
        let output = self
            .kan()
            .args(["uninstall", "--all", "--json"])
            .output()
            .unwrap();
        let json: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), json["ok"] == true);
        json
    }

    /// Installs the agent's hooks next to a handler of the user's, and returns the config.
    fn install(&self, agent: &str, directory: &str) -> Config {
        let (variable, file) = match agent {
            "claude" => ("CLAUDE_CONFIG_DIR", "settings.json"),
            _ => ("CODEX_HOME", "hooks.json"),
        };
        let path = self.path(directory).join(file);
        fs::create_dir_all(self.path(directory)).unwrap();
        fs::write(&path, user_config().to_string()).unwrap();
        let output = self
            .kan()
            .args(["install", "--agent", agent])
            .env(variable, self.path(directory))
            .output()
            .unwrap();
        assert!(output.status.success());
        let installed = fs::read(&path).unwrap();
        assert!(mentions_kanban(&installed));
        Config { path, installed }
    }
}

struct Config {
    path: PathBuf,
    installed: Vec<u8>,
}

impl Config {
    fn is_untouched(&self) -> bool {
        fs::read(&self.path).unwrap() == self.installed && self.backups() == 1
    }

    /// Only the user's own handler is left, and a backup holds the config as it was.
    fn is_removed(&self, report: &Value) -> bool {
        let left: Value = serde_json::from_slice(&fs::read(&self.path).unwrap()).unwrap();
        let backup = report["backup_path"].as_str().unwrap();
        report["file_path"] == self.path.to_str().unwrap()
            && report["state"] == "not_connected"
            && report["changed"] == true
            && left == user_config()
            && fs::read(backup).unwrap() == self.installed
            && self.backups() == 2
    }

    fn backups(&self) -> usize {
        fs::read_dir(self.path.parent().unwrap())
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                let config = self.path.file_name().unwrap().to_str().unwrap();
                let backups = format!("{config}.kanban-backup-");
                name.to_str().unwrap().starts_with(&backups)
            })
            .count()
    }
}

fn user_config() -> Value {
    json!({"theme": "dark", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "mine"}]}]}})
}

fn mentions_kanban(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).contains("kanban-hook")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn claude_alone_is_removed_without_a_codex_directory() {
    let setup = Setup::new("");
    let claude = setup.install("claude", ".claude");

    let result = setup.uninstall_all_json();

    assert_eq!(result["agents"].as_array().unwrap().len(), 1);
    assert_eq!(result["agents"][0]["agent"], "claude");
    assert!(claude.is_removed(&result["agents"][0]));
    assert!(!setup.path(".codex").exists());
}

#[test]
fn both_agents_are_removed_and_a_second_run_finds_nothing() {
    let setup = Setup::new("");
    let claude = setup.install("claude", ".claude");
    let codex = setup.install("codex", ".codex");

    let output = setup.uninstall_all();
    assert!(output.status.success());
    let text = stdout(&output);
    for (agent, config) in [("claude", &claude), ("codex", &codex)] {
        assert!(!mentions_kanban(&fs::read(&config.path).unwrap()));
        let line = format!("{agent} not_connected  {}", config.path.display());
        assert!(text.lines().any(|printed| printed == line), "{text}");
    }
    assert_eq!(text.matches("\n  backup ").count(), 2);

    let repeat = setup.uninstall_all();
    assert!(repeat.status.success());
    assert_eq!(stdout(&repeat), "No Kanban hooks found; nothing changed.\n");
    assert_eq!((claude.backups(), codex.backups()), (2, 2));
}

#[test]
fn nothing_installed_is_success() {
    let setup = Setup::new("");
    assert_eq!(
        setup.uninstall_all_json(),
        json!({"ok": true, "agents": []})
    );

    fs::create_dir(setup.path(".claude")).unwrap();
    fs::create_dir(setup.path(".codex")).unwrap();
    fs::write(setup.path(".codex/hooks.json"), user_config().to_string()).unwrap();
    let output = setup.uninstall_all();
    assert!(output.status.success());
    assert_eq!(stdout(&output), "No Kanban hooks found; nothing changed.\n");
    assert_eq!(fs::read_dir(setup.path(".claude")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(setup.path(".codex")).unwrap().count(), 1);
}

#[test]
fn configs_named_only_in_the_login_shell_are_removed_with_the_defaults() {
    let setup = Setup::new(
        "echo welcome; printf 'a\\0b\\0'
        export CLAUDE_CONFIG_DIR=\"$HOME/shell claude\" CODEX_HOME=\"$HOME/shell-codex\"
        trap 'echo goodbye' EXIT",
    );
    let configs = [
        setup.install("claude", ".claude"),
        setup.install("claude", "shell claude"),
        setup.install("codex", ".codex"),
        setup.install("codex", "shell-codex"),
    ];

    let result = setup.uninstall_all_json();

    let reports = result["agents"].as_array().unwrap();
    assert_eq!(reports.len(), 4);
    for (config, report) in configs.iter().zip(reports) {
        assert!(config.is_removed(report), "{report}");
    }
}

#[test]
fn an_override_in_kans_environment_hides_no_other_config() {
    let setup = Setup::new(": \"${CLAUDE_CONFIG_DIR:=$HOME/shell}\"");
    let in_environment = setup.install("claude", "environment");
    let in_login_shell = setup.install("claude", "shell");
    let default = setup.install("claude", ".claude");

    let output = setup
        .kan()
        .args(["uninstall", "--all", "--json"])
        .env("CLAUDE_CONFIG_DIR", setup.path("environment"))
        .output()
        .unwrap();

    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(in_environment.is_removed(&result["agents"][0]));
    assert!(in_login_shell.is_removed(&result["agents"][1]));
    assert!(default.is_removed(&result["agents"][2]));
    assert_eq!(result["agents"].as_array().unwrap().len(), 3);
}

#[test]
fn a_misleading_shell_variable_is_neither_used_nor_passed_on() {
    let setup =
        Setup::new("if [ \"$SHELL\" = \"$0\" ]; then CLAUDE_CONFIG_DIR=\"$HOME/shell\"; fi");
    let claude = setup.install("claude", "shell");
    let decoy = setup.path("decoy");
    fs::create_dir(&decoy).unwrap();
    fs::write(decoy.join("startup"), "touch \"$HOME/decoy-ran\"").unwrap();
    symlink(FAKE_SHELL, decoy.join("sh")).unwrap();

    let output = setup
        .kan()
        .args(["uninstall", "--all"])
        .env("SHELL", decoy.join("sh"))
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(!mentions_kanban(&fs::read(&claude.path).unwrap()));
    assert!(!setup.path("decoy-ran").exists());
}

#[test]
fn one_directory_under_several_names_is_handled_once() {
    for directory in [".claude", "link"] {
        let setup = Setup::new(&format!("CLAUDE_CONFIG_DIR=\"$HOME/{directory}/\""));
        fs::create_dir(setup.path(".claude")).unwrap();
        symlink(setup.path(".claude"), setup.path("link")).unwrap();
        fs::write(setup.path(".claude/settings.json"), "{").unwrap();

        let invalid = setup.uninstall_all_json();
        assert_eq!(invalid["agents"].as_array().unwrap().len(), 1);

        let claude = setup.install("claude", ".claude");
        let removed = setup.uninstall_all_json();
        assert_eq!(removed["agents"].as_array().unwrap().len(), 1);
        assert!(!mentions_kanban(&fs::read(&claude.path).unwrap()));
        assert_eq!(claude.backups(), 2);
    }
}

#[test]
fn hooks_that_status_calls_not_connected_are_removed() {
    let setup = Setup::new("");
    fs::create_dir(setup.path(".codex")).unwrap();
    let path = setup.path(".codex/hooks.json");
    let handler = json!({"type": "command", "command": "kanban-hook --agent codex", "async": true});
    let config =
        json!({"hooks": {"Stop": [{"hooks": [handler]}], "Retired": [{"hooks": [handler]}]}});
    fs::write(&path, config.to_string()).unwrap();

    let result = setup.uninstall_all_json();

    assert_eq!(result["agents"][0]["changed"], true);
    assert!(!mentions_kanban(&fs::read(&path).unwrap()));
}

#[test]
fn a_config_that_cannot_be_read_leaves_every_config_alone() {
    let setup = Setup::new("CODEX_HOME=\"$HOME/shell-codex\"");
    let claude = setup.install("claude", ".claude");
    let codex = setup.install("codex", ".codex");
    let invalid = setup.path("shell-codex/hooks.json");
    fs::create_dir(setup.path("shell-codex")).unwrap();
    fs::write(&invalid, "{\"hooks\":").unwrap();

    let result = setup.uninstall_all_json();
    assert_eq!(result["ok"], false);
    assert_eq!(result["agents"].as_array().unwrap().len(), 1);
    let report = &result["agents"][0];
    assert_eq!(report["file_path"], invalid.to_str().unwrap());
    assert_eq!(report["state"], "invalid");
    assert!(report["error"].is_string());

    let output = setup.uninstall_all();
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains(invalid.to_str().unwrap()));
    assert!(text.contains("Nothing changed."));
    assert!(claude.is_untouched());
    assert!(codex.is_untouched());
    assert_eq!(fs::read_to_string(&invalid).unwrap(), "{\"hooks\":");
}

#[test]
fn a_dangling_link_in_a_config_path_leaves_every_config_alone() {
    for directory in [
        "link",
        "link/",
        "link/claude",
        "link/claude/",
        "chain/claude",
    ] {
        let setup = Setup::new(&format!("CLAUDE_CONFIG_DIR=\"$HOME/{directory}\""));
        let codex = setup.install("codex", ".codex");
        symlink(setup.path("unmounted"), setup.path("link")).unwrap();
        symlink(setup.path("link"), setup.path("chain")).unwrap();

        let output = setup.uninstall_all();

        assert_eq!(output.status.code(), Some(1), "{directory}");
        let link = setup.path(directory.split('/').next().unwrap());
        let error = format!("{}: link to a missing target", link.display());
        assert!(stdout(&output).contains(&error), "{directory}");
        assert!(codex.is_untouched());
    }
}

#[test]
fn a_missing_directory_below_a_working_link_is_skipped() {
    let setup = Setup::new("CLAUDE_CONFIG_DIR=\"$HOME/link/missing/\"");
    let codex = setup.install("codex", ".codex");
    fs::create_dir(setup.path("mounted")).unwrap();
    symlink(setup.path("mounted"), setup.path("link")).unwrap();

    let result = setup.uninstall_all_json();

    assert_eq!(result["agents"].as_array().unwrap().len(), 1);
    assert!(codex.is_removed(&result["agents"][0]));
}

#[test]
fn a_failed_write_is_reported_with_what_changed() {
    let setup = Setup::new("");
    let claude = setup.install("claude", ".claude");
    let codex = setup.install("codex", ".codex");
    fs::write(setup.path(".codex/hooks.json.kanban-tmp"), "").unwrap();

    let result = setup.uninstall_all_json();

    assert_eq!(result["ok"], false);
    assert!(claude.is_removed(&result["agents"][0]));
    assert_eq!(result["agents"][1]["changed"], false);
    assert!(result["agents"][1]["error"].is_string());
    assert!(codex.is_untouched());
}

fn install_instructions(setup: &Setup) -> [PathBuf; 2] {
    let files = [".claude/rules/kanban.md", ".codex/AGENTS.md"].map(|file| setup.path(file));
    let output = Command::new(env!("CARGO_BIN_EXE_kan"))
        .args(["instructions", "install", "--agent", "claude"])
        .args(["--agent", "codex"])
        .env("HOME", setup.dir.path())
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(files.iter().all(|file| file.exists()));
    files
}

#[test]
fn recorded_instructions_go_with_the_hooks() {
    let setup = Setup::new("");
    let claude = setup.install("claude", ".claude");
    let codex = setup.install("codex", ".codex");
    let files = install_instructions(&setup);

    let result = setup.uninstall_all_json();

    assert_eq!(result["ok"], true);
    assert!(claude.is_removed(&result["agents"][0]));
    assert!(codex.is_removed(&result["agents"][1]));
    for (file, report) in files.iter().zip(result["instructions"].as_array().unwrap()) {
        assert_eq!(report["file_path"], file.to_str().unwrap());
        assert_eq!(report["state"], "not_added");
        assert_eq!(report["changed"], true);
        assert!(!file.exists());
    }
    assert_eq!(fs::read_dir(setup.path(".kanban")).unwrap().count(), 0);
    assert_eq!(
        setup.uninstall_all_json(),
        json!({"ok": true, "agents": []})
    );
}

#[test]
fn edited_instructions_stay_and_do_not_fail_the_run() {
    let setup = Setup::new("");
    setup.install("claude", ".claude");
    setup.install("codex", ".codex");
    let [rule, _] = install_instructions(&setup);
    fs::write(&rule, "my version").unwrap();

    let output = setup.uninstall_all();

    assert!(output.status.success());
    let text = stdout(&output);
    let line = format!("claude edited  {}", rule.display());
    assert!(text.lines().any(|printed| printed == line), "{text}");
    assert_eq!(fs::read_to_string(&rule).unwrap(), "my version");
    assert!(!setup.path(".kanban/instructions.json").exists());
}

#[test]
fn instructions_that_cannot_be_checked_leave_every_hook_alone() {
    for (problem, named) in [
        ("unreadable", "AGENTS.md"),
        ("dangling link", "AGENTS.md"),
        ("damaged record", "instructions.json"),
        ("blocked record", "instructions.json.kanban-tmp"),
    ] {
        let setup = Setup::new("");
        let claude = setup.install("claude", ".claude");
        let codex = setup.install("codex", ".codex");
        let [rule, agents_file] = install_instructions(&setup);
        match problem {
            "unreadable" => {
                fs::remove_file(&agents_file).unwrap();
                fs::create_dir(&agents_file).unwrap();
            }
            "dangling link" => {
                fs::remove_file(&agents_file).unwrap();
                symlink(setup.path("missing"), &agents_file).unwrap();
            }
            "damaged record" => {
                fs::write(setup.path(".kanban/instructions.json"), "{").unwrap();
            }
            _ => fs::create_dir(setup.path(".kanban/instructions.json.kanban-tmp")).unwrap(),
        }
        let record = fs::read(setup.path(".kanban/instructions.json")).unwrap();

        let result = setup.uninstall_all_json();

        assert_eq!(result["ok"], false);
        assert!(result.to_string().contains(named), "{result}");
        assert!(claude.is_untouched());
        assert!(codex.is_untouched());
        assert!(rule.exists());
        let after = fs::read(setup.path(".kanban/instructions.json")).unwrap();
        assert_eq!(after, record);
    }
}

#[test]
fn a_hook_config_that_cannot_be_read_leaves_the_instructions_alone() {
    let setup = Setup::new("");
    let codex = setup.install("codex", ".codex");
    fs::create_dir(setup.path(".claude")).unwrap();
    let files = install_instructions(&setup);
    let before = files.each_ref().map(|file| fs::read(file).unwrap());
    fs::write(setup.path(".claude/settings.json"), "{").unwrap();

    let output = setup.uninstall_all();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).ends_with("Nothing changed. Fix the errors above, then run this again.\n")
    );
    assert!(codex.is_untouched());
    assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
    assert!(setup.path(".kanban/instructions.json").exists());
}

/// The words of the command that deletes only Kanban's files from `~/.kanban/bin`.
fn delete_tools_command(text: &str) -> Vec<&str> {
    let start = text.find("cd ~/.kanban/bin && rm -f ").unwrap();
    let mut words = Vec::new();
    for line in text[start..].lines() {
        words.extend(line.split_whitespace().filter(|word| *word != "\\"));
        if !line.ends_with('\\') {
            break;
        }
    }
    words
}

#[test]
fn a_login_shell_that_cannot_be_asked_changes_nothing() {
    let setup = Setup::new("exit 3");
    let claude = setup.install("claude", ".claude");
    let in_guide = delete_tools_command(include_str!("../../../docs/install.md"));
    assert!(in_guide.contains(&"kan"));
    let [fails, missing] = ["sh", "missing"].map(|name| setup.path(name));
    let shells = [
        Path::new(""),
        Path::new("sh"),
        &missing,
        &fails,
        Path::new("/usr/bin/true"),
    ];
    for shell in shells {
        let run = |args: &[&str]| {
            let mut command = setup.kan();
            command.env("KANBAN_LOGIN_SHELL", shell).args(args);
            command.output().unwrap()
        };
        let output = run(&["uninstall", "--all"]);
        assert_eq!(output.status.code(), Some(1), "{shell:?}");
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        for step in [
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "kan hooks uninstall --agent",
            "kan instructions uninstall --all",
        ] {
            assert!(error.contains(step), "{error}");
        }
        assert_eq!(delete_tools_command(&error), in_guide);

        let json = run(&["uninstall", "--all", "--json"]);
        assert_eq!(json.status.code(), Some(1));
        let json: Value = serde_json::from_slice(&json.stdout).unwrap();
        assert_eq!(json["ok"], false);
        assert!(json["error"].is_string());
        assert!(claude.is_untouched());
    }
}

#[test]
fn uninstall_takes_exactly_one_of_agent_and_all() {
    let setup = Setup::new("");
    let claude = setup.install("claude", ".claude");
    for args in [
        ["uninstall"].as_slice(),
        &["uninstall", "--all", "--agent", "claude"],
    ] {
        let output = setup.kan().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8(output.stderr).unwrap().contains("--all"));
        assert!(claude.is_untouched());
    }
}

/// Runs the command as the foreground process of a terminal of its own.
fn run_in_a_terminal(command: &mut Command) -> Output {
    let (mut controller, mut terminal) = (-1, -1);
    let opened = unsafe {
        libc::openpty(
            &mut controller,
            &mut terminal,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0);
    let (_controller, terminal) = unsafe {
        (
            OwnedFd::from_raw_fd(controller),
            OwnedFd::from_raw_fd(terminal),
        )
    };
    let descriptor = terminal.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() == -1 || libc::ioctl(descriptor, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.output().unwrap()
}

#[test]
fn the_login_shell_never_gets_kans_terminal() {
    let setup = Setup::new("if (: </dev/tty) 2>/dev/null; then touch \"$HOME/has-terminal\"; fi");
    let claude = setup.install("claude", ".claude");

    let output = run_in_a_terminal(setup.kan().args(["uninstall", "--all"]));
    assert!(output.status.success());
    assert!(!mentions_kanban(&fs::read(&claude.path).unwrap()));
    assert!(!setup.path("has-terminal").exists());

    let direct = run_in_a_terminal(
        Command::new(setup.path("sh"))
            .args(["-lc", ":"])
            .env("HOME", setup.dir.path()),
    );
    assert!(direct.status.success());
    assert!(setup.path("has-terminal").exists());
}
