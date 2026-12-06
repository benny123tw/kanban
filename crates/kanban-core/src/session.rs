//! Session state machine (DESIGN §5.2–5.3): a pure fold of `events → sessions`.

use crate::schema::{Agent, Event, Kind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// The agent is running
    Working,
    /// Blocked on you: permission, question, or MCP form
    NeedsInput,
    /// This turn ended; waiting for your next prompt
    Idle,
    /// The session ended with nothing left unfinished
    Completed,
    /// working / needs_input with no events for too long (maybe Esc, or the process died)
    Stale,
}

impl SessionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            SessionState::Working => "working",
            SessionState::NeedsInput => "needs_input",
            SessionState::Idle => "idle",
            SessionState::Completed => "completed",
            SessionState::Stale => "stale",
        }
    }
}

/// Fold result (internal state; does not include derived stale / completed).
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub key: String,
    pub agent: Agent,
    pub session_id: String,
    pub cwd: String,
    pub transcript_path: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    /// Only Working / NeedsInput / Idle
    pub raw_state: SessionState,
    pub ended: bool,
    pub end_reason: Option<String>,
    /// When the last `SessionEnd` arrived (`None` while the session is live)
    pub ended_ms: Option<u64>,
    /// `source` of the `SessionStart` that began this session: startup / resume / clear / compact
    pub start_source: Option<String>,
    pub state_before_end: Option<SessionState>,
    pub interrupted: bool,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub session_title: Option<String>,
    pub last_message: Option<String>,
    pub next_step: Option<String>,
    /// When the turn that set `next_step` ended; later events such as `SessionEnd` leave it.
    pub next_step_ms: Option<u64>,
    pub last_turn_ended_with_question: bool,
    pub blocked_reason: Option<String>,
    pub last_error: Option<String>,
    pub tmux_pane: Option<String>,
    pub event_count: u64,
    /// Codex `turn_id`s that ended. A delayed `PermissionRequest` for one of them cannot reopen the dialog.
    pub ended_turns: HashSet<String>,
    /// Turn IDs observed in the current lifecycle that have yet to end.
    live_turns: HashSet<String>,
    /// Turn ID of the open approval, when known.
    pending_turn: Option<String>,
    /// Unpaired `(tool_use_id, tool_name)` of `PreToolUse` calls without a completion (oldest first, capped).
    pub in_flight_tools: Vec<(String, Option<String>)>,
    /// The tool call the open approval waits on, when known (only while needs_input)
    pub pending_tool: Option<String>,
    /// The first `SessionStart` with source `clear`, as it was at event time
    pub clear_start: Option<ClearMark>,
    /// Every `SessionEnd` with reason `clear`, as it was at event time. Never erased by a later resume, so a `/clear`
    /// handoff cannot be rewritten by later activity of the old session.
    pub clear_ends: Vec<ClearMark>,
}

/// Where and when a `/clear` boundary happened (DESIGN §5.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearMark {
    pub ts_ms: u64,
    /// Position in the log when folded together with the other sessions.
    pub event_order: Option<usize>,
    pub cwd: String,
    pub worktree: Option<String>,
    /// `TMUX_PANE` of the hook process, when known: the same terminal on both sides of a `/clear`
    pub tmux_pane: Option<String>,
}

impl ClearMark {
    fn of(s: &Session, ev: &Event, event_order: Option<usize>) -> Self {
        ClearMark {
            ts_ms: ev.ts_ms,
            event_order,
            cwd: s.cwd.clone(),
            worktree: ev.worktree.clone(),
            tmux_pane: ev.env.tmux_pane.clone().filter(|p| !p.is_empty()),
        }
    }
}

impl Session {
    fn new(ev: &Event) -> Self {
        Session {
            key: ev.session_key(),
            agent: ev.agent(),
            session_id: ev.session_id.clone(),
            cwd: ev.cwd.clone(),
            transcript_path: None,
            started_ms: ev.ts_ms,
            last_event_ms: ev.ts_ms,
            raw_state: SessionState::Idle,
            ended: false,
            end_reason: None,
            ended_ms: None,
            start_source: None,
            state_before_end: None,
            interrupted: false,
            first_prompt: None,
            last_prompt: None,
            session_title: None,
            last_message: None,
            next_step: None,
            next_step_ms: None,
            last_turn_ended_with_question: false,
            blocked_reason: None,
            last_error: None,
            tmux_pane: None,
            event_count: 0,
            ended_turns: HashSet::new(),
            live_turns: HashSet::new(),
            pending_turn: None,
            in_flight_tools: Vec::new(),
            pending_tool: None,
            clear_start: None,
            clear_ends: Vec::new(),
        }
    }

