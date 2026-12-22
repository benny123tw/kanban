use std::{
    fs,
    path::{Path, PathBuf},
};

use kanban_core::hooks::{self, Agent, HookHome, HookState};
use serde_json::{json, Value};

const TIME: u64 = 1_709_210_096_000;
const ORIGINAL: &[u8] = include_bytes!("fixtures/claude_settings.json");

fn temp_home() -> (tempfile::TempDir, HookHome) {
    let dir = tempfile::tempdir().unwrap();
    let home = HookHome {
        home: dir.path().to_owned(),
        claude_config_dir: None,
        codex_home: None,
    };
    (dir, home)
}

fn config_path(home: &HookHome, agent: Agent) -> PathBuf {
    let path = agent.config_path(home);
    fs::create_dir(path.parent().unwrap()).unwrap();
    path
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn fresh_files_match_the_documented_definitions() {
    let (_dir, home) = temp_home();
    let claude = config_path(&home, Agent::Claude);
    let codex = config_path(&home, Agent::Codex);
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
        let preview = hooks::plan_install(&home, agent, TIME);
        assert!(!path.exists());
        let result = hooks::install(&home, agent, TIME);
        assert_eq!(result.error, None);
        assert!(result.changed);
        assert_eq!(result.state, HookState::Connected);
        assert_eq!(result.backup_path, None);

        let doc = read_json(path);
        assert_eq!(result.json_fragment, Some(doc.clone()));
        assert_eq!(preview.json_fragment, result.json_fragment);
        let groups = doc["hooks"].as_object().unwrap();
        assert_eq!(
            groups.keys().map(String::as_str).collect::<Vec<_>>(),
            events
        );
        for event in events {
            let mut handler = if sync_events.contains(event) {
                json!({"type": "command", "timeout": 2, "command": command})
            } else {
                json!({"type": "command", "async": true, "command": command})
            };
            if agent == Agent::Codex {
                handler["statusMessage"] = json!("Kanban");
            }
            assert_eq!(groups[*event], json!([{"hooks": [handler]}]));
        }
        match agent {
            Agent::Claude => assert_eq!(doc.get("description"), None),
            Agent::Codex => assert_eq!(doc["description"], "kanban event logger"),
        }
    }
}

#[test]
fn unnamed_codex_install_stays_connected_without_a_write_or_backup() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Codex);
    let original = include_bytes!("fixtures/codex_hooks_unnamed.json");
    fs::write(&path, original).unwrap();

    for report in [
        hooks::status(&home, Agent::Codex),
        hooks::plan_install(&home, Agent::Codex, TIME),
        hooks::install(&home, Agent::Codex, TIME),
    ] {
        assert_eq!(report.state, HookState::Connected);
        assert_eq!(report.error, None);
        assert!(!report.changed);
        assert_eq!(report.backup_path, None);
        assert_eq!(report.json_fragment, None);
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);

    let removed = hooks::uninstall(&home, Agent::Codex, TIME);
    assert!(removed.changed);
    assert_eq!(removed.state, HookState::NotConnected);
    assert_eq!(read_json(&path)["hooks"], json!({}));
}

#[test]
fn preview_and_install_keep_key_order_user_hooks_and_original_backup() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
    fs::write(&path, ORIGINAL).unwrap();
    let preview = hooks::plan_install(&home, Agent::Claude, TIME);
    let backup = path.with_file_name("settings.json.kanban-backup-20240229-123456");
    assert!(!preview.changed);
    assert_eq!(preview.state, HookState::NotConnected);
    assert_eq!(preview.events_to_add.len(), 10);
    assert_eq!(preview.kept_count, 1);
    assert_eq!(preview.backup_path.as_deref(), Some(backup.as_path()));
    assert!(!backup.exists());
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL);

    let result = hooks::install(&home, Agent::Claude, TIME);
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
    let repeat = hooks::install(&home, Agent::Claude, TIME + 1000);
    assert_eq!(repeat.state, HookState::Connected);
    assert_eq!(repeat.error, None);
    assert!(!repeat.changed);
    assert_eq!(repeat.backup_path, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), reindented);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
}

