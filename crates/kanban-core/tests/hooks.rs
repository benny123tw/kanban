use std::{fs, path::Path};

use kanban_core::hooks::{self, Agent, HookState, ToolInstallState};
use serde_json::{json, Value};

const TIME: u64 = 1_709_210_096_000;
const ORIGINAL: &[u8] = include_bytes!("fixtures/claude_settings.json");

fn config_path(home: &Path, agent: Agent) -> std::path::PathBuf {
    let path = agent.config_path(home);
    fs::create_dir(path.parent().unwrap()).unwrap();
    path
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn fresh_files_match_the_documented_definitions() {
    let home = tempfile::tempdir().unwrap();
    let claude = config_path(home.path(), Agent::Claude);
    let codex = config_path(home.path(), Agent::Codex);
    let cases = [
        (
            Agent::Claude,
            &claude,
            [
                "SessionStart",
                "UserPromptSubmit",
                "PermissionRequest",
                "PreToolUse",
                "PostToolUse",
                "PostToolUseFailure",
                "Notification",
                "Stop",
                "StopFailure",
                "SessionEnd",
            ]
            .as_slice(),
            ["SessionStart", "SessionEnd"].as_slice(),
            "$HOME/.kanban/bin/kanban-hook --agent claude",
        ),
        (
            Agent::Codex,
            &codex,
            [
                "SessionStart",
                "UserPromptSubmit",
                "PermissionRequest",
                "PostToolUse",
                "Stop",
                "Interrupt",
                "SessionEnd",
            ]
            .as_slice(),
            ["Stop", "Interrupt", "SessionEnd"].as_slice(),
            "$HOME/.kanban/bin/kanban-hook --agent codex",
        ),
    ];
    for (agent, path, events, sync_events, command) in cases {
        let result = hooks::install(home.path(), agent, TIME);
        assert_eq!(result.error, None);
        assert!(result.changed);
        assert_eq!(result.state, HookState::Connected);
        assert_eq!(result.backup_path, None);

        let doc = read_json(path);
        assert_eq!(result.json_fragment, Some(doc.clone()));
        let groups = doc["hooks"].as_object().unwrap();
        assert_eq!(
            groups.keys().map(String::as_str).collect::<Vec<_>>(),
            events
        );
        for event in events {
            let handler = if sync_events.contains(event) {
                json!({"type": "command", "timeout": 2, "command": command})
            } else {
                json!({"type": "command", "async": true, "command": command})
            };
            assert_eq!(groups[*event], json!([{"hooks": [handler]}]));
        }
        match agent {
            Agent::Claude => assert_eq!(doc.get("description"), None),
            Agent::Codex => assert_eq!(doc["description"], "kanban event logger"),
        }
    }
}

#[test]
fn preview_and_install_keep_key_order_user_hooks_and_original_backup() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), Agent::Claude);
    fs::write(&path, ORIGINAL).unwrap();
    let preview = hooks::plan_install(home.path(), Agent::Claude, TIME);
    let backup = path.with_file_name("settings.json.kanban-backup-20240229-123456");
    assert!(!preview.changed);
    assert_eq!(preview.state, HookState::NotConnected);
    assert_eq!(preview.events_to_add.len(), 10);
    assert_eq!(preview.kept_count, 1);
    assert_eq!(preview.backup_path.as_deref(), Some(backup.as_path()));
    assert!(!backup.exists());
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL);

    let result = hooks::install(home.path(), Agent::Claude, TIME);
    assert_eq!(result.error, None);
    assert_eq!(result.backup_path, Some(backup.clone()));
    assert_eq!(result.json_fragment, preview.json_fragment);
    assert_eq!(fs::read(backup).unwrap(), ORIGINAL);

    let installed = read_json(&path);
    let fixture: Value = serde_json::from_slice(ORIGINAL).unwrap();
    assert_eq!(
        installed
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["permissions", "theme", "hooks", "alwaysThinkingEnabled"]
    );
    for key in ["permissions", "theme", "alwaysThinkingEnabled"] {
        assert_eq!(installed[key], fixture[key]);
    }
    let hook_map = installed["hooks"].as_object().unwrap();
    assert_eq!(hook_map.keys().next().unwrap(), "PostToolUse");
    assert_eq!(hook_map.len(), 10);
    assert_eq!(
        hook_map["PostToolUse"][0],
        fixture["hooks"]["PostToolUse"][0]
    );
    assert_eq!(
        hook_map["PostToolUse"][1],
        preview.json_fragment.unwrap()["hooks"]["PostToolUse"][0]
    );

    let reindented = format!(" {installed}\n");
    fs::write(&path, &reindented).unwrap();
    let repeat = hooks::install(home.path(), Agent::Claude, TIME + 1000);
    assert_eq!(repeat.state, HookState::Connected);
    assert_eq!(repeat.error, None);
    assert!(!repeat.changed);
    assert_eq!(repeat.backup_path, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), reindented);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
}

