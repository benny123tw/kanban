use kanban_core::task::parse_task_ops;
use kanban_core::{
    Assignment, BoardSnapshot, BranchChoice, ClaimTarget, Event, GitInfo, GitResolver, Kanban,
    NoGit, SessionState, SessionView, StaticGitResolver, TaskCommand, TaskOpKind,
};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;

const SCRATCH: &str = "codex:scratch";
const REVIEW: &str = "codex:review";

fn event(id: &str, name: &str, cwd: &str, ts: u64) -> Value {
    json!({"agent": "codex", "session_id": id, "event": name, "cwd": cwd, "ts_ms": ts})
}

fn clear(event: Value, field: &str) -> Value {
    let mut event = event;
    event["detail"] = json!({ field: "clear" });
    event
}

fn board(events: &[Value]) -> (tempfile::TempDir, Kanban) {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    append(&board, events);
    (dir, board)
}

fn append(board: &Kanban, events: &[Value]) {
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(board.dir().join("events.jsonl"))
        .unwrap();
    for event in events {
        writeln!(log, "{event}").unwrap();
    }
}

fn two_sessions() -> (tempfile::TempDir, Kanban) {
    board(&[
        event("scratch", "SessionStart", "/tmp/scratch", 10),
        event("review", "SessionStart", "/tmp/review", 20),
        event("review", "SessionEnd", "/tmp/review", 30),
    ])
}

fn keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| key.to_string()).collect()
}

fn listed(sessions: &[SessionView]) -> Vec<&str> {
    sessions.iter().map(|s| s.key.as_str()).collect()
}

fn snapshot(board: &Kanban, git: &dyn GitResolver) -> BoardSnapshot {
    board.snapshot_with(1_000, git, &|_| false).unwrap()
}

fn dismiss(board: &Kanban, sessions: &[&str]) -> Vec<String> {
    board
        .dismiss_sessions_with(&keys(sessions), "user", 100, &NoGit)
        .unwrap()
}

fn log(board: &Kanban) -> Vec<u8> {
    fs::read(board.store().path()).unwrap_or_default()
}

#[test]
fn a_dismissed_session_moves_to_its_own_list_until_it_is_undismissed() {
    let (_dir, board) = two_sessions();
    assert_eq!(
        listed(&snapshot(&board, &NoGit).unassigned),
        [REVIEW, SCRATCH]
    );

    assert_eq!(dismiss(&board, &[SCRATCH, REVIEW]), [SCRATCH, REVIEW]);
    let snap = snapshot(&board, &NoGit);
    assert!(snap.unassigned.is_empty());
    assert_eq!(listed(&snap.dismissed), [REVIEW, SCRATCH], "newest first");
    assert_eq!(snap.dismissed[0].assignment, Assignment::Unassigned);
    assert_eq!(
        snap.all_sessions().count(),
        2,
        "session lookup still finds them"
    );

    let restored = board
        .undismiss_sessions(&keys(&[SCRATCH]), "user", 101)
        .unwrap();
    assert_eq!(restored, [SCRATCH]);
    let snap = snapshot(&board, &NoGit);
    assert_eq!(listed(&snap.unassigned), [SCRATCH]);
    assert_eq!(listed(&snap.dismissed), [REVIEW]);

    let lines: Vec<Value> = String::from_utf8(log(&board))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            json!({"v": 1, "ts_ms": 100, "op": "dismiss", "session": SCRATCH, "by": "user"}),
            json!({"v": 1, "ts_ms": 100, "op": "dismiss", "session": REVIEW, "by": "user"}),
            json!({"v": 1, "ts_ms": 101, "op": "undismiss", "session": SCRATCH, "by": "user"}),
        ]
    );
}

#[test]
fn new_activity_does_not_bring_a_dismissed_session_back() {
    let (_dir, board) = two_sessions();
    dismiss(&board, &[REVIEW]);

    append(
        &board,
        &[event("review", "UserPromptSubmit", "/tmp/review", 200)],
    );
    let snap = snapshot(&board, &NoGit);
    assert_eq!(listed(&snap.unassigned), [SCRATCH]);
    assert_eq!(listed(&snap.dismissed), [REVIEW]);
    assert_eq!(snap.dismissed[0].state, SessionState::Working);
    assert!(snap.notifications().is_empty());
}

#[test]
fn dismissing_ended_sessions_skips_one_that_resumed_after_it_was_picked() {
    let (_dir, board) = board(&[
        event("review", "SessionStart", "/tmp/review", 10),
        event("review", "SessionEnd", "/tmp/review", 20),
        event("resumed", "SessionStart", "/tmp/resumed", 10),
        event("resumed", "SessionEnd", "/tmp/resumed", 20),
    ]);
    let picked: Vec<String> = snapshot(&board, &NoGit)
        .unassigned
        .into_iter()
        .filter(|session| session.ended)
        .map(|session| session.key)
        .collect();
    assert_eq!(picked.len(), 2);
    let resume = Racing(|| {
        append(
            &board,
            &[event("resumed", "UserPromptSubmit", "/tmp/resumed", 90)],
        );
    });

    let hidden = board
        .dismiss_ended_sessions_with(&picked, "user", 100, &resume)
        .unwrap();

    assert_eq!(hidden, [REVIEW]);
    assert_eq!(
        listed(&snapshot(&board, &NoGit).unassigned),
        ["codex:resumed"]
    );
    assert_eq!(dismiss(&board, &["codex:resumed"]), ["codex:resumed"]);
}

