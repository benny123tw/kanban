use super::*;
use TimelineEntryKind::*;

const NOW: u64 = 1_000;

fn logs(events: &str, ops: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(paths::EVENTS_FILE), events).unwrap();
    std::fs::write(dir.path().join(paths::TASKS_FILE), ops).unwrap();
    dir
}

fn read_detail(dir: &tempfile::TempDir, id: &str) -> TaskDetail {
    Kanban::open(dir.path())
        .task_detail_with(id, NOW, &NoGit, &|_| false)
        .unwrap()
}

fn kinds(detail: &TaskDetail) -> Vec<TimelineEntryKind> {
    detail.timeline.iter().map(|row| row.kind).collect()
}

#[test]
fn release_uses_its_named_task_or_the_previous_claim_in_log_order() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"moved","event":"SessionStart"}
{"ts_ms":11,"agent":"codex","session_id":"orphan","event":"SessionStart"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"create","task":"KAN-2"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:moved"}
{"ts_ms":30,"op":"release","task":"kan-2","session":"claude:moved","text":"Explicit release","by":"user"}
{"ts_ms":31,"op":"release","session":"claude:moved"}
{"ts_ms":32,"op":"release","session":"codex:orphan"}
{"ts_ms":70,"op":"claim","task":"kan-1","session":"codex:missing"}
{"ts_ms":60,"op":"release","session":"codex:missing","by":"agent"}"#,
    );
    let first = read_detail(&dir, "KAN-1");
    let second = read_detail(&dir, "KAN-2");
    let releases = |detail: &TaskDetail| {
        detail
            .timeline
            .iter()
            .filter(|row| row.kind == Released)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        releases(&first),
        [TimelineEntry {
            ts_ms: 60,
            kind: Released,
            text: None,
            session_key: Some("codex:missing".into()),
            agent: None,
            by: Some("agent".into()),
        }]
    );
    assert_eq!(
        releases(&second),
        [TimelineEntry {
            ts_ms: 30,
            kind: Released,
            text: Some("Explicit release".into()),
            session_key: Some("claude:moved".into()),
            agent: Some("claude".into()),
            by: Some("user".into()),
        }]
    );
    assert_eq!(
        kinds(&first),
        [Created, SessionStarted, Claimed, Released, Claimed]
    );
    assert_eq!(kinds(&second), [Created, SessionStarted, Released]);
}

#[test]
fn reassigned_session_is_historical_on_the_first_task_and_current_on_the_second() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"moved","event":"SessionStart","detail":{"session_title":"  Shared title  "}}
{"ts_ms":70,"agent":"claude","session_id":"moved","event":"SessionEnd"}
{"ts_ms":80,"agent":"claude","session_id":"moved","event":"PostToolUse"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"create","task":"KAN-2"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:moved","by":"agent"}
{"ts_ms":30,"op":"claim","task":"KAN-2","session":"claude:moved","by":"agent"}"#,
    );
    let first = read_detail(&dir, "KAN-1");
    let second = read_detail(&dir, "KAN-2");
    assert!(first.task.sessions.is_empty());
    assert_eq!(second.task.sessions[0].key, "claude:moved");
    for (detail, claimed_at) in [(first, 20), (second, 30)] {
        assert_eq!(
            kinds(&detail),
            [Created, SessionStarted, Claimed, SessionEnded]
        );
        assert_eq!(detail.timeline[1].ts_ms, 10);
        assert_eq!(detail.timeline[2].ts_ms, claimed_at);
        assert_eq!(detail.timeline[2].by.as_deref(), Some("agent"));
        assert_eq!(detail.timeline[3].ts_ms, 70);
        for row in [&detail.timeline[1], &detail.timeline[3]] {
            assert_eq!(row.session_key.as_deref(), Some("claude:moved"));
            assert_eq!(row.agent.as_deref(), Some("claude"));
            assert_eq!(row.text.as_deref(), Some("Shared title"));
            assert_eq!(row.by, None);
        }
    }
}

