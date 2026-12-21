use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{mpsc, Arc, Weak},
    time::{Duration, Instant},
};

use kanban_core::paths::{EVENTS_FILE, EVENTS_ROTATED_FILE, TASKS_FILE};
use kanban_ffi::{
    Board, BoardError, BoardIssue, BoardNotification, BoardObserver, BoardSnapshot, ObserverError,
    SeenMark, SessionState, TaskStatus, TimelineEntryKind,
};

#[cfg(unix)]
#[path = "../../kanban-core/tests/fixtures/stalled_git.rs"]
mod stalled_git;

const TIMEOUT: Duration = Duration::from_secs(6);
const TASK: &str = r#"{"ts_ms":1,"op":"create","task":"KAN-1","text":"First"}"#;

#[derive(Debug)]
enum Message {
    Change(u64, Box<BoardSnapshot>),
    Issue(BoardIssue),
    Notification(BoardNotification),
}

struct Observer {
    send: mpsc::Sender<Message>,
    fail_first_change: std::sync::atomic::AtomicBool,
}

impl BoardObserver for Observer {
    fn on_change(&self, revision: u64, snapshot: BoardSnapshot) -> Result<(), ObserverError> {
        let _ = self
            .send
            .send(Message::Change(revision, Box::new(snapshot)));
        if self
            .fail_first_change
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            Err(ObserverError::Failed {
                message: "injected callback error".into(),
            })
        } else {
            Ok(())
        }
    }

    fn on_notification(&self, notification: BoardNotification) -> Result<(), ObserverError> {
        let _ = self.send.send(Message::Notification(notification));
        Ok(())
    }

    fn on_error(&self, issue: BoardIssue) -> Result<(), ObserverError> {
        let _ = self.send.send(Message::Issue(issue));
        Ok(())
    }
}

fn start(board: &Board, fail_first_change: bool) -> mpsc::Receiver<Message> {
    let (send, receive) = mpsc::channel();
    board
        .start(Arc::new(Observer {
            send,
            fail_first_change: fail_first_change.into(),
        }))
        .unwrap();
    receive
}

fn board(directory: &Path) -> Arc<Board> {
    Board::new(Some(directory.to_str().unwrap().into()), Default::default()).unwrap()
}

fn next(receive: &mpsc::Receiver<Message>) -> Message {
    receive.recv_timeout(TIMEOUT).unwrap()
}

fn updated(
    receive: &mpsc::Receiver<Message>,
    accept: impl Fn(&BoardSnapshot) -> bool,
) -> (u64, BoardSnapshot) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Message::Change(revision, snapshot) if accept(&snapshot) => {
                return (revision, *snapshot)
            }
            Message::Issue(issue) => panic!("unexpected issue: {issue:?}"),
            _ => {}
        }
    }
}

fn append(dir: &Path, file: &str, line: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(file))
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

#[test]
fn updates_from_both_logs_and_keeps_a_single_detail_revision() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    append(
        dir,
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"claim","task":"KAN-1","session":"codex:work"}"#,
    );
    let now = kanban_core::now_ms();
    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"agent":"codex","session_id":"work","event":"UserPromptSubmit","ts_ms":{now}}}"#
        ),
    );
    let board = board(dir);
    let receive = start(&board, true);
    let (first, baseline) = updated(&receive, |snap| !snap.tasks.is_empty());
    assert_eq!(baseline.tasks[0].sessions[0].state, SessionState::Working);
    assert!(baseline.notification_ids.is_empty());

    append(
        dir,
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"block","task":"KAN-1","text":"Question"}"#,
    );
    let (blocked, snapshot) = updated(&receive, |s| s.tasks[0].status == TaskStatus::Blocked);
    assert!(blocked > first);
    assert_eq!(snapshot.notification_ids, ["task-blocked:KAN-1"]);
    assert_eq!(board.snapshot().unwrap(), snapshot);
    let detail = board.task_detail_at("KAN-1".into(), blocked).unwrap();
    assert_eq!(detail.task, snapshot.tasks[0]);
    assert!(detail
        .timeline
        .iter()
        .any(|entry| entry.kind == TimelineEntryKind::Blocked));
    assert_eq!(
        board.task_detail_at("KAN-1".into(), first),
        Err(BoardError::Superseded { current: blocked })
    );
    assert!(matches!(next(&receive), Message::Notification(n) if n.id == "task-blocked:KAN-1"));

    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"agent":"codex","session_id":"work","event":"PermissionRequest","ts_ms":{now}}}"#
        ),
    );
    let (waiting, snapshot) = updated(&receive, |s| {
        s.tasks[0].sessions[0].state == SessionState::NeedsInput
    });
    assert!(waiting > blocked);
    assert_eq!(
        snapshot.notification_ids,
        ["task-blocked:KAN-1", "needs-input:codex:work"]
    );
    assert!(matches!(next(&receive), Message::Notification(n) if n.id == "needs-input:codex:work"));
    assert_eq!(board.refresh().unwrap(), waiting);
    assert!(receive.try_recv().is_err());
    board.stop();
}

