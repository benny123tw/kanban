use crate::git::GitInfo;
use crate::reader::FileFingerprint;
use crate::schema::{Agent, Event, Kind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Working,
    NeedsInput,
    Idle,
    /// The session ended with nothing left unfinished, through `SessionEnd` or by aging out.
    Completed,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub key: String,
    pub agent: Agent,
    pub session_id: String,
    pub cwd: String,
    /// One entry for each run of Git records with the same repository, worktree, and branch, oldest first, so that a
    /// branch the folder left stays known.
    pub git_records: Vec<RecordedGit>,
    pub turn_end_unrecorded: bool,
    pub transcript_path: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    /// Only Working / NeedsInput / Idle
    pub raw_state: SessionState,
    pub ended: bool,
    pub end_reason: Option<String>,
    pub ended_ms: Option<u64>,
    pub state_before_end: Option<SessionState>,
    /// A `codex exec` run can end without its `Stop` hook, so its rollout is the only record that these turns finished.
    pub open_turns_at_end: Vec<String>,
    /// Set by [`CodexRollouts::confirm`] when the logs are read, never by the fold.
    pub open_turns_completed: bool,
    pub first_prompt: Option<String>,
    pub session_title: Option<String>,
    pub next_step: Option<String>,
    pub next_step_ms: Option<u64>,
    /// The latest turn with a `NEXT:` line, kept when a later turn without one clears `next_step`
    pub next_marker_ms: Option<u64>,
    pub last_turn_ended_with_question: bool,
    pub blocked_reason: Option<String>,
    /// The `blocked_reason` of the request itself, which a reminder of it replaces there.
    question: Option<String>,
    pub event_count: u64,
    /// `transitions` cannot tell when the log starts with the end of a turn, because the session was idle before and
    /// after it.
    pub had_turn: bool,
    /// A delayed `PermissionRequest` for one of them cannot reopen the dialog.
    pub ended_turns: HashSet<String>,
    live_turns: HashSet<String>,
    pending_turn: Option<String>,
    pub in_flight_tools: Vec<(String, Option<String>)>,
    pub pending_tool: Option<String>,
    pub clear_start: Option<ClearMark>,
    /// Never erased by a later resume, so a `/clear` handoff cannot be rewritten by later activity of the old session.
    pub clear_ends: Vec<ClearMark>,
    /// Stale and transcript-inferred idle are derived at read time and never appear here.
    pub transitions: Vec<StateTransition>,
    shown_state: SessionState,
    /// `raw_state` cannot tell, because Claude's context compaction starts the session again in the middle of a turn,
    /// which makes it idle.
    pub(crate) turn_open: bool,
    /// `transitions` cannot stand in for it: a start can make a session idle, and a turn that ends after Claude
    /// compacted its context was idle already.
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
    TurnStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedGit {
    /// The first record of the run
    pub since_ms: u64,
    /// The last one
    pub ts_ms: u64,
    pub info: GitInfo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateTransition {
    pub ts_ms: u64,
    pub event_order: Option<usize>,
    pub state: SessionState,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearMark {
    pub ts_ms: u64,
    pub event_order: Option<usize>,
    pub cwd: String,
    pub worktree: Option<String>,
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
            git_records: Vec::new(),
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
        if fallback && !self.turn_end_unrecorded && !self.git_records.is_empty() {
            return;
        }
        if fallback || matches!(kind, Kind::TurnEnd | Kind::TurnError | Kind::Interrupted) {
            self.turn_end_unrecorded = false;
        }
        match self.git_records.last_mut() {
            Some(last) if last.info == info => last.ts_ms = ts_ms,
            _ => self.git_records.push(RecordedGit {
                since_ms: ts_ms,
                ts_ms,
                info,
            }),
        }
    }

    pub fn recorded_git(&self) -> Option<&RecordedGit> {
        self.git_records.last()
    }

    /// When the turn that is open now began, from the state changes of the fold.
    pub(crate) fn turn_started_ms(&self) -> Option<u64> {
        self.transitions
            .iter()
            .rev()
            .take_while(|change| change.state != SessionState::Idle)
            .last()
            .map(|change| change.ts_ms)
    }

    /// The start and end of each turn, oldest first. The last one has no end while `open` says that it goes on, and
    /// otherwise ends at the session's end or its last event, as a turn that lost its end does.
    pub(crate) fn turns(&self, open: bool) -> Vec<(u64, Option<u64>)> {
        let mut turns: Vec<(u64, Option<u64>)> = Vec::new();
        for change in &self.transitions {
            let in_turn = turns.last().is_some_and(|(_, end)| end.is_none());
            match (change.state == SessionState::Idle, in_turn) {
                (false, false) => turns.push((change.ts_ms, None)),
                (true, true) => {
                    if let Some(last) = turns.last_mut() {
                        last.1 = Some(change.ts_ms);
                    }
                }
                _ => {}
            }
        }
        if let Some(last) = turns.last_mut().filter(|(_, end)| end.is_none() && !open) {
            last.1 = Some(self.ended_ms.unwrap_or(self.last_event_ms));
        }
        turns
    }

    /// `state` and `ended` are the effective ones. `resolve` has the contract of [`crate::GitResolver::resolve_over`].
    pub(crate) fn git_info(
        &self,
        state: SessionState,
        ended: bool,
        resolve: impl FnOnce(&str, Option<u64>) -> Option<GitInfo>,
    ) -> Option<GitInfo> {
        let Some(recorded) = self.recorded_git() else {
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

    pub(crate) fn branch_unknown(&self, state: SessionState, ended: bool) -> bool {
        self.git_records.is_empty() && (ended || state == SessionState::Stale)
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
            reopen(s);
            if s.clear_start.is_none() && ev.detail.source.as_deref() == Some("clear") {
                s.clear_start = Some(ClearMark::of(s, ev, event_order));
            }
            if ev.detail.session_title.is_some() {
                s.session_title = ev.detail.session_title.clone();
            }
        }
        Kind::Prompt => {
            reopen(s);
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
            reopen(s);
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
        Kind::TurnError | Kind::Interrupted => {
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
        Kind::Other => {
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
        Kind::ToolDone | Kind::Other if last == Some(SessionChangeKind::Working) => None,
        _ => (s.raw_state == SessionState::Working).then_some(SessionChangeKind::Working),
    }
}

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

fn reopen(s: &mut Session) {
    s.ended = false;
    s.end_reason = None;
    s.ended_ms = None;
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
    SessionFold::new(events, position, Keep::NOTHING).sessions
}

/// What each session keeps to fold again when an older event arrives: its newest `events`, while it has had an event
/// within `idle_ms` of the newest one in the log.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Keep {
    pub events: usize,
    pub idle_ms: u64,
}

impl Keep {
    const NOTHING: Keep = Keep {
        events: 0,
        idle_ms: 0,
    };
}

#[derive(Debug, Clone)]
pub(crate) struct Positioned {
    pub event: Event,
    pub position: (usize, u64),
}

/// The sessions of a log, in the order they started.
///
/// Each session folds only its own events, so events appended later fold into their sessions alone. A session keeps
/// its newest events and its state before them, and folds again from there when an event arrives older than one it
/// has folded.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionFold {
    sessions: Vec<Session>,
    keys: HashMap<String, KeyFold>,
    newest_start_ms: u64,
    newest_ms: u64,
    keep: Keep,
}

#[derive(Debug, Clone)]
struct KeyFold {
    /// Expiry can remove the events of a session and leave its last Git line in the next archive. Such a key has no
    /// session, and its Git lines are dropped.
    session: Option<usize>,
    start_ms: u64,
    newest_ms: u64,
    /// The key's newest events in fold order, and its session before them.
    recent: VecDeque<Positioned>,
    settled: Option<Session>,
    /// The newest time folded into `settled`, and `u64::MAX` while the key keeps nothing.
    settled_ms: u64,
}

impl Default for KeyFold {
    fn default() -> Self {
        KeyFold {
            session: None,
            start_ms: 0,
            newest_ms: 0,
            recent: VecDeque::new(),
            settled: None,
            settled_ms: u64::MAX,
        }
    }
}

impl SessionFold {
    pub(crate) fn new(
        events: &[Event],
        position: impl Fn(usize) -> (usize, u64),
        keep: Keep,
    ) -> Self {
        let mut order: Vec<(usize, &Event, String)> = events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_usable())
            .map(|(i, e)| (i, e, e.session_key()))
            .collect();
        order.sort_by_key(|(_, e, _)| e.ts_ms);
        let newest_ms = order.last().map_or(0, |(_, e, _)| e.ts_ms);
        let mut left: HashMap<String, (usize, u64)> = HashMap::new();
        if keep.events > 0 {
            for (_, ev, key) in &order {
                match left.get_mut(key) {
                    Some((count, newest)) => (*count, *newest) = (*count + 1, ev.ts_ms),
                    None => _ = left.insert(key.clone(), (1, ev.ts_ms)),
                }
            }
            left.retain(|_, (_, newest)| !keep.idle(*newest, newest_ms));
        }
        let mut fold = SessionFold {
            keep,
            ..Self::default()
        };
        for (i, ev, key) in order {
            let position = position(i);
            if let Some((left, _)) = left.get_mut(&key) {
                *left -= 1;
                if *left < keep.events {
                    fold.keep(&key, ev.clone(), position);
                }
            }
            fold.apply(key, ev, position);
        }
        fold
    }

    pub(crate) fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// Folds events appended to the log after the folded ones. Returns false and changes nothing when the whole log
    /// has to be folded again: an event would start a session before another session's start or its own, or is older
    /// than the events its session keeps.
    pub(crate) fn extend(&mut self, events: Vec<Positioned>) -> bool {
        let mut events: Vec<(String, Positioned)> = events
            .into_iter()
            .filter(|p| p.event.is_usable())
            .map(|p| (p.event.session_key(), p))
            .collect();
        events.sort_by_key(|(_, p)| p.event.ts_ms);
        let mut late = HashSet::new();
        for (key, p) in &events {
            let ev = &p.event;
            let seen = self.keys.get(key);
            let session = seen.and_then(|seen| seen.session);
            if !ev.is_git_line() && session.is_none() && ev.ts_ms < self.newest_start_ms {
                return false;
            }
            let Some(seen) = seen.filter(|seen| ev.ts_ms < seen.newest_ms) else {
                continue;
            };
            if session.is_none() && ev.is_git_line() {
                continue;
            }
            if session.is_none()
                || ev.ts_ms < seen.settled_ms
                || (!ev.is_git_line() && ev.ts_ms < seen.start_ms)
            {
                return false;
            }
            late.insert(key.clone());
        }
        for (key, p) in events {
            if late.contains(&key) {
                if let Some(seen) = self.keys.get_mut(&key) {
                    seen.recent.push_back(p);
                }
            } else {
                self.keep(&key, p.event.clone(), p.position);
                self.apply(key, &p.event, p.position);
            }
        }
        for key in &late {
            self.fold_again(key);
        }
        let (keep, newest_ms) = (self.keep, self.newest_ms);
        for seen in self.keys.values_mut() {
            seen.settle(keep.events);
            if keep.idle(seen.newest_ms, newest_ms) {
                seen.forget();
            }
        }
        true
    }

    /// Call before `apply`, so that a key's first kept event takes the session as it was before the event.
    fn keep(&mut self, key: &str, event: Event, position: (usize, u64)) {
        let seen = key_fold(&mut self.keys, key);
        if seen.recent.is_empty() {
            seen.settled = seen.session.map(|at| self.sessions[at].clone());
            seen.settled_ms = seen.newest_ms;
        }
        seen.recent.push_back(Positioned { event, position });
    }

    fn apply(&mut self, key: String, ev: &Event, position: (usize, u64)) {
        self.newest_ms = self.newest_ms.max(ev.ts_ms);
        let seen = self.keys.entry(key).or_default();
        seen.newest_ms = seen.newest_ms.max(ev.ts_ms);
        if ev.is_git_line() {
            if let Some(at) = seen.session {
                record_git_line(&mut self.sessions[at], ev);
            }
            return;
        }
        let at = *seen.session.get_or_insert_with(|| {
            seen.start_ms = ev.ts_ms;
            self.newest_start_ms = self.newest_start_ms.max(ev.ts_ms);
            self.sessions.push(Session::new(ev));
            self.sessions.len() - 1
        });
        apply_positioned(&mut self.sessions[at], ev, position);
    }

    fn fold_again(&mut self, key: &str) {
        let Some(seen) = self.keys.get_mut(key) else {
            return;
        };
        seen.recent.make_contiguous().sort_by_key(|p| p.event.ts_ms);
        let mut session = seen.settled.clone();
        for p in &seen.recent {
            fold_into(&mut session, &p.event, p.position);
        }
        if let Some(newest) = seen.recent.back() {
            seen.newest_ms = seen.newest_ms.max(newest.event.ts_ms);
        }
        self.newest_ms = self.newest_ms.max(seen.newest_ms);
        if let (Some(at), Some(session)) = (seen.session, session) {
            self.sessions[at] = session;
        }
    }
}

fn key_fold<'a>(keys: &'a mut HashMap<String, KeyFold>, key: &str) -> &'a mut KeyFold {
    if !keys.contains_key(key) {
        keys.insert(key.to_owned(), KeyFold::default());
    }
    keys.get_mut(key).expect("inserted above")
}

impl Keep {
    fn idle(&self, newest_ms: u64, log_newest_ms: u64) -> bool {
        newest_ms.saturating_add(self.idle_ms) < log_newest_ms
    }
}

impl KeyFold {
    fn forget(&mut self) {
        self.recent.clear();
        self.settled = None;
        self.settled_ms = u64::MAX;
    }

    fn settle(&mut self, kept: usize) {
        while self.recent.len() > kept {
            let Some(oldest) = self.recent.pop_front() else {
                return;
            };
            fold_into(&mut self.settled, &oldest.event, oldest.position);
            self.settled_ms = oldest.event.ts_ms;
        }
    }
}

fn fold_into(session: &mut Option<Session>, ev: &Event, position: (usize, u64)) {
    if ev.is_git_line() {
        if let Some(s) = session {
            record_git_line(s, ev);
        }
        return;
    }
    apply_positioned(
        session.get_or_insert_with(|| Session::new(ev)),
        ev,
        position,
    );
}

fn record_git_line(s: &mut Session, ev: &Event) {
    if let Some((kind, info)) = ev.recorded_git() {
        s.record_git(ev.ts_ms, kind, info);
    }
}

fn apply_positioned(s: &mut Session, ev: &Event, (event_order, omitted): (usize, u64)) {
    apply_event(s, ev, Some(event_order));
    s.event_count += omitted;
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

/// What the rollout of each Codex session that ended mid-turn confirmed when it was last read, so that a rollout is
/// read again only after it changes.
#[derive(Debug, Default)]
pub struct CodexRollouts {
    checked: HashMap<RolloutCheck, CheckedRollout>,
    #[cfg(test)]
    reads: usize,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct RolloutCheck {
    path: String,
    session_id: String,
    turns: Vec<String>,
}

#[derive(Debug)]
struct CheckedRollout {
    file: Option<FileFingerprint>,
    completed: bool,
}

impl CodexRollouts {
    pub fn confirm(&mut self, sessions: &mut [Session]) {
        let mut checked = HashMap::new();
        for s in sessions
            .iter_mut()
            .filter(|s| s.ended && !s.open_turns_at_end.is_empty())
        {
            let Some(path) = &s.transcript_path else {
                continue;
            };
            let check = RolloutCheck {
                path: path.clone(),
                session_id: s.session_id.clone(),
                turns: s.open_turns_at_end.clone(),
            };
            // Taken before the read, so that a rollout Codex writes during the read is read again on the next pass.
            let file = FileFingerprint::read(Path::new(path), &[]);
            let completed = match (&file, self.checked.remove(&check)) {
                (Ok(file), Some(known)) if known.file == *file => Ok(known.completed),
                _ => {
                    #[cfg(test)]
                    {
                        self.reads += 1;
                    }
                    codex_rollout_completed_turns(Path::new(path), &s.session_id, &check.turns)
                }
            };
            s.open_turns_completed = *completed.as_ref().unwrap_or(&false);
            // A read that failed may succeed on the next pass, and an ended run's rollout never changes again.
            if let (Ok(file), Ok(completed)) = (file, completed) {
                checked.insert(check, CheckedRollout { file, completed });
            }
        }
        self.checked = checked;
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

pub fn effective_state_and_ended(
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
    use crate::reader::parse_events;

    #[test]
    fn a_kept_rollout_check_reads_only_a_rollout_it_has_not_seen() {
        let dir = tempfile::tempdir().unwrap();
        let rollout = dir.path().join("rollout.jsonl");
        let header = |id: &str| {
            serde_json::json!({"type": "session_meta", "payload": {"id": id}}).to_string() + "\n"
        };
        let completion = serde_json::json!(
            {"type": "event_msg", "payload": {"type": "task_complete", "turn_id": "turn-1"}}
        );
        std::fs::write(&rollout, header("exec") + &completion.to_string() + "\n").unwrap();
        let ended = |session: &str| {
            let line = |event: &str, ts_ms: u64, turn: Option<&str>| {
                let mut line = serde_json::json!({
                    "v": 1, "ts_ms": ts_ms, "agent": "codex", "session_id": session,
                    "event": event, "cwd": "/tmp", "transcript_path": rollout,
                    "detail": {"tool_name": "Bash"},
                });
                if let Some(turn) = turn {
                    line["turn_id"] = turn.into();
                }
                line.to_string() + "\n"
            };
            fold_sessions(
                &parse_events(
                    &(line("UserPromptSubmit", 1_000, Some("turn-1"))
                        + &line("SessionEnd", 2_000, None)),
                )
                .events,
            )
        };
        let mut kept = CodexRollouts::default();
        let mut confirm = |session: &str| {
            let mut sessions = ended(session);
            kept.confirm(&mut sessions);
            sessions[0].open_turns_completed
        };

        assert!(confirm("exec"));
        assert!(confirm("exec"));
        assert!(!confirm("other"), "the header names another session");
        assert_eq!(kept.reads, 2);
    }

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
