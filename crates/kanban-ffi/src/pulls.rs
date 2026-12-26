use kanban_core::issues::{is_web_address, GitRemotes, IssueServers, IssueTry as CoreTry};
use kanban_core::pulls::{
    self as core, pull_remotes_to_read, PullCopies, PullHost, PullKey, PullsToRead,
};
use kanban_core::{BoardLogs, IssueProblem as CoreProblem};

use crate::issues::{IssueProblem, IssueTry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PullState {
    Open,
    Merged,
    Closed,
}

impl From<core::PullState> for PullState {
    fn from(state: core::PullState) -> Self {
        match state {
            core::PullState::Open => Self::Open,
            core::PullState::Merged => Self::Merged,
            core::PullState::Closed => Self::Closed,
        }
    }
}

/// Kanban's own words, in the order of how much each one needs you
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PullStatus {
    ChecksFailed,
    ChangesRequested,
    Conflicts,
    ChecksRunning,
    WaitingForReview,
    Approved,
    Merged,
    Closed,
}

impl From<core::PullStatus> for PullStatus {
    fn from(status: core::PullStatus) -> Self {
        match status {
            core::PullStatus::ChecksFailed => Self::ChecksFailed,
            core::PullStatus::ChangesRequested => Self::ChangesRequested,
            core::PullStatus::Conflicts => Self::Conflicts,
            core::PullStatus::ChecksRunning => Self::ChecksRunning,
            core::PullStatus::WaitingForReview => Self::WaitingForReview,
            core::PullStatus::Approved => Self::Approved,
            core::PullStatus::Merged => Self::Merged,
            core::PullStatus::Closed => Self::Closed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CheckState {
    Running,
    Passed,
    Failed,
    Skipped,
}

impl From<core::CheckState> for CheckState {
    fn from(state: core::CheckState) -> Self {
        match state {
            core::CheckState::Running => Self::Running,
            core::CheckState::Passed => Self::Passed,
            core::CheckState::Failed => Self::Failed,
            core::CheckState::Skipped => Self::Skipped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Verdict {
    Approved,
    ChangesRequested,
    /// Asked to review and has not reviewed since
    Waiting,
}

impl From<core::Verdict> for Verdict {
    fn from(verdict: core::Verdict) -> Self {
        match verdict {
            core::Verdict::Approved => Self::Approved,
            core::Verdict::ChangesRequested => Self::ChangesRequested,
            core::Verdict::Waiting => Self::Waiting,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullCheck {
    pub name: String,
    pub state: CheckState,
    /// Its log, always http or https
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullReviewer {
    pub name: String,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullValues {
    pub title: String,
    pub state: PullState,
    pub draft: bool,
    pub source_branch: String,
    pub target_branch: String,
    pub from_fork: bool,
    /// Those of the head commit
    pub checks: Vec<PullCheck>,
    pub reviewers: Vec<PullReviewer>,
    pub read_ms: u64,
}

impl PullValues {
    fn new(values: core::PullValues) -> Self {
        let checks = values.checks.into_iter().map(|check| PullCheck {
            url: check.url.filter(|url| is_web_address(url)),
            name: check.name,
            state: check.state.into(),
        });
        let reviewers = values.reviewers.into_iter().map(|reviewer| PullReviewer {
            name: reviewer.name,
            verdict: reviewer.verdict.into(),
        });
        Self {
            title: values.title,
            state: values.state.into(),
            draft: values.draft,
            source_branch: values.source_branch,
            target_branch: values.target_branch,
            from_fork: values.from_fork,
            checks: checks.collect(),
            reviewers: reviewers.collect(),
            read_ms: values.read_ms,
        }
    }
}

/// `TaskView.pulls` has the one that most needs you first, which is the one that the card shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskPull {
    /// As Kanban shows it, such as `acme/web#482`
    pub key: String,
    pub number: u64,
    /// Added by hand, and not only found from a branch
    pub added: bool,
    pub values: Option<PullValues>,
    /// Every status that holds, the one that most needs you first. Empty until it is read.
    pub statuses: Vec<PullStatus>,
    /// When Kanban first saw the first of `statuses`
    pub since_ms: Option<u64>,
    pub last_try: Option<IssueTry>,
    /// Always http or https
    pub url: Option<String>,
    /// That of the connected server, and empty without one
    pub host: Option<String>,
}

impl TaskPull {
    pub(crate) fn new(pull: core::TaskPull, servers: &IssueServers) -> Self {
        let url = pull.address(servers);
        let server = match pull.key.host() {
            PullHost::Gitea => servers.gitea.as_ref(),
        };
        let since_ms = pull
            .status()
            .and_then(|status| pull.since.get(&status).copied());
        let last_try = pull.last_try.map(|last| IssueTry {
            ts_ms: last.ts_ms,
            problem: last.problem.map(IssueProblem::from),
        });
        Self {
            number: pull.key.number(),
            key: pull.shown_key,
            added: pull.added,
            values: pull.values.map(PullValues::new),
            statuses: pull.statuses.into_iter().map(PullStatus::from).collect(),
            since_ms,
            last_try,
            url,
            host: server.map(|server| server.address.host().to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PullsToRefresh {
    /// Those of the open tasks, of the done tasks that were open when last read, and once an hour the closed ones of
    /// open tasks
    All,
    /// All of them again, only when the server did not answer the last round
    Unanswered,
    /// One pull request of a task, also of a done or archived one
    Pull { task_id: String, key: String },
}

/// What a reading found out about the pull requests besides those of each task
#[derive(Debug, Clone, Default)]
pub(crate) struct PullReading {
    to_read: Option<PullsToRead>,
    server_try: Option<CoreTry>,
}

impl PullReading {
    /// Fills in the pull requests of each task, and chooses what a round reads.
    pub(crate) fn new(
        snapshot: &mut kanban_core::BoardSnapshot,
        logs: &BoardLogs,
        (servers, from_branches): (&IssueServers, bool),
        copies: &PullCopies,
        remotes: &mut GitRemotes,
    ) -> Self {
        logs.add_pulls(snapshot, copies, servers, from_branches);
        let repo_ids = pull_remotes_to_read(snapshot, servers, from_branches);
        remotes.start(&repo_ids.iter().map(String::as_str).collect::<Vec<_>>());
        let origin = |repo_id: &str| remotes.origin(repo_id);
        Self {
            to_read: logs.pulls_to_read(snapshot, copies, servers, from_branches, origin),
            server_try: copies.server_try(servers),
        }
    }

    /// The board shows only these, so a round that changes nothing else publishes nothing.
    pub(crate) fn shown(&self) -> (Option<IssueProblem>, bool) {
        (self.problem(), self.reads_anything())
    }

    pub(crate) fn problem(&self) -> Option<IssueProblem> {
        Some(self.server_try?.problem?.into())
    }

    pub(crate) fn reads_anything(&self) -> bool {
        self.to_read
            .as_ref()
            .is_some_and(|to_read| !to_read.repositories.is_empty() || !to_read.pulls.is_empty())
    }

    pub(crate) fn to_refresh(
        &self,
        which: &PullsToRefresh,
        snapshot: &kanban_core::BoardSnapshot,
    ) -> Option<PullsToRead> {
        let to_read = self.to_read.as_ref()?;
        let unanswered = |last: Option<CoreTry>| {
            last.and_then(|last| last.problem) == Some(CoreProblem::NoAnswer)
        };
        match which {
            PullsToRefresh::All => Some(to_read.clone()),
            PullsToRefresh::Unanswered => {
                let pulls = snapshot.tasks.iter().flat_map(|task| &task.pulls);
                let mut to_try = pulls.filter(|pull| to_read.pulls.contains(&pull.key));
                let any_unanswered = to_try.any(|pull| unanswered(pull.last_try));
                (unanswered(self.server_try) || any_unanswered).then(|| to_read.clone())
            }
            PullsToRefresh::Pull { task_id, key } => {
                let pull = task_pull(snapshot, task_id, key)?;
                Some(PullsToRead {
                    server: to_read.server.clone(),
                    pulls: vec![pull],
                    ..PullsToRead::default()
                })
            }
        }
    }
}

pub(crate) fn task_pull(
    snapshot: &kanban_core::BoardSnapshot,
    task_id: &str,
    key: &str,
) -> Option<PullKey> {
    let mut tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
    let task = tasks.find(|task| task.id == task_id)?;
    let pull = task.pulls.iter().find(|pull| pull.shown_key == key)?;
    Some(pull.key.clone())
}

/// The pull request that an address on the connected Gitea server names, without a request
pub(crate) fn pull_at(servers: &IssueServers, address: &str) -> Result<PullKey, String> {
    let Some(gitea) = &servers.gitea else {
        return Err("Kanban isn’t connected to a Gitea server.".to_owned());
    };
    servers.pull_at(address.trim()).ok_or_else(|| {
        let host = gitea.address.host();
        format!("That isn’t the address of a pull request on {host}.")
    })
}

#[cfg(test)]
mod tests;