#[test]
fn partial_install_preserves_codex_description_and_custom_handler() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Codex);
    for command in [
        "/usr/local/bin/kanban-hook --agent codex",
        r#"  "$HOME/.kanban/bin/kanban-hook" --agent codex  "#,
        "'/path with spaces/kanban-hook' --agent codex",
        "exec kanban-hook --agent codex",
    ] {
        let handler = json!({
            "type": "command", "command": command, "timeout": 7, "async": false,
            "statusMessage": "My event logger"
        });
        let original =
            json!({"description": "My hooks", "hooks": {"Stop": [{"hooks": [handler]}]}});
        fs::write(&path, original.to_string()).unwrap();

        assert_eq!(hooks::status(&home, Agent::Codex).state, HookState::Partial);
        let result = hooks::install(&home, Agent::Codex, TIME);
        assert_eq!(result.error, None);
        assert_eq!(result.events_to_add.len(), 6);
        assert!(!result.events_to_add.iter().any(|event| event == "Stop"));
        assert!(result.events_to_fix.is_empty());
        let installed = read_json(&path);
        assert_eq!(installed["description"], original["description"]);
        assert_eq!(installed["hooks"]["Stop"], original["hooks"]["Stop"]);
    }

    let bare = b"{\"owner\":\"user\"}";
    fs::write(&path, bare).unwrap();
    let result = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(result.error, None);
    assert_eq!(read_json(&path).get("description"), None);
    assert_eq!(fs::read(result.backup_path.unwrap()).unwrap(), bare);
}

#[test]
fn duplicate_handlers_are_reported_and_install_keeps_the_preferred_group() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
    assert_eq!(hooks::install(&home, Agent::Claude, TIME).error, None);
    let connected = read_json(&path);
    let canonical_group = &connected["hooks"]["SessionStart"][0];
    let canonical = &canonical_group["hooks"][0];
    let alternate = json!({
        "type": "command", "timeout": 2, "command": "/tmp/kanban-hook --agent claude"
    });
    let startup = json!({"matcher": "startup", "hooks": [alternate]});
    let scoped_canonical = json!({"matcher": null, "hooks": [canonical]});
    let unscoped_alternate = json!({"hooks": [alternate]});
    let preexisting_empty = json!({"hooks": []});
    let user = json!({"type": "command", "command": "check.sh"});
    let mixed = json!({"matcher": "startup", "hooks": [user, alternate]});
    let padded_command_group = json!({"hooks": [{
        "type": "command", "timeout": 2, "command": " $HOME/.kanban/bin/kanban-hook --agent claude"
    }]});
    let mistimed_canonical = json!({"hooks": [{
        "type": "command", "timeout": 2, "async": true, "command": canonical["command"]
    }]});
    let cases = [
        (json!([startup, canonical_group]), json!([canonical_group])),
        (
            json!([scoped_canonical, canonical_group]),
            json!([canonical_group]),
        ),
        (
            json!([padded_command_group, scoped_canonical]),
            json!([scoped_canonical]),
        ),
        (json!([mistimed_canonical, startup]), json!([startup])),
        (
            json!([mixed, preexisting_empty, unscoped_alternate]),
            json!([{"matcher": "startup", "hooks": [user]}, preexisting_empty, unscoped_alternate]),
        ),
        (
            json!([startup, {"matcher": "resume", "hooks": [alternate]}]),
            json!([startup]),
        ),
    ];
    for (groups, expected) in cases {
        let mut original = connected.clone();
        original["hooks"]["SessionStart"] = groups;
        let bytes = original.to_string();
        fs::write(&path, &bytes).unwrap();
        for preview in [
            hooks::status(&home, Agent::Claude),
            hooks::plan_install(&home, Agent::Claude, TIME),
        ] {
            assert_eq!(preview.state, HookState::Partial);
            assert_eq!(preview.events_to_add, ["SessionStart"]);
            assert!(preview.events_to_fix.is_empty());
            assert!(!preview.changed);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);

        let installed = hooks::install(&home, Agent::Claude, TIME);
        assert_eq!(installed.error, None);
        assert_eq!(installed.state, HookState::Connected);
        assert_eq!(installed.events_to_add, ["SessionStart"]);
        assert!(installed.events_to_fix.is_empty());
        assert!(installed.changed);
        original["hooks"]["SessionStart"] = expected;
        assert_eq!(read_json(&path), original);

        let repeat = hooks::install(&home, Agent::Claude, TIME);
        assert_eq!(repeat.error, None);
        assert_eq!(repeat.state, HookState::Connected);
        assert!(repeat.events_to_add.is_empty());
        assert!(!repeat.changed);
        assert_eq!(repeat.backup_path, None);
    }
}