#[test]
fn equal_timestamps_keep_ops_in_log_order_then_session_rows_in_key_order() {
    let dir = logs(
        r#"{"ts_ms":5,"agent":"codex","session_id":"ended","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"z","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"a","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"z","event":"SessionEnd"}
{"ts_ms":20,"agent":"codex","session_id":"ended","event":"SessionEnd"}
{"ts_ms":30,"agent":"claude","session_id":"a","event":"UserPromptSubmit"}"#,
        r#"{"ts_ms":20,"op":"create","task":"KAN-1"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:z"}
{"ts_ms":20,"op":"note","task":"KAN-1","text":"First"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:a"}
{"ts_ms":20,"op":"note","task":"KAN-1","text":"Second"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"codex:ended"}
{"ts_ms":20,"op":"block","task":"KAN-1","text":"Waiting"}
{"ts_ms":20,"op":"unblock","task":"KAN-1"}
{"ts_ms":20,"op":"done","task":"KAN-1"}
{"ts_ms":20,"op":"reopen","task":"KAN-1"}"#,
    );
    let detail = read_detail(&dir, "KAN-1");
    assert_eq!(
        kinds(&detail),
        [
            SessionStarted,
            Created,
            Claimed,
            Note,
            Claimed,
            Note,
            Claimed,
            Blocked,
            Unblocked,
            Done,
            Reopened,
            SessionStarted,
            SessionStarted,
            SessionEnded,
            SessionEnded,
            SessionWorking,
        ]
    );
    assert_eq!(detail.timeline[3].text.as_deref(), Some("First"));
    assert_eq!(detail.timeline[5].text.as_deref(), Some("Second"));
    assert_eq!(
        detail.timeline[11..]
            .iter()
            .map(|row| (row.ts_ms, row.session_key.as_deref().unwrap()))
            .collect::<Vec<_>>(),
        [
            (20, "claude:a"),
            (20, "claude:z"),
            (20, "claude:z"),
            (20, "codex:ended"),
            (30, "claude:a")
        ]
    );
}

#[test]
fn a_new_task_has_no_resume_context_and_lookup_matches_ids_case_insensitively() {
    let dir = logs(
        "bad event\n",
        "{\"ts_ms\":10,\"op\":\"create\",\"task\":\"KAN-1\",\"text\":\"Plan next release\"}\nbad op\n",
    );
    let board = Kanban::open(dir.path());
    let detail = read_detail(&dir, "kan-1");
    let snapshot = board.snapshot_with(NOW, &NoGit, &|_| false).unwrap();
    assert_eq!(detail.now_ms, NOW);
    assert_eq!(&detail.task, snapshot.task("KAN-1").unwrap());
    assert_eq!(detail.resume.task_id, "KAN-1");
    assert_eq!(detail.resume.intent, None);
    assert_eq!(detail.resume.latest_note, None);
    assert_eq!(detail.resume.next_step, None);
    assert_eq!(detail.resume.branch, None);
    assert_eq!(detail.resume.worktree, None);
    assert!(detail.resume.sessions.is_empty());
    assert_eq!(kinds(&detail), [Created]);
    assert!(matches!(
        board.task_detail_with("kan-404", NOW, &NoGit, &|_| false),
        Err(BoardError::NotFound(message)) if message == "task kan-404"
    ));
}

#[test]
fn done_or_blank_next_steps_fall_back_to_the_latest_nonblank_note() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"codex","session_id":"done","event":"Stop","detail":{"last_message":"NEXT: DoNe"}}
{"ts_ms":20,"agent":"claude","session_id":"blank","event":"Stop","detail":{"last_message":"NEXT:   "}}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1","repo_id":"repo","branch":"feature/first"}
{"ts_ms":1,"op":"claim","task":"KAN-1","session":"codex:done","repo_id":"repo","branch":"feature/second"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:blank"}
{"ts_ms":40,"op":"note","task":"KAN-1","text":"first at this timestamp"}
{"ts_ms":40,"op":"note","task":"KAN-1","session":"codex:done","text":"  Check the logs  "}
{"ts_ms":30,"op":"note","task":"KAN-1","text":"appended later, but older"}
{"ts_ms":41,"op":"note","task":"KAN-1","text":"   "}
{"ts_ms":42,"op":"block","task":"KAN-1","text":"this is a block reason"}
{"ts_ms":1,"op":"create","task":"KAN-2"}
{"ts_ms":50,"op":"note","task":"KAN-2","session":"codex:done","text":"Historical note"}"#,
    );
    let detail = read_detail(&dir, "KAN-1");
    assert_eq!(
        detail.resume.latest_note,
        Some(LatestNote {
            ts_ms: 40,
            text: "  Check the logs  ".into(),
            session_key: Some("codex:done".into()),
        })
    );
    assert_eq!(
        detail.resume.next_step,
        Some(NextStep {
            text: "  Check the logs  ".into(),
            source: NextStepSource::LatestNote,
            session_key: Some("codex:done".into()),
            agent: Some("codex".into()),
            ts_ms: 40,
        })
    );
    assert_eq!(detail.resume.branch.as_deref(), Some("feature/second"));
    let historical = read_detail(&dir, "KAN-2").resume.next_step.unwrap();
    assert_eq!(historical.session_key.as_deref(), Some("codex:done"));
    assert_eq!(historical.agent, None);
}

