//! Integration tests for the state machine and the board (synthetic fixtures modelled on official hook payloads).

use kanban_core::board::{
    build_board, new_notifications, Assignment, NotificationKind, TaskRollup,
};
use kanban_core::reader::{parse_events, read_events_file, Tailer};
use kanban_core::schema::{normalize, to_line, EnvInfo, Event, NormalizeOptions};
use kanban_core::session::{
    claude_transcript_shows_interrupt, effective_state, fold_sessions, Session, SessionState,
    StateConfig,
};
use kanban_core::task::{fold_tasks, TaskOp, TaskOpKind, TaskStatus};
use kanban_core::{ClaimTarget, GitInfo, Kanban, NoGit, StaticGitResolver};
use serde_json::Value;
use std::path::PathBuf;

const T0: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Turn a fixture (hook stdin + relative seconds) into events; `__TRANSCRIPT__` is replaced with a real path.
fn load_fixture(name: &str, transcript: Option<&str>) -> Vec<Event> {
    let mut text = std::fs::read_to_string(fixture_path(name)).unwrap();
    if let Some(t) = transcript {
        text = text.replace("__TRANSCRIPT__", t);
    }
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            let at = v["at"].as_u64().unwrap();
            let agent = v["agent"].as_str().unwrap();
            normalize(
                agent,
                &v["payload"],
                T0 + at * 1000,
                EnvInfo::default(),
                &NormalizeOptions::default(),
            )
            .unwrap()
        })
        .collect()
}

fn state_after(events: &[Event], n: usize, now: u64) -> SessionState {
    let sessions = fold_sessions(&events[..n]);
    assert_eq!(sessions.len(), 1);
    effective_state(&sessions[0], now, &StateConfig::default(), &|_| false)
}

fn one(events: &[Event]) -> Session {
    let mut s = fold_sessions(events);
    assert_eq!(s.len(), 1);
    s.remove(0)
}

// ───────────── state transitions ─────────────

#[test]
fn claude_transitions_working_needs_input_idle() {
    let ev = load_fixture("claude_basic.jsonl", None);
    let now = |i: usize| ev[i - 1].ts_ms + 1000;
    assert_eq!(
        state_after(&ev, 1, now(1)),
        SessionState::Idle,
        "SessionStart → idle"
    );
    assert_eq!(
        state_after(&ev, 2, now(2)),
        SessionState::Working,
        "prompt → working"
    );
    assert_eq!(
        state_after(&ev, 3, now(3)),
        SessionState::Working,
        "tool_done stays working"
    );
    assert_eq!(
        state_after(&ev, 4, now(4)),
        SessionState::NeedsInput,
        "PermissionRequest → needs_input"
    );
    assert_eq!(
        state_after(&ev, 5, now(5)),
        SessionState::NeedsInput,
        "Notification(permission_prompt) stays needs_input"
    );
    assert_eq!(
        state_after(&ev, 6, now(6)),
        SessionState::Working,
        "PostToolUse after approval → working"
    );
    assert_eq!(
        state_after(&ev, 7, now(7)),
        SessionState::Idle,
        "Stop → idle"
    );
    assert_eq!(
        state_after(&ev, 8, now(8)),
        SessionState::Idle,
        "idle_prompt stays idle"
    );

    let s = one(&ev);
    assert_eq!(s.next_step.as_deref(), Some("add an e2e test"));
    assert_eq!(
        s.first_prompt.as_deref(),
        Some("Fix the login page redirect bug and run the tests to confirm")
    );
    assert_eq!(
        s.resume_command().as_deref(),
        Some("claude --resume c1111111-aaaa")
    );
}

#[test]
fn claude_blocked_reason_uses_description() {
    let ev = load_fixture("claude_basic.jsonl", None);
    let s = one(&ev[..4]);
    assert_eq!(
        s.blocked_reason.as_deref(),
        Some("PermissionRequest: Run the test suite")
    );
}

#[test]
fn codex_needs_input_comes_from_permission_request() {
    let ev = load_fixture("codex_basic.jsonl", None);
    assert!(ev.iter().all(|e| e.event != "Notification"));
    let now = |i: usize| ev[i - 1].ts_ms + 1000;
    assert_eq!(state_after(&ev, 2, now(2)), SessionState::Working);
    assert_eq!(state_after(&ev, 3, now(3)), SessionState::NeedsInput);
    let s = one(&ev[..3]);
    assert_eq!(
        s.blocked_reason.as_deref(),
        Some("PermissionRequest: Add the governor crate (needs network)")
    );
    assert_eq!(state_after(&ev, 4, now(4)), SessionState::Working);
    assert_eq!(
        state_after(&ev, 5, now(5)),
        SessionState::Idle,
        "Stop → idle"
    );
    assert!(one(&ev[..5]).last_turn_ended_with_question);
    assert_eq!(state_after(&ev, 6, now(6)), SessionState::Working);
    assert_eq!(
        state_after(&ev, 7, now(7)),
        SessionState::Idle,
        "Interrupt → idle"
    );
    assert!(one(&ev[..7]).interrupted);
    assert_eq!(ev[0].turn_id, None);
    assert_eq!(ev[1].turn_id.as_deref(), Some("turn_1"));
    assert_eq!(ev[0].detail.model.as_deref(), Some("gpt-5-codex"));
}

#[test]
fn session_end_done_vs_half_done() {
    let ev = load_fixture("codex_basic.jsonl", None);
    let s = one(&ev);
    assert!(s.ended);
    // Last turn asked a question before being interrupted → half-done → shown as idle (not completed)
    let st = effective_state(
        &s,
        ev.last().unwrap().ts_ms + 1000,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(st, SessionState::Idle);

    let mut clean = load_fixture("claude_basic.jsonl", None);
    clean.truncate(7);
    clean[6].detail.last_message = Some("All done.\nNEXT: done".into());
    let mut end = clean[0].clone();
    end.event = "SessionEnd".into();
    end.ts_ms = clean[6].ts_ms + 1000;
    end.detail.reason = Some("prompt_input_exit".into());
    clean.push(end);
    let s = one(&clean);
    assert_eq!(
        effective_state(&s, T0 + 10 * MIN, &StateConfig::default(), &|_| false),
        SessionState::Completed
    );

    let mut mid = load_fixture("claude_basic.jsonl", None);
    mid.truncate(3);
    let mut end = mid[0].clone();
    end.event = "SessionEnd".into();
    end.ts_ms = mid[2].ts_ms + 1000;
    mid.push(end);
    let s = one(&mid);
    assert_eq!(s.state_before_end, Some(SessionState::Working));
    assert_eq!(
        effective_state(&s, T0 + MIN, &StateConfig::default(), &|_| false),
        SessionState::Idle
    );
}

#[test]
fn stop_failure_goes_idle_with_error() {
    let mut ev = load_fixture("claude_basic.jsonl", None);
    ev.truncate(3);
    let mut f = ev[0].clone();
    f.event = "StopFailure".into();
    f.ts_ms = ev[2].ts_ms + 1000;
    f.detail.error = Some("rate_limit".into());
    ev.push(f);
    let s = one(&ev);
    assert_eq!(s.raw_state, SessionState::Idle);
    assert_eq!(s.last_error.as_deref(), Some("rate_limit"));
}

// ───────────── Claude Esc interrupt: no Stop ─────────────

#[test]
fn claude_esc_interrupt_goes_stale_without_transcript() {
    let ev = load_fixture(
        "claude_esc_interrupt.jsonl",
        Some("/nonexistent/transcript.jsonl"),
    );
    assert!(
        ev.iter().all(|e| e.event != "Stop"),
        "Esc interrupt has no Stop event"
    );
    let s = one(&ev);
    let last = s.last_event_ms;
    let cfg = StateConfig::default();
    let probe = claude_transcript_shows_interrupt;
    assert_eq!(
        effective_state(&s, last + 30_000, &cfg, &probe),
        SessionState::Working
    );
    assert_eq!(
        effective_state(&s, last + 5 * MIN, &cfg, &probe),
        SessionState::Working
    );
    assert_eq!(
        effective_state(&s, last + 11 * MIN, &cfg, &probe),
        SessionState::Stale,
        "no events for 10 minutes → stale"
    );
}

#[test]
fn claude_esc_interrupt_detected_from_transcript_tail() {
    let tp = fixture_path("claude_transcript_interrupted.jsonl");
    let ev = load_fixture("claude_esc_interrupt.jsonl", Some(tp.to_str().unwrap()));
    let s = one(&ev);
    let cfg = StateConfig::default();
    let probe = claude_transcript_shows_interrupt;
    assert_eq!(
        effective_state(&s, s.last_event_ms + 30_000, &cfg, &probe),
        SessionState::Working
    );
    assert_eq!(
        effective_state(&s, s.last_event_ms + 2 * MIN, &cfg, &probe),
        SessionState::Idle
    );
    assert_eq!(
        effective_state(
            &s,
            s.last_event_ms + cfg.idle_end_after_ms + 1,
            &cfg,
            &probe
        ),
        SessionState::Completed
    );

    let running = fixture_path("claude_transcript_running.jsonl");
    assert!(!claude_transcript_shows_interrupt(
        running.to_str().unwrap()
    ));
    assert!(claude_transcript_shows_interrupt(tp.to_str().unwrap()));
}

#[test]
fn claude_denied_permission_dialog_resolves_to_idle_via_transcript() {
    // Deny / Esc at the dialog emits no hook event; the transcript tail gets "[Request interrupted by user for tool use]"
    let denied = fixture_path("claude_transcript_denied.jsonl");
    let ev = load_fixture(
        "claude_permission_denied.jsonl",
        Some(denied.to_str().unwrap()),
    );
    assert!(
        ev.iter()
            .all(|e| e.event != "Stop" && e.event != "PostToolUse"),
        "no event follows the denial"
    );
    let s = one(&ev);
    assert_eq!(s.raw_state, SessionState::NeedsInput);
    let cfg = StateConfig::default();
    let probe = claude_transcript_shows_interrupt;
    assert_eq!(
        effective_state(&s, s.last_event_ms + 1_000, &cfg, &probe),
        SessionState::NeedsInput
    );
    assert_eq!(
        effective_state(&s, s.last_event_ms + 10_000, &cfg, &probe),
        SessionState::Idle
    );
    assert_eq!(
        effective_state(&s, s.last_event_ms + 3 * MIN, &cfg, &probe),
        SessionState::Idle
    );

    let ledger = fold_tasks(&[
        op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("cleanup")),
        op(TaskOpKind::Claim, T0 + 1, Some("KAN-1"), Some(&s.key), None),
    ]);
    let snap = build_board(
        std::slice::from_ref(&s),
        &ledger,
        &NoGit,
        s.last_event_ms + 10_000,
        &cfg,
        &probe,
    );
    assert!(
        snap.notifications().is_empty(),
        "{:?}",
        snap.notifications()
    );
}