#[test]
fn partial_install_respects_alternate_paths_and_existing_codex_description() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), Agent::Codex);
    let handler = json!({"type": "command", "command": "/local/bin/kanban-hook --agent codex"});
    let original = json!({"description": "My hooks", "hooks": {"Stop": [{"hooks": [handler]}]}});
    fs::write(&path, original.to_string()).unwrap();

    assert_eq!(
        hooks::status(home.path(), Agent::Codex).state,
        HookState::Partial
    );
    let result = hooks::install(home.path(), Agent::Codex, TIME);
    assert_eq!(result.error, None);
    assert_eq!(result.events_to_add.len(), 6);
    assert!(!result.events_to_add.iter().any(|event| event == "Stop"));
    let installed = read_json(&path);
    assert_eq!(installed["description"], original["description"]);
    assert_eq!(installed["hooks"]["Stop"], original["hooks"]["Stop"]);

    let bare = b"{\"owner\":\"user\"}";
    fs::write(&path, bare).unwrap();
    let result = hooks::install(home.path(), Agent::Codex, TIME);
    assert_eq!(result.error, None);
    assert_eq!(read_json(&path).get("description"), None);
    assert_eq!(fs::read(result.backup_path.unwrap()).unwrap(), bare);
}

#[test]
fn invalid_configs_and_missing_directories_never_get_written() {
    for invalid in [
        "{\"hooks\":",
        r#"{"hooks":[]}"#,
        "[]",
        r#"{"hooks":{"Stop":false}}"#,
    ] {
        let home = tempfile::tempdir().unwrap();
        let codex = config_path(home.path(), Agent::Codex);
        fs::write(&codex, invalid).unwrap();
        assert_eq!(
            hooks::status(home.path(), Agent::Claude).state,
            HookState::NotFound
        );
        let missing = hooks::install(home.path(), Agent::Claude, TIME);
        assert_eq!(missing.state, HookState::NotFound);
        assert!(missing.error.is_some());
        assert!(!missing.file_path.parent().unwrap().exists());

        let claude = config_path(home.path(), Agent::Claude);
        let results =
            [Agent::Codex, Agent::Claude].map(|agent| hooks::install(home.path(), agent, TIME));
        let [failed, installed] = results;
        assert!(failed.error.unwrap().contains(&codex.display().to_string()));
        assert_eq!(failed.backup_path, None);
        assert_eq!(fs::read_to_string(&codex).unwrap(), invalid);
        assert_eq!(fs::read_dir(codex.parent().unwrap()).unwrap().count(), 1);
        assert_eq!(installed.error, None);
        assert_eq!(installed.state, HookState::Connected);
        assert!(claude.is_file());
    }
}