#[test]
fn replacement_rotation_and_a_partial_line_converge() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    let now = kanban_core::now_ms();
    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"agent":"codex","session_id":"rotate","event":"UserPromptSubmit","ts_ms":{now}}}"#
        ),
    );
    let board = board(dir);
    let receive = start(&board, false);
    let (first, _) = updated(&receive, |s| s.unassigned.len() == 1);
    let replacement = dir.join("replacement");
    fs::write(
        &replacement,
        format!("{}\n", TASK.replace("First", "Other")),
    )
    .unwrap();
    fs::rename(replacement, dir.join(TASKS_FILE)).unwrap();
    fs::rename(dir.join(EVENTS_FILE), dir.join(EVENTS_ROTATED_FILE)).unwrap();
    fs::write(dir.join(EVENTS_FILE), b"{").unwrap();

    let (broken, broken_snap) = updated(&receive, |s| {
        s.tasks[0].title == "Other" && s.bad_event_lines == 1
    });
    assert!(broken > first);
    assert_eq!(broken_snap.unassigned.len(), 1);

    append(
        dir,
        EVENTS_FILE,
        &format!(r#""agent":"codex","session_id":"rotate","event":"Stop","ts_ms":{now}}}"#),
    );
    let (recovered, recovered_snap) = updated(&receive, |s| {
        s.bad_event_lines == 0 && s.unassigned[0].state == SessionState::Idle
    });
    assert!(recovered > broken);
    assert_eq!(recovered_snap.unassigned.len(), 1);

    fs::write(dir.join(TASKS_FILE), b"").unwrap();
    let (truncated, snapshot) = updated(&receive, |s| s.tasks.is_empty());
    assert!(truncated > recovered);
    assert_eq!(snapshot.unassigned.len(), 1);
    board.stop();
}

#[test]
fn a_dismissal_and_its_undo_are_published() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let now = kanban_core::now_ms();
    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"agent":"codex","session_id":"scratch","event":"SessionStart","ts_ms":{now}}}"#
        ),
    );
    let board = board(dir);
    let receive = start(&board, false);
    let (first, _) = updated(&receive, |s| s.unassigned.len() == 1);

    let keys = board
        .dismiss_sessions(vec!["codex:scratch".into()])
        .unwrap();
    let (hidden, snapshot) = updated(&receive, |s| s.unassigned.is_empty());
    assert!(hidden > first);
    assert_eq!(snapshot.dismissed[0].key, "codex:scratch");

    board.undismiss_sessions(keys).unwrap();
    let (restored, snapshot) = updated(&receive, |s| s.dismissed.is_empty());
    assert!(restored > hidden);
    assert_eq!(snapshot.unassigned[0].key, "codex:scratch");
    board.stop();
}