#[test]
fn a_denied_tool_cannot_capture_the_next_claude_permission_request() {
    let denied = fixture_path("claude_transcript_denied.jsonl");
    let mut events = load_fixture(
        "claude_permission_denied.jsonl",
        Some(denied.to_str().unwrap()),
    );
    let old = one(&events);
    assert_eq!(old.pending_tool.as_deref(), Some("toolu_10"));
    assert_eq!(
        effective_state(
            &old,
            old.last_event_ms + 5_000,
            &StateConfig::default(),
            &claude_transcript_shows_interrupt
        ),
        SessionState::Idle
    );

    let mut prompt = events[1].clone();
    prompt.ts_ms = old.last_event_ms + 10_000;
    prompt.detail.prompt = Some("Run the build".into());
    let mut request = events[3].clone();
    request.ts_ms = prompt.ts_ms + 1_000;
    let mut pre = events[2].clone();
    pre.ts_ms = request.ts_ms + 100;
    pre.detail.tool_use_id = Some("toolu_11".into());
    let mut done = pre.clone();
    done.event = "PostToolUse".into();
    done.ts_ms += 1_000;

    events.extend([prompt, request, pre, done]);
    let waiting = one(&events[..events.len() - 1]);
    assert_eq!(waiting.raw_state, SessionState::NeedsInput);
    assert_ne!(waiting.pending_tool, old.pending_tool);
    let finished = one(&events);
    assert_eq!(finished.raw_state, SessionState::Working);
    assert_eq!(finished.blocked_reason, None);
}

#[test]
fn claude_open_permission_dialog_stays_needs_input() {
    // While the dialog is still open the transcript tail is the assistant's tool call, not an interrupt
    let open = fixture_path("claude_transcript_permission_open.jsonl");
    let ev = load_fixture(
        "claude_permission_denied.jsonl",
        Some(open.to_str().unwrap()),
    );
    let s = one(&ev);
    let cfg = StateConfig::default();
    let probe = claude_transcript_shows_interrupt;
    assert_eq!(
        effective_state(&s, s.last_event_ms + 60_000, &cfg, &probe),
        SessionState::NeedsInput
    );
    assert_eq!(
        effective_state(&s, s.last_event_ms + 11 * MIN, &cfg, &probe),
        SessionState::Stale
    );
}

#[test]
fn codex_needs_input_is_not_probed_in_a_transcript() {
    // Codex reports Interrupt as an event, so the probe must never be consulted for it
    let ev = load_fixture("codex_basic.jsonl", None);
    let s = one(&ev[..3]);
    assert_eq!(s.raw_state, SessionState::NeedsInput);
    let never = |_: &str| -> bool { panic!("transcript probe must not run for Codex") };
    assert_eq!(
        effective_state(&s, s.last_event_ms + MIN, &StateConfig::default(), &never),
        SessionState::NeedsInput
    );
}

#[test]
fn codex_interrupt_event_moves_needs_input_to_idle_without_a_session_start() {
    // Real Codex order: sandbox attempt (Pre/Post), then PermissionRequest for the escalation; deny / Esc → Interrupt, no Stop.
    // Also: this session has no SessionStart at all (Codex rarely emits one), so the first event creates it.
    let ev = load_fixture("codex_interrupt.jsonl", None);
    assert!(ev
        .iter()
        .all(|e| e.event != "SessionStart" && e.event != "Stop"));
    let state = |n: usize| {
        let s = one(&ev[..n]);
        effective_state(
            &s,
            s.last_event_ms + 1_000,
            &StateConfig::default(),
            &|_| false,
        )
    };
    assert_eq!(
        state(1),
        SessionState::Working,
        "UserPromptSubmit creates the session"
    );
    assert_eq!(
        state(3),
        SessionState::Working,
        "sandbox failure PostToolUse is not an input request"
    );
    assert_eq!(
        state(4),
        SessionState::NeedsInput,
        "PermissionRequest escalation"
    );
    assert_eq!(state(5), SessionState::Idle, "Interrupt → idle");
    let s = one(&ev);
    assert!(s.interrupted);
    assert_eq!(s.blocked_reason, None);
    assert_eq!(s.agent.as_str(), "codex");
}

#[test]
fn late_codex_permission_request_after_interrupt_does_not_reopen_the_dialog() {
    // Recommended Codex config: PermissionRequest async, Interrupt sync. The shim stamps ts_ms when it runs, so the
    // delayed request for turn-1 sorts after turn-1's Interrupt.
    let ev = load_fixture("codex_interrupt.jsonl", None);
    let interrupt = ev[4].clone();
    assert_eq!(interrupt.event, "Interrupt");
    let mut late = ev[3].clone();
    assert_eq!(
        (late.event.as_str(), late.turn_id.as_deref()),
        ("PermissionRequest", Some("turn-1"))
    );
    late.ts_ms = interrupt.ts_ms + 300;
    let mut events = ev[..3].to_vec();
    events.push(interrupt.clone());
    events.push(late.clone());
    let s = one(&events);
    assert_eq!(
        s.raw_state,
        SessionState::Idle,
        "a late request for an interrupted turn is dropped"
    );
    assert_eq!(s.blocked_reason, None);
    assert_eq!(
        s.last_event_ms, interrupt.ts_ms,
        "a dropped event is not activity"
    );

    let mut prompt = ev[0].clone();
    prompt.turn_id = Some("turn-2".into());
    prompt.ts_ms = late.ts_ms + 5_000;
    let mut fresh = late.clone();
    fresh.turn_id = Some("turn-2".into());
    fresh.ts_ms = prompt.ts_ms + 2_000;
    events.push(prompt);
    events.push(fresh.clone());
    assert_eq!(
        one(&events).raw_state,
        SessionState::NeedsInput,
        "a request for a new turn_id still counts"
    );
    let mut stop = fresh.clone();
    stop.event = "Stop".into();
    stop.ts_ms = fresh.ts_ms + 1_000;
    let mut again = fresh.clone();
    again.ts_ms = stop.ts_ms + 1_000;
    events.push(stop);
    events.push(again);
    assert_eq!(one(&events).raw_state, SessionState::Idle);
}

#[test]
fn permission_request_does_not_reopen_an_ended_session() {
    let sid = "019ae000-0000-7000-8000-000000000003";
    let mk = |name: &str, ts: u64| ev_at("codex", sid, "/work/api", name, T0 + ts);
    let mut end = mk("SessionEnd", 1_000);
    end.detail.reason = Some("other".into());
    let events = vec![
        mk("UserPromptSubmit", 0),
        mk("Stop", 500),
        end,
        blocked("codex", sid, "/work/api", T0 + 2_000),
    ];
    let s = one(&events);
    assert!(s.ended, "no new lifecycle: the session stays ended");
    assert_eq!(
        effective_state(&s, T0 + 3_000, &StateConfig::default(), &|_| false),
        SessionState::Completed
    );
    let mut events = events;
    events.push(mk("UserPromptSubmit", 3_000));
    events.push(blocked("codex", sid, "/work/api", T0 + 4_000));
    let s = one(&events);
    assert!(!s.ended);
    assert_eq!(s.raw_state, SessionState::NeedsInput);
}

