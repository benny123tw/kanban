use crate::git::GitInfo;
use crate::schema::{Agent, Event, Kind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Seek, SeekFrom};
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
    /// The session ended with nothing left unfinished, through `SessionEnd` or by aging out.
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
    pub recorded_git: Option<RecordedGit>,
    /// The last turn has no Git record from its own end.
    pub turn_end_unrecorded: bool,
    pub transcript_path: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    /// Only Working / NeedsInput / Idle
    pub raw_state: SessionState,
    pub ended: bool,
    pub end_reason: Option<String>,
    /// When the last `SessionEnd` arrived (`None` while the session is live)
    pub ended_ms: Option<u64>,
    pub state_before_end: Option<SessionState>,
    /// Codex turns still live when the session ended mid-turn, sorted. A `codex exec` run can end
    /// without its `Stop` hook, so its rollout is the only record that these turns finished.
    pub open_turns_at_end: Vec<String>,
    /// The rollout recorded an error-free `task_complete` for every turn in `open_turns_at_end`.
    /// Set by [`confirm_codex_completions`] when the logs are read, never by the fold.
    pub open_turns_completed: bool,
    pub first_prompt: Option<String>,
    pub session_title: Option<String>,
    pub next_step: Option<String>,
    /// When the turn that set `next_step` ended; later events such as `SessionEnd` leave it.
    pub next_step_ms: Option<u64>,
    /// The latest turn with a `NEXT:` line, kept when a later turn without one clears `next_step`
    pub next_marker_ms: Option<u64>,
    pub last_turn_ended_with_question: bool,
    pub blocked_reason: Option<String>,
    /// The `blocked_reason` of the request itself, which a reminder of it replaces there.
    question: Option<String>,
    pub event_count: u64,
    /// At least one turn ran. `transitions` cannot tell when the log starts with the end of a turn,
    /// because the session was idle before and after it.
    pub had_turn: bool,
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
    /// Each change of `raw_state` while the session was live, in fold order. Stale and transcript-inferred idle are
    /// derived at read time and never appear here.
    pub transitions: Vec<StateTransition>,
    /// The state the timeline last showed, kept current while the session is ended so a revival is compared with it.
    shown_state: SessionState,
    /// A turn started and has not ended. `raw_state` cannot tell, because Claude's context compaction starts the
    /// session again in the middle of a turn, which makes it idle.
    pub(crate) turn_open: bool,
    /// The newest event that is news to someone who was away. A session start or end without an open turn and tool
    /// activity within a turn leave it. `transitions` cannot stand in for it: a start can make a session idle, and a
    /// turn that ends after Claude compacted its context was idle already.
    pub last_change: Option<SessionChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionChange {
    pub ts_ms: u64,
    pub kind: SessionChangeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionChangeKind {
    Working,
    NeedsInput,
    TurnEnded,
    /// The turn failed, was interrupted, or was open when the session ended.
    TurnStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedGit {
    pub ts_ms: u64,
    pub info: GitInfo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateTransition {
    pub ts_ms: u64,
    /// Position in the log when folded together with the other sessions.
    pub event_order: Option<usize>,
    /// Working, NeedsInput, or Idle
    pub state: SessionState,
    /// `blocked_reason` when the session started needing input
    pub reason: Option<String>,
}

/// Where and when a `/clear` boundary happened.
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
            recorded_git: None,
            turn_end_unrecorded: false,
            transcript_path: None,
            started_ms: ev.ts_ms,
            last_event_ms: ev.ts_ms,
            raw_state: SessionState::Idle,
            ended: false,
            end_reason: None,
            ended_ms: None,
            state_before_end: None,
            open_turns_at_end: Vec::new(),
            open_turns_completed: false,
            first_prompt: None,
            session_title: None,
            next_step: None,
            next_step_ms: None,
            next_marker_ms: None,
            last_turn_ended_with_question: false,
            blocked_reason: None,
            question: None,
            event_count: 0,
            had_turn: false,
            ended_turns: HashSet::new(),
            live_turns: HashSet::new(),
            pending_turn: None,
            in_flight_tools: Vec::new(),
            pending_tool: None,
            clear_start: None,
            clear_ends: Vec::new(),
            transitions: Vec::new(),
            shown_state: SessionState::Idle,
            turn_open: false,
            last_change: None,
        }
    }

    fn record_git(&mut self, ts_ms: u64, kind: Kind, info: GitInfo) {
        let fallback = kind == Kind::SessionEnd;
        if fallback && !self.turn_end_unrecorded && self.recorded_git.is_some() {
            return;
        }
        if fallback || matches!(kind, Kind::TurnEnd | Kind::TurnError | Kind::Interrupted) {
            self.turn_end_unrecorded = false;
        }
        self.recorded_git = Some(RecordedGit { ts_ms, info });
    }

    /// The repository, worktree, and branch the session belongs to, by the rule in docs/DESIGN.md §5.5.
    /// `state` and `ended` are the effective ones. `resolve` has the contract of [`crate::GitResolver::resolve_over`].
    pub(crate) fn git_info(
        &self,
        state: SessionState,
        ended: bool,
        resolve: impl FnOnce(&str, Option<u64>) -> Option<GitInfo>,
    ) -> Option<GitInfo> {
        let Some(recorded) = &self.recorded_git else {
            let branch_unknown = self.branch_unknown(state, ended);
            return resolve(&self.cwd, None).map(|folder| GitInfo {
                branch: folder.branch.filter(|_| !branch_unknown),
                ..folder
            });
        };
        let turn_open = self.turn_end_unrecorded
            || matches!(
                self.raw_state,
                SessionState::Working | SessionState::NeedsInput
            );
        let live = (turn_open && !ended)
            .then(|| resolve(&self.cwd, Some(recorded.ts_ms)))
            .flatten();
        Some(live.unwrap_or_else(|| recorded.info.clone()))
    }

    /// Whether `git_info` has no branch whatever Git says.
    pub(crate) fn branch_unknown(&self, state: SessionState, ended: bool) -> bool {
        self.recorded_git.is_none() && (ended || state == SessionState::Stale)
    }

    pub fn resume_command(&self) -> Option<String> {
        match self.agent {
            Agent::Claude => Some(format!("claude --resume {}", self.session_id)),
            Agent::Codex => Some(format!("codex resume {}", self.session_id)),
            Agent::Unknown => None,
        }
    }
}

