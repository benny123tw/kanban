//! Which repository, worktree, and branch a session shows and is assigned by, once the hook records them.

use kanban_core::board::{build_board, clear_handoffs};
use kanban_core::resolve::{resolve_session, SessionEnv};
use kanban_core::schema::Event;
use kanban_core::session::fold_sessions;
use kanban_core::task::{fold_tasks, TaskLedger, TaskOp, TaskOpKind};
use kanban_core::{
    now_ms, CommandGitResolver, GitInfo, GitResolver, NoGit, SessionState, SessionView,
    StateConfig, StaticGitResolver,
};
use std::process::Command;

const T0: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;
const CWD: &str = "/work/app";
const REPO: &str = "/work/app/.git";

fn event(session: &str, name: &str, ts: u64) -> Event {
    Event {
        v: 1,
        ts_ms: ts,
        agent: "claude".into(),
        event: name.into(),
        session_id: session.into(),
        cwd: CWD.into(),
        ..Default::default()
    }
}

fn info(branch: Option<&str>) -> GitInfo {
    GitInfo {
        repo_id: REPO.into(),
        worktree: CWD.into(),
        branch: branch.map(Into::into),
    }
}

/// An event and the Git line that the hook writes after it.
fn recorded(session: &str, name: &str, ts: u64, branch: Option<&str>) -> [Event; 2] {
    let event = event(session, name, ts);
    let line = event.git_line(info(branch));
    [event, line]
}

/// The folder is on `branch` now.
fn folder_on(branch: &str) -> StaticGitResolver {
    StaticGitResolver::default().with(CWD, REPO, CWD, Some(branch))
}

/// Fails the test when the board asks Git about a folder.
struct NoLookup;

impl GitResolver for NoLookup {
    fn resolve(&self, cwd: &str) -> Option<GitInfo> {
        panic!("looked up {cwd}");
    }
}

/// KAN-1 is bound to `feature/a` and KAN-2 to `feature/b`.
fn ledger(repo: &str) -> TaskLedger {
    let bound = |task: &str, branch: &str| {
        let mut op = TaskOp::new(TaskOpKind::Create, T0 - 1);
        op.task = Some(task.into());
        op.text = Some(branch.into());
        op.repo_id = Some(repo.into());
        op.branch = Some(branch.into());
        op
    };
    fold_tasks(&[bound("KAN-1", "feature/a"), bound("KAN-2", "feature/b")])
}

fn view_at(
    events: &[Event],
    git: &dyn GitResolver,
    now: u64,
    interrupted: bool,
    key: &str,
) -> SessionView {
    let cfg = StateConfig::default();
    let sessions = fold_sessions(events);
    build_board(&sessions, &ledger(REPO), &[], git, now, &cfg, &|_| {
        interrupted
    })
    .session(key)
    .unwrap()
    .clone()
}

fn view(events: &[Event], git: &dyn GitResolver) -> SessionView {
    view_at(events, git, T0 + MIN, false, "claude:s")
}

/// The branch a session shows and the task it belongs to.
fn place(view: &SessionView) -> (Option<&str>, Option<&str>) {
    (view.branch.as_deref(), view.task_id.as_deref())
}

const A: (Option<&str>, Option<&str>) = (Some("feature/a"), Some("KAN-1"));
const B: (Option<&str>, Option<&str>) = (Some("feature/b"), Some("KAN-2"));

#[test]
fn a_session_whose_turn_is_over_keeps_its_record_without_asking_git() {
    let turn = [
        recorded("s", "UserPromptSubmit", T0, Some("feature/b")),
        recorded("s", "Stop", T0 + 1, Some("feature/a")),
    ]
    .concat();
    let ended = [&turn[..], &[event("s", "SessionEnd", T0 + 2)]].concat();
    for events in [&turn[..], &ended] {
        let view = view(events, &NoLookup);
        assert_eq!(place(&view), A);
        assert_eq!(view.repo.as_deref(), Some("app"));
        assert_eq!(view.repo_id.as_deref(), Some(REPO));
        assert_eq!(view.worktree.as_deref(), Some(CWD));
    }
}

