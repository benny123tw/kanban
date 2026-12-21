use std::fs::{self, OpenOptions};
use std::io::Write;

use kanban_core::paths::{EVENTS_FILE, SEEN_FILE, TASKS_FILE};
use kanban_core::{
    BoardError, BoardLogs, BoardSnapshot, CatchUpChange, CatchUpEntry, Kanban, NoGit, Seen,
    SeenMark, SeenStore, SeenSubject, StaticGitResolver, TaskCommand,
};
use serde_json::{json, Value};
use tempfile::TempDir;

const START: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;
const HOUR: u64 = 60 * MIN;

/// A board you last caught up with at `START`. Times are minutes after it.
struct Board {
    dir: TempDir,
    store: SeenStore,
}

struct Reading {
    logs: BoardLogs,
    snapshot: BoardSnapshot,
    seen: Seen,
}

impl Reading {
    fn entries(&self) -> Vec<CatchUpEntry> {
        self.logs.catch_up(&self.snapshot, &self.seen)
    }

    fn rows(&self) -> Vec<String> {
        self.entries().iter().map(row).collect()
    }

    fn marks(&self, subject: &SeenSubject) -> Vec<SeenMark> {
        self.logs.unseen_marks(&self.snapshot, &self.seen, subject)
    }
}

fn row(entry: &CatchUpEntry) -> String {
    let subject = match &entry.subject {
        SeenSubject::Task(id) | SeenSubject::Session(id) => id,
    };
    let changes: Vec<_> = entry.changes.iter().map(line).collect();
    let more = match entry.more_changes {
        0 => String::new(),
        more => format!(" +{more}"),
    };
    format!("{:?} {subject}: {}{more}", entry.group, changes.join(" | "))
}

fn line(change: &CatchUpChange) -> String {
    let words = [change.agent.as_deref(), change.text.as_deref()];
    let words: Vec<_> = words.into_iter().flatten().collect();
    [vec![format!("{:?}", change.kind).as_str()], words]
        .concat()
        .join(" ")
}

fn task(id: &str) -> SeenSubject {
    SeenSubject::Task(id.into())
}

fn session(key: &str) -> SeenSubject {
    SeenSubject::Session(key.into())
}

impl Board {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = SeenStore::new(dir.path());
        store.read_or_create(START).unwrap();
        Self { dir, store }
    }

    fn append(&self, file: &str, line: &Value) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.path().join(file))
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn event(&self, minute: u64, key: &str, event: &str) {
        self.event_with(minute, key, event, json!({}));
    }

    fn event_with(&self, minute: u64, key: &str, event: &str, fields: Value) {
        let (agent, id) = key.split_once(':').unwrap();
        let mut line = json!({
            "ts_ms": START + minute * MIN, "agent": agent, "session_id": id, "event": event, "cwd": "/app",
        });
        let fields = fields.as_object().unwrap().clone();
        line.as_object_mut().unwrap().extend(fields);
        self.append(EVENTS_FILE, &line);
    }

    fn ask(&self, minute: u64, key: &str, what: &str) {
        let detail = json!({ "detail": { "tool_description": what } });
        self.event_with(minute, key, "PermissionRequest", detail);
    }

    /// `by` as the log has it, with no field at all for `None`.
    fn op(&self, minute: u64, id: &str, op: &str, text: &str, by: Option<&str>) {
        self.op_from(minute, id, op, text, by, None);
    }

    fn op_from(
        &self,
        minute: u64,
        id: &str,
        op: &str,
        text: &str,
        by: Option<&str>,
        session: Option<&str>,
    ) {
        let mut line = json!({ "ts_ms": START + minute * MIN, "op": op, "task": id });
        for (field, value) in [("text", Some(text)), ("by", by), ("session", session)] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                line[field] = value.into();
            }
        }
        self.append(TASKS_FILE, &line);
    }

    /// A task you created, with the sessions it has claimed.
    fn task(&self, id: &str, sessions: &[&str]) {
        self.op(1, id, "create", "Title", Some("user"));
        for key in sessions {
            self.op_from(1, id, "claim", "", Some("user"), Some(key));
        }
    }

    fn at(&self, minute: u64) -> Reading {
        self.at_with(minute, &|_| false)
    }

    fn at_with(&self, minute: u64, interrupted: &dyn Fn(&str) -> bool) -> Reading {
        let kanban = Kanban::open(self.dir.path());
        let logs = kanban.read_board_logs().unwrap();
        let now = START + minute * MIN;
        Reading {
            snapshot: kanban.project_board(&logs, now, &NoGit, interrupted),
            seen: self.store.read_or_create(now).unwrap(),
            logs,
        }
    }

    fn mark(&self, marks: &[SeenMark], minute: u64) {
        let logs = &self.at(minute).logs;
        self.store.mark(marks, logs, START + minute * MIN).unwrap();
    }

    fn visit(&self, subject: &SeenSubject, minute: u64) {
        self.mark(&self.at(minute).marks(subject), minute);
    }

    fn seen_file(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.path().join(SEEN_FILE)).unwrap()).unwrap()
    }
}