#[test]
fn resume_prefers_the_first_usable_session_fields_and_keeps_session_order() {
    let dir = logs(
        r#"{"ts_ms":1,"agent":"claude","session_id":"blank","cwd":"/blank","event":"SessionStart"}
{"ts_ms":10,"agent":"claude","session_id":"peer","event":"UserPromptSubmit","detail":{"prompt":"Peer intent"}}
{"ts_ms":10,"agent":"codex","session_id":"writer","cwd":"/writer","event":"UserPromptSubmit","detail":{"prompt":"  Original intent  "}}
{"ts_ms":40,"agent":"claude","session_id":"peer","event":"Stop","detail":{"last_message":"NEXT: Another step"}}
{"ts_ms":45,"agent":"codex","session_id":"writer","cwd":"/writer","event":"Stop","detail":{"last_message":"NEXT:    Write docs "}}
{"ts_ms":50,"agent":"claude","session_id":"blank","cwd":"/blank","event":"Stop","detail":{"last_message":"NEXT: done"}}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1","repo_id":"repo","branch":"feature/writer"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:peer","repo_id":"repo","branch":"feature/peer"}
{"ts_ms":3,"op":"claim","task":"KAN-1","session":"claude:blank"}"#,
    );
    let git = StaticGitResolver::default()
        .with("/blank", "repo", "", Some(""))
        .with("/writer", "repo", "/writer", Some("feature/writer"));
    let detail = Kanban::open(dir.path())
        .task_detail_with("KAN-1", NOW, &git, &|_| false)
        .unwrap();

    assert_eq!(
        detail.resume.intent.as_ref().map(|i| i.text.as_str()),
        Some("  Original intent  ")
    );
    assert_eq!(detail.resume.branch.as_deref(), Some("feature/writer"));
    assert_eq!(detail.resume.worktree.as_deref(), Some("/writer"));
    assert_eq!(detail.resume.sessions, detail.task.sessions);
    assert_eq!(
        detail.resume.next_step,
        Some(NextStep {
            text: "Write docs".into(),
            source: NextStepSource::SessionTurn,
            session_key: Some("codex:writer".into()),
            agent: Some("codex".into()),
            ts_ms: 45,
        })
    );
    assert_eq!(
        detail
            .timeline
            .iter()
            .filter_map(|row| {
                (row.session_key.as_deref() == Some("codex:writer")).then_some(row.kind)
            })
            .collect::<Vec<_>>(),
        [SessionStarted, SessionWorking, SessionIdle]
    );
}