#[test]
fn similar_command_names_are_preserved_on_install_and_uninstall() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
    let original = json!({"hooks": {"Stop": [{"matcher": "", "hooks": [
        {"type": "command", "async": true, "command": "not-kanban-hook --agent claude"},
        {"type": "command", "async": true, "command": "echo xkanban-hook --agent claude"}
    ]}]}});
    fs::write(&path, original.to_string()).unwrap();
    let status = hooks::status(&home, Agent::Claude);
    assert_eq!(status.state, HookState::NotConnected);
    assert!(status.events_to_fix.is_empty());
    assert_eq!(status.kept_count, 2);

    let installed = hooks::install(&home, Agent::Claude, TIME);
    assert_eq!(installed.state, HookState::Connected);
    assert_eq!(
        read_json(&path)["hooks"]["Stop"],
        json!([original["hooks"]["Stop"][0], {"hooks": [{
            "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude"
        }]}])
    );

    let removed = hooks::uninstall(&home, Agent::Claude, TIME);
    assert_eq!(removed.error, None);
    assert!(removed.changed);
    assert_eq!(read_json(&path), original);
}

#[test]
fn mistimed_codex_stop_is_replaced_in_place_and_install_is_idempotent() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Codex);
    let initial = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(initial.state, HookState::Connected);
    let canonical = read_json(&path);
    let handler = &canonical["hooks"]["Stop"][0]["hooks"][0];
    let user_before = json!({"type": "command", "command": "before.sh"});
    let user_after = json!({"type": "command", "command": "after.sh"});
    let other_group =
        json!({"matcher": "other", "hooks": [{"type": "command", "command": "other.sh"}]});
    let mut mistimed = canonical.clone();
    mistimed["hooks"]["Stop"] = json!([
        {"matcher": "first", "hooks": [
            user_before,
            {"type": "command", "command": "/local/bin/kanban-hook --agent codex", "async": true},
            user_after
        ]},
        {"matcher": "second", "hooks": [
            {"type": "command", "command": handler["command"], "async": "true", "timeout": 2}
        ]},
        other_group
    ]);
    let bytes = mistimed.to_string();
    fs::write(&path, &bytes).unwrap();
    for preview in [
        hooks::status(&home, Agent::Codex),
        hooks::plan_install(&home, Agent::Codex, TIME),
    ] {
        assert_eq!(preview.state, HookState::Partial);
        assert_eq!(preview.events_to_add, ["Stop"]);
        assert_eq!(preview.events_to_fix, ["Stop"]);
        assert_eq!(preview.kept_count, 3);
        assert!(!preview.changed);
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), bytes);

    let repaired = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(repaired.state, HookState::Connected);
    assert_eq!(repaired.events_to_add, ["Stop"]);
    assert_eq!(repaired.events_to_fix, ["Stop"]);
    assert!(repaired.changed);
    assert_eq!(
        fs::read_to_string(repaired.backup_path.unwrap()).unwrap(),
        bytes
    );
    mistimed["hooks"]["Stop"] = json!([
        {"matcher": "first", "hooks": [user_before, handler, user_after]},
        other_group
    ]);
    let document = read_json(&path);
    assert_eq!(document, mistimed);
    assert_eq!(
        document["hooks"]["Stop"][0]["hooks"][1]["statusMessage"],
        "Kanban"
    );

    let repeat = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(repeat.error, None);
    assert!(!repeat.changed);
    assert!(repeat.events_to_add.is_empty());
    assert!(repeat.events_to_fix.is_empty());
    assert_eq!(repeat.backup_path, None);
}