fn apply_event(s: &mut Session, ev: &Event, event_order: Option<usize>) {
    s.event_count += 1;
    let kind = ev.kind();
    let before = Before {
        state: s.raw_state,
        ended: s.ended,
        turn_open: s.turn_open,
    };
    let mut asks_again = false;
    let turn = turn_id(ev);
    let live_turn = turn.filter(|t| !s.ended_turns.contains(*t));
    let late_blocked = match turn {
        Some(_) => live_turn.is_none(),
        None => s.ended,
    };
    if kind == Kind::Blocked && late_blocked {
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
                // Claude compacts in the middle of a turn, which goes on afterwards.
                if ev.detail.source.as_deref() != Some("compact") {
                    s.turn_end_unrecorded = false;
                    s.turn_open = false;
                }
            }
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            if s.clear_start.is_none() && ev.detail.source.as_deref() == Some("clear") {
                s.clear_start = Some(ClearMark::of(s, ev, event_order));
            }
            if ev.detail.session_title.is_some() {
                s.session_title = ev.detail.session_title.clone();
            }
        }
        Kind::Prompt => {
            // A Claude background task or subagent can report back with a synthetic prompt after Stop.
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            if live_turn.is_none() || live_turn != s.pending_turn.as_deref() {
                s.raw_state = SessionState::Working;
                s.blocked_reason = None;
                s.in_flight_tools.clear();
            }
            if let Some(p) = ev
                .detail
                .prompt
                .as_ref()
                .filter(|p| !p.trim().is_empty() && !is_synthetic_prompt(p))
            {
                if s.first_prompt.is_none() {
                    s.first_prompt = Some(p.clone());
                }
            }
        }
        Kind::Blocked => {
            let pending = pending_tool_of(s, ev);
            asks_again = repeats_question(s, ev, pending.as_deref());
            if !asks_again {
                s.question = Some(blocked_reason(ev));
            }
            // An identified live turn is evidence of a resume, even before the lifecycle hooks arrive.
            s.ended = false;
            s.end_reason = None;
            s.ended_ms = None;
            if let Some(id) = &pending {
                s.in_flight_tools.retain(|(tool, _)| tool != id);
            }
            // Claude can repeat a permission request as a notification without its identity.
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
            // Async tool completions can arrive after Stop. Subagent tool events can signal ongoing work.
            let done = ev
                .detail
                .tool_use_id
                .as_deref()
                .filter(|id| !id.trim().is_empty());
            if let Some(id) = done {
                s.in_flight_tools.retain(|(t, _)| t != id);
            }
            if s.raw_state == SessionState::NeedsInput {
                // A parallel tool can finish while the approval is still open.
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
                s.next_step = parse_next_step(m);
                s.next_step_ms = s.next_step.as_ref().map(|_| ev.ts_ms);
                s.next_marker_ms = s.next_step_ms.or(s.next_marker_ms);
                s.last_turn_ended_with_question = ends_with_question(m);
            }
        }
        Kind::TurnError => {
            end_turn(s, turn);
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
        }
        Kind::Interrupted => {
            end_turn(s, turn);
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
        }
        Kind::SessionEnd => {
            if !s.ended {
                let mid_turn = matches!(
                    s.raw_state,
                    SessionState::Working | SessionState::NeedsInput
                );
                s.open_turns_at_end = if s.agent == Agent::Codex && mid_turn {
                    let mut turns: Vec<String> = s.live_turns.iter().cloned().collect();
                    turns.sort();
                    turns
                } else {
                    Vec::new()
                };
                s.open_turns_completed = false;
            }
            end_turn(s, turn);
            s.ended_turns.extend(s.live_turns.drain());
            // A repeated end with no new lifecycle in between (a hook registered twice) is the same boundary
            if ev.detail.reason.as_deref() == Some("clear")
                && !(s.ended && s.end_reason.as_deref() == Some("clear"))
            {
                s.clear_ends.push(ClearMark::of(s, ev, event_order));
            }
            if !s.ended {
                let compacted = before.turn_open && s.raw_state == SessionState::Idle;
                s.state_before_end = Some(if compacted {
                    SessionState::Working
                } else {
                    s.raw_state
                });
            }
            s.ended = true;
            s.end_reason = ev.detail.reason.clone();
            s.ended_ms = Some(ev.ts_ms);
        }
        Kind::Ignored => {
            // PreToolUse is evidence of activity even though it has no state transition of its own.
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
    if !s.ended && s.raw_state != SessionState::Idle {
        s.turn_end_unrecorded = true;
        s.turn_open = true;
    }
    if s.raw_state != SessionState::Idle
        || matches!(kind, Kind::TurnEnd | Kind::TurnError | Kind::Interrupted)
    {
        s.had_turn = true;
    }
    record_transition(s, ev.ts_ms, event_order);
    if let Some(change) = news(s, kind, before, asks_again) {
        s.last_change = Some(SessionChange {
            ts_ms: ev.ts_ms,
            kind: change,
        });
    }
}