    pub fn resume_command(&self) -> Option<String> {
        match self.agent {
            Agent::Claude => Some(format!("claude --resume {}", self.session_id)),
            Agent::Codex => Some(format!("codex resume {}", self.session_id)),
            Agent::Unknown => None,
        }
    }
}

/// Apply one event.
pub fn apply(s: &mut Session, ev: &Event) {
    apply_event(s, ev, None);
}

fn apply_event(s: &mut Session, ev: &Event, event_order: Option<usize>) {
    s.event_count += 1;
    let kind = ev.kind();
    let turn = ev.turn_id.as_deref().filter(|t| !t.trim().is_empty());
    let live_turn = turn.filter(|t| !s.ended_turns.contains(*t));
    let late_blocked = match turn {
        Some(_) => live_turn.is_none(),
        None => s.ended,
    };
    if kind == Kind::Blocked && late_blocked {
        // Dropped whole: it says nothing about the session now, so it does not count as activity either
        return;
    }
    if !is_idle_notice(ev) {
        // `idle_prompt` reports the absence of activity; letting it bump the clock would delay stale detection
        s.last_event_ms = s.last_event_ms.max(ev.ts_ms);
    }
    if !ev.cwd.is_empty() {
        s.cwd = ev.cwd.clone();
    }
    if ev.transcript_path.is_some() {
        s.transcript_path = ev.transcript_path.clone();
    }
    if ev.env.tmux_pane.is_some() {
        s.tmux_pane = ev.env.tmux_pane.clone();
    }
    let revives = matches!(kind, Kind::Blocked | Kind::Prompt | Kind::SessionStart);
    if let Some(turn) = live_turn.filter(|_| !s.ended || revives) {
        s.live_turns.insert(turn.to_owned());
    }
    match kind {
        Kind::SessionStart => {
            // An async Codex start can follow activity from its first turn.
            if s.ended || s.live_turns.is_empty() {
                s.raw_state = SessionState::Idle;
                s.blocked_reason = None;
                s.in_flight_tools.clear();
            }
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            if s.start_source.is_none() {
                s.start_source = ev.detail.source.clone();
            }
            if s.clear_start.is_none() && ev.detail.source.as_deref() == Some("clear") {
                s.clear_start = Some(ClearMark::of(s, ev, event_order));
            }
            if ev.detail.session_title.is_some() {
                s.session_title = ev.detail.session_title.clone();
            }
        }
        Kind::Prompt => {
            // Stop is not final (✅ M0): a background subagent or task keeps going and later reports back with a
            // synthetic prompt, so any prompt returns the session to working. A session that only ever got
            // SessionEnd (resumed) comes back to life the same way.
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            if live_turn.is_none() || live_turn != s.pending_turn.as_deref() {
                s.raw_state = SessionState::Working;
                s.blocked_reason = None;
                s.in_flight_tools.clear();
            }
            s.interrupted = false;
            s.last_error = None;
            // Synthetic prompts are not the user's intent
            if let Some(p) = ev
                .detail
                .prompt
                .as_ref()
                .filter(|p| !p.trim().is_empty() && !is_synthetic_prompt(p))
            {
                if s.first_prompt.is_none() {
                    s.first_prompt = Some(p.clone());
                }
                s.last_prompt = Some(p.clone());
            }
        }
        Kind::Blocked => {
            // An identified live turn is evidence of a resume, even before the lifecycle hooks arrive.
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            s.interrupted = false;
            let pending = pending_tool_of(s, ev);
            if let Some(id) = &pending {
                s.in_flight_tools.retain(|(tool, _)| tool != id);
            }
            // A follow-up without identity (Notification(permission_prompt) after PermissionRequest) keeps the
            // identity of the request it repeats
            if pending.is_some()
                || ev.event != "Notification"
                || s.raw_state != SessionState::NeedsInput
            {
                s.pending_tool = pending;
            }
            s.raw_state = SessionState::NeedsInput;
            s.pending_turn = live_turn.map(str::to_owned);
            s.blocked_reason = Some(blocked_reason(ev));
        }
        Kind::ToolDone => {
            // 💡 Only working / needs_input are affected by tool_done; idle is left unchanged,
            // because an async hook may arrive late (✅ Codex docs: background hooks may finish out of order).
            // Exception: a tool event from a subagent (carries `agent_id`) means work continues after the
            // main turn's Stop (✅ M0), and a brand-new session whose first event is a tool event is mid-turn.
            let done = ev
                .detail
                .tool_use_id
                .as_deref()
                .filter(|id| !id.trim().is_empty());
            if let Some(id) = done {
                s.in_flight_tools.retain(|(t, _)| t != id);
            }
            if s.raw_state == SessionState::NeedsInput {
                // Parallel tool calls (✅ M0): another call finishing does not answer the open approval. Only when
                // both identities are known and differ; without identity any completion clears it, as before.
                let other_call =
                    matches!((s.pending_tool.as_deref(), done), (Some(p), Some(d)) if p != d);
                if !other_call {
                    s.raw_state = SessionState::Working;
                    s.blocked_reason = None;
                }
            } else if s.raw_state == SessionState::Idle
                && (subagent_activity(ev) || first_event_mid_turn(s, ev))
            {
                s.raw_state = SessionState::Working;
            }
        }
        Kind::TurnEnd => {
            end_turn(s, turn);
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            if let Some(m) = ev.detail.last_message.as_ref() {
                s.last_message = Some(m.clone());
                s.next_step = parse_next_step(m);
                s.next_step_ms = s.next_step.as_ref().map(|_| ev.ts_ms);
                s.last_turn_ended_with_question = ends_with_question(m);
            }
        }
        Kind::TurnError => {
            end_turn(s, turn);
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            s.last_error = ev.detail.error.clone().or_else(|| Some("error".into()));
        }
        Kind::Interrupted => {
            end_turn(s, turn);
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            s.interrupted = true;
        }
        Kind::SessionEnd => {
            end_turn(s, turn);
            s.ended_turns.extend(s.live_turns.drain());
            // A repeated end with no new lifecycle in between (a hook registered twice) is the same boundary
            if ev.detail.reason.as_deref() == Some("clear")
                && !(s.ended && s.end_reason.as_deref() == Some("clear"))
            {
                s.clear_ends.push(ClearMark::of(s, ev, event_order));
            }
            if !s.ended {
                s.state_before_end = Some(s.raw_state);
            }
            s.ended = true;
            s.end_reason = ev.detail.reason.clone();
            s.ended_ms = Some(ev.ts_ms);
        }
        Kind::Ignored => {
            // PreToolUse and friends: unknown or uninteresting, but they still prove the agent is active
            if ev.event == "PreToolUse" {
                if let Some(id) = ev
                    .detail
                    .tool_use_id
                    .as_deref()
                    .filter(|id| !id.trim().is_empty())
                {
                    if s.in_flight_tools.len() >= MAX_IN_FLIGHT {
                        s.in_flight_tools.remove(0); // a lost PostToolUse must not grow this forever
                    }
                    s.in_flight_tools
                        .push((id.to_string(), ev.detail.tool_name.clone()));
                }
            }
            if s.raw_state == SessionState::Idle
                && (subagent_activity(ev) || first_event_mid_turn(s, ev))
            {
                s.raw_state = SessionState::Working;
            }
        }
    }
    if s.ended || s.raw_state != SessionState::NeedsInput {
        s.pending_tool = None;
        s.pending_turn = None;
    }
}

