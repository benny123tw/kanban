use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

fn kan_command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kan"));
    command
        .arg("hooks")
        .env("HOME", home)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME");
    command
}

fn kan(home: &Path, args: &[&str]) -> Output {
    kan_command(home).args(args).output().unwrap()
}

fn json_output(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn install_with_no_selection_prints_status_and_usage_without_changes() {
    let home = tempfile::tempdir().unwrap();
    let claude_dir = home.path().join(".claude");
    fs::create_dir(&claude_dir).unwrap();
    let settings = claude_dir.join("settings.json");
    fs::write(&settings, "{\"theme\":\"dark\"}").unwrap();
    for args in [["install"].as_slice(), ["install", "--dry-run"].as_slice()] {
        let output = kan(home.path(), args);
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("claude not_connected"));
        assert!(stdout.contains("codex not_found"));
        assert!(stdout.contains("Usage: kan hooks install --agent"));
    }

    let output = kan(home.path(), &["install", "--json"]);
    assert!(output.status.success());
    let json = json_output(&output);
    assert_eq!(json["ok"], true);
    assert!(json["usage"].as_str().unwrap().contains("--agent"));
    assert_eq!(json["agents"][0]["state"], "not_connected");
    assert_eq!(
        fs::read_to_string(settings).unwrap(),
        "{\"theme\":\"dark\"}"
    );
    assert_eq!(fs::read_dir(claude_dir).unwrap().count(), 1);
    assert!(!home.path().join(".codex").exists());
}

#[test]
fn install_without_a_terminal_never_prompts() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    let codex = home.path().join(".codex");
    fs::create_dir(&claude).unwrap();
    fs::create_dir(&codex).unwrap();
    let run = |args: &[&str], stdin: Stdio| {
        let output = kan_command(home.path())
            .args(args)
            .stdin(stdin)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        output
    };
    let piped_enter = || {
        let file = home.path().join("enter");
        fs::write(&file, "\n").unwrap();
        Stdio::from(fs::File::open(file).unwrap())
    };

    for args in [["install"].as_slice(), ["install", "--dry-run"].as_slice()] {
        for stdin in [Stdio::null(), piped_enter()] {
            let stdout = String::from_utf8(run(args, stdin).stdout).unwrap();
            assert!(stdout.contains("claude not_connected"));
            assert!(stdout.contains("codex not_connected"));
            assert!(stdout.contains("Usage: kan hooks install --agent"));
            assert!(!stdout.contains("Toggle by number"));
        }
    }
    let json = json_output(&run(&["install", "--json"], Stdio::null()));
    assert!(json["usage"].as_str().unwrap().contains("--agent"));
    assert_eq!(json["agents"][1]["state"], "not_connected");
    assert_eq!(fs::read_dir(&claude).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&codex).unwrap().count(), 0);
}

#[test]
fn install_with_no_selection_reports_invalid_config_and_usage() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join(".codex");
    fs::create_dir(&codex).unwrap();
    let config = codex.join("hooks.json");
    fs::write(&config, "{").unwrap();

    let output = kan(home.path(), &["install", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json = json_output(&output);
    assert_eq!(json["ok"], false);
    assert!(json["usage"].as_str().unwrap().contains("--agent"));
    assert_eq!(json["agents"][1]["agent"], "codex");
    assert_eq!(json["agents"][1]["state"], "invalid");
    assert!(json["agents"][1]["error"].is_string());
    assert_eq!(fs::read_to_string(config).unwrap(), "{");
}

#[test]
fn dry_run_reports_each_selected_agent_and_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    let codex = home.path().join(".codex");
    fs::create_dir(&claude).unwrap();
    fs::create_dir(&codex).unwrap();
    let settings = claude.join("settings.json");
    let fixture = include_bytes!("../../kanban-core/tests/fixtures/claude_settings.json");
    fs::write(&settings, fixture).unwrap();

    let output = kan(
        home.path(),
        &[
            "install",
            "--agent",
            "claude",
            "--agent",
            "codex",
            "--dry-run",
            "--json",
        ],
    );
    assert!(output.status.success());
    let json = json_output(&output);
    let reports = json["agents"].as_array().unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0]["events_to_add"].as_array().unwrap().len(), 10);
    assert_eq!(reports[0]["kept_count"], 1);
    let backup = Path::new(reports[0]["backup_path"].as_str().unwrap());
    assert!(backup.starts_with(&claude));
    assert!(!backup.exists());
    assert_eq!(reports[1]["events_to_add"].as_array().unwrap().len(), 7);
    assert!(reports[1]["backup_path"].is_null());
    assert_eq!(
        reports[1]["json_fragment"]["description"],
        "kanban event logger"
    );
    let codex_name = Value::from("Kanban");
    for (report, expected) in reports.iter().zip([None, Some(&codex_name)]) {
        for groups in report["json_fragment"]["hooks"]
            .as_object()
            .unwrap()
            .values()
        {
            assert_eq!(groups[0]["hooks"][0].get("statusMessage"), expected);
        }
    }
    assert_eq!(fs::read(settings).unwrap(), fixture);
    assert_eq!(fs::read_dir(claude).unwrap().count(), 1);
    assert_eq!(fs::read_dir(codex).unwrap().count(), 0);
}