#[test]
fn only_changes_by_others_after_the_baseline_are_news() {
    let board = Board::new();
    board.op(0, "KAN-1", "create", "Old", Some("agent"));
    for (n, by) in [(2, Some("user")), (3, Some("agent")), (4, None)] {
        let id = format!("KAN-{n}");
        board.op(1, &id, "create", "New", by);
    }
    assert_eq!(
        board.at(2).rows(),
        ["Other KAN-3: Created", "Other KAN-4: Created"]
    );
}

#[test]
fn each_op_that_is_news_has_a_line_and_the_bookkeeping_has_none() {
    for (op, text, expected) in [
        ("note", "Try port 8080", Some("Noted codex Try port 8080")),
        ("block", "Need a key", Some("Blocked codex Need a key")),
        ("unblock", "", Some("Unblocked codex")),
        ("done", "", Some("Done codex")),
        ("reopen", "", Some("Reopened codex")),
        ("claim", "", None),
        ("release", "", None),
        ("intent", "Ship it", None),
        ("next_step", "Ship it", None),
        ("link", "", None),
        ("unlink", "", None),
    ] {
        let board = Board::new();
        board.task("KAN-1", &[]);
        board.op_from(2, "KAN-1", op, text, Some("agent"), Some("codex:a"));
        let entries = board.at(3).entries();
        let lines: Vec<_> = entries.iter().flat_map(|e| &e.changes).map(line).collect();
        assert_eq!(lines, Vec::from_iter(expected), "{op}");
    }
}

#[test]
fn a_session_shows_its_latest_state_once() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a"]);
    let rows = |minute| board.at(minute).rows();
    board.event(2, "claude:a", "SessionStart");
    assert!(
        rows(2).is_empty(),
        "a start without a turn is not a change: {:?}",
        rows(2)
    );

    board.event(3, "claude:a", "UserPromptSubmit");
    assert_eq!(rows(3), ["Working KAN-1: SessionWorking claude"]);
    board.ask(4, "claude:a", "Install browsers");
    assert_eq!(
        rows(4),
        ["NeedsYou KAN-1: SessionWaiting claude Install browsers"]
    );
    board.event(5, "claude:a", "PostToolUse");
    assert_eq!(rows(5), ["Working KAN-1: SessionWorking claude"]);
    board.event(6, "claude:a", "Stop");
    assert_eq!(rows(6), ["Finished KAN-1: TurnEnded claude"]);
    board.event(7, "claude:a", "SessionEnd");
    assert_eq!(rows(7), ["Finished KAN-1: TurnEnded claude"]);
    assert_eq!(board.at(7).entries()[0].changed_ms, START + 6 * MIN);
}

#[test]
fn a_task_lists_its_newest_three_changes_with_one_line_for_each_session() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a", "codex:b"]);
    for minute in [2, 4, 6] {
        board.event(minute, "claude:a", "UserPromptSubmit");
        board.event(minute + 1, "claude:a", "Stop");
    }
    board.op_from(3, "KAN-1", "note", "one", Some("agent"), Some("claude:a"));
    board.op_from(5, "KAN-1", "note", "two", Some("agent"), Some("claude:a"));
    assert_eq!(
        board.at(8).rows(),
        ["Finished KAN-1: TurnEnded claude | Noted claude two | Noted claude one"]
    );

    board.event(8, "codex:b", "UserPromptSubmit");
    assert_eq!(
        board.at(8).rows(),
        ["Working KAN-1: SessionWorking codex | TurnEnded claude | Noted claude two | Noted claude one"],
        "a count of one would take the line that the change itself can have"
    );
    board.op(9, "KAN-1", "note", "three", Some("agent"));
    assert_eq!(
        board.at(9).rows(),
        ["Working KAN-1: Noted three | SessionWorking codex | TurnEnded claude +2"]
    );

    board.op(10, "KAN-1", "block", "keys", Some("agent"));
    board.op(10, "KAN-1", "unblock", "", Some("agent"));
    assert_eq!(
        board.at(10).rows(),
        ["Working KAN-1: Unblocked | Blocked keys | Noted three +4"],
        "the log's order decides between changes with the same time"
    );
}

