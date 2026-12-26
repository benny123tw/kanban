use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::copies::{PullCopies, TaskPull};
use super::key::PullKey;
use super::values::PullState;
use crate::board::{BoardSnapshot, TaskView};
use crate::git::is_default_branch;
use crate::issues::{GitRemote, IssueServers};
use crate::task::{TaskLedger, TaskStatus};

/// A round lists the repositories that were listed longest ago first, and reads the pull requests that were read
/// longest ago first. Each listing costs up to four requests and each pull request up to four.
const MAX_REPOSITORIES: usize = 10;
const MAX_PULLS: usize = 30;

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
    /// Pull requests that are open, or were never read, as far as Kanban knows
    pub pulls: Vec<PullKey>,
    /// A listing finds them again, and the round reads them no further.
    pub declined: HashSet<PullKey>,
    pub task_branches: HashSet<(String, String)>,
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
        let branches = gitea.map(|_| task_branches(task)).unwrap_or_default();
        let listings = branches
            .iter()
            .filter_map(|branch| copies.listing(&branch.repo_id, &branch.branch, &gitea?.id));
        let found = listings.flat_map(|listing| &listing.pulls);
        let keys = added.chain(found.map(|key| (key.clone(), false)));
        let mut pulls = copies.task_pulls(keys, &saved.declined_pulls);
        pulls.sort_by_key(|pull| {
            let status = pull.status();
            (status.is_none(), status, Reverse(pull.key.number()))
        });
        task.pulls = pulls;
    }
}

fn is_open(pull: &TaskPull) -> bool {
    pull.values
        .as_ref()
        .is_none_or(|values| values.state == PullState::Open)
}

/// The repository of each open task's branches, and the pull requests that can still change: those of the open tasks,
/// and those of the done ones that were open when last read. Archived tasks wait until they are restored.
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

    let mut pulls: Vec<&TaskPull> = Vec::new();
    for task in &snapshot.tasks {
        let done = task.status == TaskStatus::Done;
        let changing = task.pulls.iter().filter(|pull| match done {
            true => pull
                .values
                .as_ref()
                .is_some_and(|v| v.state == PullState::Open),
            false => is_open(pull),
        });
        for pull in changing {
            if !pulls.iter().any(|saved| saved.key == pull.key) {
                pulls.push(pull);
            }
        }
    }
    pulls.sort_by_key(|pull| {
        let read_ms = pull.values.as_ref().map(|values| values.read_ms);
        (pull.last_try.map(|last| last.ts_ms), read_ms)
    });
    pulls.truncate(MAX_PULLS);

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
        pulls: pulls.into_iter().map(|pull| pull.key.clone()).collect(),
        declined: declined
            .filter(|key| !wanted.contains(key))
            .cloned()
            .collect(),
        task_branches: all_tasks
            .flat_map(task_branches)
            .map(|branch| (branch.repo_id, branch.branch))
            .collect(),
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
