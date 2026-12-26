use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::copies::{PullCopies, TaskPull};
use super::key::{PullHost, PullKey};
use super::values::PullState;
use crate::board::{BoardSnapshot, TaskView};
use crate::git::is_default_branch;
use crate::issues::{GitRemote, IssueProblem, IssueServers};
use crate::task::{TaskLedger, TaskStatus};
use crate::DAY_MS;

/// A round lists the repositories that were listed longest ago first. Each listing costs up to four requests.
const MAX_REPOSITORIES: usize = 10;
/// The pull requests that a round reads, those found by its listings included. Each costs up to five requests.
pub const PULLS_PER_ROUND: usize = 30;
/// A closed pull request can be opened again. A listing sees that for a branch, but not for one added by hand.
const CLOSED_AGAIN_MS: u64 = 60 * 60 * 1000;
/// How long the last read of a done task's pull request, or the lack of one, keeps the task on the board. A server that
/// stopped answering, a token that it refuses, or an address that changed would otherwise keep it there for good.
const HOLD_MS: u64 = 30 * DAY_MS;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TaskBranch {
    pub repo_id: String,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryToList {
    /// As the server names it, `owner/name`
    pub repository: String,
    pub branches: Vec<TaskBranch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullsToRead {
    /// The ID of the Gitea connection
    pub server: String,
    pub repositories: Vec<RepositoryToList>,
    /// Pull requests that can still change, the one that most needs a read first
    pub pulls: Vec<PullKey>,
    /// A listing finds them again, and the round reads them no further.
    pub declined: HashSet<PullKey>,
    /// The tasks that have each branch, done and archived ones too, by repository ID and branch
    pub branch_tasks: HashMap<(String, String), Vec<String>>,
}

/// Every branch counts, from the task's sessions as well as its bindings, except `main`.
fn task_branches(task: &TaskView) -> Vec<TaskBranch> {
    let sessions = task.sessions.iter().filter_map(|session| {
        let branch = session.branch.as_deref()?;
        Some((session.repo_id.as_deref()?, branch))
    });
    let bound = task.bindings.iter();
    let bound = bound.map(|binding| (binding.repo_id.as_str(), binding.branch.as_str()));
    let mut branches: Vec<TaskBranch> = Vec::new();
    for (repo_id, branch) in sessions.chain(bound) {
        let branch_of = TaskBranch {
            repo_id: repo_id.to_owned(),
            branch: branch.to_owned(),
        };
        if !branch.is_empty() && !is_default_branch(branch) && !branches.contains(&branch_of) {
            branches.push(branch_of);
        }
    }
    branches
}

/// A pull request that a branch found and that was merged or closed before the task began is of another task on a
/// branch of the same name.
fn is_of_another_task(pull: &TaskPull, task: &TaskView) -> bool {
    let values = pull.values.as_ref().filter(|values| values.is_final());
    let closed_ms = values.and_then(|values| values.closed_ms);
    !pull.added && closed_ms.is_some_and(|closed_ms| closed_ms < task.created_ms)
}

/// With `from_branches` off only the pull requests added by hand count.
pub(crate) fn fill_pulls(
    snapshot: &mut BoardSnapshot,
    ledger: &TaskLedger,
    copies: &PullCopies,
    servers: &IssueServers,
    from_branches: bool,
) {
    let gitea = servers.gitea.as_ref().filter(|_| from_branches);
    let tasks = snapshot
        .tasks
        .iter_mut()
        .chain(&mut snapshot.archived_tasks);
    for task in tasks {
        let Some(saved) = ledger.get(&task.id) else {
            continue;
        };
        let added = saved.added_pulls.iter().map(|key| (key.clone(), true));
        let branches: Vec<_> = task_branches(task)
            .into_iter()
            .map(|branch| (branch.repo_id, branch.branch))
            .collect();
        let listings = gitea
            .into_iter()
            .flat_map(|gitea| copies.listings_of(&task.id, &branches, &gitea.id));
        let found = listings.flat_map(|listing| &listing.pulls);
        let keys = added.chain(found.map(|key| (key.clone(), false)));
        let mut pulls = copies.task_pulls(keys, &saved.declined_pulls);
        pulls.retain(|pull| !is_of_another_task(pull, task));
        pulls.sort_by_key(|pull| {
            let status = pull.status();
            (status.is_none(), status, Reverse(pull.key.number()))
        });
        task.pulls = pulls;
    }
}

/// What one pull request says about archiving its done task automatically
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PullHold {
    /// Open, or never read
    Open,
    /// Merged or closed then, or open when last read that long ago. The days count from then.
    Since(u64),
}

impl TaskPull {
    /// Only what Kanban can still learn more about holds: a pull request of a connected server that it did not fail to
    /// find, read in the last 30 days, or never read and the task done in the last 30 days.
    fn hold(&self, servers: &IssueServers, done_ms: u64, now_ms: u64) -> Option<PullHold> {
        let connected = match self.key.host() {
            PullHost::Gitea => servers.gitea.is_some(),
        };
        let not_found = self.last_try.and_then(|last| last.problem) == Some(IssueProblem::NotFound);
        if !connected || not_found {
            return None;
        }
        let Some(values) = &self.values else {
            return (now_ms.saturating_sub(done_ms) <= HOLD_MS).then_some(PullHold::Open);
        };
        match values.state {
            PullState::Open if now_ms.saturating_sub(values.read_ms) > HOLD_MS => {
                Some(PullHold::Since(values.read_ms))
            }
            PullState::Open => Some(PullHold::Open),
            PullState::Merged | PullState::Closed => values.closed_ms.map(PullHold::Since),
        }
    }
}

impl TaskView {
    fn done_ms(&self) -> Option<u64> {
        let done = self.status == TaskStatus::Done && self.archived_ms.is_none();
        self.done_ms.filter(|_| done)
    }

    /// The pull request that keeps this done task out of automatic archiving, the one that most needs you of those
    pub fn kept_by_pull(&self, servers: &IssueServers, now_ms: u64) -> Option<&TaskPull> {
        let done_ms = self.done_ms()?;
        let mut pulls = self.pulls.iter();
        pulls.find(|pull| pull.hold(servers, done_ms, now_ms) == Some(PullHold::Open))
    }

    fn pull_hold(&self, servers: &IssueServers, now_ms: u64) -> Option<PullHold> {
        let done_ms = self.done_ms()?;
        let holds = self.pulls.iter();
        let holds: Vec<_> = holds
            .filter_map(|pull| pull.hold(servers, done_ms, now_ms))
            .collect();
        match holds.contains(&PullHold::Open) {
            true => Some(PullHold::Open),
            false => holds.into_iter().max(),
        }
    }
}

/// What the pull requests of the done tasks say about archiving them automatically, by task ID. These are the last known
/// values, so one that could not be read again still holds its task, for 30 days at most.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullHolds(HashMap<String, PullHold>);

impl PullHolds {
    pub fn of(snapshot: &BoardSnapshot, servers: &IssueServers, now_ms: u64) -> Self {
        let holds = snapshot.tasks.iter().filter_map(|task| {
            let hold = task.pull_hold(servers, now_ms)?;
            Some((task.id.clone(), hold))
        });
        Self(holds.collect())
    }

    /// For a task done before `cutoff_ms`: a merge or close counts as the time it was done when it came later.
    pub(crate) fn allow(&self, task_id: &str, cutoff_ms: u64) -> bool {
        match self.0.get(task_id) {
            None => true,
            Some(PullHold::Open) => false,
            Some(PullHold::Since(ms)) => *ms < cutoff_ms,
        }
    }
}

fn branch_tasks<'a>(
    tasks: impl Iterator<Item = &'a TaskView>,
) -> HashMap<(String, String), Vec<String>> {
    let mut branch_tasks: HashMap<(String, String), Vec<String>> = HashMap::new();
    for task in tasks {
        for branch in task_branches(task) {
            let tasks = branch_tasks.entry((branch.repo_id, branch.branch));
            tasks.or_default().push(task.id.clone());
        }
    }
    branch_tasks
}

/// The repository of each open task's branches, and the pull requests that can still change. First come those of the
/// open tasks, then those that keep a done task out of automatic archiving, and last the closed ones of open tasks once
/// an hour. Within each, the one tried longest ago comes first. Archived tasks wait until they are restored.
pub(crate) fn pulls_to_read(
    snapshot: &BoardSnapshot,
    ledger: &TaskLedger,
    copies: &PullCopies,
    servers: &IssueServers,
    from_branches: bool,
    mut origin: impl FnMut(&str) -> Option<GitRemote>,
) -> Option<PullsToRead> {
    let gitea = servers.gitea.as_ref()?;
    let open_tasks = snapshot
        .tasks
        .iter()
        .filter(|task| task.status != TaskStatus::Done);
    let mut repositories: Vec<RepositoryToList> = Vec::new();
    let mut origins: HashMap<String, Option<GitRemote>> = HashMap::new();
    for branch in open_tasks.flat_map(task_branches).filter(|_| from_branches) {
        let origin = origins
            .entry(branch.repo_id.clone())
            .or_insert_with(|| origin(&branch.repo_id));
        let repository = origin
            .as_ref()
            .and_then(|o| o.repository_on(&gitea.address));
        let Some(repository) = repository.filter(|r| PullKey::is_repository(r)) else {
            continue;
        };
        let listed = repositories
            .iter_mut()
            .find(|r| r.repository.eq_ignore_ascii_case(repository));
        match listed {
            Some(listed) if !listed.branches.contains(&branch) => listed.branches.push(branch),
            Some(_) => {}
            None => repositories.push(RepositoryToList {
                repository: repository.to_owned(),
                branches: vec![branch],
            }),
        }
    }
    let listed_ms = |repository: &RepositoryToList| {
        let listings = repository.branches.iter().map(|branch| {
            let listing = copies.listing(&branch.repo_id, &branch.branch, &gitea.id);
            listing.map_or(0, |listing| listing.listed_ms)
        });
        listings.min().unwrap_or_default()
    };
    repositories.sort_by_cached_key(listed_ms);
    repositories.truncate(MAX_REPOSITORIES);

    let tried_ms = |pull: &TaskPull| pull.last_try.map_or(0, |last| last.ts_ms);
    let rank = |pull: &TaskPull, done_ms: Option<u64>| {
        let state = pull.values.as_ref().map(|values| values.state);
        match (done_ms, state) {
            (None, None | Some(PullState::Open)) => Some(0),
            (Some(done_ms), _) => {
                let hold = pull.hold(servers, done_ms, snapshot.now_ms);
                (hold == Some(PullHold::Open)).then_some(1)
            }
            (None, Some(PullState::Closed))
                if snapshot.now_ms.saturating_sub(tried_ms(pull)) >= CLOSED_AGAIN_MS =>
            {
                Some(2)
            }
            _ => None,
        }
    };
    let mut pulls: Vec<(u8, &TaskPull)> = Vec::new();
    for task in &snapshot.tasks {
        let done_ms = match task.status {
            TaskStatus::Done => Some(task.done_ms.unwrap_or_default()),
            _ => None,
        };
        for pull in &task.pulls {
            let Some(rank) = rank(pull, done_ms) else {
                continue;
            };
            match pulls.iter_mut().find(|(_, saved)| saved.key == pull.key) {
                Some(saved) => saved.0 = saved.0.min(rank),
                None => pulls.push((rank, pull)),
            }
        }
    }
    pulls.sort_by_key(|(rank, pull)| {
        let read_ms = pull.values.as_ref().map(|values| values.read_ms);
        (*rank, pull.last_try.map(|last| last.ts_ms), read_ms)
    });
    pulls.truncate(PULLS_PER_ROUND);

    let wanted: HashSet<&PullKey> = snapshot
        .tasks
        .iter()
        .flat_map(|t| &t.pulls)
        .map(|p| &p.key)
        .collect();
    let declined = ledger.tasks.iter().flat_map(|task| &task.declined_pulls);
    let all_tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
    Some(PullsToRead {
        server: gitea.id.clone(),
        repositories,
        pulls: pulls
            .into_iter()
            .map(|(_, pull)| pull.key.clone())
            .collect(),
        declined: declined
            .filter(|key| !wanted.contains(key))
            .cloned()
            .collect(),
        branch_tasks: branch_tasks(all_tasks),
    })
}

/// The Git directories whose `origin` [`pulls_to_read`] asks for
pub fn pull_remotes_to_read(
    snapshot: &BoardSnapshot,
    servers: &IssueServers,
    from_branches: bool,
) -> Vec<String> {
    if servers.gitea.is_none() || !from_branches {
        return Vec::new();
    }
    let open_tasks = snapshot
        .tasks
        .iter()
        .filter(|task| task.status != TaskStatus::Done);
    let mut repo_ids: Vec<String> = open_tasks
        .flat_map(task_branches)
        .map(|b| b.repo_id)
        .collect();
    repo_ids.sort_unstable();
    repo_ids.dedup();
    repo_ids
}
