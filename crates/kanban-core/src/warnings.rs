use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::board::{SessionView, TaskView};
use crate::git::{is_default_branch, ChangedFile, GitInfo, GitResolver, WorktreeStatus};
use crate::session::{RecordedGit, Session, SessionState};
use crate::task::{Task, TaskStatus, UncommittedRecord};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningSession {
    pub key: String,
    pub agent: String,
    pub task_id: Option<String>,
    /// When its open turn began
    pub turn_started_ms: u64,
}

/// What Git says now about a task's work, while it is true. Nothing stores it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskWarning {
    /// Two or more sessions have a turn open in one worktree, whatever their tasks.
    SharedWorktree {
        worktree: String,
        /// The task's sessions there
        sessions: Vec<WarningSession>,
        /// The others there, of other tasks or of none
        others: Vec<WarningSession>,
        /// When the second of the turns began
        since_ms: u64,
    },
    /// The folder of one of the task's sessions left a branch other than `main`, and is on none of the task's branches.
    BranchChanged {
        worktree: String,
        session: String,
        agent: String,
        from: String,
        /// None for a detached HEAD
        to: Option<String>,
        /// The last Git record that had `from`
        since_ms: u64,
    },
    /// The task was marked done with changes that were not committed, and the worktree still has some on that branch.
    Uncommitted {
        worktree: String,
        branch: String,
        /// What `git status` lists now, or None when the folder did not answer in time
        files: Option<Vec<ChangedFile>>,
        /// How many the `done` op recorded
        recorded: u32,
        /// When the task was marked done
        since_ms: u64,
    },
}

impl TaskWarning {
    pub fn since_ms(&self) -> u64 {
        match self {
            Self::SharedWorktree { since_ms, .. }
            | Self::BranchChanged { since_ms, .. }
            | Self::Uncommitted { since_ms, .. } => *since_ms,
        }
    }

    pub fn worktree(&self) -> &str {
        match self {
            Self::SharedWorktree { worktree, .. }
            | Self::BranchChanged { worktree, .. }
            | Self::Uncommitted { worktree, .. } => worktree,
        }
    }

    /// In the words of `kan` and the handoff
    pub fn words(&self) -> String {
        match self {
            Self::SharedWorktree {
                worktree,
                sessions,
                others,
                ..
            } => match others.first() {
                Some(other) => format!(
                    "{} is also working in {worktree}",
                    session_words(other, true)
                ),
                None => format!(
                    "{} are {} working in {worktree}",
                    agent_list(sessions.iter().map(|s| s.agent.as_str())),
                    if sessions.len() == 2 { "both" } else { "all" }
                ),
            },
            Self::BranchChanged {
                worktree, from, to, ..
            } => format!(
                "The branch in {worktree} changed from {from} to {}",
                to.as_deref().unwrap_or("a detached HEAD")
            ),
            Self::Uncommitted {
                worktree,
                branch,
                files,
                recorded,
                ..
            } => match files {
                Some(files) => format!(
                    "{} in {worktree} on {branch}",
                    file_count(files.len() as u32)
                ),
                None => format!(
                    "{} in {worktree} on {branch} when the task was marked done. The folder did not answer, so Kanban could not check them again",
                    file_count(*recorded)
                ),
            },
        }
    }
}

fn session_words(session: &WarningSession, capital: bool) -> String {
    let agent = agent_name(&session.agent);
    match &session.task_id {
        Some(task) => format!("{agent} on {task}"),
        None if capital => format!("An unassigned {agent} session"),
        None => format!("an unassigned {agent} session"),
    }
}

fn agent_list<'a>(agents: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = agents.map(agent_name).collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

pub(crate) fn agent_name(agent: &str) -> &'static str {
    match agent {
        "claude" => "Claude",
        "codex" => "Codex",
        _ => "An agent",
    }
}

fn file_count(files: u32) -> String {
    match files {
        1 => "1 uncommitted file".to_owned(),
        files => format!("{files} uncommitted files"),
    }
}

/// A worktree with changes that were not committed, found when a task is marked done
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncommittedWorktree {
    pub worktree: String,
    pub branch: String,
    /// None when the folder did not answer in time, so its changes are not known
    pub files: Option<Vec<ChangedFile>>,
}

impl UncommittedWorktree {
    pub(crate) fn record(&self) -> Option<UncommittedRecord> {
        let files = self.files.as_ref().filter(|files| !files.is_empty())?;
        Some(UncommittedRecord {
            worktree: self.worktree.clone(),
            branch: self.branch.clone(),
            files: files.len() as u32,
        })
    }
}

