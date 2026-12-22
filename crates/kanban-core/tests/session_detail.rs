use kanban_core::{
    BoardError, Kanban, NextStep, NextStepSource, NoGit, RecapPolicy, SessionDetail,
    TimelineEntryKind::{self, *},
};
use serde_json::{json, Value};

const NOW: u64 = 1_000;
const LOOSE: &str = "claude:loose";

fn event(agent: &str, id: &str, name: &str, ts: u64, detail: Value) -> Value {
    json!({"agent": agent, "session_id": id, "event": name, "ts_ms": ts, "detail": detail})
}

fn board(events: &[Value], ops: &[Value]) -> (tempfile::TempDir, Kanban) {
    let dir = tempfile::tempdir().unwrap();
    for (file, lines) in [("events.jsonl", events), ("tasks.jsonl", ops)] {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(dir.path().join(file), text).unwrap();
    }
    let board = Kanban::open(dir.path());
    (dir, board)
}

/// Two sessions whose events interleave, so a timeline that mixes them up is visible.
fn events() -> Vec<Value> {
    let titled = json!({"session_title": "Fix login"});
    let asks = json!({"tool_name": "Bash", "tool_use_id": "t1"});
    vec![
        event("claude", "loose", "SessionStart", 10, titled),
        event("codex", "other", "SessionStart", 15, json!({})),
        event(
            "claude",
            "loose",
            "UserPromptSubmit",
            20,
            json!({"prompt": "Fix the login redirect"}),
        ),
        event("claude", "loose", "PermissionRequest", 30, asks.clone()),
        event("codex", "other", "UserPromptSubmit", 30, json!({})),
        event("claude", "loose", "PostToolUse", 35, asks),
        event(
            "claude",
            "loose",
            "Stop",
            40,
            json!({"last_message": "Done for now.\nNEXT:  Run the suite "}),
        ),
        event("claude", "loose", "SessionEnd", 50, json!({})),
    ]
}

fn try_read(board: &Kanban, key: &str) -> Result<SessionDetail, BoardError> {
    let logs = board.read_board_logs()?;
    let snapshot = board.project_board(&logs, NOW, &NoGit, &|_| false);
    logs.session_detail(&snapshot, key, board.recaps())
}

fn read(board: &Kanban, key: &str) -> SessionDetail {
    try_read(board, key).unwrap()
}

fn rows(detail: &SessionDetail) -> Vec<(u64, TimelineEntryKind, Option<&str>)> {
    detail
        .timeline
        .iter()
        .map(|row| (row.ts_ms, row.kind, row.text.as_deref()))
        .collect()
}

const LOOSE_ROWS: [(u64, TimelineEntryKind, Option<&str>); 6] = [
    (10, SessionStarted, Some("Fix login")),
    (20, SessionWorking, None),
    (30, SessionNeedsInput, Some("PermissionRequest: Bash")),
    (35, SessionWorking, None),
    (40, SessionIdle, None),
    (50, SessionEnded, Some("Fix login")),
];

#[test]
fn a_session_without_a_task_shows_its_prompt_next_step_and_only_its_own_activity() {
    let (_dir, board) = board(&events(), &[]);
    let detail = read(&board, LOOSE);

    assert_eq!(detail.now_ms, NOW);
    assert_eq!(detail.session.key, LOOSE);
    assert_eq!(detail.session.title, "Fix login");
    assert_eq!(
        detail.session.intent.as_deref(),
        Some("Fix the login redirect")
    );
    assert_eq!(detail.session.task_id, None);
    assert_eq!(
        detail.next_step,
        Some(NextStep {
            text: "Run the suite".into(),
            source: NextStepSource::SessionTurn,
            session_key: Some(LOOSE.into()),
            agent: Some("claude".into()),
            ts_ms: 40,
        })
    );
    assert_eq!(rows(&detail), LOOSE_ROWS);
    for row in &detail.timeline {
        assert_eq!(row.session_key.as_deref(), Some(LOOSE));
        assert_eq!(row.agent.as_deref(), Some("claude"));
        assert_eq!(row.by, None);
    }
    assert_eq!(
        rows(&read(&board, "codex:other")),
        [
            (15, SessionStarted, Some("(untitled)")),
            (30, SessionWorking, None)
        ]
    );
}

