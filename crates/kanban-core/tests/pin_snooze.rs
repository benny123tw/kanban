use std::fs;

use kanban_core::paths::EVENTS_FILE;
use kanban_core::task::{fold_tasks, parse_task_ops};
use kanban_core::{
    new_notifications, BoardError, BoardSnapshot, ClaimTarget, Kanban, NoGit, TaskCommand,
    TaskDetail, TaskRollup, TaskStatus,
};
use serde_json::{json, Value};
use tempfile::TempDir;

const MIN: u64 = 60_000;
/// The minute at which the snoozes here end.
const END: u64 = 100;

struct Board {
    dir: TempDir,
    kanban: Kanban,
}

impl Board {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let kanban = Kanban::open(dir.path());
        Self { dir, kanban }
    }

    fn task(&self, title: &str) -> String {
        self.kanban
            .create_task(title, "user", None, None, MIN)
            .unwrap()
    }

    fn write(&self, command: TaskCommand<'_>, id: &str, minute: u64) -> Result<String, BoardError> {
        self.kanban.task_op(command, id, None, "user", minute * MIN)
    }

    /// A Claude session that asks for something, on a task that claimed it.
    fn ask(&self, minute: u64, id: &str, session: &str) {
        let key = format!("claude:{session}");
        let claim = ClaimTarget::Existing(id.to_owned());
        self.kanban.claim(&key, claim, None, MIN).unwrap();
        self.event(minute, session, "UserPromptSubmit");
        self.event(minute, session, "PermissionRequest");
    }

    fn event(&self, minute: u64, session: &str, event: &str) {
        self.event_with(minute, session, event, json!({}));
    }

    fn event_with(&self, minute: u64, session: &str, event: &str, detail: Value) {
        let path = self.dir.path().join(EVENTS_FILE);
        let line = json!({
            "ts_ms": minute * MIN, "agent": "claude", "session_id": session, "event": event, "detail": detail,
        });
        let log = fs::read_to_string(&path).unwrap_or_default();
        fs::write(path, format!("{log}{line}\n")).unwrap();
    }

    fn at_ms(&self, now_ms: u64) -> BoardSnapshot {
        self.kanban
            .snapshot_with(now_ms, &NoGit, &|_| false)
            .unwrap()
    }

    fn at(&self, minute: u64) -> BoardSnapshot {
        self.at_ms(minute * MIN)
    }

    fn detail(&self, id: &str, minute: u64) -> TaskDetail {
        self.kanban
            .task_detail_with(id, minute * MIN, &NoGit, &|_| false)
            .unwrap()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.kanban.store().path()).unwrap()
    }
}

fn fresh(before: &BoardSnapshot, after: &BoardSnapshot) -> Vec<String> {
    let ids = new_notifications(Some(before), after);
    ids.into_iter().map(|n| n.id).collect()
}

fn notified(snapshot: &BoardSnapshot) -> Vec<String> {
    let ids = snapshot.notifications().into_iter();
    ids.map(|n| n.id).collect()
}

fn reminders(snapshot: &BoardSnapshot) -> Vec<(String, u64)> {
    let reminders = snapshot.reminders().into_iter();
    reminders.map(|r| (r.id, r.due_ms / MIN)).collect()
}

const EVERY_COMMAND: [TaskCommand; 4] = [
    TaskCommand::Pin,
    TaskCommand::Snooze(END * MIN),
    TaskCommand::Unpin,
    TaskCommand::Unsnooze,
];

#[test]
fn the_log_has_one_line_for_each_thing_you_said() {
    let board = Board::new();
    let id = board.task("Title");
    for command in EVERY_COMMAND {
        assert_eq!(board.write(command, "kan-1", 2).unwrap(), id);
    }
    let line = |op: &str| json!({"v": 1, "ts_ms": 2 * MIN, "op": op, "task": id, "by": "user"});
    let mut snooze = line("snooze");
    snooze["until_ms"] = json!(END * MIN);
    let written: Vec<Value> = board
        .log()
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        written,
        [line("pin"), snooze, line("unpin"), line("unsnooze")]
    );
}

#[test]
fn an_agent_can_neither_pin_nor_snooze() {
    let board = Board::new();
    let id = board.task("Title");
    board.write(TaskCommand::Pin, &id, 2).unwrap();
    board.write(TaskCommand::Snooze(END * MIN), &id, 2).unwrap();
    let log = board.log();
    for command in EVERY_COMMAND {
        for (session, by) in [
            (Some("claude:a"), "user"),
            (None, "agent"),
            (Some("claude:a"), "agent"),
        ] {
            let refused = board.kanban.task_op(command, &id, session, by, 3 * MIN);
            assert!(
                matches!(refused, Err(BoardError::Invalid(message))
                    if message == "pins and snoozes come from you, not an agent session"),
                "{command:?} {session:?} {by}"
            );
        }
    }
    assert_eq!(board.log(), log);
}

