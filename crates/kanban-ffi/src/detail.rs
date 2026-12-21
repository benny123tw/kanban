use kanban_core::detail as core;
use kanban_core::{recap, IssueServers};

use crate::catch_up::{seen_marks, SeenMark};
use crate::snapshot::{SessionView, TaskView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TimelineEntryKind {
    Created,
    Claimed,
    Released,
    Note,
    Blocked,
    Unblocked,
    Done,
    Reopened,
    Archived,
    Unarchived,
    IntentEdited,
    NextStepEdited,
    IssueLinked,
    IssueUnlinked,
    SessionStarted,
    SessionWorking,
    SessionNeedsInput,
    SessionIdle,
    SessionEnded,
    LastActivity,
}

impl From<core::TimelineEntryKind> for TimelineEntryKind {
    fn from(kind: core::TimelineEntryKind) -> Self {
        use core::TimelineEntryKind as K;
        match kind {
            K::Created => Self::Created,
            K::Claimed => Self::Claimed,
            K::Released => Self::Released,
            K::Note => Self::Note,
            K::Blocked => Self::Blocked,
            K::Unblocked => Self::Unblocked,
            K::Done => Self::Done,
            K::Reopened => Self::Reopened,
            K::Archived => Self::Archived,
            K::Unarchived => Self::Unarchived,
            K::IntentEdited => Self::IntentEdited,
            K::NextStepEdited => Self::NextStepEdited,
            K::IssueLinked => Self::IssueLinked,
            K::IssueUnlinked => Self::IssueUnlinked,
            K::SessionStarted => Self::SessionStarted,
            K::SessionWorking => Self::SessionWorking,
            K::SessionNeedsInput => Self::SessionNeedsInput,
            K::SessionIdle => Self::SessionIdle,
            K::SessionEnded => Self::SessionEnded,
            K::LastActivity => Self::LastActivity,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimelineEntry {
    pub ts_ms: u64,
    pub kind: TimelineEntryKind,
    pub text: Option<String>,
    pub session_key: Option<String>,
    pub agent: Option<String>,
    pub by: Option<String>,
}

impl From<core::TimelineEntry> for TimelineEntry {
    fn from(entry: core::TimelineEntry) -> Self {
        let core::TimelineEntry {
            ts_ms,
            kind,
            text,
            session_key,
            agent,
            by,
        } = entry;
        Self {
            ts_ms,
            kind: kind.into(),
            text,
            session_key,
            agent,
            by,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NextStepSource {
    SessionTurn,
    LatestNote,
    Edited,
}

impl From<core::NextStepSource> for NextStepSource {
    fn from(source: core::NextStepSource) -> Self {
        match source {
            core::NextStepSource::SessionTurn => Self::SessionTurn,
            core::NextStepSource::LatestNote => Self::LatestNote,
            core::NextStepSource::Edited => Self::Edited,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IntentSource {
    FirstPrompt,
    Edited,
}

impl From<core::IntentSource> for IntentSource {
    fn from(source: core::IntentSource) -> Self {
        match source {
            core::IntentSource::FirstPrompt => Self::FirstPrompt,
            core::IntentSource::Edited => Self::Edited,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Intent {
    pub text: String,
    pub source: IntentSource,
    pub ts_ms: u64,
}

impl From<core::Intent> for Intent {
    fn from(intent: core::Intent) -> Self {
        let core::Intent {
            text,
            source,
            session_key: _,
            ts_ms,
        } = intent;
        Self {
            text,
            source: source.into(),
            ts_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NextStep {
    pub text: String,
    pub source: NextStepSource,
    pub agent: Option<String>,
    pub ts_ms: u64,
}

impl From<core::NextStep> for NextStep {
    fn from(step: core::NextStep) -> Self {
        let core::NextStep {
            text,
            source,
            session_key: _,
            agent,
            ts_ms,
        } = step;
        Self {
            text,
            source: source.into(),
            agent,
            ts_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LatestNote {
    pub ts_ms: u64,
    pub text: String,
    pub session_key: Option<String>,
}

impl From<core::LatestNote> for LatestNote {
    fn from(note: core::LatestNote) -> Self {
        let core::LatestNote {
            ts_ms,
            text,
            session_key,
        } = note;
        Self {
            ts_ms,
            text,
            session_key,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RecapSource {
    ClaudeRecap,
    CodexThreadTitle,
}

impl From<recap::RecapSource> for RecapSource {
    fn from(source: recap::RecapSource) -> Self {
        match source {
            recap::RecapSource::ClaudeRecap => Self::ClaudeRecap,
            recap::RecapSource::CodexThreadTitle => Self::CodexThreadTitle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Recap {
    pub text: String,
    pub source: RecapSource,
    pub ts_ms: Option<u64>,
    pub session_key: String,
}

impl From<recap::Recap> for Recap {
    fn from(recap: recap::Recap) -> Self {
        let recap::Recap {
            text,
            source,
            ts_ms,
            session_key,
        } = recap;
        Self {
            text,
            source: source.into(),
            ts_ms,
            session_key,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ResumeContext {
    pub intent: Option<Intent>,
    pub latest_note: Option<LatestNote>,
    pub next_step: Option<NextStep>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub sessions: Vec<SessionView>,
    #[uniffi(default)]
    pub recap: Option<Recap>,
}

impl From<core::ResumeContext> for ResumeContext {
    fn from(context: core::ResumeContext) -> Self {
        let core::ResumeContext {
            task_id: _,
            intent,
            latest_note,
            next_step,
            branch,
            worktree,
            sessions,
            recap,
        } = context;
        Self {
            intent: intent.map(Intent::from),
            latest_note: latest_note.map(LatestNote::from),
            next_step: next_step.map(NextStep::from),
            branch,
            worktree,
            sessions: sessions.into_iter().map(SessionView::from).collect(),
            recap: recap.map(Recap::from),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskDetail {
    pub now_ms: u64,
    pub task: TaskView,
    pub resume: ResumeContext,
    pub timeline: Vec<TimelineEntry>,
    pub handoff: String,
    /// What marks this much of the task as seen. Empty when nothing in it is new.
    #[uniffi(default)]
    pub unseen: Vec<SeenMark>,
}

impl TaskDetail {
    pub(crate) fn new(
        detail: core::TaskDetail,
        unseen: Vec<kanban_core::SeenMark>,
        servers: &IssueServers,
    ) -> Self {
        let core::TaskDetail {
            now_ms,
            task,
            resume,
            timeline,
            handoff,
        } = detail;
        Self {
            now_ms,
            task: TaskView::new(task, servers),
            resume: resume.into(),
            timeline: timeline.into_iter().map(TimelineEntry::from).collect(),
            handoff,
            unseen: seen_marks(unseen),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionDetail {
    pub now_ms: u64,
    pub session: SessionView,
    pub dismissed: bool,
    pub next_step: Option<NextStep>,
    pub recap: Option<Recap>,
    pub timeline: Vec<TimelineEntry>,
    /// What marks this much of the session as seen. Empty when nothing in it is new.
    #[uniffi(default)]
    pub unseen: Vec<SeenMark>,
}

impl SessionDetail {
    pub(crate) fn new(detail: core::SessionDetail, unseen: Vec<kanban_core::SeenMark>) -> Self {
        let core::SessionDetail {
            now_ms,
            session,
            dismissed,
            next_step,
            recap,
            timeline,
        } = detail;
        Self {
            now_ms,
            session: session.into(),
            dismissed,
            next_step: next_step.map(NextStep::from),
            recap: recap.map(Recap::from),
            timeline: timeline.into_iter().map(TimelineEntry::from).collect(),
            unseen: seen_marks(unseen),
        }
    }
}