#[test]
fn next_step_age_comes_from_the_turn_that_wrote_it() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"Stop","detail":{"last_message":"NEXT: Ship it"}}
{"ts_ms":90,"agent":"claude","session_id":"s","event":"SessionEnd"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":11,"op":"claim","task":"KAN-1","session":"claude:s"}"#,
    );
    let next = read_detail(&dir, "KAN-1").resume.next_step.unwrap();
    assert_eq!(next.text, "Ship it");
    assert_eq!(next.ts_ms, 20);
}

#[test]
fn a_session_that_ends_at_its_start_time_still_shows_its_end_after_the_start() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart"}
{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionEnd"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":10,"op":"claim","task":"KAN-1","session":"claude:s"}"#,
    );
    assert_eq!(
        kinds(&read_detail(&dir, "KAN-1")),
        [Created, Claimed, SessionStarted, SessionEnded]
    );
}

#[test]
fn a_hook_after_session_end_does_not_move_the_end_row() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart"}
{"ts_ms":30,"agent":"claude","session_id":"s","event":"SessionEnd"}
{"ts_ms":90,"agent":"claude","session_id":"s","event":"PostToolUse"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":11,"op":"claim","task":"KAN-1","session":"claude:s"}"#,
    );
    let detail = read_detail(&dir, "KAN-1");
    let end = detail
        .timeline
        .iter()
        .find(|row| row.kind == SessionEnded)
        .unwrap();
    assert_eq!(end.ts_ms, 30);
    assert_eq!(
        kinds(&detail),
        [Created, SessionStarted, Claimed, SessionEnded]
    );
}

fn session_rows(detail: &TaskDetail) -> Vec<(u64, TimelineEntryKind, Option<&str>)> {
    detail
        .timeline
        .iter()
        .filter(|row| !matches!(row.kind, Created | Claimed))
        .map(|row| (row.ts_ms, row.kind, row.text.as_deref()))
        .collect()
}

const CLAIM: &str = r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:s"}"#;

#[test]
fn state_changes_become_rows_at_their_event_times() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart","detail":{"session_title":"Fix login"}}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"UserPromptSubmit","detail":{"prompt":"go"}}
{"ts_ms":30,"agent":"claude","session_id":"s","event":"PermissionRequest","detail":{"tool_name":"Bash","tool_use_id":"t1"}}
{"ts_ms":31,"agent":"claude","session_id":"s","event":"Notification","detail":{"notification_type":"permission_prompt","message":"Claude needs your permission"}}
{"ts_ms":35,"agent":"claude","session_id":"s","event":"PostToolUse","detail":{"tool_use_id":"t1"}}
{"ts_ms":40,"agent":"claude","session_id":"s","event":"Stop"}
{"ts_ms":45,"agent":"claude","session_id":"s","event":"Notification","detail":{"notification_type":"idle_prompt"}}
{"ts_ms":50,"agent":"claude","session_id":"s","event":"PostToolUse","detail":{"tool_use_id":"late"}}"#,
        CLAIM,
    );
    assert_eq!(
        session_rows(&read_detail(&dir, "KAN-1")),
        [
            (10, SessionStarted, Some("Fix login")),
            (20, SessionWorking, None),
            (30, SessionNeedsInput, Some("PermissionRequest: Bash")),
            (35, SessionWorking, None),
            (40, SessionIdle, None),
            (50, LastActivity, Some("Fix login")),
        ]
    );
}

#[test]
fn equal_timestamps_keep_the_order_the_events_were_written() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"UserPromptSubmit"}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"PermissionRequest","detail":{"tool_name":"Edit"}}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"Stop"}"#,
        CLAIM,
    );
    assert_eq!(
        kinds(&read_detail(&dir, "KAN-1")),
        [
            Created,
            Claimed,
            SessionStarted,
            SessionWorking,
            SessionNeedsInput,
            SessionIdle
        ]
    );
}

