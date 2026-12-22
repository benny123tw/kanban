//! The issues that a branch may name. Only a server can say whether one exists.

use std::collections::HashMap;

use super::copies::{IssueCopies, IssueValues, TaskIssue};
use super::key::{is_task_id, issue_number, strip_prefix_ignoring_case, IssueKey};
use super::remote::GitRemote;
use super::servers::IssueServers;
use crate::board::{BoardSnapshot, TaskView};
use crate::task::TaskStatus;
use crate::BoardLogs;

/// For one branch. Each one costs a request.
const MAX_CANDIDATES: usize = 3;

/// The issues that the branch of a task may name
#[derive(Debug, Clone, PartialEq)]
pub struct BranchIssues {
    pub branch: String,
    /// At least one, in the order in which they are suggested
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// What the connected server said about it
    pub issue: TaskIssue,
    /// The user said that the task is not about it, or it was unlinked from the task.
    pub declined: bool,
}

impl BranchIssues {
    /// The first issue that the server confirmed and nobody declined. Its key is the server's.
    pub fn suggested(&self) -> Option<&IssueValues> {
        let mut open = self.open();
        open.find_map(|issue| issue.values.as_ref().filter(|_| !issue.is_refuted()))
    }

    /// The candidates that nobody declined
    pub fn open(&self) -> impl Iterator<Item = &TaskIssue> {
        let open = self.candidates.iter().filter(|c| !c.declined);
        open.map(|candidate| &candidate.issue)
    }

    /// Whether both have the same candidates and suggest the same, whenever the server was asked
    pub fn says_the_same(&self, other: &Self) -> bool {
        let keys = |issues: &Self| -> Vec<IssueKey> {
            issues.open().map(|issue| issue.key.clone()).collect()
        };
        let suggested = |issues: &Self| {
            issues.suggested().map(|values| IssueValues {
                read_ms: 0,
                ..values.clone()
            })
        };
        self.branch == other.branch
            && keys(self) == keys(other)
            && suggested(self) == suggested(other)
    }
}

impl IssueServers {
    /// The issues of the connected servers that `branch` may name. `origin` is the remote of the branch's repository,
    /// and is asked for only when the branch has the number of a Gitea issue, which says nothing about its repository.
    pub fn named_by(
        &self,
        branch: &str,
        origin: impl FnOnce() -> Option<GitRemote>,
    ) -> Vec<IssueKey> {
        let mut keys = Vec::new();
        if self.jira.is_some() {
            keys.extend(jira_keys(branch));
        }
        if let Some(server) = &self.gitea {
            let numbers: Vec<_> = issue_numbers(branch).collect();
            let origin = (!numbers.is_empty()).then(origin).flatten();
            let repository = origin
                .as_ref()
                .and_then(|origin| origin.repository_on(&server.address));
            if let Some(repository) = repository {
                let issues = numbers.into_iter();
                keys.extend(issues.filter_map(|n| IssueKey::gitea_issue(repository, n)));
            }
        }
        let mut distinct = Vec::new();
        for key in keys {
            if !distinct.contains(&key) {
                distinct.push(key);
            }
        }
        distinct.truncate(MAX_CANDIDATES);
        distinct
    }
}

/// A key in capitals counts anywhere. In another case it has to begin a part of the path, as in `feature/auth-123`:
/// `update-api-2` is a second try and not issue 2 of a project API.
fn jira_keys(branch: &str) -> impl Iterator<Item = IssueKey> + '_ {
    branch.split('/').flat_map(|segment| {
        segment.match_indices('-').filter_map(move |(at, _)| {
            let project = project_at_end(&segment[..at]);
            let begins = project.len() == at;
            let in_capitals = !project.contains(|c: char| c.is_ascii_lowercase());
            let number = leading_number(&segment[at + 1..])?;
            // Jira's own shortest project key has two characters.
            (project.len() >= 2 && (begins || in_capitals))
                .then(|| IssueKey::jira(&format!("{project}-{number}")))?
                .filter(|key| !is_task_id(&key.bare()))
        })
    })
}

/// The project of a key that ends `text`. In capitals, `_` joins the words of one key, as in `MY_PROJ`, because Jira
/// allows it there. Otherwise it ends a word, as in `feature_AUTH` and `my_proj`.
fn project_at_end(text: &str) -> &str {
    let run = text
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default();
    let in_capitals = |words: &&str| {
        words.starts_with(|c: char| c.is_ascii_alphabetic())
            && !words.ends_with('_')
            && !words.contains(|c: char| c.is_ascii_lowercase())
    };
    let starts = std::iter::once(0).chain(run.match_indices('_').map(|(at, _)| at + 1));
    let joined = starts.map(|start| &run[start..]).find(in_capitals);
    joined.unwrap_or_else(|| run.rsplit('_').next().unwrap_or_default())
}

