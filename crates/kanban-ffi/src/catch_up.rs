use kanban_core as core;

use crate::pulls::PullHost;
use crate::warnings::WarningNews;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SeenSubject {
    Task { id: String },
    Session { key: String },
}

impl From<core::SeenSubject> for SeenSubject {
    fn from(subject: core::SeenSubject) -> Self {
        match subject {
            core::SeenSubject::Task(id) => Self::Task { id },
            core::SeenSubject::Session(key) => Self::Session { key },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SeenSource {
    Task { id: String },
    Session { key: String },
    Snooze { task_id: String },
    Pulls { task_id: String },
    Warnings { task_id: String },
}

impl From<core::SeenSource> for SeenSource {
    fn from(source: core::SeenSource) -> Self {
        match source {
            core::SeenSource::Task(id) => Self::Task { id },
            core::SeenSource::Session(key) => Self::Session { key },
            core::SeenSource::Snooze(task_id) => Self::Snooze { task_id },
            core::SeenSource::Pulls(task_id) => Self::Pulls { task_id },
            core::SeenSource::Warnings(task_id) => Self::Warnings { task_id },
        }
    }
}

impl From<SeenSource> for core::SeenSource {
    fn from(source: SeenSource) -> Self {
        match source {
            SeenSource::Task { id } => Self::Task(id),
            SeenSource::Session { key } => Self::Session(key),
            SeenSource::Snooze { task_id } => Self::Snooze(task_id),
            SeenSource::Pulls { task_id } => Self::Pulls(task_id),
            SeenSource::Warnings { task_id } => Self::Warnings(task_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeenMark {
    pub source: SeenSource,
    pub through_ms: u64,
}

impl From<core::SeenMark> for SeenMark {
    fn from(mark: core::SeenMark) -> Self {
        let core::SeenMark { source, through_ms } = mark;
        Self {
            source: source.into(),
            through_ms,
        }
    }
}

impl From<SeenMark> for core::SeenMark {
    fn from(mark: SeenMark) -> Self {
        let SeenMark { source, through_ms } = mark;
        Self {
            source: source.into(),
            through_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CatchUpGroup {
    NeedsYou,
    Finished,
    Working,
    Other,
}

impl From<core::CatchUpGroup> for CatchUpGroup {
    fn from(group: core::CatchUpGroup) -> Self {
        match group {
            core::CatchUpGroup::NeedsYou => Self::NeedsYou,
            core::CatchUpGroup::Finished => Self::Finished,
            core::CatchUpGroup::Working => Self::Working,
            core::CatchUpGroup::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CatchUpChangeKind {
    Created,
    Noted,
    Blocked,
    Unblocked,
    Done,
    Reopened,
    SessionWorking,
    SessionWaiting,
    TurnEnded,
    TurnStopped,
    SnoozeEnded,
    /// With the change in `pull`
    Pull,
    /// With the change in `warning`
    Warning,
}

impl From<core::CatchUpChangeKind> for CatchUpChangeKind {
    fn from(kind: core::CatchUpChangeKind) -> Self {
        use core::CatchUpChangeKind as K;
        match kind {
            K::Created => Self::Created,
            K::Noted => Self::Noted,
            K::Blocked => Self::Blocked,
            K::Unblocked => Self::Unblocked,
            K::Done => Self::Done,
            K::Reopened => Self::Reopened,
            K::SessionWorking => Self::SessionWorking,
            K::SessionWaiting => Self::SessionWaiting,
            K::TurnEnded => Self::TurnEnded,
            K::TurnStopped => Self::TurnStopped,
            K::SnoozeEnded => Self::SnoozeEnded,
            K::Pull => Self::Pull,
            K::Warning => Self::Warning,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PullNews {
    /// The checks that failed since you last looked
    ChecksFailed {
        checks: Vec<String>,
    },
    ChangesRequested {
        reviewer: String,
    },
    Conflicts {
        target_branch: String,
    },
    Merged,
    Closed,
    Approved {
        reviewer: String,
    },
    ChecksPassed,
}

impl From<core::PullNews> for PullNews {
    fn from(news: core::PullNews) -> Self {
        use core::PullNews as N;
        match news {
            N::ChecksFailed(checks) => Self::ChecksFailed { checks },
            N::ChangesRequested(reviewer) => Self::ChangesRequested { reviewer },
            N::Conflicts(target_branch) => Self::Conflicts { target_branch },
            N::Merged => Self::Merged,
            N::Closed => Self::Closed,
            N::Approved(reviewer) => Self::Approved { reviewer },
            N::ChecksPassed => Self::ChecksPassed,
        }
    }
}

/// What changed on one of the task's pull requests, such as #482
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullChange {
    pub number: u64,
    pub host: PullHost,
    /// The task has the same number on the other host too, so the line names the host.
    pub shares_number: bool,
    pub news: PullNews,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpChange {
    pub kind: CatchUpChangeKind,
    pub text: Option<String>,
    pub agent: Option<String>,
    #[uniffi(default)]
    pub pull: Option<PullChange>,
    #[uniffi(default)]
    pub warning: Option<WarningNews>,
}

impl From<core::CatchUpChange> for CatchUpChange {
    fn from(change: core::CatchUpChange) -> Self {
        let core::CatchUpChange {
            ts_ms: _,
            kind,
            text,
            agent,
            pull,
            warning,
        } = change;
        Self {
            kind: kind.into(),
            text,
            agent,
            pull: pull.map(|pull| PullChange {
                number: pull.number,
                host: pull.host.into(),
                shares_number: pull.shares_number,
                news: pull.news.into(),
            }),
            warning: warning.map(WarningNews::from),
        }
    }
}

/// The task can be an archived one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpEntry {
    pub subject: SeenSubject,
    pub group: CatchUpGroup,
    pub changed_ms: u64,
    pub changes: Vec<CatchUpChange>,
    pub more_changes: u64,
    pub marks: Vec<SeenMark>,
}

impl From<core::CatchUpEntry> for CatchUpEntry {
    fn from(entry: core::CatchUpEntry) -> Self {
        let core::CatchUpEntry {
            subject,
            group,
            changed_ms,
            changes,
            more_changes,
            marks,
        } = entry;
        Self {
            subject: subject.into(),
            group: group.into(),
            changed_ms,
            changes: changes.into_iter().map(CatchUpChange::from).collect(),
            more_changes,
            marks: seen_marks(marks),
        }
    }
}

pub(crate) fn seen_marks(marks: Vec<core::SeenMark>) -> Vec<SeenMark> {
    marks.into_iter().map(SeenMark::from).collect()
}
