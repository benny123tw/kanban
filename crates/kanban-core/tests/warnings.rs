use kanban_core::board::build_board;
use kanban_core::schema::Event;
use kanban_core::session::fold_sessions;
use kanban_core::task::{fold_tasks, parse_task_ops, TaskOp, TaskOpKind};
use kanban_core::{
    uncommitted_changes, BoardSnapshot, ChangedFile, FileChange, GitInfo, Kanban, NoGit,
    StateConfig, StaticGitResolver, TaskCommand, TaskWarning, UncommittedRecord,
    UncommittedWorktree, WarningSession, WorktreeStatus,
};

const T0: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;
const REPO: &str = "/src/acme/web/.git";
const WEB: &str = "/src/acme/web";
const WEB_2: &str = "/src/acme/web-2";

fn event(key: &str, name: &str, minute: u64, cwd: &str) -> Event {
    let (agent, id) = key.split_once(':').unwrap();
    Event {
        v: 1,
        ts_ms: T0 + minute * MIN,
        agent: agent.into(),
        event: name.into(),
        session_id: id.into(),
        cwd: cwd.into(),
        ..Default::default()
    }
}

fn info(worktree: &str, branch: Option<&str>) -> GitInfo {
    GitInfo {
        repo_id: REPO.into(),
        worktree: worktree.into(),
        branch: branch.map(Into::into),
    }
}

/// The event and the Git line that the hook writes after it
fn recorded(
    key: &str,
    name: &str,
    minute: u64,
    worktree: &str,
    branch: Option<&str>,
) -> [Event; 2] {
    let event = event(key, name, minute, worktree);
    let line = event.git_line(info(worktree, branch));
    [event, line]
}

fn turn(key: &str, from: u64, to: Option<u64>, worktree: &str, branch: &str) -> Vec<Event> {
    let mut events = recorded(key, "UserPromptSubmit", from, worktree, Some(branch)).to_vec();
    if let Some(to) = to {
        events.extend(recorded(key, "Stop", to, worktree, Some(branch)));
    }
    events
}

fn create(id: &str, branch: Option<&str>) -> TaskOp {
    let mut op = TaskOp::new(TaskOpKind::Create, T0 - 1);
    op.task = Some(id.into());
    op.text = Some(format!("Task {id}"));
    if let Some(branch) = branch {
        op.repo_id = Some(REPO.into());
        op.branch = Some(branch.into());
    }
    op
}

fn claim(id: &str, key: &str) -> TaskOp {
    let mut op = TaskOp::new(TaskOpKind::Claim, T0 - 1);
    op.task = Some(id.into());
    op.session = Some(key.into());
    op
}

fn board(events: &[Event], ops: &[TaskOp], git: &StaticGitResolver, minute: u64) -> BoardSnapshot {
    build_board(
        &fold_sessions(events),
        &fold_tasks(ops),
        &[],
        git,
        T0 + minute * MIN,
        &StateConfig::default(),
        &|_| false,
    )
}

fn warnings(snapshot: &BoardSnapshot, id: &str) -> Vec<TaskWarning> {
    snapshot.task(id).unwrap().warnings.clone()
}

fn session(key: &str, task: Option<&str>, minute: u64) -> WarningSession {
    WarningSession {
        key: key.into(),
        agent: key.split_once(':').unwrap().0.into(),
        task_id: task.map(Into::into),
        turn_started_ms: T0 + minute * MIN,
    }
}

/// Git answers for the folders of open turns
fn folders(entries: &[(&str, &str, &str)]) -> StaticGitResolver {
    entries.iter().fold(
        StaticGitResolver::default(),
        |git, (cwd, worktree, branch)| git.with(cwd, REPO, worktree, Some(branch)),
    )
}