#[test]
fn a_resumed_codex_turn_can_request_permission_before_its_lifecycle_hooks() {
    let ev = load_fixture("codex_basic.jsonl", None);
    let mut old_prompt = ev[1].clone();
    let mut end = ev[7].clone();
    old_prompt.ts_ms = T0;
    end.ts_ms = T0 + 1_000;
    let mut request = ev[2].clone();
    request.ts_ms = end.ts_ms + 1_000;
    let mut late_old = request.clone();
    late_old.ts_ms += 100;
    assert!(
        one(&[old_prompt.clone(), end.clone(), late_old.clone()]).ended,
        "SessionEnd without a turn ID closes the observed turn"
    );

    request.turn_id = Some("resumed-turn".into());
    let mut prompt = ev[1].clone();
    prompt.turn_id = request.turn_id.clone();
    prompt.ts_ms = request.ts_ms + 200;
    let mut start = ev[0].clone();
    start.detail.source = Some("resume".into());
    start.ts_ms = request.ts_ms + 300;

    let mut resumed = vec![end, request, prompt, start];
    for n in 2..=4 {
        let s = one(&resumed[..n]);
        assert!(!s.ended);
        assert_eq!(
            effective_state(&s, s.last_event_ms, &StateConfig::default(), &|_| false),
            SessionState::NeedsInput
        );
        assert_eq!(
            s.blocked_reason.as_deref(),
            Some("PermissionRequest: Add the governor crate (needs network)")
        );
    }
    resumed.insert(0, old_prompt);
    late_old.ts_ms = resumed.last().unwrap().ts_ms + 1_000;
    resumed.push(late_old);
    assert_eq!(
        one(&resumed).last_event_ms,
        resumed[4].ts_ms,
        "late requests remain stale after resume"
    );
}

#[test]
fn parallel_tool_completion_does_not_dismiss_an_open_approval() {
    // Bash (needs approval) and Read run in parallel; Read finishes while the Bash dialog is still open
    let ev = load_fixture("claude_parallel_tools.jsonl", None);
    let at = |n: usize| one(&ev[..n]).raw_state;
    assert_eq!(
        at(5),
        SessionState::NeedsInput,
        "PermissionRequest for Bash"
    );
    assert_eq!(
        one(&ev[..5]).pending_tool.as_deref(),
        Some("toolu_30"),
        "paired with the in-flight Bash call"
    );
    assert_eq!(
        at(6),
        SessionState::NeedsInput,
        "Read (toolu_31) finishing does not answer the Bash dialog"
    );
    assert_eq!(
        one(&ev[..6]).blocked_reason.as_deref(),
        Some("PermissionRequest: Run the linter")
    );
    assert_eq!(
        at(7),
        SessionState::NeedsInput,
        "the follow-up Notification keeps the pairing"
    );
    assert_eq!(one(&ev[..7]).pending_tool.as_deref(), Some("toolu_30"));
    assert_eq!(
        at(8),
        SessionState::Working,
        "Bash (toolu_30) completing means it was approved"
    );
    let s = one(&ev);
    assert_eq!(s.raw_state, SessionState::Idle);
    assert!(s.in_flight_tools.is_empty());
    assert_eq!(s.pending_tool, None);

    let mut anon = ev[..6].to_vec();
    anon[5].detail.tool_use_id = None;
    assert_eq!(one(&anon).raw_state, SessionState::Working);
    // Two in-flight calls of the same tool are ambiguous: no pairing, so any completion clears it
    let mut twin = ev[..6].to_vec();
    twin[3].detail.tool_name = Some("Bash".into());
    assert_eq!(one(&twin[..5]).pending_tool, None);
    assert_eq!(one(&twin).raw_state, SessionState::Working);
}

#[test]
fn needs_input_also_goes_stale() {
    let ev = load_fixture("codex_basic.jsonl", None);
    let s = one(&ev[..3]);
    let cfg = StateConfig::default();
    assert_eq!(
        effective_state(&s, s.last_event_ms + 11 * MIN, &cfg, &|_| false),
        SessionState::Stale
    );
}

#[test]
fn late_async_tool_done_does_not_reopen_idle_turn() {
    // An async PostToolUse is written after Stop but has an earlier timestamp → still idle after sorting by ts
    let ev = load_fixture("claude_basic.jsonl", None);
    let mut shuffled: Vec<Event> = ev[..7].to_vec();
    let late = shuffled.remove(5); // PostToolUse(at 50)
    shuffled.push(late);
    assert_eq!(one(&shuffled).raw_state, SessionState::Idle);
    // A tool_done that is genuinely later than Stop also does not pull idle back to working
    let mut after = ev[..7].to_vec();
    let mut td = ev[5].clone();
    td.ts_ms = ev[6].ts_ms + 500;
    after.push(td);
    assert_eq!(one(&after).raw_state, SessionState::Idle);
}

// ───────────── M0: sessions without SessionStart, Stop is not final, subagents ─────────────

#[test]
fn stop_is_not_final_for_subagent_activity_and_synthetic_prompts() {
    let ev = load_fixture("claude_subagent.jsonl", None);
    let at = |n: usize| {
        let s = one(&ev[..n]);
        (s.raw_state, s.first_prompt.clone(), s.last_prompt.clone())
    };
    let intent = Some("Survey the module layout in the background".to_string());
    assert_eq!(at(3).0, SessionState::Idle, "Stop → idle");
    // Subagent tool events carry agent_id and share the parent session_id: they revive the session
    assert_eq!(
        at(4).0,
        SessionState::Working,
        "subagent PreToolUse after Stop"
    );
    assert_eq!(
        at(6).0,
        SessionState::Working,
        "SubagentHandback tool event"
    );
    // SubagentStop is unknown to us: ignored, and it neither creates a session nor changes the state
    assert_eq!(at(7).0, SessionState::Working);
    // The synthetic prompt keeps it working and never replaces the user's intent
    let (st, first, last) = at(8);
    assert_eq!(
        (st, first.clone(), last.clone()),
        (SessionState::Working, intent.clone(), intent.clone())
    );
    let s = one(&ev);
    assert_eq!(s.raw_state, SessionState::Idle);
    assert_eq!(s.next_step.as_deref(), Some("done"));
    assert_eq!(
        fold_sessions(&ev).len(),
        1,
        "no separate session for the subagent"
    );
}

#[test]
fn plain_tool_done_after_stop_still_does_not_reopen_the_turn() {
    // Only subagent events (agent_id) revive an idle session; an ordinary late async PostToolUse does not
    let ev = load_fixture("claude_subagent.jsonl", None);
    let mut events = ev[..3].to_vec();
    let mut late = ev[4].clone();
    late.detail.agent_id = None;
    late.ts_ms = ev[2].ts_ms + 100;
    events.push(late);
    assert_eq!(one(&events).raw_state, SessionState::Idle);
}

#[test]
fn subagent_stop_alone_does_not_revive_an_idle_session() {
    // Stop → SubagentStop: SubagentStop carries agent_id, but it is not a tool event, so the session stays idle
    let ev = load_fixture("claude_subagent.jsonl", None);
    let mut events = ev[..3].to_vec();
    let mut sub_stop = ev[6].clone();
    assert_eq!(sub_stop.event, "SubagentStop");
    assert!(sub_stop.detail.agent_id.is_some());
    sub_stop.ts_ms = ev[2].ts_ms + 1_000;
    events.push(sub_stop);
    assert_eq!(one(&events).raw_state, SessionState::Idle);
}

#[test]
fn idle_prompt_does_not_advance_the_inactivity_clock() {
    let ev = load_fixture("claude_basic.jsonl", None);
    assert_eq!(
        ev[7].detail.notification_type.as_deref(),
        Some("idle_prompt")
    );
    let s = one(&ev);
    assert_eq!(s.last_event_ms, ev[6].ts_ms);
    let mut idle = ev[7].clone();
    idle.ts_ms = ev[1].ts_ms + 9 * MIN;
    let s = one(&[ev[1].clone(), idle]);
    assert_eq!(s.last_event_ms, ev[1].ts_ms);
    let cfg = StateConfig::default();
    assert_eq!(
        effective_state(&s, ev[1].ts_ms + 11 * MIN, &cfg, &|_| false),
        SessionState::Stale
    );
    // After a transcript-derived idle the needs_input check window does not restart either
    let blocked_at = ev[3].clone();
    let mut later = ev[7].clone();
    later.ts_ms = blocked_at.ts_ms + 30_000;
    let s = one(&[ev[1].clone(), blocked_at.clone(), later]);
    assert_eq!(s.last_event_ms, blocked_at.ts_ms);
    assert_eq!(
        effective_state(&s, blocked_at.ts_ms + 31_000, &cfg, &|_| true),
        SessionState::Idle
    );
}