#[test]
fn a_turn_that_ended_on_a_detached_head_has_no_branch() {
    let events = [
        recorded("s", "UserPromptSubmit", T0, Some("feature/a")),
        recorded("s", "Stop", T0 + 1, None),
    ]
    .concat();
    let view = view(&events, &NoLookup);
    assert_eq!(place(&view), (None, None));
    assert_eq!(view.repo_id.as_deref(), Some(REPO));
}

#[test]
fn an_open_turn_follows_the_folder_until_the_folder_is_gone() {
    let working = recorded("s", "UserPromptSubmit", T0, Some("feature/a"));
    let asking = [&working[..], &[event("s", "PermissionRequest", T0 + 1)]].concat();
    for (events, state) in [
        (&working[..], SessionState::Working),
        (&asking, SessionState::NeedsInput),
    ] {
        let live = view(events, &folder_on("feature/b"));
        assert_eq!(live.state, state);
        assert_eq!(place(&live), B);
        assert_eq!(place(&view(events, &NoGit)), A);
    }
}

#[test]
fn a_turn_follows_the_folder_from_its_first_event_until_the_git_line_of_its_last() {
    let [prompt, prompt_git] = recorded("s", "UserPromptSubmit", T0 + 2, Some("feature/a"));
    let [stop, stop_git] = recorded("s", "Stop", T0 + 3, Some("feature/b"));
    let mut events = recorded("s", "Stop", T0, Some("feature/a")).to_vec();
    assert_eq!(place(&view(&events, &folder_on("feature/b"))), A);
    for event in [prompt, prompt_git, stop] {
        events.push(event);
        assert_eq!(place(&view(&events, &folder_on("feature/b"))), B);
    }
    events.push(stop_git);
    assert_eq!(place(&view(&events, &folder_on("feature/a"))), B);

    let mut subagent = event("s", "PostToolUse", T0 + 4);
    subagent.detail.agent_id = Some("reviewer".into());
    events.push(subagent);
    assert_eq!(place(&view(&events, &folder_on("feature/a"))), A);
}

#[test]
fn an_interrupted_claude_turn_follows_the_folder_until_the_session_ages_out() {
    let mut events = recorded("s", "UserPromptSubmit", T0, Some("feature/a"));
    events[0].transcript_path = Some("/transcript.jsonl".into());
    let at = |now, git: &dyn GitResolver| view_at(&events, git, now, true, "claude:s");

    let idle = at(T0 + 2 * MIN, &folder_on("feature/b"));
    assert_eq!(idle.state, SessionState::Idle);
    assert!(!idle.ended);
    assert_eq!(place(&idle), B);

    let aged_out = at(T0 + 13 * 60 * MIN, &NoLookup);
    assert!(aged_out.ended);
    assert_eq!(place(&aged_out), A);
}

#[test]
fn a_session_end_counts_only_when_the_last_turn_has_no_record_of_its_end() {
    const START: &str = "SessionStart";
    const PROMPT: &str = "UserPromptSubmit";
    const END: &str = "SessionEnd";
    let (on_a, on_b) = (Some("feature/a"), Some("feature/b"));
    let lost = None;
    for (case, expected, log) in [
        (
            "the Git line of the Stop was lost",
            B,
            &[(PROMPT, on_a), ("Stop", lost), (END, on_b)][..],
        ),
        (
            "the turn was interrupted without an event",
            B,
            &[(PROMPT, on_a), (END, on_b)],
        ),
        (
            "the turn end has a record",
            A,
            &[(PROMPT, on_b), ("Stop", on_a), (END, on_b)],
        ),
        (
            "the failed turn end has a record",
            A,
            &[(PROMPT, on_b), ("StopFailure", on_a), (END, on_b)],
        ),
        (
            "the interruption has a record",
            A,
            &[(PROMPT, on_b), ("Interrupt", on_a), (END, on_b)],
        ),
        (
            "the end arrived before the Stop",
            A,
            &[(PROMPT, on_b), (END, on_b), ("Stop", on_a)],
        ),
        (
            "resumed without a turn",
            A,
            &[
                (PROMPT, on_b),
                ("Stop", on_b),
                (END, on_b),
                (START, on_a),
                (END, on_b),
            ],
        ),
        (
            "resumed, and the second turn end has a record",
            A,
            &[
                (PROMPT, on_b),
                ("Stop", lost),
                (END, on_b),
                (START, on_b),
                (PROMPT, on_b),
                ("Stop", on_a),
                (END, on_b),
            ],
        ),
        (
            "resumed, and the second turn end has none",
            B,
            &[
                (PROMPT, on_a),
                ("Stop", on_a),
                (END, on_a),
                (START, on_a),
                (PROMPT, on_a),
                ("Stop", lost),
                (END, on_b),
            ],
        ),
        ("no turn", A, &[(START, on_a), (END, on_b)]),
        ("no other record", B, &[(START, lost), (END, on_b)]),
    ] {
        let mut events = Vec::new();
        for (ts, (name, branch)) in (T0..).zip(log) {
            match branch {
                Some(branch) => events.extend(recorded("s", name, ts, Some(branch))),
                None => events.push(event("s", name, ts)),
            }
        }
        assert_eq!(place(&view(&events, &NoLookup)), expected, "{case}");
    }
}

