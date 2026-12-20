use kanban_core::task::{fold_tasks, parse_task_ops};
use kanban_core::{
    BoardError, ClaimTarget, GitResolver, Kanban, StaticGitResolver, TaskCommand, TaskOpKind,
    TaskRollup, TaskStatus, TimelineEntryKind,
};
use std::fs;

#[test]
fn archive_is_only_available_for_done_tasks_and_reopen_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let id = board
        .create_task("Finish me", "user", None, None, 1)
        .unwrap();
    let write = |command, ts| board.task_op(command, &id, None, "user", ts);
    let task = || board.store().load().unwrap().tasks.remove(0);
    let ledger_path = board.store().path();
    let original = fs::read(&ledger_path).unwrap();

    assert!(
        matches!(write(TaskCommand::Archive, 2), Err(BoardError::Invalid(message))
        if message.contains("Mark it done first"))
    );
    assert_eq!(fs::read(&ledger_path).unwrap(), original);
    write(TaskCommand::Block("waiting"), 3).unwrap();
    assert!(write(TaskCommand::Archive, 4).is_err());
    write(TaskCommand::Done, 5).unwrap();
    write(TaskCommand::Archive, 6).unwrap();
    write(TaskCommand::Archive, 7).unwrap();
    assert_eq!(task().status, TaskStatus::Done);
    assert_eq!(task().done_ms, Some(5));
    assert_eq!(task().archived_ms, Some(6));
    assert_eq!(task().archived_by.as_deref(), Some("user"));
    write(TaskCommand::Unarchive, 8).unwrap();
    write(TaskCommand::Unarchive, 9).unwrap();
    assert_eq!(task().status, TaskStatus::Done);
    assert_eq!(task().done_ms, Some(5));
    assert_eq!(task().archived_ms, None);
    assert_eq!(task().archived_by, None);

    write(TaskCommand::Archive, 10).unwrap();
    write(TaskCommand::Reopen, 11).unwrap();
    assert_eq!(task().status, TaskStatus::Open);
    assert_eq!(task().archived_ms, None);
    assert_eq!(task().archived_by, None);
    write(TaskCommand::Done, 12).unwrap();
    assert_eq!(task().status, TaskStatus::Done);
    assert_eq!(task().done_ms, Some(12));
    assert_eq!(task().archived_ms, None);

    let (ops, _) = board.store().load_ops().unwrap();
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op.op, TaskOpKind::Archive | TaskOpKind::Unarchive))
            .map(|op| (op.v, op.op, op.ts_ms))
            .collect::<Vec<_>>(),
        vec![
            (1, TaskOpKind::Archive, 6),
            (1, TaskOpKind::Unarchive, 8),
            (1, TaskOpKind::Archive, 10),
        ]
    );
    assert!(fs::read(&ledger_path).unwrap().starts_with(&original));
}

#[test]
fn replay_ignores_an_archive_line_for_an_unfinished_task() {
    let (ops, bad) = parse_task_ops(
        r#"{"v":1,"ts_ms":1,"op":"create","task":"KAN-1"}
{"v":1,"ts_ms":2,"op":"archive","task":"KAN-1"}
{"v":1,"ts_ms":3,"op":"done","task":"KAN-1"}"#,
    );
    assert_eq!(bad, 0);
    let ledger = fold_tasks(&ops);
    let task = ledger.get("KAN-1").unwrap();
    assert_eq!(task.status, TaskStatus::Done);
    assert_eq!(task.archived_ms, None);
}