#[test]
fn stale_and_transcript_idle_add_no_rows() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart","transcript_path":"/t.jsonl"}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"UserPromptSubmit"}"#,
        CLAIM,
    );
    let late = 20 + 24 * 60 * 60 * 1000;
    for interrupted in [false, true] {
        let detail = Kanban::open(dir.path())
            .task_detail_with("KAN-1", late, &NoGit, &move |_| interrupted)
            .unwrap();
        assert_ne!(detail.task.sessions[0].state, SessionState::Working);
        assert_eq!(
            kinds(&detail),
            [Created, Claimed, SessionStarted, SessionWorking]
        );
    }
}

#[test]
fn ending_and_resuming_in_the_same_state_adds_no_rows_and_clear_starts_fresh() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"UserPromptSubmit"}
{"ts_ms":30,"agent":"claude","session_id":"s","event":"Stop"}
{"ts_ms":40,"agent":"claude","session_id":"s","event":"SessionEnd","detail":{"reason":"clear"}}
{"ts_ms":41,"agent":"claude","session_id":"n","event":"SessionStart","detail":{"source":"clear"}}
{"ts_ms":45,"agent":"claude","session_id":"s","event":"PostToolUse","detail":{"tool_use_id":"x"}}
{"ts_ms":60,"agent":"claude","session_id":"s","event":"SessionStart","detail":{"source":"resume"}}
{"ts_ms":70,"agent":"claude","session_id":"s","event":"UserPromptSubmit"}"#,
        CLAIM,
    );
    let detail = read_detail(&dir, "KAN-1");
    let rows: Vec<_> = detail
        .timeline
        .iter()
        .filter(|row| row.session_key.as_deref() == Some("claude:s") && row.kind != Claimed)
        .map(|row| (row.ts_ms, row.kind))
        .collect();
    assert_eq!(
        rows,
        [
            (10, SessionStarted),
            (20, SessionWorking),
            (30, SessionIdle),
            (70, SessionWorking),
        ]
    );
}

#[test]
fn a_turn_after_the_session_ended_is_compared_with_the_state_it_left() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"codex","session_id":"s","event":"UserPromptSubmit","turn_id":"a"}
{"ts_ms":30,"agent":"codex","session_id":"s","event":"SessionEnd"}
{"ts_ms":40,"agent":"codex","session_id":"s","event":"Stop","turn_id":"a"}
{"ts_ms":50,"agent":"codex","session_id":"s","event":"UserPromptSubmit","turn_id":"b"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"codex:s"}"#,
    );
    assert_eq!(
        session_rows(&read_detail(&dir, "KAN-1")),
        [
            (10, SessionStarted, Some("(untitled)")),
            (10, SessionWorking, None),
            (50, SessionWorking, None),
        ]
    );
}

#[test]
fn tied_state_changes_across_sessions_follow_the_log() {
    let dir = logs(
        r#"{"ts_ms":10,"agent":"claude","session_id":"a","event":"SessionStart"}
{"ts_ms":10,"agent":"claude","session_id":"z","event":"SessionStart"}
{"ts_ms":20,"agent":"claude","session_id":"z","event":"UserPromptSubmit"}
{"ts_ms":20,"agent":"claude","session_id":"a","event":"UserPromptSubmit"}"#,
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:a"}
{"ts_ms":3,"op":"claim","task":"KAN-1","session":"claude:z"}"#,
    );
    let detail = read_detail(&dir, "KAN-1");
    let working: Vec<_> = detail
        .timeline
        .iter()
        .filter(|row| row.kind == SessionWorking)
        .map(|row| row.session_key.as_deref().unwrap())
        .collect();
    assert_eq!(working, ["claude:z", "claude:a"]);
}

const DERIVED: &str = r#"{"ts_ms":10,"agent":"claude","session_id":"s","event":"UserPromptSubmit","detail":{"prompt":"Derived intent"}}
{"ts_ms":20,"agent":"claude","session_id":"s","event":"Stop","detail":{"last_message":"NEXT: Derived step"}}"#;

