use std::collections::HashMap;

use kanban_core::issues::{is_web_address, GitRemotes, IssueServers, IssueTry as CoreTry};
use kanban_core::pulls::{self as core, pull_remotes_to_read, PullCopies, PullKey, PullsToRead};
use kanban_core::{BoardLogs, IssueProblem as CoreProblem};

use crate::issues::{IssueProblem, IssueTry};
use crate::reading::IssueSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PullHost {
    Gitea,
    Github,
}

impl From<core::PullHost> for PullHost {
    fn from(host: core::PullHost) -> Self {
        match host {
            core::PullHost::Gitea => Self::Gitea,
            core::PullHost::GitHub => Self::Github,
        }
    }
}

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
    /// GitHub refused the token its check runs, so `checks` holds only the statuses.
    pub checks_unreadable: bool,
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
            checks_unreadable: values.checks_unreadable,
            reviewers: reviewers.collect(),
            read_ms: values.read_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskPull {
    /// As Kanban shows it, such as `acme/web#482`, which a pull request on the other host can share
    pub key: String,
    /// What tells it from all others, such as `github:acme/web#482`
    pub id: String,
    pub system: PullHost,
    pub number: u64,
    /// Another pull request of the task has the same number on the other host, so the number alone doesn't say which.
    pub shares_number: bool,
    pub added_by_hand: bool,
    pub values: Option<PullValues>,
    /// Every status that holds, the one that most needs you first. Empty until it is read.
    pub statuses: Vec<PullStatus>,
    /// When Kanban first saw the first of `statuses`
    pub since_ms: Option<u64>,
    pub last_try: Option<IssueTry>,
    /// Always http or https
    pub url: Option<String>,
    pub host: Option<String>,
}

impl TaskPull {
    pub(crate) fn new(pull: core::TaskPull, shares_number: bool, servers: &IssueServers) -> Self {
        let url = pull.address(servers);
        let host = pull.key.host();
        let server = servers.pull_server(host);
        let shown_host = server.map(|server| server.pull_address(host).host().to_owned());
        let since_ms = pull
            .status()
            .and_then(|status| pull.since.get(&status).copied());
        let last_try = pull.last_try.map(|last| IssueTry {
            ts_ms: last.ts_ms,
            problem: last.problem.map(IssueProblem::from),
        });
        Self {
            number: pull.key.number(),
            shares_number,
            id: pull.key.stored(),
            system: host.into(),
            key: pull.shown_key,
            added_by_hand: pull.added,
            values: pull.values.map(PullValues::new),
            statuses: pull.statuses.into_iter().map(PullStatus::from).collect(),
            since_ms,
            last_try,
            url,
            host: shown_host,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PullsToRefresh {
    /// Those of the open tasks, of the done tasks that were open when last read, and once an hour the closed ones of
    /// open tasks
    All,
    /// All of them again of each host that did not answer the last round
    Unanswered,
    /// One pull request of a task, also of a done or archived one, by its `id`
    Pull { task_id: String, id: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PullReading {
    /// One for each connected host
    to_read: Vec<PullsToRead>,
    server_tries: Vec<(core::PullHost, CoreTry)>,
}

impl PullReading {
    pub(crate) fn new(
        snapshot: &kanban_core::BoardSnapshot,
        logs: &BoardLogs,
        settings: &IssueSettings,
        copies: &PullCopies,
        remotes: &mut GitRemotes,
    ) -> Self {
        let (servers, from_branches) = (&settings.servers, settings.pulls_from_branches);
        let repo_ids = pull_remotes_to_read(snapshot, servers, from_branches);
        remotes.start(&repo_ids.iter().map(String::as_str).collect::<Vec<_>>());
        let origin = |repo_id: &str| remotes.origin(repo_id);
        let server_tries = core::PullHost::ALL.into_iter().filter_map(|host| {
            let tried = copies.server_try(servers, host)?;
            Some((host, tried.last_try))
        });
        Self {
            to_read: logs.pulls_to_read(snapshot, copies, servers, from_branches, origin),
            server_tries: server_tries.collect(),
        }
    }

    pub(crate) fn shown(&self) -> (HashMap<PullHost, IssueProblem>, bool) {
        let problems = self
            .server_tries
            .iter()
            .filter_map(|(host, tried)| Some(((*host).into(), tried.problem?.into())));
        let reads = self
            .to_read
            .iter()
            .any(|to_read| !to_read.repositories.is_empty() || !to_read.pulls.is_empty());
        (problems.collect(), reads)
    }

    fn server_try(&self, host: core::PullHost) -> Option<CoreTry> {
        let tried = self.server_tries.iter().find(|(tried, _)| *tried == host);
        tried.map(|(_, tried)| *tried)
    }

    pub(crate) fn to_refresh(
        &self,
        which: &PullsToRefresh,
        snapshot: &kanban_core::BoardSnapshot,
    ) -> Option<Vec<PullsToRead>> {
        let unanswered = |last: Option<CoreTry>| {
            last.and_then(|last| last.problem) == Some(CoreProblem::NoAnswer)
        };
        let to_read: Vec<PullsToRead> = match which {
            PullsToRefresh::All => self.to_read.clone(),
            PullsToRefresh::Unanswered => {
                let did_not_answer = |to_read: &&PullsToRead| {
                    let pulls = snapshot.tasks.iter().flat_map(|task| &task.pulls);
                    let mut to_try = pulls.filter(|pull| to_read.pulls.contains(&pull.key));
                    let any_unanswered = to_try.any(|pull| unanswered(pull.last_try));
                    unanswered(self.server_try(to_read.host)) || any_unanswered
                };
                self.to_read
                    .iter()
                    .filter(did_not_answer)
                    .cloned()
                    .collect()
            }
            PullsToRefresh::Pull { task_id, id } => {
                let pull = task_pull(snapshot, task_id, id)?;
                let host = self
                    .to_read
                    .iter()
                    .find(|to_read| to_read.host == pull.host())?;
                vec![PullsToRead {
                    host: host.host,
                    server: host.server.clone(),
                    repositories: Vec::new(),
                    pulls: vec![pull],
                    declined: Default::default(),
                    branch_tasks: Default::default(),
                }]
            }
        };
        (!to_read.is_empty()).then_some(to_read)
    }
}

pub(crate) fn task_pull(
    snapshot: &kanban_core::BoardSnapshot,
    task_id: &str,
    id: &str,
) -> Option<PullKey> {
    let mut tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
    let task = tasks.find(|task| task.id == task_id)?;
    let pull = task.pulls.iter().find(|pull| pull.key.stored() == id)?;
    Some(pull.key.clone())
}

/// The message names the hosts that the address can be on.
pub(crate) fn pull_at(servers: &IssueServers, address: &str) -> Result<PullKey, String> {
    let hosts = core::PullHost::ALL.into_iter().filter_map(|host| {
        let server = servers.pull_server(host)?;
        Some(server.pull_address(host).host().to_owned())
    });
    let hosts: Vec<String> = hosts.collect();
    if hosts.is_empty() {
        return Err("Kanban isn’t connected to Gitea or GitHub.".to_owned());
    }
    servers.pull_at(address.trim()).ok_or_else(|| {
        format!(
            "That isn’t the address of a pull request on {}.",
            hosts.join(" or ")
        )
    })
}

#[cfg(test)]
mod tests;