#[test]
fn two_open_turns_in_one_worktree_warn_each_task_until_one_turn_ends() {
    let ops = [
        create("KAN-35", None),
        create("KAN-36", None),
        claim("KAN-35", "claude:c"),
        claim("KAN-36", "codex:x"),
        claim("KAN-36", "claude:idle"),
        claim("KAN-36", "claude:elsewhere"),
    ];
    let src = "/src/acme/web/src";
    let mut events = turn("claude:c", 0, None, WEB, "fix/login");
    events.extend(recorded(
        "codex:x",
        "UserPromptSubmit",
        5,
        src,
        Some("fix/login"),
    ));
    events.extend(turn("claude:idle", 1, Some(2), WEB, "fix/login"));
    events.extend(turn(
        "claude:elsewhere",
        3,
        None,
        WEB_2,
        "fix/webhook-retry",
    ));
    let git = folders(&[
        (WEB, WEB, "fix/login"),
        (src, WEB, "fix/login"),
        (WEB_2, WEB_2, "fix/webhook-retry"),
    ]);

    let snapshot = board(&events, &ops, &git, 6);

    assert_eq!(
        warnings(&snapshot, "KAN-35"),
        [TaskWarning::SharedWorktree {
            worktree: WEB.into(),
            sessions: vec![session("claude:c", Some("KAN-35"), 0)],
            others: vec![session("codex:x", Some("KAN-36"), 5)],
            since_ms: T0 + 5 * MIN,
        }]
    );
    assert_eq!(
        warnings(&snapshot, "KAN-36"),
        [TaskWarning::SharedWorktree {
            worktree: WEB.into(),
            sessions: vec![session("codex:x", Some("KAN-36"), 5)],
            others: vec![session("claude:c", Some("KAN-35"), 0)],
            since_ms: T0 + 5 * MIN,
        }]
    );

    events.extend(recorded("codex:x", "Stop", 7, src, Some("fix/login")));
    let snapshot = board(&events, &ops, &git, 8);
    assert_eq!(warnings(&snapshot, "KAN-35"), []);
    assert_eq!(warnings(&snapshot, "KAN-36"), []);
}

#[test]
fn an_unassigned_session_counts_and_two_sessions_of_one_task_share_one_warning() {
    let ops = [
        create("KAN-35", None),
        claim("KAN-35", "claude:c"),
        claim("KAN-35", "codex:x"),
    ];
    let mut events = turn("claude:c", 0, None, WEB, "fix/login");
    events.extend(turn("codex:x", 2, None, WEB, "fix/login"));
    events.extend(turn("claude:loose", 4, None, WEB, "fix/login"));
    let git = folders(&[(WEB, WEB, "fix/login")]);

    let snapshot = board(&events, &ops, &git, 5);

    assert_eq!(
        warnings(&snapshot, "KAN-35"),
        [TaskWarning::SharedWorktree {
            worktree: WEB.into(),
            sessions: vec![
                session("claude:c", Some("KAN-35"), 0),
                session("codex:x", Some("KAN-35"), 2),
            ],
            others: vec![session("claude:loose", None, 4)],
            since_ms: T0 + 2 * MIN,
        }]
    );
}

#[test]
fn a_stale_or_needs_input_turn_follows_its_effective_state() {
    let ops = [create("KAN-35", None), claim("KAN-35", "claude:c")];
    let mut events = turn("claude:c", 0, None, WEB, "fix/login");
    events.push(event("claude:c", "PermissionRequest", 1, WEB));
    events.extend(turn("codex:x", 2, None, WEB, "fix/login"));
    let git = folders(&[(WEB, WEB, "fix/login")]);

    assert_eq!(warnings(&board(&events, &ops, &git, 3), "KAN-35").len(), 1);
    // Ten minutes without an event makes both stale.
    assert_eq!(warnings(&board(&events, &ops, &git, 20), "KAN-35"), []);
}

fn branch_changed(from: &str, to: Option<&str>, since: u64, changed: u64) -> TaskWarning {
    TaskWarning::BranchChanged {
        worktree: WEB_2.into(),
        session: "claude:c".into(),
        agent: "claude".into(),
        from: from.into(),
        to: to.map(Into::into),
        since_ms: T0 + since * MIN,
        changed_ms: T0 + changed * MIN,
    }
}