#[test]
fn any_event_can_create_a_session() {
    let sid = "019ae000-0000-7000-8000-000000000002";
    let mk = |name: &str, ts: u64| ev_at("codex", sid, "/work/api", name, T0 + ts);
    // A tool event first (Codex without SessionStart): mid-turn → working
    assert_eq!(one(&[mk("PreToolUse", 0)]).raw_state, SessionState::Working);
    assert_eq!(
        one(&[mk("PostToolUse", 0)]).raw_state,
        SessionState::Working
    );
    assert_eq!(
        one(&[blocked("codex", sid, "/work/api", T0)]).raw_state,
        SessionState::NeedsInput
    );
    assert_eq!(one(&[mk("Stop", 0)]).raw_state, SessionState::Idle);
    assert_eq!(one(&[mk("Interrupt", 0)]).raw_state, SessionState::Idle);
    // A resumed Codex session may emit only SessionEnd: it still shows up, ended, nothing unfinished
    let only_end = one(&[mk("SessionEnd", 0)]);
    assert!(only_end.ended);
    assert_eq!(
        effective_state(&only_end, T0 + 1000, &StateConfig::default(), &|_| false),
        SessionState::Completed
    );
    let back = one(&[mk("SessionEnd", 0), mk("UserPromptSubmit", 5_000)]);
    assert!(!back.ended);
    assert_eq!(back.raw_state, SessionState::Working);
    assert_eq!(
        fold_sessions(&[mk("UserPromptSubmit", 0), mk("SomethingNew", 1000)]).len(),
        1
    );
}

#[test]
fn post_tool_use_failure_from_a_deny_rule_keeps_working() {
    // Claude: a settings deny rule gives PreToolUse then PostToolUseFailure, with no PermissionRequest and no dialog
    let ev = load_fixture("claude_denied_by_rule.jsonl", None);
    assert!(ev.iter().all(|e| e.event != "PermissionRequest"));
    let s = one(&ev);
    assert_eq!(s.raw_state, SessionState::Working);
    assert_eq!(s.blocked_reason, None);
    assert_eq!(
        effective_state(&s, s.last_event_ms + 1000, &StateConfig::default(), &|_| {
            false
        }),
        SessionState::Working
    );
}

#[test]
fn unknown_fields_are_ignored_and_agent_id_is_kept() {
    let payload = serde_json::json!({
        "session_id": "c9", "cwd": "/w", "hook_event_name": "PostToolUse", "tool_name": "SubagentHandback",
        "agent_id": "agent-1", "agent_type": "x", "brand_new_field": {"nested": [1, 2, 3]}
    });
    let ev = normalize(
        "claude",
        &payload,
        T0,
        EnvInfo::default(),
        &NormalizeOptions::default(),
    )
    .unwrap();
    assert_eq!(ev.detail.agent_id.as_deref(), Some("agent-1"));
    assert_eq!(ev.session_key(), "claude:c9");
    let line = to_line(&ev);
    let back: Event = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(back, ev);
}

// ───────────── /clear continuity ─────────────

fn start_with(agent: &str, sid: &str, cwd: &str, ts: u64, source: &str) -> Event {
    let mut e = ev_at(agent, sid, cwd, "SessionStart", ts);
    e.detail.source = Some(source.into());
    e
}

fn end_with(agent: &str, sid: &str, cwd: &str, ts: u64, reason: &str) -> Event {
    let mut e = ev_at(agent, sid, cwd, "SessionEnd", ts);
    e.detail.reason = Some(reason.into());
    e
}

/// Old session `old` claims KAN-1 and ends with `reason`; `new` starts with `source` a second later.
fn clear_board(
    old: (&str, &str, &str),
    reason: &str,
    new: (&str, &str, &str),
    source: &str,
    extra_ops: Vec<TaskOp>,
) -> kanban_core::board::BoardSnapshot {
    let events = vec![
        start_with(old.0, old.1, old.2, T0, "startup"),
        ev_at(old.0, old.1, old.2, "UserPromptSubmit", T0 + 1000),
        end_with(old.0, old.1, old.2, T0 + 5 * MIN, reason),
        start_with(new.0, new.1, new.2, T0 + 5 * MIN + 1000, source),
        ev_at(new.0, new.1, new.2, "UserPromptSubmit", T0 + 5 * MIN + 2000),
    ];
    let mut ops = vec![
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limiting"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 2000,
            Some("KAN-1"),
            Some(&format!("{}:{}", old.0, old.1)),
            None,
        ),
    ];
    ops.extend(extra_ops);
    let ledger = fold_tasks(&ops);
    build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 6 * MIN,
        &StateConfig::default(),
        &|_| false,
    )
}

fn task_of(snap: &kanban_core::board::BoardSnapshot, key: &str) -> (Option<String>, Assignment) {
    let v = snap
        .all_sessions()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("{key} missing"));
    (v.task_id.clone(), v.assignment)
}

#[test]
fn clear_successor_inherits_the_explicit_claim() {
    let w = "/work/app-login";
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", w),
        "clear",
        vec![],
    );
    assert_eq!(
        task_of(&snap, "claude:new"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );
    assert_eq!(
        task_of(&snap, "claude:old"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );
    assert!(snap.unassigned.is_empty());
}

#[test]
fn clear_inheritance_is_chained_and_matches_by_worktree() {
    // Two /clear in a row; the second one starts from a subdirectory of the same worktree
    let mut events = vec![
        start_with("claude", "a", "/work/app-login", T0, "startup"),
        end_with("claude", "a", "/work/app-login", T0 + MIN, "clear"),
        start_with("claude", "b", "/work/app-login", T0 + MIN + 500, "clear"),
        end_with("claude", "b", "/work/app-login", T0 + 2 * MIN, "clear"),
        start_with(
            "claude",
            "c",
            "/work/app-login/src",
            T0 + 2 * MIN + 500,
            "clear",
        ),
    ];
    for boundary in &mut events[1..] {
        boundary.worktree = Some("/work/app-login".into());
    }
    let ledger = fold_tasks(&[
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limiting"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("claude:a"),
            None,
        ),
    ]);
    let g = StaticGitResolver::default()
        .with(
            "/work/app-login",
            "/work/app/.git",
            "/work/app-login",
            Some("feature/login"),
        )
        .with(
            "/work/app-login/src",
            "/work/app/.git",
            "/work/app-login",
            Some("feature/login"),
        );
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &g,
        T0 + 3 * MIN,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(task_of(&snap, "claude:c").0.as_deref(), Some("KAN-1"));
    assert_eq!(task_of(&snap, "claude:b").1, Assignment::Claimed);

    events[4].worktree = None;
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &g,
        T0 + 3 * MIN,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(task_of(&snap, "claude:b").1, Assignment::Claimed);
    assert_eq!(task_of(&snap, "claude:c"), (None, Assignment::Unassigned));
}