#[test]
fn uninstall_removes_only_owned_handlers_and_newly_empty_groups_and_events() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), Agent::Claude);
    let owned = json!({"type": "command", "command": "/bin/kanban-hook --agent claude"});
    let user = json!({"type": "command", "command": "check.sh"});
    let other_agent = json!({"type": "command", "command": "/bin/kanban-hook --agent codex"});
    let non_command = json!({"type": "prompt", "command": "/bin/kanban-hook --agent claude"});
    let config = json!({
        "theme": "dark",
        "hooks": {
            "PostToolUse": [
                {"matcher": "Edit", "hooks": [owned, user, other_agent, non_command]},
                {"matcher": "Read", "hooks": [owned]},
                {"matcher": "", "hooks": []}
            ],
            "Stop": [{"hooks": [owned]}],
            "Custom": [{"hooks": [owned]}],
            "SessionStart": []
        }
    });
    let bytes = config.to_string();
    fs::write(&path, &bytes).unwrap();
    let installed = hooks::install(home.path(), Agent::Claude, TIME);
    let before_uninstall = fs::read(&path).unwrap();
    let removed = hooks::uninstall(home.path(), Agent::Claude, TIME);
    assert!(removed.changed);
    assert_eq!(removed.error, None);
    assert_eq!(removed.state, HookState::NotConnected);
    assert_eq!(removed.kept_count, 3);
    let backup = removed.backup_path.unwrap();
    assert_eq!(
        backup.file_name().unwrap(),
        "settings.json.kanban-backup-20240229-123457"
    );
    assert_eq!(fs::read(backup).unwrap(), before_uninstall);
    assert_eq!(
        fs::read_to_string(installed.backup_path.unwrap()).unwrap(),
        bytes
    );
    assert_eq!(
        read_json(&path),
        json!({"theme":"dark","hooks":{
            "PostToolUse":[
                {"matcher":"Edit","hooks":[user, other_agent, non_command]},
                {"matcher":"","hooks":[]}
            ]
        }})
    );
    let repeat = hooks::uninstall(home.path(), Agent::Claude, TIME);
    assert!(!repeat.changed);
    assert_eq!(repeat.backup_path, None);
}

#[cfg(unix)]
#[test]
fn config_symlink_stays_in_place() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), Agent::Claude);
    let target = home.path().join("settings.json");
    fs::write(&target, ORIGINAL).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    let installed = hooks::install(home.path(), Agent::Claude, TIME);
    assert_eq!(installed.error, None);
    assert_eq!(fs::read_link(&path).unwrap(), target);
    assert_eq!(read_json(&target)["hooks"].as_object().unwrap().len(), 10);
    let backup = installed.backup_path.unwrap();
    assert_eq!(backup.parent(), path.parent());
    assert_eq!(fs::read(backup).unwrap(), ORIGINAL);
}

#[test]
fn conflicting_staging_file_is_left_intact_and_install_can_be_retried() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), Agent::Claude);
    let staging = path.with_file_name("settings.json.kanban-tmp");
    fs::write(&path, ORIGINAL).unwrap();
    fs::write(&staging, b"concurrent write").unwrap();

    let blocked = hooks::install(home.path(), Agent::Claude, TIME);
    assert!(blocked.error.unwrap().contains(staging.to_str().unwrap()));
    assert!(!blocked.changed);
    assert_eq!(blocked.backup_path, None);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL);
    assert_eq!(fs::read(&staging).unwrap(), b"concurrent write");

    fs::remove_file(staging).unwrap();
    let retried = hooks::install(home.path(), Agent::Claude, TIME);
    assert_eq!(retried.error, None);
    assert_eq!(retried.state, HookState::Connected);
}

#[test]
fn tool_install_reports_missing_and_same_and_corrects_non_executable_mode() {
    let home = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("kan"), b"cli").unwrap();

    let results = hooks::install_tools(source.path(), home.path());
    let [cli, shim] = results.as_slice() else {
        panic!("expected two tools")
    };
    assert_eq!(cli.state, Some(ToolInstallState::Installed));
    assert_eq!(fs::read(&cli.file_path).unwrap(), b"cli");
    assert_eq!(shim.state, Some(ToolInstallState::MissingSource));
    assert!(!shim.file_path.exists());

    fs::write(source.path().join("kanban-hook"), b"shim").unwrap();
    let results = hooks::install_tools(source.path(), home.path());
    assert_eq!(results[0].state, Some(ToolInstallState::Same));
    assert_eq!(results[1].state, Some(ToolInstallState::Installed));
    assert_eq!(fs::read(&shim.file_path).unwrap(), b"shim");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for tool in [cli, shim] {
            assert_eq!(
                fs::metadata(&tool.file_path).unwrap().permissions().mode() & 0o7777,
                0o755
            );
        }
        fs::set_permissions(&cli.file_path, fs::Permissions::from_mode(0o644)).unwrap();
        let corrected = hooks::install_tools(source.path(), home.path());
        assert_eq!(corrected[0].state, Some(ToolInstallState::Installed));
        assert_eq!(corrected[1].state, Some(ToolInstallState::Same));
    }

    let results = hooks::install_tools(source.path(), home.path());
    assert!(results
        .iter()
        .all(|tool| tool.state == Some(ToolInstallState::Same)));
}