#[test]
fn status_reports_all_states_and_uninstall_removes_the_hooks() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    let codex = home.path().join(".codex");
    fs::create_dir(&codex).unwrap();
    let status = || json_output(&kan(home.path(), &["status", "--json"]));

    let initial = status();
    assert_eq!(initial["agents"][0]["state"], "not_found");
    assert_eq!(initial["agents"][1]["state"], "not_connected");

    fs::create_dir(&claude).unwrap();
    fs::write(
        claude.join("settings.json"),
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"kanban-hook --agent claude","async":true}]}]}}"#,
    ).unwrap();
    assert_eq!(status()["agents"][0]["state"], "partial");

    assert!(kan(
        home.path(),
        &["install", "--agent", "claude", "--agent", "codex"]
    )
    .status
    .success());
    let connected = status();
    assert_eq!(connected["agents"][0]["state"], "connected");
    assert_eq!(connected["agents"][1]["state"], "connected");

    let unselected = kan(home.path(), &["uninstall"]);
    assert!(!unselected.status.success());
    assert_eq!(status()["agents"][1]["state"], "connected");

    let removed = kan(home.path(), &["uninstall", "--agent", "codex", "--json"]);
    assert!(removed.status.success());
    let result = json_output(&removed);
    assert_eq!(result["agents"][0]["state"], "not_connected");
    assert!(Path::new(result["agents"][0]["backup_path"].as_str().unwrap()).is_file());
    let after = status();
    assert_eq!(after["agents"][0]["state"], "connected");
    assert_eq!(after["agents"][1]["state"], "not_connected");

    fs::write(codex.join("hooks.json"), r#"{"hooks":{"Stop":false}}"#).unwrap();
    let invalid = kan(home.path(), &["status", "--json"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(json_output(&invalid)["agents"][1]["state"], "invalid");
    let text = kan(home.path(), &["status"]);
    assert_eq!(text.status.code(), Some(1));
    assert!(String::from_utf8(text.stdout)
        .unwrap()
        .contains("codex invalid"));
}

#[test]
fn unnamed_codex_hooks_are_connected_and_unchanged_by_install() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join(".codex");
    fs::create_dir(&codex).unwrap();
    let path = codex.join("hooks.json");
    let original = include_bytes!("../../kanban-core/tests/fixtures/codex_hooks_unnamed.json");
    fs::write(&path, original).unwrap();

    let status = kan(home.path(), &["status", "--json"]);
    assert!(status.status.success());
    assert_eq!(json_output(&status)["agents"][1]["state"], "connected");

    let install = kan(home.path(), &["install", "--agent", "codex", "--json"]);
    assert!(install.status.success());
    let installed = json_output(&install);
    let report = &installed["agents"][0];
    assert_eq!(report["state"], "connected");
    assert_eq!(report["changed"], false);
    assert!(report["backup_path"].is_null());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(codex).unwrap().count(), 1);
}