#[test]
fn what_is_already_so_writes_nothing_and_a_new_snooze_replaces_the_old_one() {
    let board = Board::new();
    let id = board.task("Title");
    let writes = |command, minute| {
        let before = board.log().lines().count();
        board.write(command, &id, minute).unwrap();
        board.log().lines().count() - before
    };
    assert_eq!(writes(TaskCommand::Unpin, 2), 0);
    assert_eq!(writes(TaskCommand::Unsnooze, 2), 0);
    assert_eq!(writes(TaskCommand::Pin, 2), 1);
    assert_eq!(writes(TaskCommand::Pin, 3), 0);
    assert_eq!(writes(TaskCommand::Snooze(20 * MIN), 3), 1);
    assert_eq!(writes(TaskCommand::Snooze(END * MIN), 3), 1);
    assert_eq!(writes(TaskCommand::Snooze(END * MIN), 4), 0);
    let task = &board.at(50).tasks[0];
    assert!(task.pinned);
    assert_eq!(task.snoozed_until_ms, Some(END * MIN));

    assert_eq!(
        writes(TaskCommand::Unsnooze, END),
        0,
        "it has ended by itself"
    );
    assert_eq!(writes(TaskCommand::Unpin, END), 1);
    assert!(!board.at(END).tasks[0].pinned);
}

#[test]
fn a_snooze_needs_a_time_in_the_future() {
    let board = Board::new();
    let id = board.task("Title");
    let log = board.log();
    let snooze = |until_ms| {
        let command = TaskCommand::Snooze(until_ms);
        board.kanban.task_op(command, &id, None, "user", END * MIN)
    };
    for past in [0, END * MIN - 1, END * MIN] {
        assert!(matches!(snooze(past), Err(BoardError::Invalid(message))
            if message.contains("already passed")));
    }
    assert_eq!(board.log(), log);
    snooze(END * MIN + 1).unwrap();
}

#[test]
fn only_an_unfinished_task_is_pinned_or_snoozed_and_reopening_brings_neither_back() {
    let board = Board::new();
    let id = board.task("Title");
    board.write(TaskCommand::Pin, &id, 2).unwrap();
    board.write(TaskCommand::Snooze(END * MIN), &id, 2).unwrap();
    board.write(TaskCommand::Done, &id, 3).unwrap();
    let log = board.log();
    for command in [TaskCommand::Pin, TaskCommand::Snooze(END * MIN)] {
        assert!(
            matches!(board.write(command, &id, 4), Err(BoardError::Invalid(message))
            if message == "KAN-1 is done. Only an unfinished task can be pinned or snoozed.")
        );
    }
    for command in [TaskCommand::Unpin, TaskCommand::Unsnooze] {
        board.write(command, &id, 4).unwrap();
    }
    assert_eq!(board.log(), log);

    let clear = |minute| {
        let snapshot = board.at(minute);
        let task = &snapshot.tasks[0];
        assert!(!task.pinned);
        assert_eq!((task.snoozed_until_ms, task.snooze_ended_ms), (None, None));
        assert!(snapshot.reminders().is_empty());
    };
    clear(4);
    board.write(TaskCommand::Reopen, &id, 5).unwrap();
    clear(6);
    clear(END + 1);
}

#[test]
fn replay_ignores_lines_that_core_would_not_have_written() {
    let (ops, bad) = parse_task_ops(
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"pin","task":"KAN-9"}
{"ts_ms":2,"op":"snooze","task":"KAN-1"}
{"ts_ms":3,"op":"done","task":"KAN-1"}
{"ts_ms":4,"op":"pin","task":"KAN-1"}
{"ts_ms":4,"op":"snooze","task":"KAN-1","until_ms":9}
{"ts_ms":5,"op":"reopen","task":"KAN-1"}"#,
    );
    assert_eq!(bad, 0);
    let ledger = fold_tasks(&ops);
    let task = ledger.get("KAN-1").unwrap();
    assert_eq!(task.status, TaskStatus::Open);
    assert!(!task.pinned);
    assert_eq!(task.snooze_until_ms, None);
}

#[test]
fn pinning_and_snoozing_are_not_work_on_the_task() {
    let board = Board::new();
    let id = board.task("Title");
    board.ask(2, &id, "a");
    let note = TaskCommand::Note("Use port 8080");
    board.write(note, &id, 3).unwrap();
    board
        .write(TaskCommand::NextStep("Ship it"), &id, 4)
        .unwrap();
    let mut before = board.detail(&id, 8);
    for command in EVERY_COMMAND {
        board.write(command, &id, 7).unwrap();
        let mut after = board.detail(&id, 8);
        for detail in [&mut before, &mut after] {
            detail.task.pinned = false;
            detail.task.snoozed_until_ms = None;
        }
        assert_eq!(after, before, "{command:?}");
    }
    assert_eq!(before.task.updated_ms, 4 * MIN);
    assert_eq!(before.task.activity.len(), 3);
}

