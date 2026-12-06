//! Task detail: the resume context and the per-task timeline (docs/m2-plan.md, "Queries for detail").
//!
//! Both are pure projections over the same inputs as [`crate::build_board`], so `kan show` and the app
//! show the same thing, and a detail read always matches the task view it is returned with.

use serde::{Deserialize, Serialize};

use crate::board::{BoardSnapshot, SessionView, TaskView};
use crate::session::Session;
use crate::task::TaskOp;

/// What a timeline row records.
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
    /// An ended session's `last_event_ms`
    SessionEnded,
    /// A session that has not ended: its `last_event_ms`
    LastActivity,
}

/// One row of a task's timeline.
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

/// Where the resume context's next step came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextStepSource {
    /// A session's `NEXT:` line from its last turn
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
    /// The session's `last_event_ms` for `SessionTurn`; the note's `ts_ms` for `LatestNote`
    pub ts_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestNote {
    pub ts_ms: u64,
    pub text: String,
    pub session_key: Option<String>,
}

/// "What was I in the middle of" for one task (DESIGN §9, view 5).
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

/// The resume context for `task`, from its current view.
pub fn resume_context(task: &TaskView) -> ResumeContext {
    let _ = task;
    todo!("PR 5: resume_context")
}

/// The timeline for `task_id`: task ops replayed in log order, merged with its sessions' start and end.
/// `ops` is the full `tasks.jsonl` in log order; `sessions` is every folded session.
pub fn task_timeline(
    task_id: &str,
    ops: &[TaskOp],
    sessions: &[Session],
    snapshot: &BoardSnapshot,
) -> Vec<TimelineEntry> {
    let _ = (task_id, ops, sessions, snapshot);
    todo!("PR 5: task_timeline")
}