#[test]
fn hook_commands_respect_absolute_environment_overrides() {
    let home = tempfile::tempdir().unwrap();
    let overrides = tempfile::tempdir().unwrap();
    let claude_dir = overrides.path().join("claude");
    let codex_home = overrides.path().join("codex");
    fs::create_dir(&claude_dir).unwrap();
    fs::create_dir(&codex_home).unwrap();
    let claude = claude_dir.join("settings.json");
    let codex = codex_home.join("hooks.json");
    let run = |args: &[&str]| {
        let output = kan_command(home.path())
            .args(args)
            .env("CLAUDE_CONFIG_DIR", &claude_dir)
            .env("CODEX_HOME", &codex_home)
            .output()
            .unwrap();
        assert!(output.status.success());
        json_output(&output)
    };
    let status = run(&["status", "--json"]);
    for (report, path) in status["agents"]
        .as_array()
        .unwrap()
        .iter()
        .zip([&claude, &codex])
    {
        assert_eq!(report["file_path"], path.to_str().unwrap());
        assert_eq!(report["state"], "not_connected");
    }
    let agents = ["--agent", "claude", "--agent", "codex", "--json"];
    let preview = run(&[&["install", "--dry-run"][..], &agents].concat());
    assert!(!claude.exists());
    assert!(!codex.exists());
    run(&[&["install"][..], &agents].concat());
    for (report, path) in preview["agents"]
        .as_array()
        .unwrap()
        .iter()
        .zip([&claude, &codex])
    {
        let document: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(document, report["json_fragment"]);
    }
    let removed = run(&[&["uninstall"][..], &agents].concat());
    for report in removed["agents"].as_array().unwrap() {
        assert_eq!(report["state"], "not_connected");
        assert_eq!(report["changed"], true);
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);

    let fallback = kan_command(home.path())
        .args(["status", "--json"])
        .env("CLAUDE_CONFIG_DIR", "")
        .env("CODEX_HOME", "relative")
        .output()
        .unwrap();
    assert!(fallback.status.success());
    let fallback = json_output(&fallback);
    for (report, path) in fallback["agents"].as_array().unwrap().iter().zip([
        home.path().join(".claude/settings.json"),
        home.path().join(".codex/hooks.json"),
    ]) {
        assert_eq!(report["file_path"], path.to_str().unwrap());
        assert_eq!(report["state"], "not_found");
    }
}

#[test]
fn timing_repairs_are_reported_in_json_and_text() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join(".codex");
    fs::create_dir(&codex).unwrap();
    fs::write(
        codex.join("hooks.json"),
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"kanban-hook --agent codex","async":true}]}]}}"#,
    ).unwrap();

    let status = kan(home.path(), &["status", "--json"]);
    assert!(status.status.success());
    assert_eq!(
        json_output(&status)["agents"][1]["events_to_fix"],
        serde_json::json!(["Stop"])
    );

    let preview = kan(home.path(), &["install", "--agent", "codex", "--dry-run"]);
    assert!(preview.status.success());
    let preview = String::from_utf8(preview.stdout).unwrap();
    assert!(preview.lines().any(|line| line.trim() == "fix timing Stop"));
    let updates = preview
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("update "))
        .unwrap();
    assert!(!updates.contains("Stop"));
}

#[test]
fn install_reports_an_agent_error_and_keeps_other_agent_results() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    let codex = home.path().join(".codex");
    fs::create_dir(&claude).unwrap();
    fs::create_dir(&codex).unwrap();
    fs::write(codex.join("hooks.json"), "{\"hooks\":").unwrap();

    let output = kan(
        home.path(),
        &["install", "--agent", "codex", "--agent", "claude", "--json"],
    );
    assert_eq!(output.status.code(), Some(1));
    let json = json_output(&output);
    assert_eq!(json["ok"], false);
    assert_eq!(json["agents"][0]["state"], "invalid");
    assert!(json["agents"][0]["error"]
        .as_str()
        .unwrap()
        .contains("hooks.json"));
    assert_eq!(json["agents"][1]["state"], "connected");
    assert_eq!(
        fs::read_to_string(codex.join("hooks.json")).unwrap(),
        "{\"hooks\":"
    );
    assert_eq!(fs::read_dir(codex).unwrap().count(), 1);
    assert!(claude.join("settings.json").is_file());
}