#[test]
fn board_omits_archived_tasks_but_detail_keeps_them_and_their_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let git =
        StaticGitResolver::default().with("/app", "/app/.git", "/app", Some("feature/finished"));
    let id = board
        .create_task("Finished", "user", git.resolve("/app").as_ref(), None, 1)
        .unwrap();
    let visible = board
        .create_task("Still open", "user", None, None, 1)
        .unwrap();
    board
        .claim("codex:work", ClaimTarget::Existing(id.clone()), None, 2)
        .unwrap();
    board
        .task_op(TaskCommand::Done, &id, None, "user", 3)
        .unwrap();
    board
        .task_op(TaskCommand::Archive, &id, None, "user", 4)
        .unwrap();
    fs::write(
        dir.path().join("events.jsonl"),
        concat!(
            "{\"ts_ms\":5,\"agent\":\"codex\",\"session_id\":\"work\",\"event\":\"UserPromptSubmit\"}\n",
            "{\"ts_ms\":6,\"agent\":\"codex\",\"session_id\":\"work\",\"event\":\"PermissionRequest\"}\n",
            "{\"ts_ms\":6,\"agent\":\"codex\",\"session_id\":\"branch\",\"event\":\"SessionStart\",\"cwd\":\"/app\"}\n",
        ),
    )
    .unwrap();

    let snapshot = board.snapshot_with(7, &git, &|_| false).unwrap();
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(snapshot.tasks[0].id, visible);
    assert_eq!(snapshot.tasks[0].rollup, TaskRollup::Open);
    assert_eq!(snapshot.archived_tasks.len(), 1);
    assert_eq!(snapshot.unassigned.len(), 1);
    assert_eq!(snapshot.unassigned[0].key, "codex:branch");
    assert!(snapshot.notifications().is_empty());

    let detail = board.task_detail(&id, 7).unwrap();
    assert_eq!(detail.task.status, TaskStatus::Done);
    assert_eq!(detail.task.rollup, TaskRollup::Done);
    assert_eq!(detail.task.archived_ms, Some(4));
    assert_eq!(detail.resume.sessions.len(), 1);
    assert!(!detail.resume.sessions[0].notifiable);
    assert!(detail
        .timeline
        .iter()
        .any(|row| row.kind == TimelineEntryKind::Archived));

    board
        .task_op(TaskCommand::Unarchive, &id, None, "user", 8)
        .unwrap();
    let detail = board.task_detail(&id, 9).unwrap();
    assert_eq!(detail.task.archived_ms, None);
    assert_eq!(
        detail.timeline.last().unwrap().kind,
        TimelineEntryKind::Unarchived
    );
}

#[test]
fn bulk_archive_checks_the_count_and_appends_only_eligible_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let ids: Vec<_> = (0..4)
        .map(|i| {
            board
                .create_task(&format!("Task {i}"), "user", None, None, 1)
                .unwrap()
        })
        .collect();
    for id in &ids[..3] {
        board
            .task_op(TaskCommand::Done, id, None, "user", 2)
            .unwrap();
    }
    board
        .task_op(TaskCommand::Archive, &ids[0], None, "user", 3)
        .unwrap();
    let path = board.store().path();
    let before = fs::read(&path).unwrap();
    assert!(board.archive_all_done(4, None, Some(3)).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(board.archive_all_done(5, None, Some(2)).unwrap(), 2);
    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(&before));
    let (ops, _) = board.store().load_ops().unwrap();
    assert_eq!(
        ops.iter()
            .filter(|op| op.op == TaskOpKind::Archive)
            .map(|op| (op.task.as_deref().unwrap(), op.ts_ms))
            .collect::<Vec<_>>(),
        vec![
            (ids[0].as_str(), 3),
            (ids[1].as_str(), 5),
            (ids[2].as_str(), 5)
        ]
    );
    assert_eq!(board.archive_all_done(6, None, None).unwrap(), 0);
    assert_eq!(fs::read(&path).unwrap(), after);
}

#[test]
fn bulk_archive_among_listed_tasks_leaves_the_others_and_counts_only_the_listed() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let ids: Vec<_> = (0..4)
        .map(|i| {
            let id = board
                .create_task(&format!("Task {i}"), "user", None, None, 1)
                .unwrap();
            board
                .task_op(TaskCommand::Done, &id, None, "user", 2)
                .unwrap();
            id
        })
        .collect();
    let listed = [ids[1].clone(), ids[3].clone()];
    let path = board.store().path();
    let before = fs::read(&path).unwrap();

    assert!(board.archive_all_done(3, Some(&listed), Some(4)).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        board.archive_all_done(4, Some(&listed), Some(2)).unwrap(),
        2
    );
    let (ops, _) = board.store().load_ops().unwrap();
    let archived: Vec<_> = ops
        .iter()
        .filter(|op| op.op == TaskOpKind::Archive)
        .map(|op| op.task.as_deref().unwrap())
        .collect();
    assert_eq!(archived, [ids[1].as_str(), ids[3].as_str()]);
}