#[test]
fn leaving_a_feature_branch_between_turns_warns_until_the_folder_is_back() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "fix/login");
    events.extend(recorded(
        "claude:c",
        "UserPromptSubmit",
        2,
        WEB_2,
        Some("fix/login"),
    ));
    events.extend(recorded("claude:c", "Stop", 3, WEB_2, Some("main")));
    let git = StaticGitResolver::default();

    assert_eq!(
        warnings(&board(&events, &ops, &git, 4), "KAN-35"),
        [branch_changed("fix/login", Some("main"), 2, 2)]
    );

    events.extend(turn("claude:c", 5, Some(6), WEB_2, "fix/other"));
    assert_eq!(
        warnings(&board(&events, &ops, &git, 7), "KAN-35"),
        [branch_changed("fix/login", Some("fix/other"), 2, 2)],
        "main on the way is not where it left from"
    );

    events.extend(turn("claude:c", 8, Some(9), WEB_2, "fix/login"));
    assert_eq!(warnings(&board(&events, &ops, &git, 10), "KAN-35"), []);
}

#[test]
fn a_move_on_to_a_third_branch_keeps_the_first_from() {
    let ops = [
        create("KAN-35", Some("feat/a")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "feat/a");
    events.extend(turn("claude:c", 2, Some(3), WEB_2, "feat/b"));
    let git = StaticGitResolver::default();

    assert_eq!(
        warnings(&board(&events, &ops, &git, 4), "KAN-35"),
        [branch_changed("feat/a", Some("feat/b"), 1, 2)]
    );

    events.extend(turn("claude:c", 5, Some(6), WEB_2, "feat/c"));
    assert_eq!(
        warnings(&board(&events, &ops, &git, 7), "KAN-35"),
        [branch_changed("feat/a", Some("feat/c"), 1, 2)]
    );

    events.extend(turn("claude:c", 8, Some(9), WEB_2, "feat/a"));
    assert_eq!(warnings(&board(&events, &ops, &git, 10), "KAN-35"), []);
}

#[test]
fn starting_on_main_and_moving_to_a_bound_branch_are_not_flagged() {
    let mut bind = claim("KAN-35", "claude:c");
    bind.repo_id = Some(REPO.into());
    bind.branch = Some("fix/login-tests".into());
    let ops = [create("KAN-35", Some("fix/login")), bind];
    let git = StaticGitResolver::default();
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "main");
    events.extend(turn("claude:c", 2, Some(3), WEB_2, "fix/login"));
    assert_eq!(warnings(&board(&events, &ops, &git, 4), "KAN-35"), []);

    events.extend(turn("claude:c", 5, Some(6), WEB_2, "fix/login-tests"));
    assert_eq!(warnings(&board(&events, &ops, &git, 7), "KAN-35"), []);
}

#[test]
fn an_open_turn_whose_folder_git_now_names_another_branch_warns_at_once() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let events = turn("claude:c", 0, None, WEB_2, "fix/login");
    let git = folders(&[(WEB_2, WEB_2, "main")]);

    assert_eq!(
        warnings(&board(&events, &ops, &git, 1), "KAN-35"),
        [branch_changed("fix/login", Some("main"), 0, 0)]
    );
}

#[test]
fn a_branch_change_ends_with_the_session() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "fix/login");
    events.extend(turn("claude:c", 2, Some(3), WEB_2, "main"));
    events.push(event("claude:c", "SessionEnd", 4, WEB_2));

    let snapshot = board(&events, &ops, &StaticGitResolver::default(), 5);
    assert_eq!(warnings(&snapshot, "KAN-35"), []);
}

fn file(change: FileChange, path: &str) -> ChangedFile {
    ChangedFile {
        change,
        path: path.into(),
    }
}