#[test]
fn the_end_of_a_snooze_is_published_without_a_write_and_without_a_second_notification() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    let board = board(dir);
    let receive = start(&board, false);
    updated(&receive, |s| !s.tasks.is_empty());

    let tomorrow = kanban_core::now_ms() + kanban_core::DAY_MS;
    board.snooze("KAN-1".into(), tomorrow).unwrap();
    let (_, snoozed) = updated(&receive, |s| s.tasks[0].snoozed_until_ms.is_some());
    let reminders = |snapshot: &BoardSnapshot| -> Vec<(String, u64)> {
        let reminders = snapshot.reminders.iter();
        reminders.map(|r| (r.id.clone(), r.due_ms)).collect()
    };
    assert_eq!(
        reminders(&snoozed),
        [("reminder:KAN-1".to_owned(), tomorrow)]
    );
    append(
        dir,
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"block","task":"KAN-1","text":"Question"}"#,
    );
    let (_, blocked) = updated(&receive, |s| s.tasks[0].status == TaskStatus::Blocked);
    assert!(blocked.notification_ids.is_empty());

    let end = kanban_core::now_ms() + 1_000;
    board.snooze("KAN-1".into(), end).unwrap();
    let (ended, snapshot) = updated(&receive, |s| s.tasks[0].snoozed_until_ms.is_none());
    assert!(snapshot.now_ms >= end);
    assert_eq!(
        reminders(&snapshot),
        [("reminder:KAN-1".to_owned(), end)],
        "it may still be showing"
    );
    assert_eq!(snapshot.notification_ids, ["task-blocked:KAN-1"]);
    assert_eq!(snapshot.catch_up.len(), 1);
    assert_eq!(board.refresh().unwrap(), ended);
    assert!(
        receive.try_recv().is_err(),
        "the block is not a notification of its own"
    );
    board.stop();
}

#[test]
fn a_mark_is_published_in_a_later_revision_and_stays_in_every_one_after_it() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    append(
        dir,
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"claim","task":"KAN-1","session":"codex:work"}"#,
    );
    let board = board(dir);
    let receive = start(&board, false);
    updated(&receive, |s| !s.tasks.is_empty());

    let later = kanban_core::now_ms() + 1_000;
    let event = |name: &str, ts_ms: u64| {
        format!(
            r#"{{"agent":"codex","session_id":"work","event":"{name}","ts_ms":{ts_ms},"detail":{{"tool_name":"Bash"}}}}"#
        )
    };
    append(dir, EVENTS_FILE, &event("UserPromptSubmit", later));
    let (working, shown) = updated(&receive, |s| !s.catch_up.is_empty());
    let detail = board.task_detail_at("KAN-1".into(), working).unwrap();
    assert_eq!(detail.unseen, shown.catch_up[0].marks);

    let marked = board.mark_seen(detail.unseen).unwrap().unwrap();
    assert!(marked > working);
    let (revision, snapshot) = updated(&receive, |_| true);
    assert_eq!(revision, marked);
    assert!(snapshot.catch_up.is_empty());
    let detail = board.task_detail_at("KAN-1".into(), marked).unwrap();
    assert!(detail.unseen.is_empty());
    assert_eq!(
        board.mark_seen(shown.catch_up[0].marks.clone()),
        Ok(Some(marked)),
        "a mark that changes nothing publishes nothing"
    );
    assert!(receive.try_recv().is_err());

    append(dir, EVENTS_FILE, &event("PostToolUse", later + 1));
    let (_, snapshot) = updated(&receive, |s| {
        s.tasks[0].sessions[0].last_event_ms == later + 1
    });
    assert!(snapshot.catch_up.is_empty());
    append(dir, EVENTS_FILE, &event("Stop", later + 2));
    updated(&receive, |s| s.catch_up.len() == 1);
    board.stop();
}