#[test]
fn sync_timeouts_must_be_positive_numbers_and_are_repaired_in_place() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Codex);
    assert_eq!(hooks::install(&home, Agent::Codex, TIME).error, None);
    let mut expected = read_json(&path);
    let canonical = expected["hooks"]["Stop"][0]["hooks"][0].clone();
    let user = json!({"type": "command", "command": "check.sh"});
    expected["hooks"]["Stop"] = json!([{"matcher": "custom", "hooks": [user, canonical]}]);
    for timeout in [
        json!(null),
        json!(false),
        json!("2"),
        json!([]),
        json!(0),
        json!(-1),
    ] {
        let mut mistimed = expected.clone();
        mistimed["hooks"]["Stop"][0]["hooks"][1]["timeout"] = timeout;
        fs::write(&path, mistimed.to_string()).unwrap();

        let status = hooks::status(&home, Agent::Codex);
        assert_eq!(status.state, HookState::Partial);
        assert_eq!(status.events_to_fix, ["Stop"]);

        let installed = hooks::install(&home, Agent::Codex, TIME);
        assert_eq!(installed.error, None);
        assert_eq!(installed.state, HookState::Connected);
        assert_eq!(installed.events_to_add, ["Stop"]);
        assert_eq!(installed.events_to_fix, ["Stop"]);
        assert!(installed.changed);
        assert_eq!(read_json(&path), expected);
    }

    expected["hooks"]["Stop"][0]["hooks"][1]["timeout"] = json!(0.5);
    fs::write(&path, expected.to_string()).unwrap();
    let installed = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(installed.error, None);
    assert_eq!(installed.state, HookState::Connected);
    assert!(installed.events_to_fix.is_empty());
    assert!(!installed.changed);
    assert_eq!(read_json(&path), expected);
}

#[test]
fn async_timing_requires_true_and_install_keeps_the_first_correct_handler() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Codex);
    let correct =
        json!({"type": "command", "command": "/bin/kanban-hook --agent codex", "async": true});
    let mistimed = json!({"type": "command", "command": "kanban-hook --agent codex", "async": 1});
    let original = json!({"hooks": {
        "SessionStart": [{"hooks": [mistimed, correct, correct]}],
        "PermissionRequest": [{"hooks": [mistimed]}]
    }});
    fs::write(&path, original.to_string()).unwrap();

    let installed = hooks::install(&home, Agent::Codex, TIME);
    assert_eq!(installed.state, HookState::Connected);
    assert_eq!(installed.events_to_fix, ["PermissionRequest"]);
    let document = read_json(&path);
    assert_eq!(
        document["hooks"]["SessionStart"],
        json!([{"hooks": [correct]}])
    );
    assert_eq!(
        document["hooks"]["PermissionRequest"],
        json!([{"hooks": [{
            "type": "command", "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "async": true,
            "statusMessage": "Kanban"
        }]}])
    );
}

#[test]
fn overrides_resolve_config_files_and_check_the_selected_directories() {
    let (_dir, mut home) = temp_home();
    let defaults = [Agent::Claude, Agent::Codex].map(|agent| config_path(&home, agent));
    let overrides = tempfile::tempdir().unwrap();
    home.claude_config_dir = Some(overrides.path().join("claude"));
    home.codex_home = Some(overrides.path().join("codex"));
    let paths = [
        overrides.path().join("claude/settings.json"),
        overrides.path().join("codex/hooks.json"),
    ];
    for (agent, path) in [Agent::Claude, Agent::Codex].into_iter().zip(paths) {
        let missing = hooks::status(&home, agent);
        assert_eq!(missing.state, HookState::NotFound);
        assert_eq!(missing.file_path, path);
        fs::create_dir(path.parent().unwrap()).unwrap();

        let plan = hooks::plan_install(&home, agent, TIME);
        assert_eq!(plan.state, HookState::NotConnected);
        assert_eq!(plan.file_path, path);
        assert!(!path.exists());
        let installed = hooks::install(&home, agent, TIME);
        assert_eq!(installed.state, HookState::Connected);
        assert!(path.is_file());
        let removed = hooks::uninstall(&home, agent, TIME);
        assert_eq!(removed.state, HookState::NotConnected);
        assert!(removed.changed);
        assert_eq!(read_json(&path)["hooks"], json!({}));
    }

    home.claude_config_dir = Some(PathBuf::from("relative"));
    home.codex_home = Some(PathBuf::new());
    for (agent, default) in [Agent::Claude, Agent::Codex].into_iter().zip(defaults) {
        assert!(!default.exists());
        let fallback = hooks::status(&home, agent);
        assert_eq!(fallback.state, HookState::NotConnected);
        assert_eq!(fallback.file_path, default);
    }
}