#[test]
fn a_snoozed_task_keeps_its_state_and_asks_for_nothing_until_the_time_comes() {
    let board = Board::new();
    let waiting = board.task("Waiting");
    let blocked = board.task("Blocked");
    let awake = board.task("Awake");
    board.ask(95, &waiting, "a");
    board
        .write(TaskCommand::Block("No key"), &blocked, 95)
        .unwrap();
    board
        .write(TaskCommand::Block("No key"), &awake, 95)
        .unwrap();
    for id in [&waiting, &blocked] {
        board.write(TaskCommand::Snooze(END * MIN), id, 96).unwrap();
    }

    let last = board.at_ms(END * MIN - 1);
    assert_eq!(last.next_snooze_end(), Some(END * MIN));
    let rollups: Vec<_> = last.tasks.iter().map(|t| (&*t.id, t.rollup)).collect();
    assert!(rollups.contains(&("KAN-1", TaskRollup::NeedsYou)));
    assert!(rollups.contains(&("KAN-2", TaskRollup::Blocked)));
    assert_eq!(notified(&last), ["task-blocked:KAN-3"]);

    let ended = board.at(END);
    assert_eq!(ended.next_snooze_end(), None);
    assert!(ended.tasks.iter().all(|t| t.snoozed_until_ms.is_none()));
    assert_eq!(
        notified(&ended),
        [
            "needs-input:claude:a",
            "task-blocked:KAN-2",
            "task-blocked:KAN-3"
        ]
    );
}

#[test]
fn a_question_from_during_the_snooze_does_not_notify_when_the_snooze_ends() {
    let board = Board::new();
    let id = board.task("Title");
    board
        .write(TaskCommand::Snooze(END * MIN), &id, 90)
        .unwrap();
    let before = board.at(94);
    board.ask(95, &id, "a");
    board.write(TaskCommand::Block("No key"), &id, 95).unwrap();
    let during = board.at(96);
    assert!(fresh(&before, &during).is_empty());

    let ended = board.at(END);
    assert_eq!(ended.notifications().len(), 2);
    assert!(fresh(&during, &ended).is_empty());
    assert!(
        fresh(&before, &ended).is_empty(),
        "also when the end arrives together with the question"
    );

    board.ask(END, &id, "b");
    assert_eq!(fresh(&ended, &board.at(END + 1)), ["needs-input:claude:b"]);
    assert_eq!(
        fresh(&during, &board.at(END + 1)),
        ["needs-input:claude:b"],
        "a question from the moment the snooze ended is not covered"
    );
}

/// One publication can span the end of the snooze and everything that came after it.
#[test]
fn a_snooze_that_no_board_showed_has_no_reminder_to_cover_a_question() {
    let board = Board::new();
    let id = board.task("Title");
    let before = board.at(90);
    board
        .write(TaskCommand::Snooze(END * MIN), &id, 91)
        .unwrap();
    board.ask(95, &id, "a");
    assert_eq!(fresh(&before, &board.at(END)), ["needs-input:claude:a"]);

    let asked = board.at(END);
    board
        .write(TaskCommand::Snooze((END + 2) * MIN), &id, END + 1)
        .unwrap();
    assert!(
        fresh(&asked, &board.at(END + 2)).is_empty(),
        "the question was there before"
    );
}

#[test]
fn what_began_after_the_end_notifies_although_the_same_kind_was_open_before() {
    let board = Board::new();
    let id = board.task("Title");
    board
        .write(TaskCommand::Snooze(END * MIN), &id, 90)
        .unwrap();
    board.ask(95, &id, "a");
    board.write(TaskCommand::Block("No key"), &id, 95).unwrap();
    let during = board.at(96);
    let renew = |minute: u64| {
        board.event(minute, "a", "PostToolUse");
        board.event(minute, "a", "PermissionRequest");
        board.write(TaskCommand::Unblock, &id, minute).unwrap();
        board
            .write(TaskCommand::Block("No key"), &id, minute)
            .unwrap();
    };

    renew(97);
    assert!(fresh(&during, &board.at(END)).is_empty());

    renew(END);
    let ended = board.at(END);
    assert_eq!(
        fresh(&during, &ended),
        ["task-blocked:KAN-1", "needs-input:claude:a"]
    );
    assert!(fresh(&ended, &board.at(END + 1)).is_empty(), "only once");
}