#[test]
fn a_mark_shows_in_the_revision_it_returns_even_when_no_row_goes() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let board = board(dir);
    append(dir, TASKS_FILE, TASK);
    let receive = start(&board, false);
    updated(&receive, |s| !s.tasks.is_empty());

    let later = kanban_core::now_ms() + 1_000;
    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"agent":"codex","session_id":"away","event":"UserPromptSubmit","ts_ms":{later}}}"#
        ),
    );
    for line in [
        r#""op":"note","task":"KAN-1","text":"Half way","by":"agent""#,
        r#""op":"done","task":"KAN-1","by":"user""#,
        r#""op":"archive","task":"KAN-1","by":"user""#,
        r#""op":"dismiss","session":"codex:away","by":"user""#,
    ] {
        append(dir, TASKS_FILE, &format!(r#"{{"ts_ms":{later},{line}}}"#));
    }
    let (mut revision, shown) = updated(&receive, |s| {
        s.archived_tasks.len() == 1 && s.dismissed.len() == 1
    });
    assert!(shown.catch_up.is_empty());

    let task = |revision| {
        let detail = board.task_detail_at("KAN-1".into(), revision).unwrap();
        detail.unseen
    };
    let session = |revision| {
        let detail = board
            .session_detail_at("codex:away".into(), revision)
            .unwrap();
        detail.unseen
    };
    for unseen in [&task as &dyn Fn(u64) -> Vec<SeenMark>, &session] {
        let marks = unseen(revision);
        assert_eq!(marks.len(), 1);
        revision = board.mark_seen(marks).unwrap().unwrap();
        assert!(unseen(revision).is_empty());
    }
    board.stop();
}

#[test]
fn a_failed_refresh_reports_before_return_and_keeps_the_last_good_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    let board = board(dir);
    let receive = start(&board, false);
    let (first, baseline) = updated(&receive, |s| !s.tasks.is_empty());

    let saved = dir.join("saved");
    fs::rename(dir.join(TASKS_FILE), &saved).unwrap();
    fs::create_dir(dir.join(TASKS_FILE)).unwrap();
    assert!(matches!(board.refresh(), Err(BoardError::Io { .. })));
    assert!(matches!(next(&receive), Message::Issue(issue) if issue.code == "read_failed"));
    while let Ok(message) = receive.try_recv() {
        assert!(matches!(message, Message::Issue(issue) if issue.code == "read_failed"));
    }
    assert_eq!(board.snapshot().unwrap(), baseline);

    fs::remove_dir(dir.join(TASKS_FILE)).unwrap();
    fs::rename(saved, dir.join(TASKS_FILE)).unwrap();
    let (recovered, snapshot) = updated(&receive, |s| s.tasks == baseline.tasks);
    assert!(recovered > first);
    assert_eq!(snapshot.tasks[0].title, "First");
    board.stop();
}

#[test]
fn an_explicit_missing_directory_recovers_on_the_safety_poll() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("logs");
    let board = board(&missing);
    let receive = start(&board, false);
    assert!(matches!(next(&receive), Message::Issue(issue) if issue.code == "data_dir_missing"));
    assert!(matches!(
        board.snapshot(),
        Err(BoardError::Unavailable { .. })
    ));

    fs::create_dir(&missing).unwrap();
    append(&missing, TASKS_FILE, TASK);
    let (_revision, snapshot) = updated(&receive, |s| !s.tasks.is_empty());
    assert_eq!(snapshot.tasks[0].title, "First");

    fs::remove_dir_all(&missing).unwrap();
    assert!(matches!(next(&receive), Message::Issue(issue) if issue.code == "data_dir_missing"));
    assert_eq!(board.snapshot().unwrap(), snapshot);
    board.stop();
    assert!(board.snapshot().unwrap().tasks.is_empty());
}

struct StopInCallback {
    board: Weak<Board>,
    send: mpsc::Sender<u64>,
}

impl BoardObserver for StopInCallback {
    fn on_change(&self, revision: u64, _: BoardSnapshot) -> Result<(), ObserverError> {
        self.board.upgrade().unwrap().stop();
        let _ = self.send.send(revision);
        Ok(())
    }

    fn on_notification(&self, _: BoardNotification) -> Result<(), ObserverError> {
        Ok(())
    }

    fn on_error(&self, _: BoardIssue) -> Result<(), ObserverError> {
        Ok(())
    }
}

