use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::board::{BoardSnapshot, SessionView, TaskView};
use crate::issues::IssueKey;
use crate::recap::Recap;
use crate::session::{Session, SessionState};
use crate::task::{Task, TaskNote, TaskOp, TaskOpKind};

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
    Archived,
    Unarchived,
    /// `intent` op; `text` is None when the edit was cleared
    IntentEdited,
    /// `next_step` op; `text` is None when the edit was cleared
    NextStepEdited,
    /// `link` op; `text` is the issue's key as people see it
    IssueLinked,
    /// `unlink` op; `text` is the key of the issue it took away
    IssueUnlinked,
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
    /// Op text (title, note, block reason, edit), an issue's key, or the session title for session rows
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
    /// A hand edit that no later `NEXT:` line has replaced
    Edited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextStep {
    pub text: String,
    pub source: NextStepSource,
    /// The session for `SessionTurn`; the note's or edit's session, if any, otherwise
    pub session_key: Option<String>,
    pub agent: Option<String>,
    /// The note's or edit's timestamp, or `next_step_ms` for a session turn with `last_event_ms` as fallback.
    pub ts_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentSource {
    /// The first prompt of the earliest-started session under the task that has one
    FirstPrompt,
    /// A hand edit
    Edited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intent {
    pub text: String,
    pub source: IntentSource,
    /// The session whose first prompt it is, or the edit's session, if any
    pub session_key: Option<String>,
    /// The session's `started_ms`, or the edit's timestamp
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
    /// Same as `TaskView.intent`
    pub intent: Option<Intent>,
    pub latest_note: Option<LatestNote>,
    /// Same as `TaskView.next_step`
    pub next_step: Option<NextStep>,
    /// Newest session's non-empty branch, else the most recent binding's branch
    pub branch: Option<String>,
    /// Newest session's worktree
    pub worktree: Option<String>,
    /// The task's current sessions, newest activity first (same order as `TaskView.sessions`)
    pub sessions: Vec<SessionView>,
    /// From the agents' own files, so only a detail read fills it
    #[serde(default)]
    pub recap: Option<Recap>,
}

/// Everything the detail view shows, from one read of the logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDetail {
    pub now_ms: u64,
    pub task: TaskView,
    pub resume: ResumeContext,
    /// Oldest first, with a stable order for equal timestamps
    pub timeline: Vec<TimelineEntry>,
    /// Markdown for the first prompt of a fresh agent session that continues the task
    pub handoff: String,
}

/// One session's page, whether or not a task owns the session, from one read of the logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionDetail {
    pub now_ms: u64,
    pub session: SessionView,
    /// Listed under Dismissed rather than Unassigned; false once a task has the session
    pub dismissed: bool,
    /// The session's own `NEXT:` line; None for a blank line or `NEXT: done`
    pub next_step: Option<NextStep>,
    /// From the agent's own files
    pub recap: Option<Recap>,
    /// The session's start, state changes, and end, oldest first
    pub timeline: Vec<TimelineEntry>,
}

/// A hand edit wins over the first prompt.
pub(crate) fn task_intent(task: &Task, sessions: &[SessionView]) -> Option<Intent> {
    if let Some(edit) = &task.intent_edit {
        return Some(Intent {
            text: edit.text.clone(),
            source: IntentSource::Edited,
            session_key: edit.session.clone(),
            ts_ms: edit.ts_ms,
        });
    }
    sessions
        .iter()
        .filter(|s| {
            s.intent
                .as_ref()
                .is_some_and(|text| !text.trim().is_empty())
        })
        .min_by_key(|s| s.started_ms)
        .map(|s| Intent {
            text: s.intent.clone().unwrap_or_default(),
            source: IntentSource::FirstPrompt,
            session_key: Some(s.key.clone()),
            ts_ms: s.started_ms,
        })
}

/// The latest wins between a hand edit and the `NEXT:` lines, `NEXT: done` included, of `sessions`. Once you
/// edit, lines older than the edit never return. Without an edit, the newest session's usable line, then the
/// latest note.
pub(crate) fn task_next_step(task: &Task, sessions: &[SessionView]) -> Option<NextStep> {
    let Some(edit) = &task.next_step_edit else {
        return sessions
            .iter()
            .find_map(session_next_step)
            .or_else(|| note_next_step(task, sessions));
    };
    let superseded = sessions
        .iter()
        .filter_map(|s| s.next_marker_ms)
        .any(|marker| marker > edit.ts_ms);
    if !superseded {
        let agent = edit
            .session
            .as_ref()
            .and_then(|key| sessions.iter().find(|s| &s.key == key))
            .map(|s| s.agent.clone());
        return Some(NextStep {
            text: edit.text.clone(),
            source: NextStepSource::Edited,
            session_key: edit.session.clone(),
            agent,
            ts_ms: edit.ts_ms,
        });
    }
    sessions
        .iter()
        .filter(|s| s.next_step_ms.is_some_and(|ms| ms > edit.ts_ms))
        .max_by_key(|s| s.next_step_ms)
        .and_then(session_next_step)
        .or_else(|| note_next_step(task, sessions))
}