#[test]
fn claiming_clears_the_dismissal_even_after_a_release() {
    for assign in [false, true] {
        let (_dir, board) = two_sessions();
        dismiss(&board, &[SCRATCH]);
        let id = board
            .create_task("Track it", "user", None, None, 110)
            .unwrap();
        if assign {
            board
                .assign_session(SCRATCH, &id, &BranchChoice::Undecided)
                .unwrap();
        } else {
            board
                .claim(SCRATCH, ClaimTarget::Existing(id), None, 120)
                .unwrap();
        }
        let snap = snapshot(&board, &NoGit);
        assert_eq!(listed(&snap.tasks[0].sessions), [SCRATCH]);
        assert!(snap.dismissed.is_empty());

        board.release(SCRATCH, 130).unwrap();
        let snap = snapshot(&board, &NoGit);
        assert_eq!(listed(&snap.unassigned), [REVIEW, SCRATCH]);
        assert!(snap.dismissed.is_empty());
    }
}

#[test]
fn a_session_a_task_owns_cannot_be_dismissed() {
    let (_dir, board) = board(&[
        event("claimed", "SessionStart", "/tmp/a", 10),
        event("branch", "SessionStart", "/work/login", 10),
        // `next` inherits the claim of `before`, which ended with /clear.
        event("before", "SessionStart", "/tmp/b", 10),
        clear(event("before", "SessionEnd", "/tmp/b", 20), "reason"),
        clear(event("next", "SessionStart", "/tmp/b", 21), "source"),
    ]);
    let git = StaticGitResolver::default().with(
        "/work/login",
        "/work/.git",
        "/work/login",
        Some("feature/login"),
    );
    for (session, ts) in [("codex:claimed", 11), ("codex:before", 12)] {
        let title = ClaimTarget::New(session.into());
        board.claim(session, title, None, ts).unwrap();
    }
    board
        .create_task(
            "Login",
            "user",
            git.resolve("/work/login").as_ref(),
            None,
            13,
        )
        .unwrap();
    let before = log(&board);

    let owned = keys(&["codex:claimed", "codex:branch", "codex:next", "codex:gone"]);
    let hidden = board
        .dismiss_sessions_with(&owned, "user", 100, &git)
        .unwrap();

    assert!(hidden.is_empty(), "{hidden:?}");
    assert_eq!(log(&board), before);
}

#[test]
fn a_finished_turn_is_dismissed_by_its_recorded_branch() {
    for (folder_branch, expected) in [
        ("feature/login", &["codex:free"][..]),
        ("main", &["codex:free", "codex:working"]),
    ] {
        let on = |branch: &str| GitInfo {
            repo_id: "/work/app/.git".into(),
            worktree: "/work/app".into(),
            branch: Some(branch.into()),
        };
        let recorded = |id: &str, name: &str, branch: &str| {
            let event: Event = serde_json::from_value(event(id, name, "/work/app", 10)).unwrap();
            [json!(event), json!(event.git_line(on(branch)))]
        };
        let (_dir, board) = board(
            &[
                recorded("owned", "Stop", "feature/login"),
                recorded("free", "Stop", "main"),
                recorded("working", "UserPromptSubmit", "main"),
            ]
            .concat(),
        );
        let login = on("feature/login");
        board
            .create_task("Login", "user", Some(&login), None, 20)
            .unwrap();

        let folder = StaticGitResolver::default().with(
            "/work/app",
            "/work/app/.git",
            "/work/app",
            Some(folder_branch),
        );
        let sessions = keys(&["codex:owned", "codex:free", "codex:working"]);
        let hidden = board
            .dismiss_sessions_with(&sessions, "user", 100, &folder)
            .unwrap();
        assert_eq!(hidden, expected, "the folder is on {folder_branch}");
    }
}

#[test]
fn a_task_shows_a_dismissed_session_once_it_owns_its_branch_and_adds_no_activity() {
    let (_dir, board) = board(&[event("branch", "SessionStart", "/work/login", 10)]);
    let git = StaticGitResolver::default().with(
        "/work/login",
        "/work/.git",
        "/work/login",
        Some("feature/login"),
    );
    let key = keys(&["codex:branch"]);
    board.dismiss_sessions_with(&key, "user", 20, &git).unwrap();
    let id = board
        .create_task(
            "Login",
            "user",
            git.resolve("/work/login").as_ref(),
            None,
            30,
        )
        .unwrap();

    let snap = snapshot(&board, &git);
    assert_eq!(listed(&snap.tasks[0].sessions), ["codex:branch"]);
    assert!(snap.dismissed.is_empty() && snap.unassigned.is_empty());
    assert!(snap.tasks[0].activity.is_empty());
    assert_eq!(snap.tasks[0].updated_ms, 30);
    let detail = board
        .task_detail_with(&id, 1_000, &git, &|_| false)
        .unwrap();
    assert!(detail.timeline.iter().all(|row| row.ts_ms != 20));

    board
        .task_op(TaskCommand::Done, &id, None, "user", 40)
        .unwrap();
    assert_eq!(listed(&snapshot(&board, &git).dismissed), ["codex:branch"]);
}