#[test]
fn a_callback_can_stop_and_restart_advances_the_revision() {
    let directory = tempfile::tempdir().unwrap();
    let board = board(directory.path());
    let (send, receive) = mpsc::channel();
    board
        .start(Arc::new(StopInCallback {
            board: Arc::downgrade(&board),
            send,
        }))
        .unwrap();
    let first = receive.recv_timeout(TIMEOUT).unwrap();
    board.stop();
    board.stop();
    assert!(matches!(
        receive.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(matches!(
        board.refresh(),
        Err(BoardError::Unavailable { .. })
    ));

    append(directory.path(), TASKS_FILE, TASK);
    assert_eq!(board.snapshot().unwrap().tasks[0].title, "First");
    let restarted = start(&board, false);
    let (second, _) = updated(&restarted, |s| !s.tasks.is_empty());
    assert!(second > first);
    let (send, _) = mpsc::channel();
    assert!(matches!(
        board.start(Arc::new(Observer {
            send,
            fail_first_change: false.into()
        })),
        Err(BoardError::Unavailable { .. })
    ));
    board.stop();
    assert!(matches!(
        restarted.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn startup_is_quiet_and_a_cleared_condition_can_notify_again() {
    let directory = tempfile::tempdir().unwrap();
    append(directory.path(), TASKS_FILE, TASK);
    append(
        directory.path(),
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"block","task":"KAN-1"}"#,
    );
    let board = board(directory.path());
    let receive = start(&board, false);
    let (baseline, snapshot) = updated(&receive, |s| s.tasks[0].status == TaskStatus::Blocked);
    assert_eq!(snapshot.notification_ids, ["task-blocked:KAN-1"]);
    assert_eq!(board.refresh().unwrap(), baseline);
    assert!(receive.try_recv().is_err());

    append(
        directory.path(),
        TASKS_FILE,
        r#"{"ts_ms":2,"op":"unblock","task":"KAN-1"}"#,
    );
    let (cleared, snapshot) = updated(&receive, |s| s.tasks[0].status == TaskStatus::Open);
    assert!(cleared > baseline);
    assert!(snapshot.notification_ids.is_empty());

    append(
        directory.path(),
        TASKS_FILE,
        r#"{"ts_ms":3,"op":"block","task":"KAN-1"}"#,
    );
    let (blocked, snapshot) = updated(&receive, |s| s.tasks[0].status == TaskStatus::Blocked);
    assert!(blocked > cleared);
    assert_eq!(snapshot.notification_ids, ["task-blocked:KAN-1"]);
    assert!(matches!(next(&receive), Message::Notification(n) if n.id == "task-blocked:KAN-1"));
    board.stop();
}

#[test]
fn dropping_the_board_releases_the_observer() {
    let directory = tempfile::tempdir().unwrap();
    let board = board(directory.path());
    let receive = start(&board, false);
    updated(&receive, |s| s.tasks.is_empty());
    drop(board);
    assert!(matches!(
        receive.recv_timeout(TIMEOUT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[cfg(unix)]
#[test]
fn a_folder_where_git_does_not_answer_holds_up_neither_the_board_nor_stop() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let project = tempfile::tempdir().unwrap();
    let stalled = stalled_git::StalledGit::new(project.path());
    append(dir, TASKS_FILE, TASK);
    let cwd = project.path().to_str().unwrap();
    append(
        dir,
        EVENTS_FILE,
        &format!(
            r#"{{"v":1,"ts_ms":{},"agent":"claude","event":"UserPromptSubmit","session_id":"s1","cwd":"{cwd}"}}"#,
            kanban_core::now_ms()
        ),
    );

    let (send, stopped) = mpsc::channel();
    let path = dir.to_path_buf();
    std::thread::spawn(move || {
        let board = board(&path);
        let receive = start(&board, false);
        let first = receive.recv();
        board.stop();
        let _ = send.send(first);
    });
    let stopped = stopped.recv_timeout(10 * TIMEOUT);

    stalled.answer();
    let Message::Change(_, snapshot) = stopped.expect("the board stops").unwrap() else {
        panic!("the first message is the board");
    };
    assert_eq!(snapshot.tasks.len(), 1);
}

#[test]
fn concurrent_task_and_event_writes_converge_in_one_revision() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let board = board(dir);
    let receive = start(&board, false);
    let (baseline, _) = updated(&receive, |s| s.tasks.is_empty());
    let count = 24;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for i in 0..count {
                board.create_task(format!("Task {i}"), None).unwrap();
            }
        });
        scope.spawn(|| {
            let now = kanban_core::now_ms();
            for i in 0..count {
                append(dir, EVENTS_FILE, &format!(
                    r#"{{"agent":"codex","session_id":"session-{i}","event":"SessionStart","ts_ms":{now}}}"#
                ));
            }
        });
    });
    let final_revision = board.refresh().unwrap();
    let (observed, snapshot) = updated(&receive, |s| {
        s.tasks.len() == count && s.unassigned.len() == count
    });
    assert!(observed > baseline);
    assert_eq!(observed, final_revision);
    assert_eq!(snapshot.bad_event_lines, 0);
    assert_eq!(snapshot.bad_task_lines, 0);
    assert_eq!(
        board
            .task_detail_at("KAN-1".into(), observed)
            .unwrap()
            .task
            .id,
        "KAN-1"
    );
    board.stop();
}

#[test]
fn the_app_environment_decides_which_recaps_a_detail_reads() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let home = dir.join("home");
    let codex_home = dir.join("codex");
    fs::create_dir_all(&codex_home).unwrap();
    fs::write(
        codex_home.join("session_index.jsonl"),
        r#"{"id":"thr_1","thread_name":"Add rate limits"}"#,
    )
    .unwrap();
    let transcript = dir.join("s1.jsonl");
    fs::write(
        &transcript,
        r#"{"type":"system","subtype":"away_summary","content":"Fixed the redirect."}"#,
    )
    .unwrap();
    append(dir, TASKS_FILE, TASK);
    for line in [
        r#"{"ts_ms":1,"op":"create","task":"KAN-2","text":"Second"}"#,
        r#"{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:s1"}"#,
        r#"{"ts_ms":2,"op":"claim","task":"KAN-2","session":"codex:thr_1"}"#,
    ] {
        append(dir, TASKS_FILE, line);
    }
    let claude = format!(
        r#"{{"ts_ms":3,"agent":"claude","session_id":"s1","event":"SessionStart","transcript_path":"{}"}}"#,
        transcript.display()
    );
    append(dir, EVENTS_FILE, &claude);
    append(
        dir,
        EVENTS_FILE,
        r#"{"ts_ms":3,"agent":"codex","session_id":"thr_1","event":"SessionStart"}"#,
    );

    let recaps = |environment: &[(&str, &Path)]| {
        let environment = environment
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect();
        let board = Board::new(Some(dir.to_str().unwrap().into()), environment).unwrap();
        let read = |detail: Result<kanban_ffi::TaskDetail, BoardError>| {
            detail.unwrap().resume.recap.map(|recap| recap.text)
        };
        let pulled = ["KAN-1", "KAN-2"].map(|id| read(board.task_detail(id.into())));
        let receive = start(&board, false);
        let (revision, _) = updated(&receive, |_| true);
        let live = ["KAN-1", "KAN-2"].map(|id| read(board.task_detail_at(id.into(), revision)));
        board.stop();
        assert_eq!(pulled, live);
        pulled
    };

    let claude = Some("Fixed the redirect.".to_owned());
    let codex = Some("Add rate limits".to_owned());
    assert_eq!(
        recaps(&[("HOME", &home), ("CODEX_HOME", &codex_home)]),
        [claude.clone(), codex]
    );
    assert_eq!(recaps(&[("HOME", &home)]), [claude.clone(), None]);
    assert_eq!(recaps(&[]), [claude, None]);
    assert_eq!(
        recaps(&[
            ("HOME", &home),
            ("CODEX_HOME", &codex_home),
            ("KANBAN_NO_TEXT", Path::new("1")),
        ]),
        [None, None]
    );
}

#[test]
fn a_state_change_that_leaves_the_card_unchanged_still_publishes_the_detail() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    append(
        dir,
        TASKS_FILE,
        r#"{"ts_ms":1,"op":"claim","task":"KAN-1","session":"codex:work"}"#,
    );
    let now = kanban_core::now_ms();
    let event = |name: &str, ts_ms: u64| {
        format!(
            r#"{{"agent":"codex","session_id":"work","event":"{name}","ts_ms":{ts_ms},"detail":{{"tool_use_id":"call"}}}}"#
        )
    };
    append(dir, EVENTS_FILE, &event("UserPromptSubmit", now - 10));
    append(dir, EVENTS_FILE, &event("PreToolUse", now));
    let board = board(dir);
    let receive = start(&board, false);
    let (first, before) = updated(&receive, |snap| !snap.tasks.is_empty());
    assert_eq!(before.tasks[0].sessions[0].state, SessionState::Working);

    // Delayed writes from earlier in the turn: the fold places them before the newest event.
    append(dir, EVENTS_FILE, &event("PermissionRequest", now - 8));
    append(dir, EVENTS_FILE, &event("PostToolUse", now - 6));
    let (revision, after) = updated(&receive, |_| true);
    assert!(revision > first);
    assert_eq!(after.tasks, before.tasks);
    let kinds: Vec<_> = board
        .task_detail_at("KAN-1".into(), revision)
        .unwrap()
        .timeline
        .into_iter()
        .map(|entry| entry.kind)
        .filter(|kind| {
            matches!(
                kind,
                TimelineEntryKind::SessionWorking | TimelineEntryKind::SessionNeedsInput
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            TimelineEntryKind::SessionWorking,
            TimelineEntryKind::SessionNeedsInput,
            TimelineEntryKind::SessionWorking,
        ]
    );
}

#[test]
fn a_live_session_detail_comes_from_the_revision_it_names() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let now = kanban_core::now_ms();
    let event = |name: &str, ts_ms: u64| {
        format!(
            r#"{{"agent":"codex","session_id":"loose","event":"{name}","ts_ms":{ts_ms},"detail":{{"tool_use_id":"call"}}}}"#
        )
    };
    append(dir, EVENTS_FILE, &event("UserPromptSubmit", now - 10));
    let board = board(dir);
    assert_eq!(
        board.session_detail_at("codex:loose".into(), 1),
        Err(BoardError::Unavailable {
            message: "the live board is not running".into()
        })
    );
    let receive = start(&board, false);
    let (first, before) = updated(&receive, |snap| !snap.unassigned.is_empty());
    let detail = board
        .session_detail_at("codex:loose".into(), first)
        .unwrap();
    assert_eq!(detail.session, before.unassigned[0]);
    assert_eq!(board.session_detail("codex:loose".into()).unwrap(), detail);

    append(dir, EVENTS_FILE, &event("PermissionRequest", now - 5));
    let (revision, _) = updated(&receive, |snap| {
        snap.unassigned[0].state == SessionState::NeedsInput
    });
    assert_eq!(
        board.session_detail_at("codex:loose".into(), first),
        Err(BoardError::Superseded { current: revision })
    );
    let kinds: Vec<_> = board
        .session_detail_at("codex:loose".into(), revision)
        .unwrap()
        .timeline
        .into_iter()
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            TimelineEntryKind::SessionStarted,
            TimelineEntryKind::SessionWorking,
            TimelineEntryKind::SessionNeedsInput,
        ]
    );
    board.stop();
}