#[test]
fn tool_activity_and_a_compaction_within_a_turn_do_not_bring_a_task_back() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a"]);
    board.event(2, "claude:a", "UserPromptSubmit");
    board.visit(&task("KAN-1"), 2);
    assert!(board.at(2).rows().is_empty());

    board.event(3, "claude:a", "PreToolUse");
    board.event(3, "claude:a", "PostToolUse");
    let compact = json!({ "detail": { "source": "compact" } });
    board.event_with(4, "claude:a", "SessionStart", compact);
    let subagent = json!({ "detail": { "agent_id": "sub" } });
    board.event_with(5, "claude:a", "PostToolUse", subagent);
    assert!(board.at(5).rows().is_empty(), "{:?}", board.at(5).rows());

    let compact = json!({ "detail": { "source": "compact" } });
    board.event_with(6, "claude:a", "SessionStart", compact);
    board.event(7, "claude:a", "Stop");
    assert_eq!(
        board.at(7).rows(),
        ["Finished KAN-1: TurnEnded claude"],
        "the turn ended although the compaction had made the session idle"
    );
}

#[test]
fn a_turn_that_goes_on_after_a_compaction_was_not_stopped() {
    let board = Board::new();
    board.event(2, "claude:a", "UserPromptSubmit");
    let compact = json!({ "detail": { "source": "compact" } });
    board.event_with(3, "claude:a", "SessionStart", compact);
    assert_eq!(
        board.at(3).rows(),
        ["Other claude:a: SessionWorking claude"]
    );

    board.visit(&session("claude:a"), 3);
    board.event(4, "claude:a", "SessionEnd");
    assert_eq!(
        board.at(4).rows(),
        ["Other claude:a: TurnStopped claude"],
        "the compaction made the session idle, but the end cut off its turn"
    );
    let ended = &board.at(4).snapshot.unassigned[0];
    assert!(ended.half_done, "its state agrees: {:?}", ended.state);
}

#[test]
fn an_end_after_the_turn_was_over_is_not_news_whatever_started_the_session_again() {
    for (last_event, source) in [("Stop", "compact"), ("UserPromptSubmit", "resume")] {
        let board = Board::new();
        board.event(2, "claude:a", "UserPromptSubmit");
        board.event(3, "claude:a", last_event);
        let start = json!({ "detail": { "source": source } });
        board.event_with(4, "claude:a", "SessionStart", start);
        board.visit(&session("claude:a"), 4);
        board.event(5, "claude:a", "SessionEnd");
        assert!(board.at(5).rows().is_empty(), "{source}");
    }
}

#[test]
fn a_session_that_started_again_without_an_end_lost_its_turn() {
    let board = Board::new();
    board.event(2, "claude:a", "UserPromptSubmit");
    let resume = json!({ "detail": { "source": "resume" } });
    board.event_with(3, "claude:a", "SessionStart", resume);
    assert_eq!(board.at(3).rows(), ["Other claude:a: TurnStopped claude"]);
}

#[test]
fn another_question_while_one_is_open_is_news_and_a_reminder_is_not() {
    let board = Board::new();
    let key = "claude:a";
    let call = |minute, event: &str, tool: &str, id: Option<&str>, what: Option<&str>| {
        let detail = json!({ "tool_name": tool, "tool_use_id": id, "tool_description": what });
        board.event_with(minute, key, event, json!({ "detail": detail }));
    };
    let visited_rows = |minute| {
        let rows = board.at(minute).rows();
        board.visit(&session(key), minute);
        rows
    };
    let reminder =
        json!({ "detail": { "notification_type": "permission_prompt", "message": "Needs you" } });
    board.event(2, key, "UserPromptSubmit");
    call(3, "PreToolUse", "Bash", Some("t1"), None);
    call(3, "PreToolUse", "Bash", Some("t2"), None);
    call(4, "PermissionRequest", "Bash", Some("t1"), Some("Push"));
    assert_eq!(
        visited_rows(4),
        ["NeedsYou claude:a: SessionWaiting claude Push"]
    );

    board.event_with(5, key, "Notification", reminder.clone());
    assert!(visited_rows(5).is_empty(), "a reminder names no call");
    call(6, "PermissionRequest", "Bash", Some("t1"), Some("Push"));
    assert!(visited_rows(6).is_empty(), "the same call");

    call(7, "PermissionRequest", "Bash", None, Some("Push"));
    assert_eq!(
        visited_rows(7),
        ["NeedsYou claude:a: SessionWaiting claude Push"],
        "the fold pairs this request with the other call, t2"
    );
    call(8, "PermissionRequest", "Write", None, None);
    assert_eq!(
        visited_rows(8),
        ["NeedsYou claude:a: SessionWaiting claude Write"]
    );
    call(9, "PermissionRequest", "Write", None, None);
    assert!(
        visited_rows(9).is_empty(),
        "the same words, and no call to tell them apart"
    );
    board.event_with(9, key, "Notification", reminder);
    call(9, "PermissionRequest", "Write", None, None);
    assert!(
        visited_rows(9).is_empty(),
        "the same words after a reminder with words of its own"
    );

    let form = json!({ "detail": { "notification_type": "elicitation_dialog", "message": "Pick a region" } });
    board.event_with(10, key, "Notification", form);
    assert_eq!(
        visited_rows(10),
        ["NeedsYou claude:a: SessionWaiting claude Pick a region"]
    );
}