struct Before {
    state: SessionState,
    ended: bool,
    turn_open: bool,
}

fn news(s: &Session, event: Kind, before: Before, asks_again: bool) -> Option<SessionChangeKind> {
    let last = s.last_change.map(|change| change.kind);
    match event {
        Kind::TurnEnd => Some(SessionChangeKind::TurnEnded),
        Kind::TurnError | Kind::Interrupted => {
            (before.turn_open || last.is_none()).then_some(SessionChangeKind::TurnStopped)
        }
        Kind::SessionEnd => before.turn_open.then_some(SessionChangeKind::TurnStopped),
        Kind::SessionStart => None,
        Kind::Blocked => (!asks_again).then_some(SessionChangeKind::NeedsInput),
        _ if s.ended || (s.raw_state == before.state && !before.ended) => None,
        Kind::ToolDone | Kind::Ignored if last == Some(SessionChangeKind::Working) => None,
        _ => (s.raw_state == SessionState::Working).then_some(SessionChangeKind::Working),
    }
}

/// Whether `ev` asks for what the session already waits for. `tool` is the call it asks about, when known.
fn repeats_question(s: &Session, ev: &Event, tool: Option<&str>) -> bool {
    if s.ended || s.raw_state != SessionState::NeedsInput {
        return false;
    }
    match (s.pending_tool.as_deref(), tool) {
        (Some(waiting), Some(asked)) => waiting == asked,
        // Claude's reminder of a permission request has neither the request's tool nor its text.
        _ => {
            ev.detail.notification_type.as_deref() == Some("permission_prompt")
                || s.question.as_deref() == Some(blocked_reason(ev).as_str())
        }
    }
}

