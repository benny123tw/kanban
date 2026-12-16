//! Which repository, worktree, and branch a session shows and is assigned by, once the hook records them.

use kanban_core::board::build_board;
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

fn recorded(session: &str, name: &str, ts: u64, branch: Option<&str>) -> Event {
    Event {
        repo_id: Some(REPO.into()),
        worktree: Some(CWD.into()),
        branch: branch.map(Into::into),
        ..event(session, name, ts)
    }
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
    build_board(&sessions, &ledger(REPO), git, now, &cfg, &|_| interrupted)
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
    ];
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
    ];
    let view = view(&events, &NoLookup);
    assert_eq!(place(&view), (None, None));
    assert_eq!(view.repo_id.as_deref(), Some(REPO));
}

#[test]
fn an_open_turn_follows_the_folder_until_the_folder_is_gone() {
    let working = [recorded("s", "UserPromptSubmit", T0, Some("feature/a"))];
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
fn an_interrupted_claude_turn_follows_the_folder_until_the_session_ages_out() {
    let mut prompt = recorded("s", "UserPromptSubmit", T0, Some("feature/a"));
    prompt.transcript_path = Some("/transcript.jsonl".into());
    let events = [prompt];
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
fn a_session_without_a_record_follows_the_folder_in_every_state() {
    let mut events = Vec::new();
    for (name, ts) in [
        ("SessionStart", T0),
        ("UserPromptSubmit", T0 + 1),
        ("Stop", T0 + 2),
        ("SessionEnd", T0 + 3),
    ] {
        events.push(event("s", name, ts));
        assert_eq!(place(&view(&events, &folder_on("feature/a"))), A, "{name}");
        assert_eq!(place(&view(&events, &NoGit)), (None, None), "{name}");
    }
}

#[test]
fn an_event_without_git_info_leaves_the_record() {
    let mut clear = event("s", "SessionEnd", T0 + 4);
    clear.detail.reason = Some("clear".into());
    clear.worktree = Some("/work/other".into());
    let events = [
        recorded("s", "Stop", T0, Some("feature/a")),
        event("s", "Notification", T0 + 1),
        event("s", "SessionStart", T0 + 2),
        event("s", "Stop", T0 + 3),
        clear,
    ];
    for count in 1..=events.len() {
        let view = view(&events[..count], &NoLookup);
        assert_eq!(place(&view), A);
        assert_eq!(view.worktree.as_deref(), Some(CWD));
    }
}

#[test]
fn an_idle_session_moves_with_its_next_prompt_not_with_another_sessions_branch() {
    let mut events = vec![
        recorded("s", "UserPromptSubmit", T0, Some("feature/a")),
        recorded("s", "Stop", T0 + 1, Some("feature/a")),
        recorded("other", "UserPromptSubmit", T0 + 2, Some("feature/a")),
    ];
    let folder = folder_on("feature/b");
    let places = |events: &[Event]| {
        ["claude:s", "claude:other"].map(|key| {
            let view = view_at(events, &folder, T0 + MIN, false, key);
            view.task_id.unwrap()
        })
    };
    assert_eq!(places(&events), ["KAN-1", "KAN-2"]);

    events.push(recorded("s", "UserPromptSubmit", T0 + 3, Some("feature/b")));
    events.push(recorded("s", "Stop", T0 + 4, Some("feature/b")));
    assert_eq!(places(&events), ["KAN-2", "KAN-2"]);
}

#[test]
fn a_prompt_does_not_bring_back_a_branch_cached_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "feature/a"]);
    let cwd = dir.path().to_str().unwrap();
    let info = || CommandGitResolver::new().resolve(cwd).unwrap();
    let repo_id = info().repo_id;
    let at_now = |name: &str| {
        let info = info();
        Event {
            cwd: cwd.into(),
            repo_id: Some(info.repo_id),
            worktree: Some(info.worktree),
            branch: info.branch,
            ..event("s", name, now_ms())
        }
    };
    // The app's worker keeps one resolver for 30 seconds.
    let cached = CommandGitResolver::new();
    let shown = |events: &[Event]| {
        let cfg = StateConfig::default();
        let sessions = fold_sessions(events);
        let board = build_board(
            &sessions,
            &ledger(&repo_id),
            &cached,
            now_ms(),
            &cfg,
            &|_| false,
        );
        board.session("claude:s").unwrap().branch.clone()
    };

    let mut events = vec![at_now("UserPromptSubmit")];
    assert_eq!(shown(&events).as_deref(), Some("feature/a"));

    std::thread::sleep(std::time::Duration::from_millis(5));
    git(&["symbolic-ref", "HEAD", "refs/heads/feature/b"]);
    events.push(at_now("Stop"));
    assert_eq!(shown(&events).as_deref(), Some("feature/b"));
    events.push(at_now("UserPromptSubmit"));
    assert_eq!(shown(&events).as_deref(), Some("feature/b"));
}