#[test]
fn a_repeated_question_prompt_or_session_end_is_not_a_new_change() {
    let board = Board::new();
    board.event(2, "claude:a", "UserPromptSubmit");
    board.visit(&session("claude:a"), 2);
    board.event(3, "claude:a", "UserPromptSubmit");
    assert!(board.at(3).rows().is_empty(), "{:?}", board.at(3).rows());

    board.ask(4, "claude:a", "Install browsers");
    board.visit(&session("claude:a"), 4);
    let reminder = json!({ "detail": { "notification_type": "permission_prompt" } });
    board.event_with(5, "claude:a", "Notification", reminder);
    assert!(board.at(5).rows().is_empty(), "{:?}", board.at(5).rows());

    board.event(6, "claude:a", "SessionEnd");
    board.visit(&session("claude:a"), 6);
    board.event(7, "claude:a", "SessionEnd");
    assert!(board.at(7).rows().is_empty(), "{:?}", board.at(7).rows());
}

#[test]
fn a_session_end_is_news_only_when_it_cut_off_a_turn() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a"]);
    board.task("KAN-2", &["codex:b"]);
    for key in ["claude:a", "codex:b"] {
        board.event(2, key, "UserPromptSubmit");
    }
    board.event(3, "claude:a", "Stop");
    board.visit(&task("KAN-1"), 4);
    board.visit(&task("KAN-2"), 4);
    assert!(board.at(4).rows().is_empty());

    for key in ["claude:a", "codex:b"] {
        board.event(5, key, "SessionEnd");
    }
    assert_eq!(board.at(6).rows(), ["Other KAN-2: TurnStopped codex"]);

    board.event(7, "codex:b", "UserPromptSubmit");
    assert_eq!(
        board.at(7).rows(),
        ["Working KAN-2: SessionWorking codex"],
        "a turn that revives the session is a new one"
    );
}

/// A request in a new turn revives a Codex session without any other event.
#[test]
fn the_same_question_after_the_session_ended_is_a_new_one() {
    let board = Board::new();
    let ask = |minute, turn: &str| {
        let fields = json!({ "turn_id": turn, "detail": { "tool_description": "Push" } });
        board.event_with(minute, "codex:a", "PermissionRequest", fields);
    };
    ask(2, "one");
    board.event(3, "codex:a", "SessionEnd");
    board.visit(&session("codex:a"), 3);
    ask(4, "two");
    assert_eq!(
        board.at(4).rows(),
        ["NeedsYou codex:a: SessionWaiting codex Push"]
    );
}

#[test]
fn a_turn_that_failed_or_was_interrupted_did_not_finish() {
    for event in ["StopFailure", "Interrupt"] {
        let board = Board::new();
        board.event(2, "codex:a", "UserPromptSubmit");
        board.event(3, "codex:a", event);
        assert_eq!(
            board.at(3).rows(),
            ["Other codex:a: TurnStopped codex"],
            "{event}"
        );
        board.event(4, "codex:a", "UserPromptSubmit");
        board.event(5, "codex:a", "Stop");
        board.event(6, "codex:a", event);
        assert_eq!(
            board.at(6).rows(),
            ["Finished codex:a: TurnEnded codex"],
            "{event} without an open turn"
        );
    }
}

/// Claude writes no event for an interrupt with Esc, so only its transcript shows it.
#[test]
fn a_question_you_dismissed_in_the_terminal_no_longer_waits() {
    let transcript = json!({ "transcript_path": "/transcripts/a.jsonl" });
    let board = Board::new();
    board.event_with(2, "claude:a", "UserPromptSubmit", transcript);
    board.ask(3, "claude:a", "Install browsers");
    assert_eq!(
        board.at(4).rows(),
        ["NeedsYou claude:a: SessionWaiting claude Install browsers"]
    );
    for minute in [4, 24 * 60] {
        assert_eq!(
            board.at_with(minute, &|_| true).rows(),
            ["Other claude:a: TurnStopped claude"]
        );
    }
}

#[test]
fn a_question_left_by_a_killed_terminal_does_not_wait_in_the_resumed_session() {
    let board = Board::new();
    board.event(2, "claude:a", "UserPromptSubmit");
    board.ask(3, "claude:a", "Install browsers");
    board.event(4, "claude:a", "SessionStart");
    assert_eq!(board.at(4).rows(), ["Other claude:a: TurnStopped claude"]);
}

