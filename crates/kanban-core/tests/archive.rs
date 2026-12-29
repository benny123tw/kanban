use kanban_core::pulls::PullHolds;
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
    write(TaskCommand::Done(&[]), 5).unwrap();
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
    write(TaskCommand::Done(&[]), 12).unwrap();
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
        .task_op(TaskCommand::Done(&[]), &id, None, "user", 3)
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
            .task_op(TaskCommand::Done(&[]), id, None, "user", 2)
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
                .task_op(TaskCommand::Done(&[]), &id, None, "user", 2)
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
    let at_cutoff = task("Finished at the cutoff", &[(TaskCommand::Done(&[]), 100)]);
    let before_cutoff = task("Finished 1 ms earlier", &[(TaskCommand::Done(&[]), 99)]);
    task("Open", &[]);
    task("Blocked", &[(TaskCommand::Block("waiting"), 10)]);
    task(
        "Reopened",
        &[(TaskCommand::Done(&[]), 10), (TaskCommand::Reopen, 20)],
    );
    task(
        "Already archived",
        &[(TaskCommand::Done(&[]), 10), (TaskCommand::Archive, 20)],
    );
    let refinished = task(
        "Reopened and finished again",
        &[
            (TaskCommand::Done(&[]), 10),
            (TaskCommand::Archive, 20),
            (TaskCommand::Unarchive, 30),
            (TaskCommand::Reopen, 40),
            (TaskCommand::Done(&[]), 50),
        ],
    );
    let path = board.store().path();
    let before = fs::read(&path).unwrap();

    assert_eq!(
        board
            .archive_done_before(|| Some(100), &PullHolds::default(), "auto", 1_000)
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
            .archive_done_before(|| Some(100), &PullHolds::default(), "auto", 2_000)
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

    write(TaskCommand::Done(&[]), 10);
    assert_eq!(
        board
            .archive_done_before(|| Some(11), &PullHolds::default(), "auto", 20)
            .unwrap(),
        1
    );
    write(TaskCommand::Unarchive, 30);
    assert_eq!(
        board
            .archive_done_before(|| Some(1_000), &PullHolds::default(), "auto", 40)
            .unwrap(),
        0
    );
    assert_eq!(
        board
            .archive_done_before(|| Some(1_000), &PullHolds::default(), "user", 50)
            .unwrap(),
        0
    );

    write(TaskCommand::Reopen, 60);
    write(TaskCommand::Done(&[]), 70);
    assert_eq!(
        board
            .archive_done_before(|| Some(70), &PullHolds::default(), "user", 80)
            .unwrap(),
        0
    );
    assert_eq!(
        board
            .archive_done_before(|| Some(71), &PullHolds::default(), "user", 90)
            .unwrap(),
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
            .archive_done_before(|| Some(u64::MAX), &PullHolds::default(), "auto", 1)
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
        .task_op(TaskCommand::Done(&[]), &id, None, "user", 2)
        .unwrap();
    let path = board.store().path();
    let before = fs::read(&path).unwrap();
    let lock = dir.path().join(kanban_core::paths::TASKS_LOCK_FILE);

    let cutoff = || {
        assert!(lock.exists());
        None
    };
    assert_eq!(
        board
            .archive_done_before(cutoff, &PullHolds::default(), "auto", 10)
            .unwrap(),
        0
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_done_task_stays_while_a_pull_request_is_open_and_counts_its_days_from_the_last_merge() {
    use kanban_core::issues::{IssueServer, ServerAddress};
    use kanban_core::pulls::{PullsFound, TaskPull};
    use kanban_core::{
        FailedRead, IssueProblem, IssueServers, IssueSystem, PullKey, PullState, PullValues, DAY_MS,
    };

    const NOW: u64 = 1_700_000_000_000;
    let ago = |days: u64| NOW - days * DAY_MS;
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let gitea = IssueServer::new(ServerAddress::parse("https://git.acme.test").unwrap());
    let servers = board.issue_servers();
    servers.connect(IssueSystem::Gitea, gitea).unwrap();
    let servers = servers.load().unwrap();
    let key = |number| PullKey::gitea("acme/web", number).unwrap();
    let task = |title: &str, pulls: &[u64], done_ms: u64| {
        let id = board
            .create_task(title, "user", None, None, ago(60))
            .unwrap();
        for number in pulls {
            let pull = key(*number);
            board
                .task_op(TaskCommand::AddPull(&pull), &id, None, "user", ago(59))
                .unwrap();
        }
        board
            .task_op(TaskCommand::Done(&[]), &id, None, "user", done_ms)
            .unwrap();
        id
    };
    let open = task("Open", &[482], ago(10));
    let stale = task("Open when last read", &[483], ago(10));
    let unread = task("Never read", &[484], ago(10));
    let unread_long = task(
        "Never read in the 30 days after it was done",
        &[490],
        ago(31),
    );
    let not_found = task("Not found", &[485], ago(10));
    let gone = task("Not found after it was read", &[491], ago(10));
    let read_long_ago = task("Open when last read 31 days ago", &[492], ago(40));
    let merged_later = task("Merged after it was done", &[486, 487], ago(10));
    let merged_before = task("Merged before it was done", &[488], ago(10));
    let declined = task("Hidden", &[489], ago(10));
    board
        .task_op(
            TaskCommand::DeclinePull(&key(489)),
            &declined,
            None,
            "user",
            ago(9),
        )
        .unwrap();
    let plain = task("No pull request", &[], ago(10));

    let values = |number, state, closed_ms, read_ms| PullValues {
        key: key(number),
        title: "Keep the query string on the login redirect".into(),
        url: format!("https://git.acme.test/acme/web/pulls/{number}"),
        state,
        draft: false,
        source_branch: "fix/AUTH-123-redirect".into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: false,
        head_sha: "a1".into(),
        checks: Vec::new(),
        checks_unreadable: false,
        reviewers: Vec::new(),
        closed_ms,
        read_ms,
    };
    let open_at = |number, read_ms| Ok(values(number, PullState::Open, None, read_ms));
    let failed = |problem| {
        Err(FailedRead {
            ts_ms: ago(1) + 1,
            problem,
        })
    };
    let found = PullsFound {
        pulls: vec![
            (key(482), open_at(482, ago(1))),
            (key(483), open_at(483, ago(1))),
            (key(483), failed(IssueProblem::NoAnswer)),
            (key(485), failed(IssueProblem::NotFound)),
            (key(491), open_at(491, ago(1))),
            (key(491), failed(IssueProblem::NotFound)),
            (key(492), open_at(492, ago(31))),
            (key(492), failed(IssueProblem::TokenRefused)),
            (
                key(486),
                Ok(values(486, PullState::Merged, Some(ago(12)), ago(1))),
            ),
            (
                key(487),
                Ok(values(487, PullState::Closed, Some(ago(5)), ago(1))),
            ),
            (
                key(488),
                Ok(values(488, PullState::Merged, Some(ago(20)), ago(1))),
            ),
            (key(489), open_at(489, ago(1))),
        ],
        ..PullsFound::default()
    };
    board.pull_copies().record(&found).unwrap();
    let logs = board.read_board_logs().unwrap();
    let snapshot = board.project_board(&logs, NOW, &StaticGitResolver::default(), &|_| false);
    let stale_pull: &TaskPull = &snapshot.task(&stale).unwrap().pulls[0];
    assert!(stale_pull.last_try.unwrap().problem.is_some());
    let kept = |id: &str| {
        let task = snapshot.task(id).unwrap();
        task.kept_by_pull(&servers, NOW)
            .map(|pull| pull.key.number())
    };
    assert_eq!(
        [&open, &stale, &unread, &gone, &read_long_ago, &merged_later].map(|id| kept(id)),
        [Some(482), Some(483), Some(484), None, None, None]
    );
    let pulls = PullHolds::of(&snapshot, &servers, NOW);
    let archived = || {
        let ledger = board.store().load().unwrap();
        let tasks = ledger
            .tasks
            .iter()
            .filter(|task| task.archived_ms.is_some());
        tasks.map(|task| task.id.clone()).collect::<Vec<_>>()
    };
    let archive = |cutoff_ms: u64, pulls: &PullHolds| {
        board
            .archive_done_before(|| Some(cutoff_ms), pulls, "auto", NOW)
            .unwrap()
    };

    assert_eq!(archive(ago(7), &pulls), 7);
    let first = [
        &unread_long,
        &not_found,
        &gone,
        &read_long_ago,
        &merged_before,
        &declined,
        &plain,
    ];
    assert_eq!(archived(), first.map(String::clone));
    assert_eq!(
        archive(ago(5), &pulls),
        0,
        "the days count from the last close"
    );
    assert_eq!(archive(ago(5) + 1, &pulls), 1);
    assert!(archived().contains(&merged_later));
    assert_eq!(
        archive(u64::MAX, &pulls),
        0,
        "{open}, {stale}, and {unread} stay whatever the number of days"
    );

    board
        .task_op(TaskCommand::Archive, &open, None, "user", NOW)
        .unwrap();
    assert!(
        archived().contains(&open),
        "archiving it by hand still works"
    );
    let disconnected = PullHolds::of(&snapshot, &IssueServers::default(), NOW);
    assert_eq!(
        archive(ago(7), &disconnected),
        2,
        "without Gitea {stale} and {unread} go too"
    );
}

#[test]
fn a_github_pull_request_holds_its_done_task_only_while_github_is_connected() {
    use kanban_core::issues::{IssueServer, ServerAddress, ServerSystem};
    use kanban_core::pulls::PullsFound;
    use kanban_core::{IssueSystem, PullKey, PullState, PullValues, DAY_MS};

    const NOW: u64 = 1_700_000_000_000;
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let id = board
        .create_task("Rate limits", "user", None, None, NOW - 60 * DAY_MS)
        .unwrap();
    let key = PullKey::github("acme/web", 482).unwrap();
    for command in [TaskCommand::AddPull(&key), TaskCommand::Done(&[])] {
        let at = NOW - 10 * DAY_MS;
        board.task_op(command, &id, None, "user", at).unwrap();
    }
    let values = PullValues {
        key: key.clone(),
        title: "Respect Retry-After".into(),
        url: "https://github.com/acme/web/pull/482".into(),
        state: PullState::Open,
        draft: false,
        source_branch: "feature/limits".into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: false,
        head_sha: "a1".into(),
        checks: Vec::new(),
        checks_unreadable: false,
        reviewers: Vec::new(),
        closed_ms: None,
        read_ms: NOW - DAY_MS,
    };
    let found = PullsFound {
        pulls: vec![(key, Ok(values))],
        ..PullsFound::default()
    };
    board.pull_copies().record(&found).unwrap();
    let store = board.issue_servers();
    let gitea = IssueServer::new(ServerAddress::parse("https://git.acme.test").unwrap());
    store.connect(IssueSystem::Gitea, gitea).unwrap();
    let holds = || {
        let logs = board.read_board_logs().unwrap();
        let git = StaticGitResolver::default();
        let snapshot = board.project_board(&logs, NOW, &git, &|_| false);
        PullHolds::of(&snapshot, &store.load().unwrap(), NOW)
    };
    let gitea_only = holds();
    store
        .connect(
            ServerSystem::GitHub,
            IssueServer::new(ServerAddress::github()),
        )
        .unwrap();
    let both = holds();
    let archive = |pulls: &PullHolds| {
        let cutoff = NOW - 7 * DAY_MS;
        board
            .archive_done_before(|| Some(cutoff), pulls, "auto", NOW)
            .unwrap()
    };
    assert_eq!(archive(&both), 0, "GitHub can still say that it was merged");
    assert_eq!(archive(&gitea_only), 1, "nothing reads it without GitHub");
}