fn turn_id(event: &Event) -> Option<&str> {
    event
        .turn_id
        .as_deref()
        .filter(|turn| !turn.trim().is_empty())
}

/// Changes while ended move the baseline without a row, so a revival is compared with the state it left.
fn record_transition(s: &mut Session, ts_ms: u64, event_order: Option<usize>) {
    let changed = s.raw_state != s.shown_state;
    s.shown_state = s.raw_state;
    if s.ended || !changed {
        return;
    }
    s.transitions.push(StateTransition {
        ts_ms,
        event_order,
        state: s.raw_state,
        reason: (s.raw_state == SessionState::NeedsInput)
            .then(|| s.blocked_reason.clone())
            .flatten(),
    });
}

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
    s.turn_open = false;
}

/// Subagents share the parent’s session ID. `SubagentStop` also carries an agent ID and only signals completion.
fn subagent_activity(ev: &Event) -> bool {
    is_tool_event(ev) && !is_blank(ev.detail.agent_id.as_deref())
}

pub(crate) fn is_tool_event(ev: &Event) -> bool {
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

/// Codex can omit `SessionStart`, so the first event may arrive mid-turn.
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

/// Extract the last `NEXT:` / `下一步：` line. `NEXT: done` is returned as-is.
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

/// Async hook writes can arrive out of order. Use timestamps and keep log order for ties.
pub fn fold_sessions(events: &[Event]) -> Vec<Session> {
    fold_with_positions(events, |index| (index, 0))
}

pub(crate) fn fold_with_positions(
    events: &[Event],
    position: impl Fn(usize) -> (usize, u64),
) -> Vec<Session> {
    let mut order: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.is_usable())
        .collect();
    order.sort_by_key(|(_, e)| e.ts_ms);
    let mut map: HashMap<String, Session> = HashMap::new();
    let mut keys: Vec<String> = Vec::new();
    for (i, ev) in order {
        let key = ev.session_key();
        if ev.is_git_line() {
            // Expiry can remove the events of a session and leave its last Git line in the next archive.
            if let (Some(s), Some((kind, info))) = (map.get_mut(&key), ev.recorded_git()) {
                s.record_git(ev.ts_ms, kind, info);
            }
            continue;
        }
        let s = map.entry(key.clone()).or_insert_with(|| {
            keys.push(key.clone());
            Session::new(ev)
        });
        let (event_order, omitted) = position(i);
        apply_event(s, ev, Some(event_order));
        s.event_count += omitted;
    }
    keys.into_iter().filter_map(|k| map.remove(&k)).collect()
}

pub(crate) fn compact_prefix(rows: &[(usize, &Event)], retained: &mut [Option<u64>]) {
    let Some((&(first, event), rest)) = rows.split_first() else {
        return;
    };
    let mut state = Session::new(event);
    apply_event(&mut state, event, Some(first));
    for run in rest.split_inclusive(|(_, event)| !is_tool_event(event)) {
        compact_run(run, &mut state, retained);
    }
}