#[test]
fn archive_done_before_takes_tasks_finished_before_the_cutoff_in_one_append() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let task = |title: &str, commands: &[(TaskCommand<'_>, u64)]| {
        let id = board.create_task(title, "user", None, None, 1).unwrap();
        for &(command, ts) in commands {
            board.task_op(command, &id, None, "user", ts).unwrap();
        }
        id
    };
    let at_cutoff = task("Finished at the cutoff", &[(TaskCommand::Done, 100)]);
    let before_cutoff = task("Finished 1 ms earlier", &[(TaskCommand::Done, 99)]);
    task("Open", &[]);
    task("Blocked", &[(TaskCommand::Block("waiting"), 10)]);
    task(
        "Reopened",
        &[(TaskCommand::Done, 10), (TaskCommand::Reopen, 20)],
    );
    task(
        "Already archived",
        &[(TaskCommand::Done, 10), (TaskCommand::Archive, 20)],
    );
    let refinished = task(
        "Reopened and finished again",
        &[
            (TaskCommand::Done, 10),
            (TaskCommand::Archive, 20),
            (TaskCommand::Unarchive, 30),
            (TaskCommand::Reopen, 40),
            (TaskCommand::Done, 50),
        ],
    );
    let path = board.store().path();
    let before = fs::read(&path).unwrap();

    assert_eq!(
        board
            .archive_done_before(|| Some(100), "auto", 1_000)
            .unwrap(),
        2
    );

    let after = fs::read(&path).unwrap();
    let appended: Vec<serde_json::Value> = String::from_utf8_lossy(&after[before.len()..])
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(after.starts_with(&before));
    assert_eq!(
        appended,
        [before_cutoff, refinished].map(|id| serde_json::json!({
            "v": 1, "ts_ms": 1_000, "op": "archive", "task": id, "by": "auto"
        }))
    );
    assert_eq!(
        board
            .store()
            .load()
            .unwrap()
            .get(&at_cutoff)
            .unwrap()
            .archived_ms,
        None
    );

    assert_eq!(
        board
            .archive_done_before(|| Some(100), "auto", 2_000)
            .unwrap(),
        0
    );
    assert_eq!(fs::read(&path).unwrap(), after);
}

#[test]
fn a_task_unarchived_since_it_was_finished_is_archived_again_only_after_it_is_finished_again() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let id = board.create_task("Keep me", "user", None, None, 1).unwrap();
    let write = |command, ts| board.task_op(command, &id, None, "user", ts).unwrap();
    let archived_by = || {
        let (ops, _) = board.store().load_ops().unwrap();
        ops.iter()
            .filter(|op| op.op == TaskOpKind::Archive)
            .map(|op| (op.ts_ms, op.by.clone().unwrap(), op.session.clone()))
            .collect::<Vec<_>>()
    };

    write(TaskCommand::Done, 10);
    assert_eq!(
        board.archive_done_before(|| Some(11), "auto", 20).unwrap(),
        1
    );
    write(TaskCommand::Unarchive, 30);
    assert_eq!(
        board
            .archive_done_before(|| Some(1_000), "auto", 40)
            .unwrap(),
        0
    );
    assert_eq!(
        board
            .archive_done_before(|| Some(1_000), "user", 50)
            .unwrap(),
        0
    );

    write(TaskCommand::Reopen, 60);
    write(TaskCommand::Done, 70);
    assert_eq!(
        board.archive_done_before(|| Some(70), "user", 80).unwrap(),
        0
    );
    assert_eq!(
        board.archive_done_before(|| Some(71), "user", 90).unwrap(),
        1
    );
    assert_eq!(
        archived_by(),
        [(20, "auto".to_owned(), None), (90, "user".to_owned(), None)]
    );
}

#[test]
fn archive_done_before_leaves_a_missing_data_directory_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("missing");
    let board = Kanban::open(&dir);

    assert_eq!(
        board
            .archive_done_before(|| Some(u64::MAX), "auto", 1)
            .unwrap(),
        0
    );
    assert!(!dir.exists());
}

#[test]
fn archive_done_before_asks_for_the_cutoff_under_the_lock_and_none_archives_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let id = board
        .create_task("Finished long ago", "user", None, None, 1)
        .unwrap();
    board
        .task_op(TaskCommand::Done, &id, None, "user", 2)
        .unwrap();
    let path = board.store().path();
    let before = fs::read(&path).unwrap();
    let lock = dir.path().join(kanban_core::paths::TASKS_LOCK_FILE);

    let cutoff = || {
        assert!(lock.exists());
        None
    };
    assert_eq!(board.archive_done_before(cutoff, "auto", 10).unwrap(), 0);
    assert_eq!(fs::read(&path).unwrap(), before);
}