#[test]
fn invalid_configs_and_missing_directories_never_get_written() {
    for invalid in [
        Some("{\"hooks\":"),
        Some(r#"{"hooks":[]}"#),
        Some("[]"),
        Some(r#"{"hooks":{"Stop":false}}"#),
        Some(r#"{"hooks":{"Custom":false}}"#),
        None,
    ] {
        let (_dir, home) = temp_home();
        let codex = config_path(&home, Agent::Codex);
        if let Some(invalid) = invalid {
            fs::write(&codex, invalid).unwrap();
        } else {
            fs::create_dir(&codex).unwrap();
        }
        assert_eq!(
            hooks::status(&home, Agent::Claude).state,
            HookState::NotFound
        );
        let missing = hooks::install(&home, Agent::Claude, TIME);
        assert_eq!(missing.state, HookState::NotFound);
        assert!(missing.error.is_some());
        assert!(!missing.file_path.parent().unwrap().exists());

        for failed in [
            hooks::status(&home, Agent::Codex),
            hooks::plan_install(&home, Agent::Codex, TIME),
            hooks::install(&home, Agent::Codex, TIME),
            hooks::uninstall(&home, Agent::Codex, TIME),
        ] {
            assert_eq!(failed.state, HookState::Invalid);
            assert!(failed.error.unwrap().contains(codex.to_str().unwrap()));
            assert_eq!(failed.backup_path, None);
            assert!(!failed.changed);
        }
        if let Some(invalid) = invalid {
            assert_eq!(fs::read_to_string(&codex).unwrap(), invalid);
        } else {
            assert!(codex.is_dir());
        }
        assert_eq!(fs::read_dir(codex.parent().unwrap()).unwrap().count(), 1);
    }
}

#[test]
fn a_file_in_place_of_the_config_directory_is_an_error_and_stays() {
    for agent in Agent::ALL {
        let (_dir, home) = temp_home();
        let directory = agent.config_path(&home).parent().unwrap().to_owned();
        fs::write(&directory, "mine").unwrap();
        for failed in [
            hooks::status(&home, agent),
            hooks::plan_install(&home, agent, TIME),
            hooks::install(&home, agent, TIME),
            hooks::uninstall(&home, agent, TIME),
        ] {
            assert_eq!(failed.state, HookState::Invalid);
            assert!(failed.error.unwrap().contains(directory.to_str().unwrap()));
            assert!(!failed.changed);
        }
        assert_eq!(fs::read_to_string(&directory).unwrap(), "mine");
    }
}

#[test]
fn uninstall_removes_only_owned_handlers_and_newly_empty_groups_and_events() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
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
    let installed = hooks::install(&home, Agent::Claude, TIME);
    let before_uninstall = fs::read(&path).unwrap();
    let removed = hooks::uninstall(&home, Agent::Claude, TIME);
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
    let repeat = hooks::uninstall(&home, Agent::Claude, TIME);
    assert!(!repeat.changed);
    assert_eq!(repeat.backup_path, None);
}

#[cfg(unix)]
#[test]
fn config_symlink_stays_in_place() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
    let target = home.home.join("settings.json");
    fs::write(&target, ORIGINAL).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    let installed = hooks::install(&home, Agent::Claude, TIME);
    assert_eq!(installed.error, None);
    assert_eq!(fs::read_link(&path).unwrap(), target);
    assert_eq!(read_json(&target)["hooks"].as_object().unwrap().len(), 10);
    let backup = installed.backup_path.unwrap();
    assert_eq!(backup.parent(), path.parent());
    assert_eq!(fs::read(backup).unwrap(), ORIGINAL);
}

#[test]
fn conflicting_staging_file_is_left_intact_and_install_can_be_retried() {
    let (_dir, home) = temp_home();
    let path = config_path(&home, Agent::Claude);
    let staging = path.with_file_name("settings.json.kanban-tmp");
    fs::write(&path, ORIGINAL).unwrap();
    fs::write(&staging, b"concurrent write").unwrap();

    let blocked = hooks::install(&home, Agent::Claude, TIME);
    assert!(blocked.error.unwrap().contains(staging.to_str().unwrap()));
    assert!(!blocked.changed);
    assert_eq!(blocked.backup_path, None);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL);
    assert_eq!(fs::read(&staging).unwrap(), b"concurrent write");

    fs::remove_file(staging).unwrap();
    let retried = hooks::install(&home, Agent::Claude, TIME);
    assert_eq!(retried.error, None);
    assert_eq!(retried.state, HookState::Connected);
}
