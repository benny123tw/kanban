use kanban_core as core;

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
}

impl From<core::SeenSource> for SeenSource {
    fn from(source: core::SeenSource) -> Self {
        match source {
            core::SeenSource::Task(id) => Self::Task { id },
            core::SeenSource::Session(key) => Self::Session { key },
            core::SeenSource::Snooze(task_id) => Self::Snooze { task_id },
        }
    }
}

impl From<SeenSource> for core::SeenSource {
    fn from(source: SeenSource) -> Self {
        match source {
            SeenSource::Task { id } => Self::Task(id),
            SeenSource::Session { key } => Self::Session(key),
            SeenSource::Snooze { task_id } => Self::Snooze(task_id),
        }
    }
}

/// What the app passes back to `Board.mark_seen` once the user has seen it.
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

/// In the order the page shows them.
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpChange {
    pub ts_ms: u64,
    pub kind: CatchUpChangeKind,
    pub text: Option<String>,
    pub agent: Option<String>,
}

impl From<core::CatchUpChange> for CatchUpChange {
    fn from(change: core::CatchUpChange) -> Self {
        let core::CatchUpChange {
            ts_ms,
            kind,
            text,
            agent,
        } = change;
        Self {
            ts_ms,
            kind: kind.into(),
            text,
            agent,
        }
    }
}

/// A task or a session without one that has changed since the user last saw it. The snapshot has its view, among the
/// archived tasks too.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatchUpEntry {
    pub subject: SeenSubject,
    pub group: CatchUpGroup,
    /// The newest change that is not seen
    pub changed_ms: u64,
    /// The newest few, newest first
    pub changes: Vec<CatchUpChange>,
    pub more_changes: u64,
    /// What marks this entry as seen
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