fn done_with(records: &[(&str, &str, u32)]) -> TaskOp {
    let mut op = TaskOp::new(TaskOpKind::Done, T0 + 10 * MIN);
    op.task = Some("KAN-31".into());
    op.uncommitted = records
        .iter()
        .map(|(worktree, branch, files)| UncommittedRecord {
            worktree: (*worktree).into(),
            branch: (*branch).into(),
            files: *files,
            head: None,
        })
        .collect();
    op
}

const API: &str = "/src/acme/api";

#[test]
fn a_done_task_warns_while_its_worktree_has_changes_on_the_recorded_branch() {
    let ops = [
        create("KAN-31", None),
        done_with(&[(API, "feat/audit-paging", 3)]),
    ];
    let listed = |branch: &str, files: Vec<ChangedFile>| {
        StaticGitResolver::default().with_status(
            API,
            WorktreeStatus::Listed {
                branch: Some(branch.into()),
                head: None,
                files,
            },
        )
    };
    let two = vec![
        file(FileChange::Changed, "src/audit/list.rs"),
        file(FileChange::New, "docs/audit-paging.md"),
    ];
    let uncommitted = |files: Option<Vec<ChangedFile>>| TaskWarning::Uncommitted {
        worktree: API.into(),
        branch: "feat/audit-paging".into(),
        files,
        recorded: 3,
        since_ms: T0 + 10 * MIN,
    };

    let still = listed("feat/audit-paging", two.clone());
    assert_eq!(
        warnings(&board(&[], &ops, &still, 11), "KAN-31"),
        [uncommitted(Some(two.clone()))]
    );
    assert_eq!(
        warnings(
            &board(&[], &ops, &StaticGitResolver::default(), 11),
            "KAN-31"
        ),
        [uncommitted(None)],
        "a folder that does not answer is not clean"
    );
    let gone = StaticGitResolver::default().with_status(API, WorktreeStatus::Gone);
    for (git, why) in [
        (listed("feat/audit-paging", vec![]), "clean"),
        (listed("feat/next", two.clone()), "another branch"),
        (gone, "gone"),
    ] {
        assert_eq!(warnings(&board(&[], &ops, &git, 11), "KAN-31"), [], "{why}");
    }

    let mut archived = TaskOp::new(TaskOpKind::Archive, T0 + 12 * MIN);
    archived.task = Some("KAN-31".into());
    let snapshot = board(&[], &[ops.to_vec(), vec![archived]].concat(), &still, 13);
    assert_eq!(snapshot.archived_tasks[0].warnings, []);

    let mut reopen = TaskOp::new(TaskOpKind::Reopen, T0 + 12 * MIN);
    reopen.task = Some("KAN-31".into());
    let snapshot = board(&[], &[ops.to_vec(), vec![reopen]].concat(), &still, 13);
    assert_eq!(warnings(&snapshot, "KAN-31"), []);
}