#[test]
fn a_turn_known_only_from_its_approval_request_is_open_until_its_end_is_recorded() {
    let [stop, stop_git] = recorded("s", "Stop", T0, Some("feature/a"));
    let approval = event("s", "PermissionRequest", T0 + 1);
    let unrecorded_stop = event("s", "Stop", T0 + 2);
    let mut events = vec![stop, stop_git, approval, unrecorded_stop];
    assert_eq!(place(&view(&events, &folder_on("feature/b"))), B);
    events.extend(recorded("s", "SessionEnd", T0 + 3, Some("feature/b")));
    assert_eq!(place(&view(&events, &NoLookup)), B);
}

#[test]
fn a_restarted_session_stays_on_the_branch_of_its_start() {
    let after = |source: &str| {
        let [mut start, start_git] = recorded("s", "SessionStart", T0 + 2, Some("feature/a"));
        start.detail.source = Some(source.into());
        let mut events = recorded("s", "UserPromptSubmit", T0, Some("feature/b")).to_vec();
        events.extend([start, start_git]);
        view(&events, &folder_on("feature/b"))
    };
    assert_eq!(place(&after("resume")), A);
    assert_eq!(place(&after("compact")), B, "the turn goes on");
}

#[test]
fn the_folder_finds_only_sessions_that_are_in_it_now() {
    let mut events = recorded("s", "Stop", T0, Some("feature/a")).to_vec();
    let found = |events: &[Event]| {
        let git = folder_on("feature/a");
        let sessions = fold_sessions(events);
        let cfg = StateConfig::default();
        let board = build_board(&sessions, &ledger(REPO), &[], &git, T0 + MIN, &cfg, &|_| {
            false
        });
        resolve_session(&board, None, &SessionEnv::default(), CWD, &git).map(|found| found.key)
    };
    assert_eq!(found(&events).unwrap(), "claude:s");

    let mut moved = event("s", "UserPromptSubmit", T0 + 1);
    moved.cwd = "/elsewhere".into();
    events.push(moved);
    assert_eq!(place(&view(&events, &folder_on("feature/a"))), A);
    assert!(found(&events).is_err());
}

#[test]
fn a_session_without_a_record_follows_the_folder_until_it_is_over() {
    let mut events = Vec::new();
    for (name, ts) in [
        ("SessionStart", T0),
        ("UserPromptSubmit", T0 + 1),
        ("PermissionRequest", T0 + 2),
        ("Stop", T0 + 3),
    ] {
        events.push(event("s", name, ts));
        assert_eq!(place(&view(&events, &folder_on("feature/a"))), A, "{name}");
        assert_eq!(place(&view(&events, &NoGit)), (None, None), "{name}");
    }

    let on =
        |events: &[Event], now| view_at(events, &folder_on("feature/a"), now, false, "claude:s");
    let aged_out = on(&events, T0 + 13 * 60 * MIN);
    let stale = on(&events[..2], T0 + 60 * MIN);
    events.push(event("s", "SessionEnd", T0 + 4));
    let ended = on(&events, T0 + MIN);
    assert_eq!((stale.state, stale.ended), (SessionState::Stale, false));
    assert!(aged_out.ended && ended.ended);
    for view in [stale, aged_out, ended] {
        assert_eq!(place(&view), (None, None));
        assert_eq!(view.repo_id.as_deref(), Some(REPO));
        assert_eq!(view.worktree.as_deref(), Some(CWD));
    }
}

