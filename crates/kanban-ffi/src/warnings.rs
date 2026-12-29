use kanban_core as core;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileChange {
    Changed,
    New,
    Deleted,
}

impl From<core::FileChange> for FileChange {
    fn from(change: core::FileChange) -> Self {
        match change {
            core::FileChange::Changed => Self::Changed,
            core::FileChange::New => Self::New,
            core::FileChange::Deleted => Self::Deleted,
        }
    }
}

impl From<FileChange> for core::FileChange {
    fn from(change: FileChange) -> Self {
        match change {
            FileChange::Changed => Self::Changed,
            FileChange::New => Self::New,
            FileChange::Deleted => Self::Deleted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChangedFile {
    pub change: FileChange,
    /// From the top of the worktree
    pub path: String,
}

impl From<core::ChangedFile> for ChangedFile {
    fn from(file: core::ChangedFile) -> Self {
        Self {
            change: file.change.into(),
            path: file.path,
        }
    }
}

impl From<ChangedFile> for core::ChangedFile {
    fn from(file: ChangedFile) -> Self {
        Self {
            change: file.change.into(),
            path: file.path,
        }
    }
}

fn files<T, U: From<T>>(files: Option<Vec<T>>) -> Option<Vec<U>> {
    files.map(|files| files.into_iter().map(U::from).collect())
}

/// A worktree with changes that are not committed. Mark Done passes back what the check found, and the `done` op
/// records it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UncommittedWorktree {
    pub worktree: String,
    pub branch: String,
    /// The commit that HEAD named, which the `done` op records
    #[uniffi(default)]
    pub head: Option<String>,
    /// None when the folder did not answer in time, so its changes are not known
    pub files: Option<Vec<ChangedFile>>,
}

impl From<core::UncommittedWorktree> for UncommittedWorktree {
    fn from(found: core::UncommittedWorktree) -> Self {
        Self {
            worktree: found.worktree,
            branch: found.branch,
            head: found.head,
            files: files(found.files),
        }
    }
}

impl From<UncommittedWorktree> for core::UncommittedWorktree {
    fn from(found: UncommittedWorktree) -> Self {
        Self {
            worktree: found.worktree,
            branch: found.branch,
            head: found.head,
            files: files(found.files),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WarningSession {
    pub key: String,
    pub agent: String,
    pub task_id: Option<String>,
    /// When its open turn began
    pub turn_started_ms: u64,
}

impl From<core::WarningSession> for WarningSession {
    fn from(session: core::WarningSession) -> Self {
        let core::WarningSession {
            key,
            agent,
            task_id,
            turn_started_ms,
        } = session;
        Self {
            key,
            agent,
            task_id,
            turn_started_ms,
        }
    }
}

fn sessions(sessions: Vec<core::WarningSession>) -> Vec<WarningSession> {
    sessions.into_iter().map(WarningSession::from).collect()
}

/// What Git says now about the task's work, newest first
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TaskWarning {
    /// Two or more sessions have a turn open in one worktree.
    SharedWorktree {
        worktree: String,
        /// The task's sessions there, the first to begin first
        sessions: Vec<WarningSession>,
        /// The others there, of other tasks or of none
        others: Vec<WarningSession>,
        since_ms: u64,
    },
    /// The folder of one of the task's sessions left `from`, a branch other than `main`.
    BranchChanged {
        worktree: String,
        session_key: String,
        agent: String,
        from: String,
        /// None for a detached HEAD
        to: Option<String>,
        /// The last Git record that had `from`
        since_ms: u64,
        /// The start of the turn in which the new branch first showed
        changed_ms: u64,
    },
    /// The task was marked done with changes that are still not committed on that branch.
    Uncommitted {
        worktree: String,
        branch: String,
        /// What `git status` lists now, or None when the folder did not answer in time
        files: Option<Vec<ChangedFile>>,
        /// How many the `done` op recorded
        recorded: u32,
        since_ms: u64,
    },
}

impl From<core::TaskWarning> for TaskWarning {
    fn from(warning: core::TaskWarning) -> Self {
        match warning {
            core::TaskWarning::SharedWorktree {
                worktree,
                sessions: mine,
                others,
                since_ms,
            } => Self::SharedWorktree {
                worktree,
                sessions: sessions(mine),
                others: sessions(others),
                since_ms,
            },
            core::TaskWarning::BranchChanged {
                worktree,
                session,
                agent,
                from,
                to,
                since_ms,
                changed_ms,
            } => Self::BranchChanged {
                worktree,
                session_key: session,
                agent,
                from,
                to,
                since_ms,
                changed_ms,
            },
            core::TaskWarning::Uncommitted {
                worktree,
                branch,
                files: listed,
                recorded,
                since_ms,
            } => Self::Uncommitted {
                worktree,
                branch,
                files: files(listed),
                recorded,
                since_ms,
            },
        }
    }
}

/// A warning that started, or an overlap of two turns that is over
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WarningNews {
    /// `started` began its turn in `worktree` while `working` had one open there.
    SharedWorktree {
        worktree: String,
        started: WarningSession,
        working: WarningSession,
    },
    /// The task's `agent` and `other_agent` had turns open in `worktree` at the same time.
    SharedWorktreeEnded {
        worktree: String,
        agent: String,
        other_agent: String,
        start_ms: u64,
        end_ms: u64,
    },
    BranchChanged {
        worktree: String,
        agent: String,
        from: String,
        to: Option<String>,
    },
    /// The change's agent marked the task done with `files` uncommitted in `worktree`, and some in `more_worktrees`
    /// others.
    DoneUncommitted {
        worktree: String,
        files: u32,
        more_worktrees: u32,
    },
}

impl From<core::catch_up::WarningNews> for WarningNews {
    fn from(news: core::catch_up::WarningNews) -> Self {
        use core::catch_up::WarningNews as N;
        match news {
            N::SharedWorktree {
                worktree,
                started,
                working,
            } => Self::SharedWorktree {
                worktree,
                started: started.into(),
                working: working.into(),
            },
            N::SharedWorktreeEnded(overlap) => Self::SharedWorktreeEnded {
                worktree: overlap.worktree,
                agent: overlap.agents.0,
                other_agent: overlap.agents.1,
                start_ms: overlap.start_ms,
                end_ms: overlap.end_ms,
            },
            N::BranchChanged {
                worktree,
                agent,
                from,
                to,
            } => Self::BranchChanged {
                worktree,
                agent,
                from,
                to,
            },
            N::DoneUncommitted {
                worktree,
                files,
                more_worktrees,
            } => Self::DoneUncommitted {
                worktree,
                files,
                more_worktrees,
            },
        }
    }
}

/// A folder on this branch is checked when its task is marked done but not watched afterwards.
#[uniffi::export]
pub fn is_default_branch(branch: String) -> bool {
    core::git::is_default_branch(&branch)
}