#[test]
fn an_assigned_session_names_its_task_and_leaves_the_task_ops_to_the_task() {
    let (_dir, board) = board(
        &events(),
        &[
            json!({"ts_ms": 1, "op": "create", "task": "KAN-1", "text": "Login"}),
            json!({"ts_ms": 12, "op": "claim", "task": "KAN-1", "session": LOOSE}),
            json!({"ts_ms": 45, "op": "note", "task": "KAN-1", "session": LOOSE, "text": "A note"}),
        ],
    );
    let detail = read(&board, LOOSE);
    assert_eq!(detail.session.task_id.as_deref(), Some("KAN-1"));
    assert_eq!(rows(&detail), LOOSE_ROWS);

    let task = board
        .task_detail_with("KAN-1", NOW, &NoGit, &|_| false)
        .unwrap();
    assert_eq!(
        task.timeline.iter().map(|row| row.kind).collect::<Vec<_>>(),
        [
            Created,
            SessionStarted,
            Claimed,
            SessionWorking,
            SessionNeedsInput,
            SessionWorking,
            SessionIdle,
            Note,
            SessionEnded
        ]
    );
    let session_rows: Vec<_> = task
        .timeline
        .into_iter()
        .filter(|row| !matches!(row.kind, Created | Claimed | Note))
        .collect();
    assert_eq!(session_rows, detail.timeline);
}

#[test]
fn a_dismissed_session_still_has_a_detail() {
    let (_dir, board) = board(&events(), &[]);
    board
        .dismiss_sessions_with(&[LOOSE.into()], "user", 100, &NoGit)
        .unwrap();
    let detail = read(&board, LOOSE);
    assert_eq!(detail.session.key, LOOSE);
    assert_eq!(detail.session.task_id, None);
    assert!(detail.dismissed);
    assert_eq!(rows(&detail), LOOSE_ROWS);

    board
        .undismiss_sessions(&[LOOSE.into()], "user", 101)
        .unwrap();
    assert!(!read(&board, LOOSE).dismissed);
}

#[test]
fn a_blank_or_finished_next_line_leaves_no_next_step() {
    for (message, expected) in [
        ("NEXT: done", None),
        ("NEXT:   ", None),
        ("No marker", None),
        ("NEXT: Ship it", Some("Ship it")),
    ] {
        let stop = event("claude", "s", "Stop", 20, json!({"last_message": message}));
        let (_dir, board) = board(&[stop], &[]);
        let next = read(&board, "claude:s").next_step;
        assert_eq!(
            next.as_ref().map(|n| n.text.as_str()),
            expected,
            "{message}"
        );
    }
}

#[test]
fn the_recap_comes_from_the_agents_file_only_when_the_policy_reads_it() {
    let (dir, board) = board(&[], &[]);
    let transcript = dir.path().join("t.jsonl");
    let away = json!({"type": "system", "subtype": "away_summary", "content": "Fixed the redirect.",
        "timestamp": "2026-12-12T08:00:00Z"});
    std::fs::write(&transcript, format!("{away}\n")).unwrap();
    let mut start = event("claude", "loose", "SessionStart", 10, json!({}));
    start["transcript_path"] = json!(transcript);
    let other = event("claude", "bare", "SessionStart", 11, json!({}));
    std::fs::write(
        dir.path().join("events.jsonl"),
        format!("{start}\n{other}\n"),
    )
    .unwrap();

    let recap = read(&board, LOOSE).recap.unwrap();
    assert_eq!(recap.text, "Fixed the redirect.");
    assert_eq!(recap.session_key, LOOSE);
    assert_eq!(
        read(&board, "claude:bare").recap,
        None,
        "another session's recap is not borrowed"
    );
    assert_eq!(
        read(&board.with_recaps(RecapPolicy::Off), LOOSE).recap,
        None
    );
}

#[test]
fn an_unknown_session_is_not_found() {
    let (_dir, board) = board(&events(), &[]);
    assert!(matches!(
        try_read(&board, "claude:gone"),
        Err(BoardError::NotFound(message)) if message == "session claude:gone"
    ));
}