#[test]
fn asking_again_after_the_end_for_the_same_reason_is_not_new() {
    let board = Board::new();
    let id = board.task("Title");
    board
        .write(TaskCommand::Snooze(END * MIN), &id, 90)
        .unwrap();
    board.ask(94, &id, "a");
    let call = |id: &str| json!({"tool_name": "Bash", "tool_use_id": id});
    board.event_with(94, "a", "PermissionRequest", call("asked"));
    board.write(TaskCommand::Block("No key"), &id, 95).unwrap();
    let during = board.at(96);

    let reminder = json!({"notification_type": "permission_prompt", "message": "Claude needs you"});
    board.event_with(END + 1, "a", "Notification", reminder);
    board.event_with(END + 2, "a", "PostToolUse", call("another"));
    board.write(TaskCommand::Note("Waiting"), &id, END).unwrap();
    board
        .write(TaskCommand::Block("No key"), &id, END + 1)
        .unwrap();
    let after = board.at(END + 3);
    assert_eq!(after.tasks[0].sessions[0].last_event_ms, (END + 2) * MIN);
    assert_eq!(after.notifications().len(), 2);
    assert!(fresh(&during, &after).is_empty());
    assert!(!serde_json::to_string(&after)
        .unwrap()
        .contains("asking_since"));

    board
        .write(TaskCommand::Block("No network"), &id, END + 3)
        .unwrap();
    assert_eq!(
        fresh(&during, &board.at(END + 4)),
        ["task-blocked:KAN-1"],
        "another reason"
    );
}

#[test]
fn ending_a_snooze_yourself_does_not_notify_about_what_was_open() {
    let board = Board::new();
    let id = board.task("Title");
    board.ask(95, &id, "a");
    board
        .write(TaskCommand::Snooze(END * MIN), &id, 96)
        .unwrap();
    let snoozed = board.at(97);
    board.write(TaskCommand::Unsnooze, &id, 98).unwrap();
    let awake = board.at(98);
    assert_eq!(notified(&awake), ["needs-input:claude:a"]);
    assert!(fresh(&snoozed, &awake).is_empty());
}

#[test]
fn a_reminder_stays_due_after_its_time_until_the_task_is_done_or_snoozed_again() {
    let board = Board::new();
    let quiet = board.task("Quiet task");
    board.task("Never snoozed");
    assert!(board.at(2).reminders().is_empty());
    board
        .write(TaskCommand::Snooze(END * MIN), &quiet, 2)
        .unwrap();
    let reminder = &board.at(3).reminders()[0];
    assert_eq!(
        (&*reminder.title, &*reminder.body, &*reminder.task_id),
        ("Reminder: KAN-1", "Quiet task", "KAN-1")
    );
    for minute in [3, END, 10 * END] {
        assert_eq!(
            reminders(&board.at(minute)),
            [("reminder:KAN-1".to_owned(), END)]
        );
    }

    board
        .write(TaskCommand::Snooze(200 * MIN), &quiet, END + 1)
        .unwrap();
    assert_eq!(
        reminders(&board.at(END + 1)),
        [("reminder:KAN-1".to_owned(), 200)]
    );
    board.write(TaskCommand::Unsnooze, &quiet, 102).unwrap();
    assert!(board.at(103).reminders().is_empty());
    assert!(board.at(300).reminders().is_empty());

    board
        .write(TaskCommand::Snooze(400 * MIN), &quiet, 300)
        .unwrap();
    board.write(TaskCommand::Done, &quiet, 401).unwrap();
    assert!(board.at(402).reminders().is_empty());
}

#[test]
fn pinned_tasks_lead_their_state_and_keep_the_order_by_update_among_them() {
    let board = Board::new();
    for title in ["1", "2", "3", "4", "5"] {
        board.task(title);
    }
    let note = TaskCommand::Note("x");
    for (minute, id) in [(2, "KAN-3"), (3, "KAN-1"), (4, "KAN-2"), (5, "KAN-4")] {
        board.write(note, id, minute).unwrap();
    }
    board.write(TaskCommand::Block("x"), "KAN-5", 6).unwrap();
    let order = |minute| -> Vec<String> {
        let tasks = board.at(minute).tasks;
        tasks.into_iter().map(|task| task.id).collect()
    };
    assert_eq!(order(7), ["KAN-5", "KAN-4", "KAN-2", "KAN-1", "KAN-3"]);
    board.write(TaskCommand::Pin, "KAN-3", 7).unwrap();
    board.write(TaskCommand::Pin, "KAN-1", 8).unwrap();
    assert_eq!(
        order(9),
        ["KAN-5", "KAN-1", "KAN-3", "KAN-4", "KAN-2"],
        "a pin does not move a task out of its state"
    );
}