/// Runs `git status` once in each worktree that a session of the task last used, while the folder is on the branch
/// that the session had there. Changes on another branch belong to other work. A clean or missing folder is left out,
/// and one that did not answer is in without files.
pub fn uncommitted_changes(task: &TaskView, git: &dyn GitResolver) -> Vec<UncommittedWorktree> {
    let mut asked = HashSet::new();
    let mut found = Vec::new();
    // The newest session in a folder decides its branch.
    let mut sessions: Vec<&SessionView> = task.sessions.iter().collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.last_event_ms));
    for session in sessions {
        let (Some(worktree), Some(branch)) = (&session.worktree, &session.branch) else {
            continue;
        };
        if !asked.insert(worktree.as_str()) {
            continue;
        }
        let files = match git.status(worktree) {
            None => None,
            Some(WorktreeStatus::Listed { branch: now, files })
                if now.as_ref() == Some(branch) && !files.is_empty() =>
            {
                Some(files)
            }
            Some(_) => continue,
        };
        found.push(UncommittedWorktree {
            worktree: worktree.clone(),
            branch: branch.clone(),
            files,
        });
    }
    found
}

/// The sessions whose turn is open now, by worktree, the first to begin first
pub(crate) struct OpenTurns<'a> {
    by_worktree: BTreeMap<&'a str, Vec<WarningSession>>,
}

impl<'a> OpenTurns<'a> {
    pub(crate) fn new(
        views: impl Iterator<Item = &'a SessionView>,
        sessions: &HashMap<&str, &Session>,
    ) -> Self {
        let mut by_worktree: BTreeMap<&str, Vec<WarningSession>> = BTreeMap::new();
        for view in views.filter(|view| has_open_turn(view)) {
            let Some(worktree) = view.worktree.as_deref() else {
                continue;
            };
            let started = sessions
                .get(view.key.as_str())
                .and_then(|session| session.turn_started_ms())
                .unwrap_or(view.started_ms);
            by_worktree
                .entry(worktree)
                .or_default()
                .push(WarningSession {
                    key: view.key.clone(),
                    agent: view.agent.clone(),
                    task_id: view.task_id.clone(),
                    turn_started_ms: started,
                });
        }
        by_worktree.retain(|_, turns| turns.len() > 1);
        for turns in by_worktree.values_mut() {
            turns.sort_by(|a, b| (a.turn_started_ms, &a.key).cmp(&(b.turn_started_ms, &b.key)));
        }
        Self { by_worktree }
    }
}

/// Stale is left out, because a session that was killed during a turn never ends, and so is a Claude turn that the
/// transcript shows was interrupted.
pub(crate) fn has_open_turn(view: &SessionView) -> bool {
    !view.ended && matches!(view.state, SessionState::Working | SessionState::NeedsInput)
}

/// Newest first. An archived task has none.
pub(crate) fn task_warnings(
    task: &Task,
    views: &[SessionView],
    open: &OpenTurns<'_>,
    sessions: &HashMap<&str, &Session>,
    git: &dyn GitResolver,
) -> Vec<TaskWarning> {
    if task.archived_ms.is_some() {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for (worktree, turns) in &open.by_worktree {
        let (mine, others): (Vec<_>, Vec<_>) = turns
            .iter()
            .cloned()
            .partition(|turn| turn.task_id.as_deref() == Some(task.id.as_str()));
        if mine.is_empty() {
            continue;
        }
        let mut starts: Vec<u64> = turns.iter().map(|turn| turn.turn_started_ms).collect();
        starts.sort_unstable();
        warnings.push(TaskWarning::SharedWorktree {
            worktree: (*worktree).to_owned(),
            sessions: mine,
            others,
            since_ms: starts[1],
        });
    }
    for view in views
        .iter()
        .filter(|view| !view.ended && view.state != SessionState::Stale)
    {
        let (Some(session), Some(now)) = (sessions.get(view.key.as_str()), view.git_info()) else {
            continue;
        };
        let Some(left) = left_branch(&session.git_records, &now) else {
            continue;
        };
        let bound = task.bindings.iter().any(|binding| {
            binding.repo_id == now.repo_id && Some(&binding.branch) == now.branch.as_ref()
        });
        if !bound {
            warnings.push(TaskWarning::BranchChanged {
                worktree: now.worktree,
                session: view.key.clone(),
                agent: view.agent.clone(),
                from: left.from,
                to: now.branch,
                since_ms: left.since_ms,
            });
        }
    }
    if task.status == TaskStatus::Done {
        let done_ms = task.done_ms.unwrap_or(task.updated_ms);
        for record in &task.uncommitted {
            let files = match git.status(&record.worktree) {
                None => None,
                Some(WorktreeStatus::Listed { branch, files })
                    if branch.as_ref() == Some(&record.branch) && !files.is_empty() =>
                {
                    Some(files)
                }
                Some(_) => continue,
            };
            warnings.push(TaskWarning::Uncommitted {
                worktree: record.worktree.clone(),
                branch: record.branch.clone(),
                files,
                recorded: record.files,
                since_ms: done_ms,
            });
        }
    }
    warnings.sort_by_key(|warning| std::cmp::Reverse(warning.since_ms()));
    warnings
}

struct Left {
    from: String,
    since_ms: u64,
}

/// The branch other than `main` that the folder left last, while it has not come back to it. `now` is where the
/// session is now, which an open turn reads from Git, so it can differ from the last record.
fn left_branch(records: &[RecordedGit], now: &GitInfo) -> Option<Left> {
    let live = records.last().is_none_or(|last| &last.info != now);
    let steps = records
        .iter()
        .map(|record| (record.ts_ms, &record.info))
        .chain(live.then_some((u64::MAX, now)));
    let mut left: Option<Left> = None;
    let mut previous: Option<(u64, &GitInfo)> = None;
    for (ts_ms, info) in steps {
        if let Some((last_ms, last)) = previous {
            if last.worktree != info.worktree {
                left = None;
            } else if last.branch != info.branch {
                if let Some(from) = last.branch.as_deref().filter(|b| !is_default_branch(b)) {
                    left = Some(Left {
                        from: from.to_owned(),
                        since_ms: last_ms,
                    });
                }
                if left
                    .as_ref()
                    .is_some_and(|left| info.branch.as_deref() == Some(left.from.as_str()))
                {
                    left = None;
                }
            }
        }
        previous = Some((ts_ms, info));
    }
    left
}

/// Two turns in one worktree at the same time that are over
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub worktree: String,
    /// The task's session first
    pub agents: (String, String),
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Each turn, with its worktree, that ended after a time
pub(crate) struct TurnIndex<'a> {
    by_worktree: HashMap<&'a str, Vec<Turn<'a>>>,
}