#[test]
fn clear_inheritance_has_strict_conditions() {
    let w = "/work/app-login";
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("codex", "new", w),
        "clear",
        vec![],
    );
    assert_eq!(task_of(&snap, "codex:new"), (None, Assignment::Unassigned));
    // A different worktree does not inherit (and /work/api has no binding)
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", "/work/api"),
        "clear",
        vec![],
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
    let snap = clear_board(
        ("claude", "old", w),
        "prompt_input_exit",
        ("claude", "new", "/work/api"),
        "clear",
        vec![],
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
    let snap = clear_board(
        ("claude", "old", "/work/api"),
        "prompt_input_exit",
        ("claude", "new", "/work/api"),
        "clear",
        vec![],
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
    let snap = clear_board(
        ("claude", "old", "/work/api"),
        "clear",
        ("claude", "new", "/work/api"),
        "startup",
        vec![],
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
    let events = vec![
        start_with("claude", "old", "/work/api", T0, "startup"),
        end_with("claude", "old", "/work/api", T0 + MIN, "clear"),
        start_with("claude", "new", "/work/api", T0 + MIN + 500, "clear"),
    ];
    let ledger = fold_tasks(&[op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x"))]);
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 2 * MIN,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
    let events = vec![
        start_with("claude", "old", "/work/api", T0, "startup"),
        end_with("claude", "old", "/work/api", T0 + MIN, "clear"),
        start_with("claude", "new", "/work/api", T0 + 3_600_000, "clear"),
    ];
    let ledger = fold_tasks(&[
        op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x")),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("claude:old"),
            None,
        ),
    ]);
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 3_700_000,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
}

#[test]
fn clear_successor_own_claim_and_release_win() {
    let w = "/work/app-login";
    let ops = vec![
        op(
            TaskOpKind::Create,
            T0 + 3000,
            Some("KAN-2"),
            None,
            Some("other"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 5 * MIN + 3000,
            Some("KAN-2"),
            Some("claude:new"),
            None,
        ),
    ];
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", w),
        "clear",
        ops,
    );
    assert_eq!(
        task_of(&snap, "claude:new"),
        (Some("KAN-2".into()), Assignment::Claimed)
    );
    let ops = vec![op(
        TaskOpKind::Release,
        T0 + 5 * MIN + 3000,
        None,
        Some("claude:new"),
        None,
    )];
    let snap = clear_board(
        ("claude", "old", "/work/api"),
        "clear",
        ("claude", "new", "/work/api"),
        "clear",
        ops,
    );
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
}

fn board_at(events: &[Event], ops: &[TaskOp], now: u64) -> kanban_core::board::BoardSnapshot {
    build_board(
        &fold_sessions(events),
        &fold_tasks(ops),
        &git(),
        now,
        &StateConfig::default(),
        &|_| false,
    )
}

fn two_tasks_claimed_by(a: &str, b: &str) -> Vec<TaskOp> {
    vec![
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limiting"),
        ),
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-2"),
            None,
            Some("audit log"),
        ),
        op(TaskOpKind::Claim, T0 + 1, Some("KAN-1"), Some(a), None),
        op(TaskOpKind::Claim, T0 + 2, Some("KAN-2"), Some(b), None),
    ]
}

#[test]
fn interleaved_clears_in_one_worktree_pair_each_start_with_its_own_end() {
    let w = "/work/api";
    let t = T0 + MIN;
    let mut events = vec![
        start_with("claude", "x", w, T0, "startup"),
        start_with("claude", "y", w, T0 + 10, "startup"),
        end_with("claude", "x", w, t, "clear"),
        start_with("claude", "x2", w, t + 300, "clear"),
        end_with("claude", "y", w, t + 1_000, "clear"),
        start_with("claude", "y2", w, t + 1_300, "clear"),
    ];
    let ops = two_tasks_claimed_by("claude:x", "claude:y");
    let snap = board_at(&events, &ops, t + 5_000);
    assert_eq!(
        task_of(&snap, "claude:x2"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );
    assert_eq!(
        task_of(&snap, "claude:y2"),
        (Some("KAN-2".into()), Assignment::Claimed)
    );

    // Both clear before either new session starts: two ends qualify for each start → leave both unmatched
    events[4].ts_ms = t + 100;
    events[3].ts_ms = t + 200;
    events[5].ts_ms = t + 300;
    let snap = board_at(&events, &ops, t + 5_000);
    assert_eq!(task_of(&snap, "claude:x2"), (None, Assignment::Unassigned));
    assert_eq!(task_of(&snap, "claude:y2"), (None, Assignment::Unassigned));

    // Pane IDs disambiguate the two eligible ends.
    for (i, pane) in [(2, "%1"), (3, "%1"), (4, "%2"), (5, "%2")] {
        events[i].env.tmux_pane = Some(pane.into());
    }
    let snap = board_at(&events, &ops, t + 5_000);
    assert_eq!(task_of(&snap, "claude:x2").0.as_deref(), Some("KAN-1"));
    assert_eq!(task_of(&snap, "claude:y2").0.as_deref(), Some("KAN-2"));
}

#[test]
fn clear_with_equal_timestamps() {
    let w = "/work/api";
    let t = T0 + MIN;
    let ops = two_tasks_claimed_by("claude:x", "claude:y");
    let events = vec![
        start_with("claude", "x", w, T0, "startup"),
        end_with("claude", "x", w, t, "clear"),
        start_with("claude", "x2", w, t, "clear"),
    ];
    assert_eq!(
        task_of(&board_at(&events, &ops, t + 1_000), "claude:x2")
            .0
            .as_deref(),
        Some("KAN-1")
    );
    let events = vec![
        start_with("claude", "x", w, T0, "startup"),
        start_with("claude", "y", w, T0, "startup"),
        end_with("claude", "x", w, t, "clear"),
        end_with("claude", "y", w, t, "clear"),
        start_with("claude", "n", w, t + 200, "clear"),
    ];
    assert_eq!(
        task_of(&board_at(&events, &ops, t + 1_000), "claude:n"),
        (None, Assignment::Unassigned)
    );
}

#[test]
fn a_clear_start_cannot_pair_with_an_end_logged_later_in_the_same_millisecond() {
    let w = "/work/api";
    let t = T0 + MIN;
    let events = [
        start_with("claude", "old", w, T0, "startup"),
        start_with("claude", "new", w, t, "clear"),
        end_with("claude", "old", w, t, "clear"),
    ];
    let ops = two_tasks_claimed_by("claude:old", "claude:other");
    let snap = board_at(&events, &ops, t + 1_000);
    assert_eq!(task_of(&snap, "claude:new"), (None, Assignment::Unassigned));
}

#[test]
fn two_same_millisecond_clear_starts_competing_for_one_end_are_unmatched() {
    let w = "/work/api";
    let t = T0 + MIN;
    let events = [
        start_with("claude", "old", w, T0, "startup"),
        end_with("claude", "old", w, t, "clear"),
        start_with("claude", "z", w, t, "clear"),
        start_with("claude", "a", w, t, "clear"),
    ];
    let ops = two_tasks_claimed_by("claude:old", "claude:other");
    let snap = board_at(&events, &ops, t + 1_000);
    for key in ["claude:z", "claude:a"] {
        assert_eq!(task_of(&snap, key), (None, Assignment::Unassigned));
    }
}

#[test]
fn three_clears_within_a_minute_each_inherit_from_their_own_predecessor() {
    let w = "/work/api";
    let t = T0 + MIN;
    let events = vec![
        start_with("claude", "a", w, T0, "startup"),
        end_with("claude", "a", w, t, "clear"),
        start_with("claude", "b", w, t + 500, "clear"),
        end_with("claude", "b", w, t + 10_000, "clear"),
        start_with("claude", "c", w, t + 10_500, "clear"),
        end_with("claude", "c", w, t + 20_000, "clear"),
        start_with("claude", "d", w, t + 20_500, "clear"),
    ];
    // a holds KAN-1; b switches to KAN-2 before its own /clear
    let ops = vec![
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limiting"),
        ),
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-2"),
            None,
            Some("audit log"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("claude:a"),
            None,
        ),
        op(
            TaskOpKind::Claim,
            t + 5_000,
            Some("KAN-2"),
            Some("claude:b"),
            None,
        ),
    ];
    let snap = board_at(&events, &ops, t + 30_000);
    assert_eq!(task_of(&snap, "claude:a").0.as_deref(), Some("KAN-1"));
    assert_eq!(
        task_of(&snap, "claude:b").0.as_deref(),
        Some("KAN-2"),
        "b's own claim"
    );
    assert_eq!(
        task_of(&snap, "claude:c").0.as_deref(),
        Some("KAN-2"),
        "c continues b, not a"
    );
    assert_eq!(
        task_of(&snap, "claude:d").0.as_deref(),
        Some("KAN-2"),
        "d continues c, never looks forward"
    );

    let snap = board_at(&events, &ops[..3], t + 30_000);
    for k in ["claude:b", "claude:c", "claude:d"] {
        assert_eq!(
            task_of(&snap, k),
            (Some("KAN-1".into()), Assignment::Claimed),
            "{k}"
        );
    }
}

#[test]
fn clear_handoff_survives_later_release_reclaim_and_resume_of_the_old_session() {
    let w = "/work/app-login";
    let base = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", w),
        "clear",
        vec![],
    );
    assert_eq!(task_of(&base, "claude:new").0.as_deref(), Some("KAN-1"));
    let later = T0 + 5 * MIN + 10_000;
    let ops = |extra: Vec<TaskOp>| {
        let mut v = vec![op(
            TaskOpKind::Create,
            T0 + 3000,
            Some("KAN-2"),
            None,
            Some("other"),
        )];
        v.extend(extra);
        v
    };
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", w),
        "clear",
        ops(vec![op(
            TaskOpKind::Release,
            later,
            None,
            Some("claude:old"),
            None,
        )]),
    );
    assert_eq!(
        task_of(&snap, "claude:new"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );
    let snap = clear_board(
        ("claude", "old", w),
        "clear",
        ("claude", "new", w),
        "clear",
        ops(vec![op(
            TaskOpKind::Claim,
            later,
            Some("KAN-2"),
            Some("claude:old"),
            None,
        )]),
    );
    assert_eq!(task_of(&snap, "claude:old").0.as_deref(), Some("KAN-2"));
    assert_eq!(
        task_of(&snap, "claude:new"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );

    // `claude --resume old` later: the old session lives again (same id) and its end markers are cleared
    let events = vec![
        start_with("claude", "old", w, T0, "startup"),
        end_with("claude", "old", w, T0 + 5 * MIN, "clear"),
        start_with("claude", "new", w, T0 + 5 * MIN + 1000, "clear"),
        start_with("claude", "old", w, T0 + 20 * MIN, "resume"),
        ev_at("claude", "old", w, "UserPromptSubmit", T0 + 20 * MIN + 1000),
    ];
    let ops = vec![
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limiting"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 2000,
            Some("KAN-1"),
            Some("claude:old"),
            None,
        ),
    ];
    let sessions = fold_sessions(&events);
    let old = sessions.iter().find(|s| s.key == "claude:old").unwrap();
    assert!(
        !old.ended && old.end_reason.is_none(),
        "resume clears the live end markers"
    );
    assert_eq!(old.clear_ends.len(), 1, "…but not the /clear record");
    let snap = board_at(&events, &ops, T0 + 21 * MIN);
    assert_eq!(
        task_of(&snap, "claude:new"),
        (Some("KAN-1".into()), Assignment::Claimed)
    );
}

