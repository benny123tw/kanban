//! The CLI and app use the same projections, each from a single read of the logs.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::board::{BoardSnapshot, SessionView, TaskView};
use crate::session::{Session, SessionState};
use crate::task::{TaskOp, TaskOpKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineEntryKind {
    /// `create` op
    Created,
    /// `claim` op naming this task
    Claimed,
    /// `release` op, attributed to the task the session last explicitly claimed before it
    Released,
    Note,
    Blocked,
    Unblocked,
    Done,
    Reopened,
    /// A session's `started_ms`
    SessionStarted,
    /// The session started a turn or resumed work
    SessionWorking,
    /// The session began waiting on the user; `text` is the blocked reason
    SessionNeedsInput,
    /// The turn ended, failed, or was interrupted
    SessionIdle,
    /// The recorded `SessionEnd` time (`ended_ms`), falling back to `last_event_ms`.
    SessionEnded,
    /// A session that has not ended: its `last_event_ms`, unless a state change already shows that time
    LastActivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineEntry {
    pub ts_ms: u64,
    pub kind: TimelineEntryKind,
    /// Op text (title, note, block reason), or the session title for session rows
    pub text: Option<String>,
    /// The session that wrote the op, or the session a session row describes
    pub session_key: Option<String>,
    /// That session's agent ("claude", "codex"), when the session is known to the event log
    pub agent: Option<String>,
    /// The op's `by` ("agent" or "user"), when recorded. Always None for session rows.
    pub by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextStepSource {
    /// The session turn that supplied the `NEXT:` line.
    SessionTurn,
    /// The latest task note, when no session has a usable next step
    LatestNote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextStep {
    pub text: String,
    pub source: NextStepSource,
    /// The session for `SessionTurn`; the note's session, if any, for `LatestNote`
    pub session_key: Option<String>,
    pub agent: Option<String>,
    /// The note's timestamp, or `next_step_ms` for a session turn with `last_event_ms` as fallback.
    pub ts_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestNote {
    pub ts_ms: u64,
    pub text: String,
    pub session_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumeContext {
    pub task_id: String,
    /// `intent` of the earliest-started session under the task that has one
    pub intent: Option<String>,
    pub latest_note: Option<LatestNote>,
    pub next_step: Option<NextStep>,
    /// Newest session's non-empty branch, else the most recent binding's branch
    pub branch: Option<String>,
    /// Newest session's worktree
    pub worktree: Option<String>,
    /// The task's current sessions, newest activity first (same order as `TaskView.sessions`)
    pub sessions: Vec<SessionView>,
}

/// Everything the detail view shows, from one read of the logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDetail {
    pub now_ms: u64,
    pub task: TaskView,
    pub resume: ResumeContext,
    /// Oldest first, with a stable order for equal timestamps
    pub timeline: Vec<TimelineEntry>,
}

pub fn resume_context(task: &TaskView) -> ResumeContext {
    let intent = task
        .sessions
        .iter()
        .filter(|s| {
            s.intent
                .as_ref()
                .is_some_and(|text| !text.trim().is_empty())
        })
        .min_by_key(|s| s.started_ms)
        .and_then(|s| s.intent.clone());
    let latest_note = task
        .activity
        .iter()
        .filter(|note| note.op == TaskOpKind::Note)
        .filter_map(|note| {
            let text = note
                .text
                .as_deref()
                .filter(|text| !text.trim().is_empty())?;
            Some((note, text))
        })
        .max_by_key(|(note, _)| note.ts_ms)
        .map(|(note, text)| LatestNote {
            ts_ms: note.ts_ms,
            text: text.to_owned(),
            session_key: note.session.clone(),
        });
    let next_step = task
        .sessions
        .iter()
        .find_map(|s| {
            let text = s.next_step.as_deref()?.trim();
            if text.is_empty() || text.eq_ignore_ascii_case("done") {
                return None;
            }
            Some(NextStep {
                text: text.to_owned(),
                source: NextStepSource::SessionTurn,
                session_key: Some(s.key.clone()),
                agent: Some(s.agent.clone()),
                ts_ms: s.next_step_ms.unwrap_or(s.last_event_ms),
            })
        })
        .or_else(|| {
            let note = latest_note.as_ref()?;
            let agent = task
                .sessions
                .iter()
                .find(|s| Some(&s.key) == note.session_key.as_ref())
                .map(|s| s.agent.clone());
            Some(NextStep {
                text: note.text.clone(),
                source: NextStepSource::LatestNote,
                session_key: note.session_key.clone(),
                agent,
                ts_ms: note.ts_ms,
            })
        });
    let branch = task
        .sessions
        .iter()
        .filter_map(|s| s.branch.as_ref())
        .find(|branch| !branch.is_empty())
        .cloned()
        .or_else(|| {
            task.bindings
                .iter()
                .max_by_key(|binding| binding.bound_ms)
                .map(|binding| binding.branch.clone())
        });
    let worktree = task
        .sessions
        .iter()
        .filter_map(|s| s.worktree.as_ref())
        .find(|worktree| !worktree.is_empty())
        .cloned();

    ResumeContext {
        task_id: task.id.clone(),
        intent,
        latest_note,
        next_step,
        branch,
        worktree,
        sessions: task.sessions.clone(),
    }
}

/// The timeline for `task_id`: task ops replayed in log order, merged with its sessions' start and end.
/// `ops` is the full `tasks.jsonl` in log order; `sessions` is every folded session.
pub fn task_timeline(
    task_id: &str,
    ops: &[TaskOp],
    sessions: &[Session],
    snapshot: &BoardSnapshot,
) -> Vec<TimelineEntry> {
    let session_views: HashMap<_, _> = snapshot
        .all_sessions()
        .map(|s| (s.key.as_str(), s))
        .collect();
    let mut session_keys: HashSet<_> = snapshot
        .task(task_id)
        .into_iter()
        .flat_map(|task| task.sessions.iter().map(|s| s.key.as_str()))
        .collect();
    let mut claims = HashMap::new();
    let mut timeline = Vec::new();

    for op in ops {
        let session_key = op.session.as_deref();
        let mut task = op.task.as_deref();
        let kind = match op.op {
            TaskOpKind::Create => TimelineEntryKind::Created,
            TaskOpKind::Claim => {
                if let (Some(session), Some(task)) = (session_key, task) {
                    claims.insert(session, task);
                }
                TimelineEntryKind::Claimed
            }
            TaskOpKind::Release => {
                let previous_claim = session_key.and_then(|session| claims.remove(session));
                task = task.or(previous_claim);
                TimelineEntryKind::Released
            }
            TaskOpKind::Note => TimelineEntryKind::Note,
            TaskOpKind::Block => TimelineEntryKind::Blocked,
            TaskOpKind::Unblock => TimelineEntryKind::Unblocked,
            TaskOpKind::Done => TimelineEntryKind::Done,
            TaskOpKind::Reopen => TimelineEntryKind::Reopened,
        };
        if !task.is_some_and(|id| id.eq_ignore_ascii_case(task_id)) {
            continue;
        }
        if let Some(key) = session_key {
            session_keys.insert(key);
        }
        timeline.push(TimelineEntry {
            ts_ms: op.ts_ms,
            kind,
            text: op.text.clone(),
            session_key: op.session.clone(),
            agent: session_key
                .and_then(|key| session_views.get(key))
                .map(|s| s.agent.clone()),
            by: op.by.clone(),
        });
    }

    let mut related_sessions: Vec<_> = sessions
        .iter()
        .filter(|s| session_keys.contains(s.key.as_str()))
        .collect();
    related_sessions.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    let mut transitions = Vec::new();
    let mut finishes = Vec::new();
    for session in related_sessions {
        let view = session_views.get(session.key.as_str());
        let start = TimelineEntry {
            ts_ms: session.started_ms,
            kind: TimelineEntryKind::SessionStarted,
            text: view.map(|s| s.title.clone()),
            session_key: Some(session.key.clone()),
            agent: view.map(|s| s.agent.clone()),
            by: None,
        };
        let rows: Vec<_> = session
            .transitions
            .iter()
            .map(|t| {
                (
                    t.event_order,
                    TimelineEntry {
                        ts_ms: t.ts_ms,
                        kind: match t.state {
                            SessionState::NeedsInput => TimelineEntryKind::SessionNeedsInput,
                            SessionState::Working => TimelineEntryKind::SessionWorking,
                            _ => TimelineEntryKind::SessionIdle,
                        },
                        text: t.reason.clone(),
                        ..start.clone()
                    },
                )
            })
            .collect();
        let last_shown = rows.last().map_or(session.started_ms, |(_, t)| t.ts_ms);
        // A late hook can advance last activity past the recorded SessionEnd.
        let finish = if session.ended {
            Some((
                TimelineEntryKind::SessionEnded,
                session.ended_ms.unwrap_or(session.last_event_ms),
            ))
        } else {
            (session.last_event_ms > last_shown)
                .then_some((TimelineEntryKind::LastActivity, session.last_event_ms))
        }
        .map(|(kind, ts_ms)| TimelineEntry {
            ts_ms,
            kind,
            ..start.clone()
        });
        timeline.push(start);
        transitions.extend(rows);
        finishes.extend(finish);
    }
    // Starts, then state changes in log order, then ends, so tied rows across sessions follow the log.
    transitions.sort_by_key(|(order, _)| *order);
    timeline.extend(transitions.into_iter().map(|(_, row)| row));
    timeline.extend(finishes);

    // Equal timestamps retain operation log order and keep a session start before its end.
    timeline.sort_by_key(|row| row.ts_ms);
    timeline
}