#[test]
fn a_codex_run_whose_rollout_confirms_the_turn_finished_it() {
    let board = Board::new();
    let rollout = board.dir.path().join("rollout.jsonl");
    let turn = json!({ "turn_id": "t1", "transcript_path": rollout });
    board.event_with(2, "codex:a", "UserPromptSubmit", turn);
    board.event(3, "codex:a", "SessionEnd");
    assert_eq!(board.at(3).rows(), ["Other codex:a: TurnStopped codex"]);

    let lines = [
        json!({ "type": "session_meta", "payload": { "id": "a" } }),
        json!({ "type": "event_msg", "payload": { "type": "task_complete", "turn_id": "t1" } }),
    ];
    fs::write(&rollout, lines.map(|line| line.to_string()).join("\n")).unwrap();
    assert_eq!(board.at(3).rows(), ["Finished codex:a: TurnEnded codex"]);
}

/// A day later: the board calls sessions stale 10 minutes after they go quiet, and ended after 12 idle hours.
#[test]
fn groups_follow_the_state_now_and_a_question_stays_open_after_a_day() {
    let board = Board::new();
    let sessions = ["asks", "works", "ends", "b", "d", "n"];
    for (n, id) in sessions.into_iter().enumerate() {
        let key = format!("claude:{id}");
        board.task(&format!("KAN-{}", n + 1), &[&key]);
        board.event(2, &key, "UserPromptSubmit");
    }
    board.ask(3, "claude:asks", "Install browsers");
    board.event(4, "claude:ends", "Stop");
    board.op(5, "KAN-4", "block", "Need a key", Some("agent"));
    board.event(6, "claude:b", "Stop");
    board.op(7, "KAN-5", "done", "", Some("agent"));
    board.event(8, "claude:d", "SessionEnd");
    board.event(9, "claude:n", "SessionEnd");
    board.op(10, "KAN-6", "note", "Half way", Some("agent"));

    assert_eq!(
        board.at(11).rows(),
        [
            "NeedsYou KAN-4: TurnEnded claude | Blocked Need a key",
            "NeedsYou KAN-1: SessionWaiting claude Install browsers",
            "Finished KAN-5: TurnStopped claude | Done",
            "Finished KAN-3: TurnEnded claude",
            "Working KAN-2: SessionWorking claude",
            "Other KAN-6: Noted Half way | TurnStopped claude",
        ]
    );
    let after_a_day = board.at(24 * 60).rows();
    assert_eq!(
        after_a_day,
        [
            "NeedsYou KAN-4: TurnEnded claude | Blocked Need a key",
            "NeedsYou KAN-1: SessionWaiting claude Install browsers",
            "Finished KAN-5: TurnStopped claude | Done",
            "Finished KAN-3: TurnEnded claude",
            "Other KAN-6: Noted Half way | TurnStopped claude",
            "Other KAN-2: SessionWorking claude",
        ]
    );
}

#[test]
fn the_newest_session_decides_whether_an_idle_task_finished() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a", "codex:b"]);
    for key in ["claude:a", "codex:b"] {
        board.event(2, key, "UserPromptSubmit");
    }
    board.event(3, "claude:a", "Stop");
    board.event(4, "codex:b", "SessionEnd");
    assert_eq!(
        board.at(4).rows(),
        ["Other KAN-1: TurnStopped codex | TurnEnded claude"]
    );

    board.event(5, "claude:a", "UserPromptSubmit");
    board.event(6, "claude:a", "Stop");
    assert_eq!(
        board.at(6).rows(),
        ["Finished KAN-1: TurnEnded claude | TurnStopped codex"]
    );
}

#[test]
fn tasks_come_before_sessions_without_one_and_the_newest_change_first() {
    let board = Board::new();
    for (minute, key) in [
        (2, "codex:a"),
        (3, "codex:b"),
        (4, "codex:c"),
        (5, "codex:d"),
    ] {
        board.event(minute, key, "UserPromptSubmit");
    }
    board.task("KAN-1", &["codex:a"]);
    board.task("KAN-2", &["codex:b"]);
    let subjects: Vec<_> = board
        .at(6)
        .entries()
        .into_iter()
        .map(|e| e.subject)
        .collect();
    assert_eq!(
        subjects,
        [
            task("KAN-2"),
            task("KAN-1"),
            session("codex:d"),
            session("codex:c")
        ]
    );
}