#[test]
fn the_done_check_asks_each_worktree_once_on_the_branch_its_newest_session_had() {
    let ops = [
        create("KAN-31", None),
        claim("KAN-31", "claude:api"),
        claim("KAN-31", "claude:older"),
        claim("KAN-31", "codex:moved"),
        claim("KAN-31", "codex:slow"),
        claim("KAN-31", "codex:clean"),
    ];
    let elsewhere = "/src/acme/admin";
    let slow = "/src/acme/slow";
    let clean = "/src/acme/clean";
    let events = [
        turn("claude:older", 0, Some(1), API, "feat/older"),
        turn("claude:api", 2, Some(3), API, "feat/audit-paging"),
        turn("codex:moved", 2, Some(3), elsewhere, "feat/admin"),
        turn("codex:slow", 2, Some(3), slow, "feat/slow"),
        turn("codex:clean", 2, Some(3), clean, "feat/clean"),
    ]
    .concat();
    let two = vec![
        file(FileChange::Changed, "src/audit/list.rs"),
        file(FileChange::Deleted, "src/audit/old.rs"),
    ];
    let listed = |branch: &str, files: Vec<ChangedFile>| WorktreeStatus::Listed {
        branch: Some(branch.into()),
        head: None,
        files,
    };
    let git = StaticGitResolver::default()
        .with_status(API, listed("feat/audit-paging", two.clone()))
        .with_status(elsewhere, listed("main", two.clone()))
        .with_status(clean, listed("feat/clean", vec![]));
    let snapshot = board(&events, &ops, &git, 4);

    let mut found = uncommitted_changes(snapshot.task("KAN-31").unwrap(), &git);
    found.sort_by(|a, b| a.worktree.cmp(&b.worktree));
    assert_eq!(
        found,
        [
            UncommittedWorktree {
                worktree: API.into(),
                branch: "feat/audit-paging".into(),
                head: None,
                files: Some(two),
            },
            UncommittedWorktree {
                worktree: slow.into(),
                branch: "feat/slow".into(),
                head: None,
                files: None,
            },
        ]
    );
}

#[test]
fn done_records_only_the_worktrees_whose_changes_are_known() {
    let dir = tempfile::tempdir().unwrap();
    let kanban = Kanban::open(dir.path());
    let id = kanban
        .create_task("Add paging to the audit log", "agent", None, None, T0)
        .unwrap();
    let found = [
        UncommittedWorktree {
            worktree: API.into(),
            branch: "feat/audit-paging".into(),
            head: None,
            files: Some(vec![
                file(FileChange::Changed, "src/audit/list.rs"),
                file(FileChange::New, "docs/audit-paging.md"),
            ]),
        },
        UncommittedWorktree {
            worktree: "/src/acme/slow".into(),
            branch: "feat/slow".into(),
            head: None,
            files: None,
        },
    ];
    kanban
        .task_op(TaskCommand::Done(&found), &id, None, "user", T0 + 1)
        .unwrap();

    let text = std::fs::read_to_string(dir.path().join("tasks.jsonl")).unwrap();
    let done = text.lines().last().unwrap();
    let value: serde_json::Value = serde_json::from_str(done).unwrap();
    assert_eq!(
        value["uncommitted"],
        serde_json::json!([{"worktree": API, "branch": "feat/audit-paging", "files": 2}])
    );
    let snapshot = kanban.snapshot_with(T0 + 2, &NoGit, &|_| false).unwrap();
    assert_eq!(snapshot.task(&id).unwrap().warnings.len(), 1);
}

#[test]
fn a_done_op_reads_with_and_without_the_field_and_with_fields_still_to_come() {
    let old = r#"{"v":1,"ts_ms":1800000000000,"op":"done","task":"KAN-31","by":"agent"}"#;
    let new = r#"{"v":1,"ts_ms":1800000000000,"op":"done","task":"KAN-31","by":"agent","uncommitted":[{"worktree":"/src/acme/api","branch":"feat/audit-paging","files":3}]}"#;
    let later = r#"{"v":1,"ts_ms":1800000000000,"op":"done","task":"KAN-31","uncommitted":[{"worktree":"/src/acme/api","branch":"feat/audit-paging","files":3,"staged":1}],"stashes":2}"#;

    let (ops, bad) = parse_task_ops(&[old, new, later].join("\n"));

    assert_eq!(bad, 0);
    assert_eq!(ops[0].uncommitted, []);
    let record = UncommittedRecord {
        worktree: API.into(),
        branch: "feat/audit-paging".into(),
        files: 3,
        head: None,
    };
    assert_eq!(ops[1].uncommitted, std::slice::from_ref(&record));
    assert_eq!(ops[2].uncommitted, [record]);
    assert!(!serde_json::to_string(&ops[0])
        .unwrap()
        .contains("uncommitted"));
}