/// None for a blank line or `NEXT: done`.
pub(crate) fn session_next_step(s: &SessionView) -> Option<NextStep> {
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
}

fn note_next_step(task: &Task, sessions: &[SessionView]) -> Option<NextStep> {
    let note = latest_note(&task.activity)?;
    let agent = sessions
        .iter()
        .find(|s| Some(&s.key) == note.session_key.as_ref())
        .map(|s| s.agent.clone());
    Some(NextStep {
        text: note.text,
        source: NextStepSource::LatestNote,
        session_key: note.session_key,
        agent,
        ts_ms: note.ts_ms,
    })
}

fn latest_note(activity: &[TaskNote]) -> Option<LatestNote> {
    activity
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
        })
}

pub(crate) fn resume_context(task: &TaskView) -> ResumeContext {
    let latest_note = latest_note(&task.activity);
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
        intent: task.intent.clone(),
        latest_note,
        next_step: task.next_step.clone(),
        branch,
        worktree,
        sessions: task.sessions.clone(),
        recap: None,
    }
}

/// The timeline for `task_id`: task ops replayed in log order, merged with its sessions' start and end.
/// `ops` is the full `tasks.jsonl` in log order; `sessions` is every folded session.
pub(crate) fn task_timeline(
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
            TaskOpKind::Archive => TimelineEntryKind::Archived,
            TaskOpKind::Unarchive => TimelineEntryKind::Unarchived,
            TaskOpKind::Intent => TimelineEntryKind::IntentEdited,
            TaskOpKind::NextStep => TimelineEntryKind::NextStepEdited,
            TaskOpKind::Link if op.issue.is_none() => continue,
            TaskOpKind::Link => TimelineEntryKind::IssueLinked,
            TaskOpKind::Unlink => TimelineEntryKind::IssueUnlinked,
            TaskOpKind::Dismiss
            | TaskOpKind::Undismiss
            | TaskOpKind::Pin
            | TaskOpKind::Unpin
            | TaskOpKind::Snooze
            | TaskOpKind::Unsnooze
            | TaskOpKind::Decline => continue,
        };
        if !task.is_some_and(|id| id.eq_ignore_ascii_case(task_id)) {
            continue;
        }
        if let Some(key) = session_key {
            session_keys.insert(key);
        }
        let text = match kind {
            TimelineEntryKind::IntentEdited | TimelineEntryKind::NextStepEdited => op
                .text
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            TimelineEntryKind::IssueLinked | TimelineEntryKind::IssueUnlinked => {
                op.issue.as_ref().map(IssueKey::shown)
            }
            _ => op.text.clone(),
        };
        timeline.push(TimelineEntry {
            ts_ms: op.ts_ms,
            kind,
            text,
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
    timeline.extend(session_rows(&related_sessions, &session_views));

    // Equal timestamps retain operation log order and keep a session start before its end.
    timeline.sort_by_key(|row| row.ts_ms);
    timeline
}

/// One session's own rows, without the task ops it wrote.
pub(crate) fn session_timeline(view: &SessionView, sessions: &[Session]) -> Vec<TimelineEntry> {
    let own: Vec<_> = sessions.iter().filter(|s| s.key == view.key).collect();
    let mut timeline = session_rows(&own, &HashMap::from([(view.key.as_str(), view)]));
    timeline.sort_by_key(|row| row.ts_ms);
    timeline
}

/// Starts, then state changes in log order, then ends, so tied rows across sessions follow the log.
fn session_rows(sessions: &[&Session], views: &HashMap<&str, &SessionView>) -> Vec<TimelineEntry> {
    let mut rows = Vec::new();
    let mut transitions = Vec::new();
    let mut finishes = Vec::new();
    for session in sessions {
        let view = views.get(session.key.as_str());
        let start = TimelineEntry {
            ts_ms: session.started_ms,
            kind: TimelineEntryKind::SessionStarted,
            text: view.map(|s| s.title.clone()),
            session_key: Some(session.key.clone()),
            agent: view.map(|s| s.agent.clone()),
            by: None,
        };
        let changes: Vec<_> = session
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
        let last_shown = changes.last().map_or(session.started_ms, |(_, t)| t.ts_ms);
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
        rows.push(start);
        transitions.extend(changes);
        finishes.extend(finish);
    }
    transitions.sort_by_key(|(order, _)| *order);
    rows.extend(transitions.into_iter().map(|(_, row)| row));
    rows.extend(finishes);
    rows
}