type Resolved<'a> = (
    Option<(&'a str, IntentSource)>,
    Option<(&'a str, NextStepSource)>,
);

fn resolved(detail: &TaskDetail) -> Resolved<'_> {
    assert_eq!(detail.resume.intent, detail.task.intent);
    assert_eq!(detail.resume.next_step, detail.task.next_step);
    (
        detail
            .task
            .intent
            .as_ref()
            .map(|i| (i.text.as_str(), i.source)),
        detail
            .task
            .next_step
            .as_ref()
            .map(|n| (n.text.as_str(), n.source)),
    )
}

#[test]
fn edits_replace_the_derived_intent_and_next_step_until_cleared() {
    let edited = format!(
        "{CLAIM}\n{}\n{}",
        r#"{"ts_ms":30,"op":"intent","task":"KAN-1","text":"Edited intent","by":"user"}"#,
        r#"{"ts_ms":31,"op":"next_step","task":"kan-1","text":"Edited step","by":"user"}"#,
    );
    let detail = read_detail(&logs(DERIVED, &edited), "KAN-1");
    assert_eq!(
        resolved(&detail),
        (
            Some(("Edited intent", IntentSource::Edited)),
            Some(("Edited step", NextStepSource::Edited))
        )
    );
    assert_eq!(
        detail
            .task
            .next_step
            .as_ref()
            .map(|n| (n.ts_ms, n.agent.clone())),
        Some((31, None))
    );

    let cleared = format!(
        "{edited}\n{}\n{}",
        r#"{"ts_ms":40,"op":"intent","task":"KAN-1","by":"user"}"#,
        r#"{"ts_ms":41,"op":"next_step","task":"KAN-1","text":"  ","by":"user"}"#,
    );
    let detail = read_detail(&logs(DERIVED, &cleared), "KAN-1");
    assert_eq!(
        resolved(&detail),
        (
            Some(("Derived intent", IntentSource::FirstPrompt)),
            Some(("Derived step", NextStepSource::SessionTurn))
        )
    );
    let edits: Vec<_> = detail
        .timeline
        .iter()
        .filter(|row| matches!(row.kind, IntentEdited | NextStepEdited))
        .map(|row| (row.ts_ms, row.kind, row.text.as_deref(), row.by.as_deref()))
        .collect();
    assert_eq!(
        edits,
        [
            (30, IntentEdited, Some("Edited intent"), Some("user")),
            (31, NextStepEdited, Some("Edited step"), Some("user")),
            (40, IntentEdited, None, Some("user")),
            (41, NextStepEdited, None, Some("user")),
        ]
    );
}

#[test]
fn the_latest_wins_between_a_next_step_edit_and_a_next_line() {
    let ops = |edits: &str| format!("{CLAIM}\n{edits}");
    let edit = |ts: u64| {
        format!(
            r#"{{"ts_ms":{ts},"op":"next_step","task":"KAN-1","text":"Edited step","by":"user"}}"#
        )
    };
    let later_turn = |message: &str| {
        format!(
            r#"{DERIVED}
{{"ts_ms":50,"agent":"claude","session_id":"s","event":"Stop","detail":{{"last_message":"{message}"}}}}"#
        )
    };

    let detail = read_detail(
        &logs(&later_turn("NEXT: Agent step"), &ops(&edit(30))),
        "KAN-1",
    );
    assert_eq!(
        resolved(&detail).1,
        Some(("Agent step", NextStepSource::SessionTurn))
    );

    let detail = read_detail(
        &logs(&later_turn("NEXT: Agent step"), &ops(&edit(60))),
        "KAN-1",
    );
    assert_eq!(
        resolved(&detail).1,
        Some(("Edited step", NextStepSource::Edited))
    );

    let with_note = format!(
        "{}\n{}",
        r#"{"ts_ms":5,"op":"note","task":"KAN-1","text":"Older note"}"#,
        edit(30)
    );
    let detail = read_detail(&logs(&later_turn("NEXT: done"), &ops(&with_note)), "KAN-1");
    assert_eq!(
        resolved(&detail).1,
        Some(("Older note", NextStepSource::LatestNote))
    );

    let detail = read_detail(&logs(&later_turn("No marker"), &ops(&edit(30))), "KAN-1");
    assert_eq!(
        resolved(&detail).1,
        Some(("Edited step", NextStepSource::Edited))
    );
}

