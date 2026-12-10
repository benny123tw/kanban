use std::fmt::Debug;
use std::fs;

use kanban_ffi::{
    hook_status, install_hooks, install_tools, BoardError, HookAgent, HookState, ToolInstallState,
    UniFfiTag,
};
use uniffi::{Lift, Lower};

fn assert_round_trip<T: Clone + Debug + PartialEq + Lift<UniFfiTag> + Lower<UniFfiTag>>(record: T) {
    let mut bytes = Vec::new();
    T::write(record.clone(), &mut bytes);
    let mut input = bytes.as_slice();
    let decoded = T::try_read(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(decoded, record);
}

#[test]
fn statuses_and_review_fields_round_trip() {
    let home = tempfile::tempdir().unwrap();
    let home_arg = home.path().to_str().unwrap().to_owned();
    let claude_dir = home.path().join(".claude");
    let codex_dir = home.path().join(".codex");
    let claude = claude_dir.join("settings.json");
    fs::create_dir(&claude_dir).unwrap();
    let first = hook_status(home_arg.clone(), None, None).unwrap();
    assert_eq!(first[0].agent, HookAgent::Claude);
    assert_eq!(first[0].state, HookState::NotConnected);
    assert_eq!(first[0].file_path, claude.to_str().unwrap());
    assert_eq!(first[0].events_to_add.len(), 10);
    assert_eq!(first[0].backup_path, None);
    assert_eq!(first[1].agent, HookAgent::Codex);
    assert_eq!(first[1].state, HookState::NotFound);
    assert_eq!(first[1].error, None);
    for record in first {
        assert_round_trip(record);
    }

    fs::write(&claude, r#"{"hooks":{
        "Stop":[{"hooks":[{"type":"command","command":"kanban-hook --agent claude","async":true},{"type":"command","command":"user-hook"}]}],
        "SessionStart":[{"hooks":[{"type":"command","command":"kanban-hook --agent claude","async":true}]}]
    }}"#).unwrap();
    let partial = hook_status(home_arg.clone(), None, None).unwrap().remove(0);
    assert_eq!(partial.state, HookState::Partial);
    assert_eq!(partial.kept_count, 1);
    assert_eq!(partial.events_to_add.len(), 9);
    assert!(!partial.events_to_add.contains(&"Stop".into()));
    assert_eq!(partial.events_to_fix, ["SessionStart"]);
    assert!(partial
        .json_fragment
        .as_deref()
        .unwrap()
        .contains("SessionStart"));
    let backup = partial.backup_path.as_ref().unwrap();
    assert!(backup.contains("settings.json.kanban-backup-"));
    assert!(!std::path::Path::new(backup).exists());
    assert_round_trip(partial);

    fs::create_dir(&codex_dir).unwrap();
    let codex = codex_dir.join("hooks.json");
    fs::write(&codex, r#"{"hooks":null}"#).unwrap();
    let results = install_hooks(
        home_arg.clone(),
        None,
        None,
        vec![HookAgent::Codex, HookAgent::Claude],
    )
    .unwrap();
    assert!(!results[0].changed);
    assert_eq!(results[0].status.state, HookState::Invalid);
    assert!(results[0]
        .status
        .error
        .as_deref()
        .unwrap()
        .contains(codex.to_str().unwrap()));
    assert!(results[1].changed);
    assert_eq!(results[1].status.state, HookState::Connected);
    assert_eq!(results[1].status.kept_count, 1);
    assert_eq!(results[1].status.events_to_fix, ["SessionStart"]);
    assert!(std::path::Path::new(results[1].status.backup_path.as_ref().unwrap()).is_file());
    for result in results {
        assert_round_trip(result);
    }
    let statuses = hook_status(home_arg, None, None).unwrap();
    assert_eq!(statuses[0].state, HookState::Connected);
    assert!(statuses[0].events_to_add.is_empty());
    assert!(statuses[0].events_to_fix.is_empty());
    assert_eq!(statuses[1].state, HookState::Invalid);
    assert!(statuses[1].error.is_some());
    for status in statuses {
        assert_round_trip(status);
    }
}

#[test]
fn hook_status_and_install_use_both_overrides() {
    let home = tempfile::tempdir().unwrap();
    let claude = tempfile::tempdir().unwrap();
    let codex = tempfile::tempdir().unwrap();
    let home_arg = home.path().to_str().unwrap().to_owned();
    let claude_arg = Some(claude.path().to_str().unwrap().to_owned());
    let codex_arg = Some(codex.path().to_str().unwrap().to_owned());
    let paths = [
        claude.path().join("settings.json"),
        codex.path().join("hooks.json"),
    ];
    let statuses = hook_status(home_arg.clone(), claude_arg.clone(), codex_arg.clone()).unwrap();
    for (status, path) in statuses.into_iter().zip(&paths) {
        assert_eq!(status.file_path, path.to_str().unwrap());
        assert_eq!(status.state, HookState::NotConnected);
        assert!(!path.exists());
    }

    let installed = install_hooks(
        home_arg,
        claude_arg,
        codex_arg,
        vec![HookAgent::Claude, HookAgent::Codex],
    )
    .unwrap();
    for (result, path) in installed.into_iter().zip(paths) {
        assert!(result.changed);
        assert_eq!(result.status.state, HookState::Connected);
        assert_eq!(result.status.file_path, path.to_str().unwrap());
        assert!(path.is_file());
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn tool_results_round_trip_and_fail_independently() {
    let home = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let home_arg = home.path().to_str().unwrap().to_owned();
    let source_arg = source.path().to_str().unwrap().to_owned();
    fs::write(source.path().join("kan"), b"cli").unwrap();

    let tools = install_tools(source_arg.clone(), home_arg.clone(), None, true).unwrap();
    assert_eq!(tools[0].state, None);
    assert!(tools[0].error.as_deref().unwrap().contains("kanban-hook"));
    assert_eq!(tools[1].state, Some(ToolInstallState::MissingSource));
    for tool in tools {
        assert_round_trip(tool);
    }

    fs::write(source.path().join("kanban-hook"), b"shim").unwrap();
    fs::create_dir_all(home.path().join(".kanban/bin/kanban-hook/in-the-way")).unwrap();
    let kept = install_tools(source_arg.clone(), home_arg.clone(), None, false).unwrap();
    assert!(kept
        .iter()
        .all(|tool| tool.state == Some(ToolInstallState::Kept)));
    let tools = install_tools(source_arg.clone(), home_arg.clone(), None, true).unwrap();
    assert!(tools
        .iter()
        .all(|tool| tool.state.is_none() && tool.error.is_some()));
    for tool in tools.into_iter().chain(kept) {
        assert_round_trip(tool);
    }
}

#[test]
fn only_invalid_arguments_throw() {
    let home = tempfile::tempdir().unwrap();
    let home_arg = home.path().to_str().unwrap().to_owned();
    assert!(matches!(
        hook_status("relative".into(), None, None),
        Err(BoardError::Invalid { .. })
    ));
    assert!(matches!(
        install_hooks(String::new(), None, None, vec![HookAgent::Codex]),
        Err(BoardError::Invalid { .. })
    ));
    assert!(matches!(
        install_tools("relative".into(), home_arg.clone(), None, true),
        Err(BoardError::Invalid { .. })
    ));
    for (claude, codex) in [(Some("relative".into()), None), (None, Some(String::new()))] {
        assert!(matches!(
            hook_status(home_arg.clone(), claude.clone(), codex.clone()),
            Err(BoardError::Invalid { .. })
        ));
        assert!(matches!(
            install_hooks(home_arg.clone(), claude, codex, vec![HookAgent::Codex]),
            Err(BoardError::Invalid { .. })
        ));
    }
    assert!(install_hooks(home_arg.clone(), None, None, vec![])
        .unwrap()
        .is_empty());
    let missing = install_hooks(home_arg, None, None, vec![HookAgent::Codex]).unwrap();
    assert_eq!(missing[0].status.state, HookState::NotFound);
    assert!(missing[0].status.error.is_some());
    assert_round_trip(missing[0].clone());
}