#[test]
fn a_switch_during_a_turn_keeps_its_change_time_when_the_turn_ends() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "fix/login");
    events.extend(turn("claude:c", 5, None, WEB_2, "fix/login"));
    let live = folders(&[(WEB_2, WEB_2, "main")]);
    assert_eq!(
        warnings(&board(&events, &ops, &live, 6), "KAN-35"),
        [branch_changed("fix/login", Some("main"), 5, 5)]
    );

    events.extend(recorded("claude:c", "Stop", 7, WEB_2, Some("main")));
    assert_eq!(
        warnings(&board(&events, &ops, &live, 8), "KAN-35"),
        [branch_changed("fix/login", Some("main"), 5, 5)]
    );
}

#[test]
fn a_switch_between_turns_changes_at_the_prompt_that_shows_it() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "fix/login");
    events.extend(turn("claude:c", 10, Some(11), WEB_2, "main"));

    assert_eq!(
        warnings(
            &board(&events, &ops, &StaticGitResolver::default(), 12),
            "KAN-35"
        ),
        [branch_changed("fix/login", Some("main"), 1, 10)]
    );
}

#[test]
fn a_detached_head_during_a_rebase_or_bisect_is_not_a_branch_change() {
    let ops = [
        create("KAN-35", Some("fix/login")),
        claim("KAN-35", "claude:c"),
    ];
    let mut events = turn("claude:c", 0, Some(1), WEB_2, "fix/login");
    events.extend(turn("claude:c", 2, None, WEB_2, "fix/login"));
    let detached = StaticGitResolver::default().with(WEB_2, REPO, WEB_2, None);

    assert_eq!(
        warnings(
            &board(&events, &ops, &detached.clone().rebasing(WEB_2), 3),
            "KAN-35"
        ),
        []
    );
    assert_eq!(
        warnings(&board(&events, &ops, &detached, 3), "KAN-35"),
        [branch_changed("fix/login", None, 2, 2)]
    );
}

fn dirty(branch: &str, head: Option<&str>) -> StaticGitResolver {
    StaticGitResolver::default().with_status(
        API,
        WorktreeStatus::Listed {
            branch: Some(branch.into()),
            head: head.map(Into::into),
            files: vec![file(FileChange::Changed, "src/audit/list.rs")],
        },
    )
}

#[test]
fn a_done_on_a_default_branch_is_not_checked_again() {
    let ops = [create("KAN-31", None), done_with(&[(API, "main", 3)])];
    assert_eq!(
        warnings(&board(&[], &ops, &dirty("main", None), 11), "KAN-31"),
        []
    );
}

#[test]
fn a_commit_after_the_done_ends_the_warning() {
    let mut done = done_with(&[(API, "feat/audit-paging", 1)]);
    done.uncommitted[0].head = Some("4b825dc".into());
    let ops = [create("KAN-31", None), done];

    let same = dirty("feat/audit-paging", Some("4b825dc"));
    assert_eq!(warnings(&board(&[], &ops, &same, 11), "KAN-31").len(), 1);
    let moved = dirty("feat/audit-paging", Some("9f3e21a"));
    assert_eq!(warnings(&board(&[], &ops, &moved, 11), "KAN-31"), []);
}

#[test]
fn a_turn_that_begins_in_the_worktree_after_the_done_ends_the_warning() {
    let ops = [
        create("KAN-31", None),
        claim("KAN-31", "claude:c"),
        done_with(&[(API, "feat/audit-paging", 1)]),
    ];
    let git = dirty("feat/audit-paging", None);
    let marking = turn("claude:c", 8, Some(12), API, "feat/audit-paging");
    assert_eq!(
        warnings(&board(&marking, &ops, &git, 13), "KAN-31").len(),
        1,
        "the turn that marked it done began before"
    );

    let elsewhere = [
        marking.clone(),
        turn("codex:x", 14, Some(15), WEB, "fix/login"),
    ]
    .concat();
    assert_eq!(
        warnings(&board(&elsewhere, &ops, &git, 16), "KAN-31").len(),
        1
    );
    let there = [
        marking,
        turn("codex:x", 14, Some(15), API, "feat/audit-paging"),
    ]
    .concat();
    assert_eq!(warnings(&board(&there, &ops, &git, 16), "KAN-31"), []);
}