#[test]
fn a_repeated_clear_end_is_handed_off_once() {
    // The same SessionEnd(clear) logged twice (hook registered at two layers) must not feed a second, unrelated start
    let w = "/work/api";
    let t = T0 + MIN;
    let events = vec![
        start_with("claude", "a", w, T0, "startup"),
        end_with("claude", "a", w, t, "clear"),
        end_with("claude", "a", w, t + 5, "clear"),
        start_with("claude", "b", w, t + 300, "clear"),
        start_with("claude", "z", w, t + 20_000, "clear"),
    ];
    let ops = two_tasks_claimed_by("claude:a", "claude:other");
    let snap = board_at(&events, &ops, t + 30_000);
    assert_eq!(task_of(&snap, "claude:b").0.as_deref(), Some("KAN-1"));
    assert_eq!(task_of(&snap, "claude:z"), (None, Assignment::Unassigned));
}

// ───────────── reading: skip bad lines ─────────────

#[test]
fn bad_lines_are_skipped_and_counted() {
    let out = read_events_file(&fixture_path("bad_lines.jsonl")).unwrap();
    assert_eq!(out.events.len(), 3);
    assert_eq!(out.bad_lines, 4);
    let sessions = fold_sessions(&out.events);
    assert_eq!(sessions.len(), 2);
    let good = sessions.iter().find(|s| s.session_id == "good-1").unwrap();
    assert_eq!(good.raw_state, SessionState::Working);
    assert!(sessions.iter().any(|s| s.session_id == "future-1"));
}

#[test]
fn missing_file_is_empty() {
    let out = read_events_file(&PathBuf::from("/nonexistent/events.jsonl")).unwrap();
    assert!(out.events.is_empty());
}

#[test]
fn tailer_handles_partial_lines_and_truncation() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("events.jsonl");
    let ev = load_fixture("claude_basic.jsonl", None);
    let l0 = to_line(&ev[0]);
    let l1 = to_line(&ev[1]);
    let mut t = Tailer::new(&p);
    assert!(t.poll().unwrap().is_empty(), "missing file → empty");

    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .unwrap();
    f.write_all(l0.as_bytes()).unwrap();
    f.write_all(&l1.as_bytes()[..10]).unwrap(); // partial line
    assert_eq!(t.poll().unwrap().len(), 1);
    f.write_all(&l1.as_bytes()[10..]).unwrap();
    f.write_all(b"garbage line\n").unwrap();
    let got = t.poll().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].event, "UserPromptSubmit");
    assert_eq!(t.bad_lines(), 1);

    std::fs::write(&p, to_line(&ev[6])).unwrap();
    let got = t.poll().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].event, "Stop");
}

#[test]
fn parse_events_counts_non_objects() {
    let out = parse_events("{}\n42\nnull\n");
    assert_eq!(out.events.len(), 0);
    assert_eq!(out.bad_lines, 3);
}

// ───────────── tasks: claim, branch grouping, unassigned, notifications ─────────────

fn op(
    kind: TaskOpKind,
    ts: u64,
    task: Option<&str>,
    session: Option<&str>,
    text: Option<&str>,
) -> TaskOp {
    let mut o = TaskOp::new(kind, ts);
    o.task = task.map(Into::into);
    o.session = session.map(Into::into);
    o.text = text.map(Into::into);
    o
}

/// Two repos, three worktrees:
/// /work/app (main), /work/app-login (feature/login), /work/api (feature/ratelimit)
fn git() -> StaticGitResolver {
    StaticGitResolver::default()
        .with("/work/app", "/work/app/.git", "/work/app", Some("main"))
        .with(
            "/work/app-login",
            "/work/app/.git",
            "/work/app-login",
            Some("feature/login"),
        )
        .with(
            "/work/api",
            "/work/api/.git",
            "/work/api",
            Some("feature/ratelimit"),
        )
}

fn ev_at(agent: &str, sid: &str, cwd: &str, name: &str, ts: u64) -> Event {
    Event {
        v: 1,
        ts_ms: ts,
        agent: agent.into(),
        event: name.into(),
        session_id: sid.into(),
        cwd: cwd.into(),
        ..Default::default()
    }
}

fn blocked(agent: &str, sid: &str, cwd: &str, ts: u64) -> Event {
    let mut e = ev_at(agent, sid, cwd, "PermissionRequest", ts);
    e.detail.tool_name = Some("Bash".into());
    e
}

#[test]
fn idle_sessions_age_out_like_session_end_and_revive_on_activity() {
    let ledger = fold_tasks(&[
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("Update API"),
        ),
        op(
            TaskOpKind::Claim,
            T0,
            Some("KAN-1"),
            Some("codex:mine"),
            None,
        ),
    ]);
    let mut stop = ev_at("codex", "mine", "/work/api", "Stop", T0 - 1);
    stop.detail.last_message = Some("NEXT: verify the update".into());
    let mut events = vec![
        stop,
        ev_at("codex", "mine", "/work/api", "Interrupt", T0),
        ev_at("claude", "stray", "/work/app", "SessionStart", T0),
    ];
    let cfg = StateConfig::default();
    let deadline = T0 + 12 * 60 * MIN;
    let snapshot = |events: &[Event], now| {
        build_board(&fold_sessions(events), &ledger, &NoGit, now, &cfg, &|_| {
            false
        })
    };
    let open_unassigned =
        |board: &kanban_core::BoardSnapshot| board.unassigned.iter().filter(|s| !s.ended).count();
    for now in [deadline - 1, deadline] {
        let board = snapshot(&events, now);
        let task = board.task("KAN-1").unwrap();
        assert_eq!(task.rollup, TaskRollup::Idle);
        assert_eq!(task.sessions[0].state, SessionState::Idle);
        assert!(!task.sessions[0].ended);
        assert_eq!(open_unassigned(&board), 1);
    }

    let aged = snapshot(&events, deadline + 1);
    let mut ended_events = events.clone();
    ended_events.push(ev_at("codex", "mine", "/work/api", "SessionEnd", T0 + 1));
    let ended = snapshot(&ended_events, T0 + 1);
    for board in [&aged, &ended] {
        let task = board.task("KAN-1").unwrap();
        assert_eq!(task.rollup, TaskRollup::Open);
        assert_eq!(task.sessions[0].state, SessionState::Idle);
        assert!(task.sessions[0].ended);
        assert!(task.sessions[0].half_done);
        assert_eq!(task.next_step.as_ref().unwrap().text, "verify the update");
    }
    assert_eq!(aged.unassigned.len(), 1);
    assert_eq!(open_unassigned(&aged), 0);
    assert_eq!(aged.unassigned[0].state, SessionState::Completed);
    assert!(aged.unassigned[0].ended);

    events.push(ev_at(
        "codex",
        "mine",
        "/work/api",
        "PostToolUse",
        deadline + 2,
    ));
    events.push(ev_at(
        "claude",
        "stray",
        "/work/app",
        "PreCompact",
        deadline + 2,
    ));
    let revived = snapshot(&events, deadline + 2);
    assert_eq!(revived.task("KAN-1").unwrap().rollup, TaskRollup::Idle);
    assert_eq!(open_unassigned(&revived), 1);
    for session in revived.all_sessions() {
        assert_eq!(session.state, SessionState::Idle);
        assert!(!session.ended);
    }

    events.push(ev_at(
        "codex",
        "mine",
        "/work/api",
        "UserPromptSubmit",
        deadline + 3,
    ));
    let working = snapshot(&events, deadline + 3);
    assert_eq!(working.task("KAN-1").unwrap().rollup, TaskRollup::Working);
}

#[test]
fn quiet_working_and_needs_input_sessions_stay_open_and_stale() {
    for agent in ["claude", "codex"] {
        let events = [
            ev_at(agent, "working", "/work/api", "UserPromptSubmit", T0),
            blocked(agent, "waiting", "/work/api", T0),
        ];
        let cfg = StateConfig::default();
        let board = build_board(
            &fold_sessions(&events),
            &fold_tasks(&[]),
            &NoGit,
            T0 + cfg.idle_end_after_ms + 1,
            &cfg,
            &|_| false,
        );
        assert_eq!(board.unassigned.len(), 2);
        for session in &board.unassigned {
            assert_eq!(session.state, SessionState::Stale);
            assert!(!session.ended);
        }
    }
}

#[test]
fn branch_grouping_and_claim_override() {
    let mut create = op(
        TaskOpKind::Create,
        T0,
        Some("KAN-1"),
        None,
        Some("login page redirect"),
    );
    create.repo_id = Some("/work/app/.git".into());
    create.branch = Some("feature/login".into());
    let ops = vec![
        create,
        op(
            TaskOpKind::Create,
            T0 + 1,
            Some("KAN-2"),
            None,
            Some("rate limit"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 2,
            Some("KAN-2"),
            Some("claude:s3"),
            None,
        ),
    ];
    let ledger = fold_tasks(&ops);
    let events = vec![
        ev_at(
            "claude",
            "s1",
            "/work/app-login",
            "UserPromptSubmit",
            T0 + 10,
        ),
        ev_at(
            "codex",
            "s2",
            "/work/app-login",
            "UserPromptSubmit",
            T0 + 20,
        ),
        ev_at(
            "claude",
            "s3",
            "/work/app-login",
            "UserPromptSubmit",
            T0 + 30,
        ),
        ev_at("claude", "s4", "/work/app", "UserPromptSubmit", T0 + 40), // main: not auto-bound
        ev_at("codex", "s5", "/tmp/scratch", "UserPromptSubmit", T0 + 50), // not a git repo
    ];
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 60,
        &StateConfig::default(),
        &|_| false,
    );

    let ab1 = snap.task("KAN-1").unwrap();
    let keys: Vec<&str> = ab1.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        vec!["codex:s2", "claude:s1"],
        "Claude and Codex sessions on the same branch belong to the same task"
    );
    assert!(ab1
        .sessions
        .iter()
        .all(|s| s.assignment == Assignment::Branch));

    let ab2 = snap.task("KAN-2").unwrap();
    assert_eq!(ab2.sessions.len(), 1);
    assert_eq!(ab2.sessions[0].key, "claude:s3");
    assert_eq!(ab2.sessions[0].assignment, Assignment::Claimed);

    let un: Vec<&str> = snap.unassigned.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(un, vec!["codex:s5", "claude:s4"]);
    assert!(snap
        .unassigned
        .iter()
        .all(|s| s.task_id.is_none() && s.assignment == Assignment::Unassigned));
}