pub(crate) fn compact_after_prompt(
    rows: &[(usize, &Event)],
    older_newest: u64,
    retained: &mut [Option<u64>],
) {
    let Some((&(_, mut previous), rest)) = rows.split_first() else {
        return;
    };
    for run in rest.split_inclusive(|(_, event)| !is_tool_event(event)) {
        let (&(checkpoint, end), candidates) = run.split_last().unwrap();
        // A turnless prompt resets the tool and approval state; Stop clears any remaining tools.
        // All older events must precede the prompt so losing any of them cannot affect this run.
        if previous.ts_ms > older_newest
            && previous.kind() == Kind::Prompt
            && turn_id(previous).is_none()
            && end.kind() == Kind::TurnEnd
            && candidates.iter().all(|(_, event)| {
                turn_id(event).is_none()
                    && (event.cwd.is_empty() || !end.cwd.is_empty() || event.cwd == previous.cwd)
                    && (event.transcript_path.is_none()
                        || end.transcript_path.is_some()
                        || event.transcript_path == previous.transcript_path)
                    && (event.env.tmux_pane.is_none()
                        || end.env.tmux_pane.is_some()
                        || event.env.tmux_pane == previous.env.tmux_pane)
            })
        {
            omit_run(checkpoint, candidates, retained);
        }
        previous = end;
    }
}

fn compact_run(rows: &[(usize, &Event)], state: &mut Session, retained: &mut [Option<u64>]) {
    let Some((&(checkpoint, event), candidates)) = rows.split_last() else {
        return;
    };
    if candidates.is_empty() {
        apply_event(state, event, Some(checkpoint));
        return;
    }

    let mut compacted = trial_state(state, rows);
    let mut full = compacted.clone();
    for &(index, event) in rows {
        apply_event(&mut full, event, Some(index));
    }
    apply_event(&mut compacted, event, Some(checkpoint));
    compacted.event_count += candidates.len() as u64;
    if compacted == full {
        omit_run(checkpoint, candidates, retained);
        apply_event(state, event, Some(checkpoint));
        state.event_count += candidates.len() as u64;
    } else if rows.len() > 2 {
        let (left, right) = rows.split_at(rows.len() / 2);
        compact_run(left, state, retained);
        compact_run(right, state, retained);
    } else {
        for &(index, event) in rows {
            apply_event(state, event, Some(index));
        }
    }
}

fn omit_run(checkpoint: usize, candidates: &[(usize, &Event)], retained: &mut [Option<u64>]) {
    for &(index, _) in candidates {
        retained[index] = None;
    }
    retained[checkpoint] = Some(candidates.len() as u64);
}