#[test]
fn the_session_after_a_clear_is_not_dismissed() {
    let (_dir, board) = two_sessions();
    dismiss(&board, &[SCRATCH]);
    append(
        &board,
        &[
            clear(
                event("scratch", "SessionEnd", "/tmp/scratch", 200),
                "reason",
            ),
            clear(event("next", "SessionStart", "/tmp/scratch", 201), "source"),
        ],
    );
    let snap = snapshot(&board, &NoGit);
    assert_eq!(listed(&snap.unassigned), ["codex:next", REVIEW]);
    assert_eq!(listed(&snap.dismissed), [SCRATCH]);
}

/// Runs a write while the dismissal resolves Git, before it takes the ledger lock.
struct Racing<F: Fn()>(F);

impl<F: Fn()> GitResolver for Racing<F> {
    fn resolve(&self, _cwd: &str) -> Option<GitInfo> {
        (self.0)();
        None
    }
}

#[test]
fn a_claim_that_lands_before_the_dismissal_wins() {
    let (_dir, board) = two_sessions();
    let claim = Racing(|| {
        if board.store().load().unwrap().tasks.is_empty() {
            let title = ClaimTarget::New("Track it".into());
            board.claim(SCRATCH, title, None, 50).unwrap();
        }
    });

    let hidden = board
        .dismiss_sessions_with(&keys(&[SCRATCH, REVIEW]), "user", 100, &claim)
        .unwrap();

    assert_eq!(hidden, [REVIEW]);
    let snap = snapshot(&board, &NoGit);
    assert_eq!(listed(&snap.tasks[0].sessions), [SCRATCH]);
    assert_eq!(listed(&snap.dismissed), [REVIEW]);
}

#[test]
fn a_claim_the_session_inherits_while_it_is_dismissed_wins() {
    let (_dir, board) = board(&[
        event("before", "SessionStart", "/tmp/b", 10),
        clear(event("before", "SessionEnd", "/tmp/b", 20), "reason"),
        clear(event("next", "SessionStart", "/tmp/b", 21), "source"),
    ]);
    let claim = Racing(|| {
        let title = ClaimTarget::New("Before clear".into());
        board.claim("codex:before", title, None, 15).unwrap();
    });

    let hidden = board
        .dismiss_sessions_with(&keys(&["codex:next"]), "user", 100, &claim)
        .unwrap();

    assert!(hidden.is_empty());
    assert!(board.store().load().unwrap().dismissed.is_empty());
}

#[test]
fn repeated_and_unneeded_changes_write_nothing() {
    let (_dir, board) = two_sessions();
    assert_eq!(dismiss(&board, &[SCRATCH, SCRATCH]), [SCRATCH]);
    let dismissed = log(&board);
    assert!(dismiss(&board, &[SCRATCH, "codex:missing"]).is_empty());
    assert_eq!(log(&board), dismissed);

    let restore = |sessions: &[&str]| {
        board
            .undismiss_sessions(&keys(sessions), "user", 110)
            .unwrap()
    };
    assert!(restore(&[REVIEW]).is_empty());
    assert_eq!(log(&board), dismissed);
    assert_eq!(restore(&[SCRATCH, SCRATCH]), [SCRATCH]);
    let restored = log(&board);
    assert!(restore(&[SCRATCH]).is_empty());
    assert_eq!(log(&board), restored);
}

#[test]
fn a_missing_data_directory_stays_missing() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path().join("missing"));
    assert!(dismiss(&board, &[SCRATCH]).is_empty());
    assert!(board
        .undismiss_sessions(&keys(&[SCRATCH]), "user", 1)
        .unwrap()
        .is_empty());
    assert!(!board.dir().exists());
}

#[test]
fn a_reader_that_does_not_know_an_operation_counts_the_line_and_keeps_the_rest() {
    let (ops, bad) = parse_task_ops(
        r#"{"v":1,"ts_ms":1,"op":"create","task":"KAN-1"}
{"v":1,"ts_ms":2,"op":"from_a_newer_kan","session":"codex:scratch","by":"user"}
{"v":1,"ts_ms":3,"op":"done","task":"KAN-1"}"#,
    );
    assert_eq!(bad, 1);
    assert_eq!(
        ops.iter().map(|op| op.op).collect::<Vec<_>>(),
        [TaskOpKind::Create, TaskOpKind::Done]
    );
}