#[test]
fn a_worktree_found_clean_once_stays_clean_while_the_memory_lasts() {
    let ops = [
        create("KAN-31", None),
        done_with(&[(API, "feat/audit-paging", 1)]),
    ];
    let memory = kanban_core::CleanWorktrees::default();
    let clean = StaticGitResolver {
        clean: memory.clone(),
        ..StaticGitResolver::default().with_status(
            API,
            WorktreeStatus::Listed {
                branch: Some("feat/audit-paging".into()),
                head: None,
                files: vec![],
            },
        )
    };
    assert_eq!(warnings(&board(&[], &ops, &clean, 11), "KAN-31"), []);

    let dirty_again = StaticGitResolver {
        clean: memory,
        ..dirty("feat/audit-paging", None)
    };
    assert_eq!(warnings(&board(&[], &ops, &dirty_again, 12), "KAN-31"), []);
    let forgotten = dirty("feat/audit-paging", None);
    assert_eq!(
        warnings(&board(&[], &ops, &forgotten, 12), "KAN-31").len(),
        1
    );
}

#[test]
fn the_done_check_goes_by_the_recorded_branch_except_for_a_turn_that_began_on_main() {
    let ops = [create("KAN-31", None), claim("KAN-31", "claude:c")];
    let status = |branch: &str| WorktreeStatus::Listed {
        branch: Some(branch.into()),
        head: None,
        files: vec![file(FileChange::New, "docs/audit-paging.md")],
    };
    let found = |events: &[Event], live: &str| {
        let git = StaticGitResolver::default()
            .with(API, REPO, API, Some(live))
            .with_status(API, status(live));
        let snapshot = board(events, &ops, &git, 3);
        uncommitted_changes(snapshot.task("KAN-31").unwrap(), &git)
    };

    let on_feature = turn("claude:c", 2, None, API, "feat/audit-paging");
    assert_eq!(
        found(&on_feature, "feat/next"),
        [],
        "another branch is other work"
    );
    let on_main = turn("claude:c", 2, None, API, "main");
    assert_eq!(
        found(&on_main, "feat/audit-paging"),
        [UncommittedWorktree {
            worktree: API.into(),
            branch: "feat/audit-paging".into(),
            head: None,
            files: Some(vec![file(FileChange::New, "docs/audit-paging.md")]),
        }]
    );
}

#[test]
fn a_done_whose_records_this_version_cannot_read_still_counts() {
    let odd = r#"{"v":1,"ts_ms":1800000000000,"op":"done","task":"KAN-31","uncommitted":[{"worktree":"/src/acme/api"},{"branch":"x"},7,{"worktree":"/w","files":"three"}]}"#;
    let shapeless = r#"{"v":1,"ts_ms":1800000000000,"op":"done","task":"KAN-32","uncommitted":{"worktrees":2}}"#;
    let create = |id: &str| {
        format!(r#"{{"v":1,"ts_ms":1799999999999,"op":"create","task":"{id}","text":"Paging"}}"#)
    };

    let text = [
        create("KAN-31"),
        create("KAN-32"),
        odd.into(),
        shapeless.into(),
    ]
    .join("\n");
    let (ops, bad) = parse_task_ops(&text);

    assert_eq!(bad, 0);
    assert_eq!(
        ops[2].uncommitted,
        [UncommittedRecord {
            worktree: API.into(),
            branch: String::new(),
            files: 0,
            head: None,
        }]
    );
    assert_eq!(ops[3].uncommitted, []);
    let ledger = fold_tasks(&ops);
    assert!(ledger
        .tasks
        .iter()
        .all(|task| task.status == kanban_core::TaskStatus::Done));
}