#[test]
fn other_events_leave_the_record() {
    let mut clear = event("s", "SessionEnd", T0 + 4);
    clear.detail.reason = Some("clear".into());
    clear.worktree = Some("/work/other".into());
    let [stop, git_line] = recorded("s", "Stop", T0, Some("feature/a"));
    let events = [
        stop,
        git_line,
        event("s", "Notification", T0 + 1),
        event("s", "SessionStart", T0 + 2),
        event("s", "Stop", T0 + 3),
        clear,
    ];
    for count in 2..=events.len() {
        let view = view(&events[..count], &NoLookup);
        assert_eq!(place(&view), A);
        assert_eq!(view.worktree.as_deref(), Some(CWD));
    }
}

#[test]
fn an_idle_session_moves_with_its_next_prompt_not_with_another_sessions_branch() {
    let mut events = [
        recorded("s", "UserPromptSubmit", T0, Some("feature/a")),
        recorded("s", "Stop", T0 + 1, Some("feature/a")),
        recorded("other", "UserPromptSubmit", T0 + 2, Some("feature/a")),
    ]
    .concat();
    let folder = folder_on("feature/b");
    let places = |events: &[Event]| {
        ["claude:s", "claude:other"].map(|key| {
            let view = view_at(events, &folder, T0 + MIN, false, key);
            view.task_id.unwrap()
        })
    };
    assert_eq!(places(&events), ["KAN-1", "KAN-2"]);

    events.extend(recorded("s", "UserPromptSubmit", T0 + 3, Some("feature/b")));
    events.extend(recorded("s", "Stop", T0 + 4, Some("feature/b")));
    assert_eq!(places(&events), ["KAN-2", "KAN-2"]);
}

/// A repository on `feature/a` whose commands all succeed.
fn repository() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap().to_owned();
    git(&cwd, &["init", "-q", "-b", "feature/a"]);
    (dir, cwd)
}