/// The number that begins a part of the path, alone or after `issue`: `52-new-tokens`, `fix/52`, `issue-52`. The `2` of
/// `release/2` is a version, and `2026-12-plan` begins with a date.
fn issue_numbers(branch: &str) -> impl Iterator<Item = u64> + '_ {
    let folders = std::iter::once("").chain(branch.split('/'));
    folders
        .zip(branch.split('/'))
        .filter_map(|(folder, segment)| {
            let after_word = ["issues", "issue"]
                .into_iter()
                .find_map(|word| strip_prefix_ignoring_case(segment, word));
            let text = after_word.map_or(segment, |rest| rest.trim_start_matches(['-', '_']));
            let text = text.strip_prefix('#').unwrap_or(text);
            let number = leading_number(text)?;
            let is_number =
                |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
            let begins_date = text.split(is_separator).nth(1).is_some_and(is_number);
            let is_version = ["release", "releases"]
                .iter()
                .any(|name| folder.eq_ignore_ascii_case(name));
            (!begins_date && !is_version).then_some(number)
        })
}

/// None when a `.` follows, as in the version `1.2`
fn leading_number(text: &str) -> Option<u64> {
    let digits = text.split(is_separator).next()?;
    issue_number(digits).filter(|_| !text[digits.len()..].starts_with('.'))
}

fn is_separator(c: char) -> bool {
    !c.is_ascii_alphanumeric()
}

/// Finds what the branches of the open tasks without an issue may name, for a board that suggests issues. `origin` gives
/// the remote of a repository by its ID.
pub fn read_branches(
    snapshot: &mut BoardSnapshot,
    logs: &BoardLogs,
    servers: &IssueServers,
    copies: &IssueCopies,
    mut origin: impl FnMut(&str) -> Option<GitRemote>,
) {
    let tasks = logs.ledger.tasks.iter();
    let declined: HashMap<&str, &[IssueKey]> = tasks
        .filter(|task| !task.declined_issues.is_empty())
        .map(|task| (task.id.as_str(), task.declined_issues.as_slice()))
        .collect();
    for task in &mut snapshot.tasks {
        let Some((branch, repo_id)) = branch_to_read(task) else {
            continue;
        };
        let keys = servers.named_by(branch, || origin(repo_id?));
        let declined = declined.get(task.id.as_str()).copied().unwrap_or_default();
        let candidates = keys.into_iter().filter_map(|key| {
            let issue = copies.candidate(key, servers)?;
            let is_declined = declined.iter().any(|key| issue.is_about(key));
            Some(Candidate {
                issue,
                declined: is_declined,
            })
        });
        let issues = BranchIssues {
            branch: branch.to_owned(),
            candidates: candidates.collect(),
        };
        task.branch_issues = (!issues.candidates.is_empty()).then_some(issues);
    }
}

/// The repositories whose remote `read_branches` asks for, so that Git can read them all at once before
pub fn remotes_to_read<'a>(snapshot: &'a BoardSnapshot, servers: &IssueServers) -> Vec<&'a str> {
    if servers.gitea.is_none() {
        return Vec::new();
    }
    let branches = snapshot.tasks.iter().filter_map(branch_to_read);
    let numbered = branches.filter(|(branch, _)| issue_numbers(branch).next().is_some());
    let mut repo_ids: Vec<_> = numbered.filter_map(|(_, repo_id)| repo_id).collect();
    repo_ids.sort_unstable();
    repo_ids.dedup();
    repo_ids
}

/// The branch of an open task without an issue
fn branch_to_read(task: &TaskView) -> Option<(&str, Option<&str>)> {
    let wants_issue = task.status != TaskStatus::Done && task.issue.is_none();
    wants_issue.then(|| branch_of(task))?
}

/// The branch that the card shows, with the repository that it is in: the one of the newest session that has one, or
/// else the last that was bound.
fn branch_of(task: &TaskView) -> Option<(&str, Option<&str>)> {
    // `max_by_key` takes the last of equals, and the card the first.
    let sessions = task.sessions.iter().rev().filter_map(|session| {
        let branch = session.branch.as_deref().filter(|b| !b.is_empty())?;
        Some((session.last_event_ms, branch, session.repo_id.as_deref()))
    });
    let newest = sessions.max_by_key(|(last_event_ms, ..)| *last_event_ms);
    if let Some((_, branch, repo_id)) = newest {
        return Some((branch, repo_id));
    }
    let bindings = task.bindings.iter().rev();
    let bound = bindings.max_by_key(|binding| binding.bound_ms)?;
    Some((&bound.branch, Some(&bound.repo_id)))
}