#[test]
fn a_task_you_archived_is_gone_and_one_that_kanban_archived_stays_until_you_see_it() {
    let board = Board::new();
    for (id, by) in [
        ("KAN-1", Some("user")),
        ("KAN-2", Some("auto")),
        ("KAN-3", None),
    ] {
        board.task(id, &[]);
        board.op(2, id, "done", "", Some("agent"));
        board.op(3, id, "archive", "", by);
    }
    assert_eq!(board.at(4).rows(), ["Finished KAN-2: Done"]);

    board.op(5, "KAN-1", "unarchive", "", Some("user"));
    board.op(6, "KAN-2", "unarchive", "", Some("user"));
    board.op(7, "KAN-2", "archive", "", Some("user"));
    assert_eq!(
        board.at(8).rows(),
        ["Finished KAN-1: Done"],
        "the latest archive decides"
    );

    board.visit(&task("KAN-3"), 9);
    board.op(10, "KAN-3", "unarchive", "", Some("user"));
    assert_eq!(
        board.at(11).rows(),
        ["Finished KAN-1: Done"],
        "an archived task that you opened is seen"
    );
}

#[test]
fn dismissed_sessions_are_left_out_and_their_pages_still_mark_them() {
    let board = Board::new();
    for key in ["codex:a", "codex:b"] {
        board.event(2, key, "UserPromptSubmit");
        board.event(3, key, "Stop");
    }
    let dismissal = |op: &str, key: &str| {
        let line = json!({ "ts_ms": START, "op": op, "session": key, "by": "user" });
        board.append(TASKS_FILE, &line);
    };
    dismissal("dismiss", "codex:a");
    assert_eq!(board.at(4).rows(), ["Finished codex:b: TurnEnded codex"]);

    board.visit(&session("codex:a"), 4);
    board.visit(&session("codex:b"), 4);
    dismissal("undismiss", "codex:a");
    assert!(board.at(5).rows().is_empty());
}

#[test]
fn seeing_a_session_on_its_page_or_on_its_tasks_page_is_enough() {
    let board = Board::new();
    board.event(2, "codex:a", "UserPromptSubmit");
    board.event(3, "codex:a", "Stop");
    board.visit(&session("codex:a"), 4);
    board.task("KAN-1", &["codex:a"]);
    assert!(
        board.at(5).rows().is_empty(),
        "filing it under a task does not bring it back"
    );

    board.event(6, "codex:a", "UserPromptSubmit");
    board.visit(&task("KAN-1"), 6);
    board.append(
        TASKS_FILE,
        &json!({ "ts_ms": START + 7 * MIN, "op": "release", "session": "codex:a", "by": "user" }),
    );
    assert!(
        board.at(7).rows().is_empty(),
        "leaving the task does not bring it back"
    );
}

#[test]
fn a_session_you_never_saw_is_new_under_a_task_you_saw_until_you_open_either() {
    for page in [session("codex:a"), task("KAN-1")] {
        let board = Board::new();
        board.task("KAN-1", &[]);
        board.event(2, "codex:a", "UserPromptSubmit");
        board.event(3, "codex:a", "Stop");
        board.op(4, "KAN-1", "note", "later", Some("agent"));
        board.visit(&task("KAN-1"), 4);
        board.op_from(5, "KAN-1", "claim", "", Some("user"), Some("codex:a"));
        assert_eq!(board.at(5).rows(), ["Finished KAN-1: TurnEnded codex"]);

        board.visit(&page, 6);
        assert!(board.at(6).rows().is_empty(), "{page:?}");
    }
}

/// The hook and `kan` write their lines a moment after the time in them.
#[test]
fn a_change_written_after_the_read_is_new_even_if_what_you_saw_is_stamped_later() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a"]);
    board.event(2, "claude:a", "UserPromptSubmit");
    board.op(4, "KAN-1", "note", "first", Some("agent"));
    board.visit(&task("KAN-1"), 4);
    board.event(3, "claude:a", "Stop");
    assert_eq!(board.at(5).rows(), ["Finished KAN-1: TurnEnded claude"]);

    board.op(5, "KAN-1", "note", "second", Some("agent"));
    board.event(7, "claude:a", "UserPromptSubmit");
    board.visit(&task("KAN-1"), 7);
    board.op(6, "KAN-1", "note", "third", Some("agent"));
    assert_eq!(board.at(8).rows(), ["Working KAN-1: Noted third"]);
}

/// A branch binds a session only to an unfinished task.
#[test]
fn a_session_you_saw_on_its_task_stays_seen_when_the_task_is_done() {
    let board = Board::new();
    let kanban = Kanban::open(board.dir.path());
    let git = StaticGitResolver::default().with("/app", "/app/.git", "/app", Some("feat/a"));
    board.append(
        TASKS_FILE,
        &json!({
            "ts_ms": START, "op": "create", "task": "KAN-1", "by": "user", "repo_id": "/app/.git",
            "branch": "feat/a",
        }),
    );
    board.event(2, "codex:a", "UserPromptSubmit");
    board.event(3, "codex:a", "Stop");
    let read = |minute| {
        let logs = kanban.read_board_logs().unwrap();
        let now = START + minute * MIN;
        Reading {
            snapshot: kanban.project_board(&logs, now, &git, &|_| false),
            seen: board.store.read_or_create(now).unwrap(),
            logs,
        }
    };
    assert_eq!(read(4).rows(), ["Finished KAN-1: TurnEnded codex"]);
    board.mark(&read(4).marks(&task("KAN-1")), 4);

    kanban
        .task_op(TaskCommand::Done, "KAN-1", None, "user", START + 5 * MIN)
        .unwrap();
    let after = read(6);
    assert_eq!(after.snapshot.unassigned.len(), 1);
    assert!(after.rows().is_empty(), "{:?}", after.rows());
}