fn git(cwd: &str, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

/// The branch on the board of the app's worker, which keeps one resolver for 30 seconds.
fn shown(events: &[Event], resolver: &CommandGitResolver) -> Option<String> {
    let sessions = fold_sessions(events);
    let cfg = StateConfig::default();
    let board = build_board(
        &sessions,
        &ledger(REPO),
        &[],
        resolver,
        now_ms(),
        &cfg,
        &|_| false,
    );
    let session = board.session("claude:s").unwrap();
    assert!(session.repo_id.is_some() && session.worktree.is_some());
    session.branch.clone()
}

#[test]
fn a_prompt_does_not_bring_back_a_branch_cached_before_it() {
    let (_dir, cwd) = repository();
    let now = |name: &str| {
        let event = Event {
            cwd: cwd.clone(),
            ..event("s", name, now_ms())
        };
        let line = event.git_line(CommandGitResolver::new().resolve(&cwd).unwrap());
        [event, line]
    };
    let cached = CommandGitResolver::new();

    let mut events = now("UserPromptSubmit").to_vec();
    assert_eq!(shown(&events, &cached).as_deref(), Some("feature/a"));

    std::thread::sleep(std::time::Duration::from_millis(5));
    git(&cwd, &["symbolic-ref", "HEAD", "refs/heads/feature/b"]);
    events.extend(now("Stop"));
    assert_eq!(shown(&events, &cached).as_deref(), Some("feature/b"));
    events.extend(now("UserPromptSubmit"));
    assert_eq!(shown(&events, &cached).as_deref(), Some("feature/b"));
}

#[test]
fn an_open_turn_keeps_its_record_while_git_cannot_read_the_branch() {
    let (dir, cwd) = repository();
    let refs = dir.path().join(".git/refs/heads/feature");
    std::fs::create_dir_all(&refs).unwrap();
    std::fs::write(refs.join("a"), "not a commit id\n").unwrap();
    let prompt = Event {
        cwd: cwd.clone(),
        ..event("s", "UserPromptSubmit", now_ms())
    };
    let git_line = prompt.git_line(info(Some("feature/a")));
    let resolver = CommandGitResolver::new();

    let without_record = [prompt];
    assert_eq!(shown(&without_record, &resolver), None);
    let [prompt] = without_record;
    let with_record = [prompt, git_line];
    assert_eq!(shown(&with_record, &resolver).as_deref(), Some("feature/a"));

    std::fs::remove_file(refs.join("a")).unwrap();
    git(&cwd, &["symbolic-ref", "HEAD", "refs/heads/feature/b"]);
    let resolver = CommandGitResolver::new();
    assert_eq!(shown(&with_record, &resolver).as_deref(), Some("feature/b"));
}

#[test]
fn a_git_line_changes_nothing_but_the_git_info() {
    let with = |name: &str, ts: u64, session: &str, detail: serde_json::Value| Event {
        detail: serde_json::from_value(detail).unwrap(),
        ..event(session, name, ts)
    };
    let codex = |name: &str, ts: u64| Event {
        agent: "codex".into(),
        turn_id: Some("turn".into()),
        ..event("c", name, ts)
    };
    let bash = |id: &str| serde_json::json!({"tool_name": "Bash", "tool_use_id": id});
    let events = [
        event("s", "SessionStart", T0),
        event("s", "UserPromptSubmit", T0 + 1),
        with("PreToolUse", T0 + 2, "s", bash("a")),
        with(
            "PermissionRequest",
            T0 + 2,
            "s",
            serde_json::json!({"tool_name": "Bash"}),
        ),
        with("PreToolUse", T0 + 3, "s", bash("b")),
        with("PostToolUse", T0 + 4, "s", bash("b")),
        with("PostToolUse", T0 + 5, "s", bash("a")),
        with(
            "Stop",
            T0 + 6,
            "s",
            serde_json::json!({"last_message": "NEXT: test it"}),
        ),
        with(
            "SessionEnd",
            T0 + 7,
            "s",
            serde_json::json!({"reason": "clear"}),
        ),
        with(
            "SessionStart",
            T0 + 7,
            "next",
            serde_json::json!({"source": "clear"}),
        ),
        event("next", "UserPromptSubmit", T0 + 8),
        event("next", "PermissionRequest", T0 + 8),
        codex("UserPromptSubmit", T0 + 8),
        codex("PermissionRequest", T0 + 9),
        codex("Interrupt", T0 + 10),
        codex("SessionEnd", T0 + 11),
    ];
    let expected = fold_sessions(&events);
    // Written last, the lines keep the log positions of the events while replay sorts them in between.
    let lines = events.iter().map(|event| event.git_line(info(None)));
    let log: Vec<_> = events.iter().cloned().chain(lines).collect();
    let mut sessions = fold_sessions(&log);
    assert_eq!(clear_handoffs(&sessions), clear_handoffs(&expected));
    assert_eq!(clear_handoffs(&sessions).len(), 1);
    for (session, expected) in sessions.iter_mut().zip(&expected) {
        assert!(session.recorded_git.take().is_some());
        session.turn_end_unrecorded = expected.turn_end_unrecorded;
    }
    assert_eq!(sessions, expected);
}

#[test]
fn a_git_line_whose_event_is_gone_makes_no_session() {
    let [_, orphan] = recorded("s", "Stop", T0, Some("feature/a"));
    assert!(fold_sessions(std::slice::from_ref(&orphan)).is_empty());
    let resumed = event("s", "SessionStart", T0 + 1);
    assert_eq!(
        fold_sessions(&[orphan, resumed.clone()]),
        fold_sessions(&[resumed])
    );
}