/// Cap on remembered in-flight tool calls per session.
const MAX_IN_FLIGHT: usize = 32;

/// An approval uses its own tool ID or the only unpaired in-flight call with the same tool name.
fn pending_tool_of(s: &Session, ev: &Event) -> Option<String> {
    if let Some(id) = ev
        .detail
        .tool_use_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        return Some(id.to_string());
    }
    let name = ev.detail.tool_name.as_deref()?;
    let mut hits = s
        .in_flight_tools
        .iter()
        .filter(|(_, n)| n.as_deref() == Some(name));
    match (hits.next(), hits.next()) {
        (Some((id, _)), None) => Some(id.clone()),
        _ => None,
    }
}

fn end_turn(s: &mut Session, turn: Option<&str>) {
    if let Some(t) = turn {
        s.live_turns.remove(t);
        s.ended_turns.insert(t.to_string());
    }
    s.in_flight_tools.clear();
}

/// A tool event emitted by a subagent (extra `agent_id` field, ✅ M0). Subagents share the parent `session_id`, so
/// this is activity of the same session, never a separate one. Only recognized tool events count: `SubagentStop`
/// also carries `agent_id`, but it reports that a subagent finished, not that work continues.
fn subagent_activity(ev: &Event) -> bool {
    is_tool_event(ev) && !is_blank(ev.detail.agent_id.as_deref())
}