#[test]
fn rotation_at_the_threshold_keeps_the_board_and_posts_no_notification() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let event = |ts: u64, sid: &str, name: &str, extra: &str| {
        format!(
            r#"{{"v":1,"ts_ms":{ts},"agent":"codex","session_id":"{sid}","event":"{name}","cwd":"/tmp","turn_id":"t-{sid}"{extra}}}"#
        )
    };
    let now = kanban_core::now_ms();
    append(dir, TASKS_FILE, TASK);
    for sid in ["old", "live"] {
        append(
            dir,
            TASKS_FILE,
            &format!(r#"{{"ts_ms":2,"op":"claim","task":"KAN-1","session":"codex:{sid}"}}"#),
        );
    }
    append(
        dir,
        EVENTS_FILE,
        &event(now - 9_000, "old", "UserPromptSubmit", ""),
    );
    append(dir, EVENTS_FILE, &event(now - 8_000, "old", "Stop", ""));
    append(
        dir,
        EVENTS_FILE,
        &event(now - 7_000, "live", "UserPromptSubmit", ""),
    );
    let ask = r#","detail":{"tool_name":"Bash"}"#;
    append(
        dir,
        EVENTS_FILE,
        &event(now - 5_000, "live", "PermissionRequest", ask),
    );
    let padding = event(
        now - 4_000,
        "pad",
        "Stop",
        &format!(r#","detail":{{"last_message":"{}"}}"#, "x".repeat(900)),
    );
    let below = kanban_core::rotate::ROTATE_BYTES - 2 * padding.len() as u64;
    {
        let mut file = OpenOptions::new()
            .append(true)
            .open(dir.join(EVENTS_FILE))
            .unwrap();
        let mut written = fs::metadata(dir.join(EVENTS_FILE)).unwrap().len();
        while written < below {
            writeln!(file, "{padding}").unwrap();
            written += padding.len() as u64 + 1;
        }
    }

    let board = board(dir);
    let receive = start(&board, false);
    let needs_you = |s: &BoardSnapshot| {
        s.tasks[0]
            .sessions
            .iter()
            .any(|session| session.key == "codex:live" && session.state == SessionState::NeedsInput)
    };
    let (_, before) = updated(&receive, |s| needs_you(s) && s.tasks[0].sessions.len() == 2);
    assert_eq!(before.notification_ids, ["needs-input:codex:live"]);

    for _ in 0..3 {
        append(dir, EVENTS_FILE, &padding);
    }
    append(dir, EVENTS_FILE, &event(now, "pad", "SessionEnd", ""));
    let deadline = Instant::now() + TIMEOUT;
    let after = loop {
        let wait = deadline.saturating_duration_since(Instant::now());
        match receive.recv_timeout(wait).unwrap() {
            Message::Notification(notification) => panic!("rotation notified: {notification:?}"),
            Message::Issue(issue) => panic!("unexpected issue: {issue:?}"),
            Message::Change(_, snapshot)
                if snapshot
                    .unassigned
                    .iter()
                    .any(|u| u.state == SessionState::Completed) =>
            {
                break snapshot
            }
            Message::Change(..) => {}
        }
    };
    assert!(dir.join(EVENTS_ROTATED_FILE).exists());
    let retained = fs::read_to_string(dir.join(EVENTS_ROTATED_FILE)).unwrap()
        + &fs::read_to_string(dir.join(EVENTS_FILE)).unwrap_or_default();
    assert_eq!(retained.matches(r#""event":"SessionEnd""#).count(), 1);
    assert_eq!(after.tasks, before.tasks);
    assert_eq!(after.notification_ids, before.notification_ids);
    std::thread::sleep(Duration::from_millis(300));
    while let Ok(message) = receive.try_recv() {
        assert!(!matches!(message, Message::Notification(_)), "{message:?}");
    }
    board.stop();
}

#[test]
fn a_change_to_the_projects_from_another_process_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    append(dir, TASKS_FILE, TASK);
    let board = board(dir);
    let receive = start(&board, false);
    let (first, _) = updated(&receive, |s| s.tasks.len() == 1);

    let kan = kanban_core::Kanban::open(dir);
    let create = kanban_core::ProjectCommand::Create { name: "Acme" };
    let project = kan.change_project(create, kanban_core::now_ms()).unwrap();
    let (created, snapshot) = updated(&receive, |s| s.projects.len() == 1);
    assert!(created > first);
    assert_eq!(snapshot.projects[0].id, project.id);

    board.set_project_favorite(project.id, true).unwrap();
    let published = board.snapshot().unwrap();
    assert!(
        published.projects[0].favorite,
        "published before it returns"
    );
    let (starred, _) = updated(&receive, |s| s.projects[0].favorite);
    assert!(starred > created);
    board.stop();
}