struct Turn<'a> {
    key: &'a str,
    agent: &'a str,
    start_ms: u64,
    end_ms: Option<u64>,
}

impl<'a> TurnIndex<'a> {
    /// `views` decide which sessions have a turn open now.
    pub(crate) fn new<'v>(
        sessions: &'a [Session],
        views: impl Iterator<Item = &'v SessionView>,
        after_ms: u64,
    ) -> Self {
        let open: HashSet<&str> = views
            .filter(|view| has_open_turn(view))
            .map(|view| view.key.as_str())
            .collect();
        let mut by_worktree: HashMap<&str, Vec<Turn>> = HashMap::new();
        for session in sessions.iter().filter(|s| s.last_event_ms > after_ms) {
            let turns = session.turns(open.contains(session.key.as_str()));
            for (start_ms, end_ms) in turns {
                if end_ms.is_some_and(|end| end <= after_ms) {
                    continue;
                }
                let Some(worktree) = worktree_at(&session.git_records, start_ms, end_ms) else {
                    continue;
                };
                by_worktree.entry(worktree).or_default().push(Turn {
                    key: &session.key,
                    agent: session.agent.as_str(),
                    start_ms,
                    end_ms,
                });
            }
        }
        Self { by_worktree }
    }

    /// The overlaps of the task's sessions with any other session that ended after `after_ms`. Two of the task's own
    /// sessions count once.
    pub(crate) fn overlaps(&self, own: &[&str], after_ms: u64) -> Vec<Overlap> {
        let mut found = Vec::new();
        for (worktree, turns) in &self.by_worktree {
            for mine in turns.iter().filter(|turn| own.contains(&turn.key)) {
                for other in turns.iter().filter(|turn| turn.key != mine.key) {
                    if own.contains(&other.key) && other.key < mine.key {
                        continue;
                    }
                    let start_ms = mine.start_ms.max(other.start_ms);
                    let end_ms = match (mine.end_ms, other.end_ms) {
                        (Some(a), Some(b)) => a.min(b),
                        (Some(end), None) | (None, Some(end)) => end,
                        (None, None) => continue,
                    };
                    if end_ms > start_ms && end_ms > after_ms {
                        found.push(Overlap {
                            worktree: (*worktree).to_owned(),
                            agents: (mine.agent.to_owned(), other.agent.to_owned()),
                            start_ms,
                            end_ms,
                        });
                    }
                }
            }
        }
        found
    }
}

/// The worktree of the record in force when the turn began, or else of the first one during the turn
fn worktree_at(records: &[RecordedGit], start_ms: u64, end_ms: Option<u64>) -> Option<&str> {
    let before = records
        .iter()
        .rev()
        .find(|record| record.since_ms <= start_ms);
    let during = || {
        records
            .iter()
            .find(|record| end_ms.is_none_or(|end| record.since_ms <= end))
    };
    before
        .or_else(during)
        .map(|record| record.info.worktree.as_str())
}