#[test]
fn claim_on_feature_branch_binds_later_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let board = Kanban::open(dir.path());
    let id = board
        .create_task("login page redirect", "user", None, T0)
        .unwrap();
    assert_eq!(id, "KAN-1");
    let gi = GitInfo {
        repo_id: "/work/app/.git".into(),
        worktree: "/work/app-login".into(),
        branch: Some("feature/login".into()),
    };
    board
        .claim(
            "claude:s1",
            ClaimTarget::Existing("kan-1".into()),
            Some(&gi),
            T0 + 1,
        )
        .unwrap();
    let ledger = board.store().load().unwrap();
    assert_eq!(
        ledger.claims.get("claude:s1").map(String::as_str),
        Some("KAN-1")
    );
    assert_eq!(ledger.tasks[0].bindings.len(), 1);

    let events = vec![ev_at(
        "codex",
        "later",
        "/work/app-login",
        "SessionStart",
        T0 + 100,
    )];
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 200,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(snap.task("KAN-1").unwrap().sessions[0].key, "codex:later");

    let main = GitInfo {
        repo_id: "/work/app/.git".into(),
        worktree: "/work/app".into(),
        branch: Some("main".into()),
    };
    let id2 = board
        .claim(
            "claude:s9",
            ClaimTarget::New("small fix on main".into()),
            Some(&main),
            T0 + 2,
        )
        .unwrap();
    assert_eq!(id2, "KAN-2");
    assert!(board
        .store()
        .load()
        .unwrap()
        .get("KAN-2")
        .unwrap()
        .bindings
        .is_empty());

    assert!(board
        .claim(
            "claude:s1",
            ClaimTarget::Existing("KAN-99".into()),
            None,
            T0 + 3
        )
        .is_err());
}

#[test]
fn done_task_releases_branch_binding() {
    let mut create = op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x"));
    create.repo_id = Some("/work/api/.git".into());
    create.branch = Some("feature/ratelimit".into());
    let ops = vec![
        create,
        op(TaskOpKind::Done, T0 + 5, Some("KAN-1"), None, None),
    ];
    let ledger = fold_tasks(&ops);
    assert_eq!(ledger.tasks[0].status, TaskStatus::Done);
    let events = vec![ev_at("codex", "n1", "/work/api", "SessionStart", T0 + 10)];
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &git(),
        T0 + 20,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(
        snap.unassigned.len(),
        1,
        "after the task is done, a new session on the same branch goes back to unassigned"
    );
}

#[test]
fn unassigned_sessions_never_notify() {
    let ops = vec![
        op(
            TaskOpKind::Create,
            T0,
            Some("KAN-1"),
            None,
            Some("rate limit"),
        ),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("codex:mine"),
            None,
        ),
    ];
    let ledger = fold_tasks(&ops);
    let events = vec![
        ev_at("codex", "mine", "/work/api", "UserPromptSubmit", T0 + 10),
        ev_at("claude", "stray", "/tmp/x", "UserPromptSubmit", T0 + 10),
    ];
    let cfg = StateConfig::default();
    let before = build_board(
        &fold_sessions(&events),
        &ledger,
        &NoGit,
        T0 + 20,
        &cfg,
        &|_| false,
    );
    assert!(before.notifications().is_empty());

    let mut events2 = events.clone();
    events2.push(blocked("codex", "mine", "/work/api", T0 + 30));
    events2.push(blocked("claude", "stray", "/tmp/x", T0 + 30));
    let after = build_board(
        &fold_sessions(&events2),
        &ledger,
        &NoGit,
        T0 + 40,
        &cfg,
        &|_| false,
    );

    let stray = after
        .unassigned
        .iter()
        .find(|s| s.key == "claude:stray")
        .unwrap();
    assert_eq!(stray.state, SessionState::NeedsInput);
    assert!(
        !stray.notifiable,
        "an unassigned session does not notify even when it needs_input"
    );

    let fresh = new_notifications(Some(&before), &after);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].kind, NotificationKind::SessionNeedsInput);
    assert_eq!(fresh[0].session_key.as_deref(), Some("codex:mine"));
    assert_eq!(after.task("KAN-1").unwrap().rollup, TaskRollup::NeedsYou);

    assert!(new_notifications(Some(&after), &after).is_empty());
}

#[test]
fn done_task_sessions_do_not_notify() {
    let ops = vec![
        op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x")),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("codex:a"),
            None,
        ),
        op(
            TaskOpKind::Done,
            T0 + 2,
            Some("KAN-1"),
            Some("codex:a"),
            None,
        ),
    ];
    let ledger = fold_tasks(&ops);
    let events = vec![blocked("codex", "a", "/w", T0 + 10)];
    let snap = build_board(
        &fold_sessions(&events),
        &ledger,
        &NoGit,
        T0 + 20,
        &StateConfig::default(),
        &|_| false,
    );
    assert_eq!(snap.task("KAN-1").unwrap().sessions.len(), 1);
    assert!(snap.notifications().is_empty());
}

#[test]
fn block_note_done_lifecycle() {
    let ops = vec![
        op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x")),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("claude:a"),
            None,
        ),
        op(
            TaskOpKind::Note,
            T0 + 2,
            Some("KAN-1"),
            Some("claude:a"),
            Some("check the middleware first"),
        ),
        op(
            TaskOpKind::Block,
            T0 + 3,
            Some("KAN-1"),
            Some("claude:a"),
            Some("need the staging API key"),
        ),
    ];
    let ledger = fold_tasks(&ops);
    let t = ledger.get("KAN-1").unwrap();
    assert_eq!(t.status, TaskStatus::Blocked);
    assert_eq!(t.activity.len(), 3);
    let snap = build_board(
        &[],
        &ledger,
        &NoGit,
        T0 + 10,
        &StateConfig::default(),
        &|_| false,
    );
    let n = snap.notifications();
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].kind, NotificationKind::TaskBlocked);

    let mut ops2 = ops.clone();
    ops2.push(op(TaskOpKind::Unblock, T0 + 4, Some("KAN-1"), None, None));
    ops2.push(op(TaskOpKind::Done, T0 + 5, Some("KAN-1"), None, None));
    let l2 = fold_tasks(&ops2);
    assert_eq!(l2.get("KAN-1").unwrap().status, TaskStatus::Done);
    ops2.push(op(TaskOpKind::Reopen, T0 + 6, Some("KAN-1"), None, None));
    assert_eq!(
        fold_tasks(&ops2).get("KAN-1").unwrap().status,
        TaskStatus::Open
    );
}

#[test]
fn release_removes_claim() {
    let ops = vec![
        op(TaskOpKind::Create, T0, Some("KAN-1"), None, Some("x")),
        op(
            TaskOpKind::Claim,
            T0 + 1,
            Some("KAN-1"),
            Some("claude:a"),
            None,
        ),
        op(TaskOpKind::Release, T0 + 2, None, Some("claude:a"), None),
    ];
    let ledger = fold_tasks(&ops);
    assert!(ledger.claims.is_empty());
}

#[test]
fn task_ids_are_sequential_under_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let p = path.clone();
            std::thread::spawn(move || {
                Kanban::open(p)
                    .create_task(&format!("t{i}"), "user", None, T0)
                    .unwrap()
            })
        })
        .collect();
    let mut ids: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 8, "parallel creates do not collide on ids");
}

#[test]
fn claude_notification_alone_triggers_needs_input() {
    let ev = load_fixture("claude_basic.jsonl", None);
    // Only a prompt + Notification(permission_prompt); no PermissionRequest
    let events = vec![ev[1].clone(), ev[4].clone()];
    assert_eq!(events[1].event, "Notification");
    let s = one(&events);
    assert_eq!(s.raw_state, SessionState::NeedsInput);
    let r = s.blocked_reason.clone().unwrap_or_default();
    assert!(r.starts_with("permission_prompt"), "{r}");
    let events = vec![ev[1].clone(), ev[7].clone()];
    assert_eq!(
        ev[7].detail.notification_type.as_deref(),
        Some("idle_prompt")
    );
    assert_eq!(one(&events).raw_state, SessionState::Working);
}