fn trial_state(state: &mut Session, rows: &[(usize, &Event)]) -> Session {
    let mut live = HashSet::new();
    let mut ended = HashSet::new();
    for turn in rows.iter().filter_map(|(_, event)| turn_id(event)) {
        if state.live_turns.contains(turn) {
            live.insert(turn.to_owned());
        }
        if state.ended_turns.contains(turn) {
            ended.insert(turn.to_owned());
        }
    }
    // Only the checkpoint can end turns. It can test whether the live set is empty or move
    // all live IDs together, so one ID that no event can name represents the unmentioned live IDs.
    if live.len() < state.live_turns.len() {
        live.insert(String::new());
    }
    let live = std::mem::replace(&mut state.live_turns, live);
    let ended = std::mem::replace(&mut state.ended_turns, ended);
    // Both trials start with the same history. Compare only appended rows and any new end
    // snapshot, which only the checkpoint can replace and only if the session is still live.
    let transitions = std::mem::take(&mut state.transitions);
    let clear_ends = std::mem::take(&mut state.clear_ends);
    let open_turns = std::mem::take(&mut state.open_turns_at_end);
    let trial = state.clone();
    state.live_turns = live;
    state.ended_turns = ended;
    state.transitions = transitions;
    state.clear_ends = clear_ends;
    state.open_turns_at_end = open_turns;
    trial
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateConfig {
    pub stale_after_ms: u64,
    pub idle_end_after_ms: u64,
    /// If Claude stays working this long with no events, inspect the transcript tail for an interrupt marker
    pub transcript_check_after_ms: u64,
    /// Denying or dismissing a Claude permission dialog emits no hook event, so probe its transcript sooner.
    pub needs_input_check_after_ms: u64,
}

impl Default for StateConfig {
    fn default() -> Self {
        StateConfig {
            stale_after_ms: 10 * 60 * 1000,
            idle_end_after_ms: 12 * 60 * 60 * 1000,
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
        || (matches!(
            s.state_before_end,
            Some(SessionState::Working) | Some(SessionState::NeedsInput)
        ) && !s.open_turns_completed)
}

/// Reads the rollout of each Codex session that ended mid-turn and marks its turns completed when
/// Codex recorded an error-free `task_complete` for each one. `turn_aborted`, no marker, or a
/// rollout that cannot be read or belongs to another session keep the session half-done.
pub fn confirm_codex_completions(sessions: &mut [Session]) {
    for s in sessions
        .iter_mut()
        .filter(|s| s.ended && !s.open_turns_at_end.is_empty())
    {
        let Some(path) = &s.transcript_path else {
            continue;
        };
        s.open_turns_completed =
            codex_rollout_completed_turns(Path::new(path), &s.session_id, &s.open_turns_at_end)
                .unwrap_or(false);
    }
}

/// Codex's rollout format can change. When it no longer matches, the session stays half-done.
/// The path comes from the event log, so only a regular file whose header names this session counts.
fn codex_rollout_completed_turns(
    path: &Path,
    session_id: &str,
    turns: &[String],
) -> std::io::Result<bool> {
    if !std::fs::metadata(path)?.is_file() {
        return Ok(false);
    }
    let mut f = std::fs::File::open(path)?;
    let mut header = String::new();
    std::io::BufReader::new((&f).take(ROLLOUT_HEADER_BYTES)).read_line(&mut header)?;
    let header: serde_json::Value = serde_json::from_str(header.trim()).unwrap_or_default();
    if header["type"] != "session_meta" || header["payload"]["id"] != session_id {
        return Ok(false);
    }

    let len = f.metadata()?.len();
    let start = len.saturating_sub(ROLLOUT_TAIL_BYTES);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.take(len - start).read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let mut pending: Vec<&str> = turns.iter().map(String::as_str).collect();
    for line in lines.into_iter().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        if v["type"] != "event_msg" {
            continue;
        }
        let payload = &v["payload"];
        let Some(index) = pending.iter().position(|turn| payload["turn_id"] == *turn) else {
            continue;
        };
        let completed = payload["type"] == "task_complete"
            && payload.get("error").is_none_or(serde_json::Value::is_null);
        if !completed {
            return Ok(false);
        }
        pending.remove(index);
        if pending.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The turns end just before the session does, so their markers sit near the end of the rollout.
const ROLLOUT_TAIL_BYTES: u64 = 1024 * 1024;
/// The first line holds the session's metadata, including its base instructions.
const ROLLOUT_HEADER_BYTES: u64 = 256 * 1024;

/// Derived state. `interrupt_probe` is the Claude interrupt fallback (passed the transcript path).
pub fn effective_state(
    s: &Session,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> SessionState {
    effective_state_and_ended(s, now_ms, cfg, interrupt_probe).0
}

pub(crate) fn effective_state_and_ended(
    s: &Session,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> (SessionState, bool) {
    let quiet = now_ms.saturating_sub(s.last_event_ms);
    let state = if s.ended {
        s.raw_state
    } else {
        live_state(s, quiet, cfg, interrupt_probe)
    };
    let aged_out = state == SessionState::Idle && quiet > cfg.idle_end_after_ms;
    let ended = s.ended || aged_out;
    let state = if ended {
        if half_done(s) {
            SessionState::Idle
        } else {
            SessionState::Completed
        }
    } else {
        state
    };
    (state, ended)
}

fn live_state(
    s: &Session,
    quiet: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> SessionState {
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
            // Claude can interrupt a turn with Esc without emitting Stop.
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
            // A dismissed dialog leaves an interrupt marker. An open dialog still ends with the tool call.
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

/// Claude’s transcript format can change. When its tail no longer matches, stale detection still applies.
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
        assert_eq!(
            parse_next_step("下一步：部署到 staging"),
            Some("部署到 staging".into())
        );
        assert_eq!(parse_next_step("**NEXT:** done"), Some("done".into()));
        assert_eq!(parse_next_step("no marker"), None);
        assert_eq!(parse_next_step("NEXT: a\nmore\nNEXT: b"), Some("b".into()));
    }
}
