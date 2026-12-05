use std::fs;

use kanban_core::{now_ms, paths, Kanban};
use kanban_ffi::{
    Assignment, Board, BoardError, BoardSnapshot, SessionState, TaskOpKind, TaskRollup, TaskStatus,
    UniFfiTag,
};
use uniffi::{Lift, Lower};

#[test]
fn board_can_be_shared_between_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Board>();
}

#[test]
fn omitted_directory_uses_the_core_default() {
    assert_eq!(
        Board::new(None).data_dir(),
        paths::data_dir().to_string_lossy()
    );
}

#[test]
fn missing_directory_has_an_empty_snapshot_and_is_not_created() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("missing");
    let board = Board::new(Some(dir.to_str().unwrap().into()));

    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.tasks.is_empty());
    assert!(snapshot.unassigned.is_empty());
    assert_eq!(snapshot.bad_event_lines, 0);
    assert_eq!(snapshot.bad_task_lines, 0);
    assert!(!dir.exists());
}

#[test]
fn snapshot_preserves_the_core_board_projection() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let board = Board::new(Some(dir.into()));
    assert_eq!(board.data_dir(), dir);

    assert!(board.snapshot().unwrap().tasks.is_empty());

    let at = now_ms();
    fs::write(
        tmp.path().join(paths::EVENTS_ROTATED_FILE),
        format!(
            r#"{{"agent":"claude","session_id":"work","event":"UserPromptSubmit","ts_ms":{at},"detail":{{"prompt":"Fix redirect"}}}}
bad event
"#
        ),
    )
    .unwrap();
    fs::write(
        tmp.path().join(paths::EVENTS_FILE),
        format!(
            r#"{{"agent":"codex","session_id":"scratch","event":"SessionStart","ts_ms":{at}}}
{{"agent":"claude","session_id":"work","event":"PermissionRequest","ts_ms":{at},"detail":{{"tool_description":"Run tests"}}}}
"#
        ),
    )
    .unwrap();
    fs::write(
        tmp.path().join(paths::TASKS_FILE),
        r#"{"ts_ms":10,"op":"create","task":"KAN-1","text":"Fix login","repo_id":"app","branch":"feature/login"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:work"}
{"ts_ms":30,"op":"note","task":"KAN-1","session":"claude:work","text":"Check redirect"}
{"ts_ms":40,"op":"create","task":"KAN-2","text":"Update docs"}
{"ts_ms":50,"op":"done","task":"KAN-2"}
bad task
"#,
    )
    .unwrap();

    let snapshot = board.snapshot().unwrap();
    let core = Kanban::open(dir).snapshot(snapshot.now_ms).unwrap();
    assert_eq!(snapshot, core.into());

    let mut bytes = Vec::new();
    <BoardSnapshot as Lower<UniFfiTag>>::write(snapshot.clone(), &mut bytes);
    let mut input = bytes.as_slice();
    let decoded = <BoardSnapshot as Lift<UniFfiTag>>::try_read(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(decoded, snapshot);

    assert_eq!(snapshot.bad_event_lines, 1);
    assert_eq!(snapshot.bad_task_lines, 1);

    let [active, done] = snapshot.tasks.as_slice() else {
        panic!("expected an active task and a done task");
    };
    assert_eq!(active.id, "KAN-1");
    assert_eq!(active.rollup, TaskRollup::NeedsYou);
    assert_eq!(active.bindings[0].branch, "feature/login");
    assert_eq!(active.activity.last().unwrap().op, TaskOpKind::Note);
    assert_eq!(done.id, "KAN-2");
    assert_eq!(done.status, TaskStatus::Done);
    assert_eq!(done.done_ms, Some(50));

    let assigned = &active.sessions[0];
    assert_eq!(assigned.key, "claude:work");
    assert_eq!(assigned.state, SessionState::NeedsInput);
    assert_eq!(assigned.assignment, Assignment::Claimed);
    assert_eq!(assigned.intent.as_deref(), Some("Fix redirect"));
    assert_eq!(
        assigned.blocked_reason.as_deref(),
        Some("PermissionRequest: Run tests")
    );
    assert_eq!(
        assigned.resume_command.as_deref(),
        Some("claude --resume work")
    );
    assert!(assigned.notifiable);

    let unassigned = &snapshot.unassigned[0];
    assert_eq!(unassigned.key, "codex:scratch");
    assert_eq!(unassigned.assignment, Assignment::Unassigned);
    assert_eq!(unassigned.task_id, None);
    assert!(!unassigned.notifiable);
}

#[test]
fn snapshot_io_error_preserves_the_failed_path_and_message() {
    let tmp = tempfile::tempdir().unwrap();
    let events = tmp.path().join(paths::EVENTS_FILE);
    fs::create_dir(&events).unwrap();
    let board = Board::new(Some(tmp.path().to_str().unwrap().into()));

    let error = board.snapshot().unwrap_err();
    let BoardError::Io { path, message } = error else {
        panic!("expected a typed I/O error, got {error:?}");
    };
    assert_eq!(path, events.to_str().unwrap());
    assert_eq!(message, fs::read_to_string(events).unwrap_err().to_string());
}