fn is_tool_event(ev: &Event) -> bool {
    matches!(
        ev.event.as_str(),
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure"
    )
}

fn is_idle_notice(ev: &Event) -> bool {
    ev.event == "Notification" && ev.detail.notification_type.as_deref() == Some("idle_prompt")
}

fn is_blank(v: Option<&str>) -> bool {
    v.map(|x| x.trim().is_empty()).unwrap_or(true)
}

/// Codex often emits no `SessionStart` (✅ M0), so the first event we see for a session can be a tool event.
fn first_event_mid_turn(s: &Session, ev: &Event) -> bool {
    s.event_count == 1 && is_tool_event(ev)
}

/// Claude injects `<task-notification>` / `<agent-message …>` prompts when a background task or subagent reports back.
fn is_synthetic_prompt(p: &str) -> bool {
    let t = p.trim_start();
    t.starts_with("<task-notification") || t.starts_with("<agent-message")
}

fn blocked_reason(ev: &Event) -> String {
    let d = &ev.detail;
    let what = d
        .tool_description
        .clone()
        .or_else(|| d.tool_name.clone())
        .or_else(|| d.message.clone())
        .unwrap_or_default();
    let head = match ev.event.as_str() {
        "Notification" => d
            .notification_type
            .clone()
            .unwrap_or_else(|| "notification".into()),
        other => other.to_string(),
    };
    if what.is_empty() {
        head
    } else {
        format!("{head}: {what}")
    }
}

/// Extract the last `NEXT:` / `下一步：` line (DESIGN §6). `NEXT: done` is returned as-is.
fn parse_next_step(msg: &str) -> Option<String> {
    msg.lines().rev().find_map(|line| {
        let t = line.trim().trim_start_matches(['*', '-', '>', ' ']);
        let rest = t
            .strip_prefix("NEXT")
            .or_else(|| t.strip_prefix("Next"))
            .or_else(|| t.strip_prefix("下一步"))?;
        let rest = rest
            .trim_start()
            .strip_prefix(':')
            .or_else(|| rest.trim_start().strip_prefix('：'))?;
        let v = rest.trim().trim_matches('*').trim();
        if v.is_empty() {
            None
        } else {
            Some(v.to_string())
        }
    })
}

fn ends_with_question(msg: &str) -> bool {
    let t = msg.trim_end();
    t.ends_with('?') || t.ends_with('？')
}

