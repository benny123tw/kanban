use std::fmt::Debug;
use std::fs;

use kanban_ffi::{
    event_log_bytes, health_report, install_tools, BoardError, HealthLevel, HookState, UniFfiTag,
};
use uniffi::{Lift, Lower};

fn assert_round_trip<T: Clone + Debug + PartialEq + Lift<UniFfiTag> + Lower<UniFfiTag>>(record: T) {
    let mut bytes = Vec::new();
    T::write(record.clone(), &mut bytes);
    let mut input = bytes.as_slice();
    assert_eq!(T::try_read(&mut input).unwrap(), record);
    assert!(input.is_empty());
}

#[test]
fn the_report_compares_tools_with_the_app_and_labels_the_path() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let helpers = root.path().join("Kanban.app/Contents/Helpers");
    let data = root.path().join("data");
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::create_dir_all(&helpers).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("events.jsonl"),
        "{\"ts_ms\":7,\"agent\":\"claude\",\"session_id\":\"a\",\"event\":\"Stop\"}\n",
    )
    .unwrap();
    fs::write(helpers.join("kan"), b"kan").unwrap();
    fs::write(helpers.join("kanban-hook"), b"hook").unwrap();
    let text = |path: &std::path::Path| path.to_str().unwrap().to_owned();
    install_tools(text(&helpers), text(&home), None, true).unwrap();
    fs::write(helpers.join("kan"), b"newer kan").unwrap();

    let report = health_report(
        text(&home),
        None,
        None,
        text(&data),
        Some(text(&helpers)),
        Some(text(&home.join(".kanban/bin"))),
        "your login shell (fish)".into(),
        "Kanban".into(),
    )
    .unwrap();

    assert!(report.data_dir_exists);
    assert_eq!(report.agents[0].hook_state, HookState::NotConnected);
    assert_eq!(report.agents[0].last_event_ms, Some(7));
    assert_eq!(report.tools[0].matches_app, Some(false));
    assert_eq!(report.tools[1].matches_app, Some(true));
    let path = report.path.as_ref().unwrap();
    assert!(path.bin_on_path);
    assert_eq!(path.source, "your login shell (fish)");
    assert_eq!(report.findings[0].level, HealthLevel::Warning);
    assert_round_trip(report);
}

#[test]
fn only_invalid_arguments_throw() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().to_str().unwrap().to_owned();
    for (data, app) in [
        ("relative".to_owned(), None),
        (home.clone(), Some("relative".to_owned())),
    ] {
        assert!(matches!(
            health_report(
                home.clone(),
                None,
                None,
                data,
                app,
                None,
                String::new(),
                "Kanban".into()
            ),
            Err(BoardError::Invalid { .. })
        ));
    }
    let missing = health_report(
        home.clone(),
        None,
        None,
        format!("{home}/missing"),
        None,
        None,
        String::new(),
        "Kanban".into(),
    )
    .unwrap();
    assert!(!missing.data_dir_exists);
    assert!(missing.path.is_none());
}

#[test]
fn the_event_log_size_counts_only_the_logs_and_archives_core_reads() {
    let root = tempfile::tempdir().unwrap();
    let archive = "events.archive-00000000000000000001-00000001765000000000-\
                   1a2b-17f3c-fa0-0123456789abcdef0123456789abcdef.jsonl";
    for (name, bytes) in [
        ("events.jsonl", 100),
        ("events.1.jsonl", 20),
        (archive, 3),
        ("events.archive-backup.jsonl", 5_000),
        ("tasks.jsonl", 5_000),
    ] {
        fs::write(root.path().join(name), vec![b'x'; bytes]).unwrap();
    }

    let data_dir = root.path().to_str().unwrap().to_owned();
    assert_eq!(event_log_bytes(data_dir.clone()), Some(123));
    assert_eq!(event_log_bytes(format!("{data_dir}/missing")), None);
    assert_eq!(event_log_bytes(format!("{data_dir}/events.jsonl")), None);
}

#[test]
fn the_event_log_size_is_unknown_for_a_path_that_is_not_absolute() {
    for data_dir in ["", ".", "data", "./data"] {
        assert_eq!(event_log_bytes(data_dir.to_owned()), None, "{data_dir:?}");
    }
}