#[test]
fn edits_on_another_task_or_an_unknown_task_change_nothing() {
    let ops = format!(
        "{CLAIM}\n{}\n{}\n{}",
        r#"{"ts_ms":2,"op":"create","task":"KAN-2"}"#,
        r#"{"ts_ms":30,"op":"intent","task":"KAN-2","text":"Other task","by":"user"}"#,
        r#"{"ts_ms":31,"op":"next_step","task":"KAN-9","text":"Missing task","by":"user"}"#,
    );
    let dir = logs(DERIVED, &ops);
    let detail = read_detail(&dir, "KAN-1");
    assert_eq!(
        resolved(&detail),
        (
            Some(("Derived intent", IntentSource::FirstPrompt)),
            Some(("Derived step", NextStepSource::SessionTurn))
        )
    );
    assert_eq!(
        resolved(&read_detail(&dir, "KAN-2")).0,
        Some(("Other task", IntentSource::Edited))
    );
}

#[test]
fn an_edit_superseded_by_one_session_never_shows_an_older_line_from_another() {
    let events = r#"{"ts_ms":10,"agent":"claude","session_id":"a","event":"Stop","detail":{"last_message":"NEXT: Old step"}}
{"ts_ms":30,"agent":"codex","session_id":"b","event":"Stop","detail":{"last_message":"MARKER"}}
{"ts_ms":40,"agent":"claude","session_id":"a","event":"PostToolUse","detail":{"agent_id":"sub"}}"#;
    let ops = format!(
        "{}\n{}\n{}\n{}",
        r#"{"ts_ms":1,"op":"create","task":"KAN-1"}"#,
        r#"{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:a"}"#,
        r#"{"ts_ms":3,"op":"claim","task":"KAN-1","session":"codex:b"}"#,
        r#"{"ts_ms":20,"op":"next_step","task":"KAN-1","text":"Edited step","by":"user"}"#,
    );
    let next = |marker: &str| {
        let detail = read_detail(&logs(&events.replace("MARKER", marker), &ops), "KAN-1");
        assert_eq!(detail.task.sessions[0].key, "claude:a");
        resolved(&detail)
            .1
            .map(|(text, source)| (text.to_owned(), source))
    };

    assert_eq!(
        next("NEXT: New step"),
        Some(("New step".into(), NextStepSource::SessionTurn))
    );
    assert_eq!(next("NEXT: done"), None);
    assert_eq!(
        next("No marker"),
        Some(("Edited step".into(), NextStepSource::Edited))
    );
}

#[test]
fn a_superseded_edit_stays_gone_after_a_turn_without_a_next_line() {
    let events = format!(
        "{DERIVED}\n{}\n{}",
        r#"{"ts_ms":40,"agent":"claude","session_id":"s","event":"Stop","detail":{"last_message":"NEXT: Agent step"}}"#,
        r#"{"ts_ms":50,"agent":"claude","session_id":"s","event":"Stop","detail":{"last_message":"No marker"}}"#,
    );
    let ops = format!(
        "{CLAIM}\n{}\n{}",
        r#"{"ts_ms":5,"op":"note","task":"KAN-1","text":"A note"}"#,
        r#"{"ts_ms":30,"op":"next_step","task":"KAN-1","text":"Edited step","by":"user"}"#,
    );
    let detail = read_detail(&logs(&events, &ops), "KAN-1");
    assert_eq!(
        resolved(&detail).1,
        Some(("A note", NextStepSource::LatestNote))
    );
}