fn snooze(board: &Board, minute: u64, until: u64) {
    let line = json!({
        "ts_ms": START + minute * MIN, "op": "snooze", "task": "KAN-1", "by": "user",
        "until_ms": START + until * MIN,
    });
    board.append(TASKS_FILE, &line);
}

#[test]
fn a_snooze_that_ended_needs_you_until_you_look_at_the_task() {
    let board = Board::new();
    board.task("KAN-1", &[]);
    snooze(&board, 2, 10);
    board.op(3, "KAN-1", "note", "Half way", Some("agent"));
    board.visit(&task("KAN-1"), 4);
    assert!(board.at(9).rows().is_empty());
    assert_eq!(board.at(10).rows(), ["NeedsYou KAN-1: SnoozeEnded"]);
    assert_eq!(board.at(20).entries()[0].changed_ms, START + 10 * MIN);

    board.visit(&task("KAN-1"), 20);
    assert!(board.at(21).rows().is_empty());
    board.op(22, "KAN-1", "note", "More", Some("agent"));
    assert_eq!(
        board.at(22).rows(),
        ["Other KAN-1: Noted More"],
        "only the end that you have not seen needs you"
    );

    snooze(&board, 23, 30);
    board.visit(&task("KAN-1"), 24);
    assert_eq!(board.at(30).rows(), ["NeedsYou KAN-1: SnoozeEnded"]);
}

#[test]
fn a_snooze_you_ended_yourself_or_by_finishing_the_task_leaves_nothing() {
    for op in ["unsnooze", "done"] {
        let board = Board::new();
        board.task("KAN-1", &[]);
        snooze(&board, 2, 10);
        board.op(3, "KAN-1", op, "", Some("user"));
        assert!(board.at(11).rows().is_empty(), "{op}");
    }
}

#[test]
fn a_snoozed_task_with_news_is_listed_without_asking_for_you() {
    let board = Board::new();
    board.task("KAN-1", &["claude:a"]);
    snooze(&board, 2, 10);
    board.event(3, "claude:a", "UserPromptSubmit");
    assert_eq!(board.at(3).rows(), ["Working KAN-1: SessionWorking claude"]);
    board.ask(4, "claude:a", "Push");
    assert_eq!(
        board.at(5).rows(),
        ["Other KAN-1: SessionWaiting claude Push"]
    );
    assert_eq!(
        board.at(10).rows(),
        ["NeedsYou KAN-1: SnoozeEnded | SessionWaiting claude Push"]
    );
}

#[test]
fn seeing_the_end_of_a_snooze_hides_no_change_that_the_log_gets_later() {
    let board = Board::new();
    board.task("KAN-1", &[]);
    snooze(&board, 2, 10);
    board.visit(&task("KAN-1"), 10);
    assert_eq!(
        board.seen_file(),
        json!({
            "version": 1, "baseline_ms": START, "tasks": {}, "sessions": {},
            "snoozes": { "KAN-1": START + 10 * MIN },
        })
    );
    for minute in [9, 10] {
        board.op(minute, "KAN-1", "note", "late", Some("agent"));
    }
    assert_eq!(
        board.at(11).rows(),
        ["Other KAN-1: Noted late | Noted late"]
    );
}

#[test]
fn a_change_between_the_read_and_the_mark_stays_new() {
    let board = Board::new();
    board.task("KAN-1", &["codex:a"]);
    board.event(2, "codex:a", "UserPromptSubmit");
    board.event(2, "codex:b", "UserPromptSubmit");
    let shown = board.at(3);
    assert_eq!(shown.rows().len(), 2);

    board.ask(4, "codex:a", "Push");
    board.event(4, "codex:b", "Stop");
    let marks: Vec<_> = shown.entries().into_iter().flat_map(|e| e.marks).collect();
    board.mark(&marks, 5);
    assert_eq!(
        board.at(5).rows(),
        [
            "NeedsYou KAN-1: SessionWaiting codex Push",
            "Finished codex:b: TurnEnded codex"
        ]
    );
}