/// #33: a `codex exec` run can end without its `Stop` hook. Codex's own rollout still records
/// whether each turn finished, matched by `turn_id`.
mod codex_end_without_stop {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn hook_line(
        agent: &str,
        event: &str,
        at: u64,
        turn: Option<&str>,
        transcript: &Path,
    ) -> String {
        let mut line = serde_json::json!({
            "v": 1, "ts_ms": T0 + at * 1000, "agent": agent, "session_id": "exec",
            "event": event, "cwd": "/tmp", "transcript_path": transcript,
            "detail": {"tool_name": "Bash"},
        });
        if let Some(turn) = turn {
            line["turn_id"] = turn.into();
        }
        line.to_string() + "\n"
    }

    fn header() -> String {
        serde_json::json!({"type": "session_meta", "payload": {"id": "exec"}}).to_string() + "\n"
    }

    fn rollout_line(kind: &str, turn: &str) -> String {
        serde_json::json!({"type": "event_msg", "payload": {"type": kind, "turn_id": turn}})
            .to_string()
            + "\n"
    }

    /// Writes an exec run that ends without `Stop`, and a rollout with the given markers.
    fn ended_mid_turn(agent: &str, rollout: Option<&[(&str, &str)]>) -> Session {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        if let Some(markers) = rollout {
            let mut text =
                serde_json::json!({"type": "session_meta", "payload": {"id": "exec", "originator": "codex_exec"}})
                    .to_string() + "\n";
            for (kind, turn) in markers {
                text += &rollout_line(kind, turn);
            }
            fs::write(&transcript, text).unwrap();
        }
        let turn = (agent == "codex").then_some("turn-1");
        let events = hook_line(agent, "SessionStart", 0, None, &transcript)
            + &hook_line(agent, "UserPromptSubmit", 1, turn, &transcript)
            + &hook_line(agent, "PostToolUse", 2, turn, &transcript)
            + &hook_line(agent, "SessionEnd", 3, None, &transcript);
        let mut sessions = fold_sessions(&parse_events(&events).events);
        kanban_core::session::confirm_codex_completions(&mut sessions);
        assert_eq!(sessions.len(), 1);
        sessions.remove(0)
    }

    fn state(s: &Session) -> (SessionState, bool) {
        let state = effective_state(s, T0 + 10_000, &StateConfig::default(), &|_| false);
        (state, kanban_core::session::half_done(s))
    }

    #[test]
    fn a_completed_turn_in_the_rollout_ends_completed() {
        let s = ended_mid_turn(
            "codex",
            Some(&[("task_started", "turn-1"), ("task_complete", "turn-1")]),
        );
        assert_eq!(s.open_turns_at_end, ["turn-1"]);
        assert_eq!(state(&s), (SessionState::Completed, false));
    }

    #[test]
    fn the_board_reads_the_rollout_when_it_reads_the_logs() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        fs::write(
            &transcript,
            header() + &rollout_line("task_complete", "turn-1"),
        )
        .unwrap();
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), &transcript)
            + &hook_line("codex", "SessionEnd", 2, None, &transcript);
        fs::write(dir.path().join("events.jsonl"), events).unwrap();

        let snapshot = Kanban::open(dir.path())
            .snapshot_with(T0 + 10_000, &NoGit, &|_| false)
            .unwrap();
        assert_eq!(snapshot.unassigned[0].state, SessionState::Completed);
        assert!(!snapshot.unassigned[0].half_done);
    }

    #[test]
    fn an_aborted_turn_stays_half_done() {
        let s = ended_mid_turn(
            "codex",
            Some(&[("task_started", "turn-1"), ("turn_aborted", "turn-1")]),
        );
        assert_eq!(state(&s), (SessionState::Idle, true));
    }

    #[test]
    fn a_turn_without_its_own_marker_stays_half_done() {
        for markers in [
            &[("task_started", "turn-1")][..],
            &[("task_complete", "turn-0"), ("task_started", "turn-1")][..],
            &[][..],
        ] {
            let s = ended_mid_turn("codex", Some(markers));
            assert_eq!(state(&s), (SessionState::Idle, true), "{markers:?}");
        }
        let missing = ended_mid_turn("codex", None);
        assert_eq!(state(&missing), (SessionState::Idle, true));
    }

    #[test]
    fn claude_ending_while_working_stays_half_done() {
        let s = ended_mid_turn("claude", Some(&[("task_complete", "turn-1")]));
        assert!(s.open_turns_at_end.is_empty());
        assert_eq!(state(&s), (SessionState::Idle, true));
    }

    #[test]
    fn a_stop_before_the_end_needs_no_rollout() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("missing.jsonl");
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), &transcript)
            + &hook_line("codex", "Stop", 2, Some("turn-1"), &transcript)
            + &hook_line("codex", "SessionEnd", 3, None, &transcript);
        let s = one(&parse_events(&events).events);
        assert!(s.open_turns_at_end.is_empty());
        assert_eq!(state(&s), (SessionState::Completed, false));
    }

    #[test]
    fn every_live_turn_must_complete() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-a"), &transcript)
            + &hook_line("codex", "UserPromptSubmit", 2, Some("turn-b"), &transcript)
            + &hook_line("codex", "PostToolUse", 3, Some("turn-a"), &transcript)
            + &hook_line("codex", "SessionEnd", 4, None, &transcript);
        let fold = |rollout: String| {
            fs::write(&transcript, header() + &rollout).unwrap();
            let mut sessions = fold_sessions(&parse_events(&events).events);
            kanban_core::session::confirm_codex_completions(&mut sessions);
            state(&sessions[0])
        };

        let one_aborted =
            rollout_line("task_complete", "turn-a") + &rollout_line("turn_aborted", "turn-b");
        assert_eq!(fold(one_aborted), (SessionState::Idle, true));
        let both =
            rollout_line("task_complete", "turn-b") + &rollout_line("task_complete", "turn-a");
        assert_eq!(fold(both), (SessionState::Completed, false));
    }

    #[test]
    fn a_completion_with_an_error_stays_half_done() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        let failed = serde_json::json!({"type": "event_msg", "payload": {
            "type": "task_complete", "turn_id": "turn-1", "error": {"message": "stream failed"},
        }});
        fs::write(&transcript, header() + &failed.to_string() + "\n").unwrap();
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), &transcript)
            + &hook_line("codex", "SessionEnd", 2, None, &transcript);
        let mut sessions = fold_sessions(&parse_events(&events).events);
        kanban_core::session::confirm_codex_completions(&mut sessions);
        assert_eq!(state(&sessions[0]), (SessionState::Idle, true));
    }

    #[test]
    fn only_this_sessions_regular_rollout_counts() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.jsonl");
        let foreign =
            serde_json::json!({"type": "session_meta", "payload": {"id": "someone-else"}});
        fs::write(
            &other,
            foreign.to_string() + "\n" + &rollout_line("task_complete", "turn-1"),
        )
        .unwrap();
        let fifo = dir.path().join("fifo");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());

        for transcript in [&other, &fifo] {
            let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), transcript)
                + &hook_line("codex", "SessionEnd", 2, None, transcript);
            let mut sessions = fold_sessions(&parse_events(&events).events);
            kanban_core::session::confirm_codex_completions(&mut sessions);
            assert_eq!(
                state(&sessions[0]),
                (SessionState::Idle, true),
                "{transcript:?}"
            );
        }
    }

    #[test]
    fn a_marker_cut_by_the_tail_window_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        let filler = serde_json::json!({"type": "response_item", "payload": {"text": "x".repeat(2 * 1024 * 1024)}});
        fs::write(
            &transcript,
            header() + &rollout_line("task_complete", "turn-1") + &filler.to_string() + "\n",
        )
        .unwrap();
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), &transcript)
            + &hook_line("codex", "SessionEnd", 2, None, &transcript);
        let mut sessions = fold_sessions(&parse_events(&events).events);
        kanban_core::session::confirm_codex_completions(&mut sessions);
        assert_eq!(state(&sessions[0]), (SessionState::Idle, true));
    }

    #[test]
    fn a_reader_looks_again_until_the_rollout_confirms_a_recent_end() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("rollout.jsonl");
        fs::write(&transcript, header()).unwrap();
        let events = hook_line("codex", "UserPromptSubmit", 1, Some("turn-1"), &transcript)
            + &hook_line("codex", "SessionEnd", 2, None, &transcript);
        fs::write(dir.path().join("events.jsonl"), &events).unwrap();
        let kanban = Kanban::open(dir.path());
        let ended = T0 + 2_000;

        let waiting = kanban.read_board_logs().unwrap();
        assert!(waiting.awaits_codex_rollout(ended + 1_000, 60_000));
        assert!(!waiting.awaits_codex_rollout(ended + 61_000, 60_000));
        fs::write(
            &transcript,
            header() + &rollout_line("task_complete", "turn-1"),
        )
        .unwrap();
        assert!(!kanban
            .read_board_logs()
            .unwrap()
            .awaits_codex_rollout(ended + 1_000, 60_000));
    }
}