/// Fold events into sessions by time (stable file order when timestamps tie).
/// 💡 Sort by timestamp because an async hook may be written out of occurrence order.
pub fn fold_sessions(events: &[Event]) -> Vec<Session> {
    let mut order: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.is_usable())
        .collect();
    order.sort_by_key(|(_, e)| e.ts_ms); // stable
    let mut map: HashMap<String, Session> = HashMap::new();
    let mut keys: Vec<String> = Vec::new();
    for (i, ev) in order {
        let key = ev.session_key();
        let s = map.entry(key.clone()).or_insert_with(|| {
            keys.push(key.clone());
            Session::new(ev)
        });
        apply_event(s, ev, Some(i));
    }
    keys.into_iter().filter_map(|k| map.remove(&k)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateConfig {
    /// DESIGN §5.3: same 10-minute window as Pitwall
    pub stale_after_ms: u64,
    /// If Claude stays working this long with no events, inspect the transcript tail for an interrupt marker
    pub transcript_check_after_ms: u64,
    /// Same check for a Claude session sitting in needs_input. Shorter, because denying (or Esc at) a permission
    /// dialog emits no hook event at all (✅ M0) and the transcript is the only signal that the dialog is gone.
    pub needs_input_check_after_ms: u64,
}

impl Default for StateConfig {
    fn default() -> Self {
        StateConfig {
            stale_after_ms: 10 * 60 * 1000,
            transcript_check_after_ms: 90 * 1000,
            needs_input_check_after_ms: 5 * 1000,
        }
    }
}

/// "Half-done": has a next step, the last turn ended on a question, or it was ended mid-flight.
pub fn half_done(s: &Session) -> bool {
    if s.next_step
        .as_deref()
        .map(|n| n.eq_ignore_ascii_case("done"))
        .unwrap_or(false)
    {
        return false;
    }
    s.next_step.is_some()
        || s.last_turn_ended_with_question
        || matches!(
            s.state_before_end,
            Some(SessionState::Working) | Some(SessionState::NeedsInput)
        )
}

/// Derived state. `interrupt_probe` is the Claude interrupt fallback (passed the transcript path).
pub fn effective_state(
    s: &Session,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> SessionState {
    if s.ended {
        return if half_done(s) {
            SessionState::Idle
        } else {
            SessionState::Completed
        };
    }
    let quiet = now_ms.saturating_sub(s.last_event_ms);
    let interrupted_in_transcript = || {
        s.transcript_path
            .as_deref()
            .map(interrupt_probe)
            .unwrap_or(false)
    };
    match s.raw_state {
        SessionState::Working
            if s.agent == Agent::Claude && quiet >= cfg.transcript_check_after_ms =>
        {
            // ✅ Claude Esc does not fire Stop. Check whether the transcript tail is an interrupt marker.
            if interrupted_in_transcript() {
                SessionState::Idle
            } else if quiet > cfg.stale_after_ms {
                SessionState::Stale
            } else {
                SessionState::Working
            }
        }
        SessionState::NeedsInput
            if s.agent == Agent::Claude && quiet >= cfg.needs_input_check_after_ms =>
        {
            // ✅ M0: deny or Esc at a permission dialog emits no event; the transcript gets
            // "[Request interrupted by user for tool use]". While the dialog is still open the tail is the
            // assistant's tool call, so this only fires once the dialog is gone.
            if interrupted_in_transcript() {
                SessionState::Idle
            } else if quiet > cfg.stale_after_ms {
                SessionState::Stale
            } else {
                SessionState::NeedsInput
            }
        }
        SessionState::Working | SessionState::NeedsInput if quiet > cfg.stale_after_ms => {
            SessionState::Stale
        }
        other => other,
    }
}

/// Read the tail of a Claude transcript (up to 64KB). Returns true if the last user / assistant message is
/// `[Request interrupted by user…]`, including `… for tool use]` (approach and string from Pitwall's
/// `ClaudeTranscript.swift` ✅; the `for tool use` variant for a denied permission dialog ✅ verified in M0;
/// ⚠️ the transcript format is not a stable interface — if it breaks we just fall back to stale).
pub fn claude_transcript_shows_interrupt(path: &str) -> bool {
    tail_shows_interrupt(Path::new(path)).unwrap_or(false)
}

fn tail_shows_interrupt(path: &Path) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(64 * 1024);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("user") => return Ok(user_line_is_interrupt(&v)),
            Some("assistant") => return Ok(false),
            _ => continue,
        }
    }
    Ok(false)
}

fn user_line_is_interrupt(v: &serde_json::Value) -> bool {
    let content = v.get("message").and_then(|m| m.get("content"));
    let is_marker = |t: &str| t.trim_start().starts_with("[Request interrupted by user");
    match content {
        Some(serde_json::Value::String(t)) => is_marker(t),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|i| i.get("text").and_then(|t| t.as_str()))
            .any(is_marker),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_step_parsing() {
        assert_eq!(
            parse_next_step("All done.\nNEXT: write tests"),
            Some("write tests".into())
        );
        // The Chinese marker (with a full-width colon) is supported on purpose
        assert_eq!(
            parse_next_step("下一步：部署到 staging"),
            Some("部署到 staging".into())
        );
        assert_eq!(parse_next_step("**NEXT:** done"), Some("done".into()));
        assert_eq!(parse_next_step("no marker"), None);
        assert_eq!(parse_next_step("NEXT: a\nmore\nNEXT: b"), Some("b".into()));
    }
}