#[test]
fn seen_times_only_grow_and_nothing_new_writes_nothing() {
    let board = Board::new();
    board.task("KAN-1", &["codex:a"]);
    board.event(2, "codex:a", "UserPromptSubmit");
    let old = board.at(2).marks(&task("KAN-1"));
    board.op(2, "KAN-1", "note", "Half way", Some("agent"));
    board.event(3, "codex:a", "Stop");
    board.visit(&task("KAN-1"), 3);
    let written = board.seen_file();
    assert_eq!(
        written,
        json!({
            "version": 1, "baseline_ms": START, "tasks": { "KAN-1": START + 2 * MIN },
            "sessions": { "codex:a": START + 3 * MIN },
        })
    );

    board.mark(&old, 4);
    assert_eq!(board.seen_file(), written);
    assert!(board.at(4).marks(&task("KAN-1")).is_empty());

    let path = board.dir.path().join(SEEN_FILE);
    let mut spaced = fs::read(&path).unwrap();
    spaced.push(b'\n');
    fs::write(&path, &spaced).unwrap();
    board.visit(&task("KAN-1"), 5);
    board.mark(&old, 5);
    assert_eq!(fs::read(&path).unwrap(), spaced, "the file was rewritten");
}

#[test]
fn a_write_drops_the_sessions_that_left_the_logs() {
    let board = Board::new();
    board.event(2, "codex:gone", "UserPromptSubmit");
    board.visit(&session("codex:gone"), 2);
    fs::remove_file(board.dir.path().join(EVENTS_FILE)).unwrap();
    board.event(3, "codex:new", "UserPromptSubmit");
    board.visit(&session("codex:new"), 3);
    assert_eq!(
        board.seen_file()["sessions"],
        json!({ "codex:new": START + 3 * MIN })
    );
}

#[test]
fn a_missing_or_damaged_file_starts_over_from_now() {
    let board = Board::new();
    let path = board.dir.path().join(SEEN_FILE);
    board.event(2, "codex:a", "UserPromptSubmit");
    assert_eq!(board.at(3).rows().len(), 1);
    for damaged in [
        None,
        Some("{"),
        Some(""),
        Some("[]"),
        Some(r#"{"version":1,"baseline_ms":1}"#),
        Some(r#"{"version":0,"baseline_ms":1,"tasks":{},"sessions":{}}"#),
        Some(r#"{"version":"2"}"#),
    ] {
        match damaged {
            Some(text) => fs::write(&path, text).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }
        assert!(board.at(3).rows().is_empty(), "{damaged:?}");
        assert_eq!(
            board.seen_file()["baseline_ms"],
            json!(START + 3 * MIN),
            "{damaged:?}"
        );
    }
    board.event(4, "codex:a", "Stop");
    assert_eq!(board.at(4).rows(), ["Finished codex:a: TurnEnded codex"]);
}

#[test]
fn a_file_from_a_newer_version_is_left_alone() {
    let board = Board::new();
    let path = board.dir.path().join(SEEN_FILE);
    board.event(2, "codex:a", "UserPromptSubmit");
    let marks = board.at(3).marks(&session("codex:a"));
    let newer = r#"{"version":2,"seen":"differently"}"#;
    fs::write(&path, newer).unwrap();

    let now = START + 3 * MIN;
    let logs = Kanban::open(board.dir.path()).read_board_logs().unwrap();
    for result in [
        board.store.read_or_create(now).map(|_| ()),
        board.store.mark(&marks, &logs, now),
    ] {
        assert!(matches!(result, Err(BoardError::Unavailable(_))));
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn a_write_leaves_no_other_file_even_after_one_that_was_cut_short() {
    let board = Board::new();
    board.event(2, "codex:a", "UserPromptSubmit");
    let staged = board.dir.path().join(format!("{SEEN_FILE}.kanban-tmp"));
    fs::write(&staged, "{").unwrap();
    board.visit(&session("codex:a"), 2);
    assert!(board.at(2).rows().is_empty());
    assert!(!staged.exists());
}

#[test]
fn a_missing_data_directory_stays_missing() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("data");
    let store = SeenStore::new(&missing);
    let seen = store.read_or_create(START).unwrap();
    assert_eq!(
        store.read_or_create(START + MIN).unwrap(),
        seen,
        "a baseline that moved on would be a change to publish on every look"
    );
    assert!(!missing.exists());
}

#[test]
fn kan_never_writes_what_you_have_seen() {
    let dir = tempfile::tempdir().unwrap();
    let kanban = Kanban::open(dir.path());
    let id = kanban
        .create_task("Title", "agent", None, None, START)
        .unwrap();
    kanban.snapshot(START + HOUR).unwrap();
    kanban.task_detail(&id, START + HOUR).unwrap();
    assert!(!dir.path().join(SEEN_FILE).exists());
}
