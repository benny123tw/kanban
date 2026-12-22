mod archive;
pub mod board;
pub mod catch_up;
mod config_file;
pub mod detail;
pub mod error;
pub mod git;
mod handoff;
pub mod health;
pub mod hooks;
pub mod instructions;
pub mod issues;
mod lock;
pub mod login_shell;
pub mod paths;
pub mod projects;
pub mod reader;
pub mod recap;
pub mod resolve;
pub mod rotate;
pub mod schema;
pub mod seen;
pub mod session;
pub mod task;
pub mod tools;

pub use board::{
    build_board, new_notifications, Assignment, BoardNotification, BoardReminder, BoardSnapshot,
    NotificationKind, SessionView, TaskRollup, TaskView,
};
pub use catch_up::{CatchUpChange, CatchUpChangeKind, CatchUpEntry, CatchUpGroup};
pub use detail::{
    Intent, IntentSource, LatestNote, NextStep, NextStepSource, ResumeContext, SessionDetail,
    TaskDetail, TimelineEntry, TimelineEntryKind,
};
pub use error::BoardError;
pub use git::{CommandGitResolver, GitInfo, GitResolver, NoGit, StaticGitResolver};
pub use issues::{
    FailedRead, IssueKey, IssueProblem, IssueServers, IssueSystem, IssueValues, TaskIssue, TypedKey,
};
pub use lock::LOCK_STALE_AFTER;
pub use projects::{Project, ProjectCommand, ProjectStore, Repository, Scope};
pub use recap::{Recap, RecapPolicy, RecapSource};
pub use schema::{Agent, Event, Kind};
pub use seen::{Seen, SeenMark, SeenSource, SeenStore, SeenSubject};
pub use session::{SessionState, StateConfig};
pub use task::{Task, TaskEdit, TaskOp, TaskOpKind, TaskStatus, TaskStore};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use board::{clear_handoffs, AssignmentLookup};
use issues::{IssueCopies, IssueCopyStore, IssueServerStore};
use reader::EventLogFingerprint;
use session::Session;
use task::TaskLedger;

pub const DAY_MS: u64 = 86_400_000;

/// "2m ago", for text output
pub fn ago(now_ms: u64, then_ms: u64) -> String {
    let s = now_ms.saturating_sub(then_ms) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86_399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86_400),
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Days since 1970-01-01 in the proleptic Gregorian calendar (Howard Hinnant's algorithm).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[derive(Debug, Clone)]
pub struct Kanban {
    dir: PathBuf,
    cfg: StateConfig,
    recaps: RecapPolicy,
}

pub struct BoardLogs {
    sessions: Vec<Session>,
    ops: Vec<TaskOp>,
    ledger: TaskLedger,
    bad_event_lines: u64,
}

impl BoardLogs {
    /// A Codex session ended mid-turn within `window_ms` and its rollout has not confirmed the
    /// turn yet. Codex can write the rollout after the hook, so a reader should look again.
    pub fn awaits_codex_rollout(&self, now_ms: u64, window_ms: u64) -> bool {
        self.sessions.iter().any(|s| {
            s.ended
                && !s.open_turns_at_end.is_empty()
                && !s.open_turns_completed
                && s.ended_ms
                    .is_some_and(|end| now_ms.saturating_sub(end) < window_ms)
        })
    }

    /// Logs can change a task's timeline without changing its board card.
    pub fn same_detail_inputs(&self, other: &Self) -> bool {
        self.ops == other.ops && self.sessions == other.sessions
    }

    pub fn task_detail(
        &self,
        snapshot: &BoardSnapshot,
        task_id: &str,
        recaps: &RecapPolicy,
    ) -> Result<TaskDetail, BoardError> {
        let task = snapshot
            .task(task_id)
            .cloned()
            .ok_or_else(|| BoardError::NotFound(format!("task {task_id}")))?;
        let recap = recap::session_recap(&task.sessions, &self.sessions, recaps);
        Ok(TaskDetail {
            now_ms: snapshot.now_ms,
            handoff: handoff::handoff_text(&task, recap.as_ref(), &self.sessions, snapshot.now_ms),
            resume: ResumeContext {
                recap,
                ..detail::resume_context(&task)
            },
            timeline: detail::task_timeline(&task.id, &self.ops, &self.sessions, snapshot),
            task,
        })
    }

    pub fn session_detail(
        &self,
        snapshot: &BoardSnapshot,
        session_key: &str,
        recaps: &RecapPolicy,
    ) -> Result<SessionDetail, BoardError> {
        let session = snapshot
            .session(session_key)
            .cloned()
            .ok_or_else(|| BoardError::NotFound(format!("session {session_key}")))?;
        Ok(SessionDetail {
            now_ms: snapshot.now_ms,
            next_step: detail::session_next_step(&session),
            recap: recap::session_recap(std::slice::from_ref(&session), &self.sessions, recaps),
            timeline: detail::session_timeline(&session, &self.sessions),
            dismissed: snapshot.dismissed.iter().any(|s| s.key == session.key),
            session,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimTarget {
    Existing(String),
    New(String),
}

/// What became of claiming a task by its issue. Only `Claimed` wrote anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueClaim {
    Claimed {
        task_id: String,
        /// The key of the task's link, which is the older one when the issue has moved since
        issue: IssueKey,
        /// No task had the issue, so the claim created this one.
        created: bool,
    },
    /// Several open tasks have it, so the caller must name one.
    Shared(Vec<LinkedTask>),
    /// Only done tasks have it.
    Finished(Vec<LinkedTask>),
    /// No task has it, and the caller did not say what it is.
    Unlinked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedTask {
    pub id: String,
    pub title: String,
}

/// Whether filing a session under a task binds the session's feature branch. The other sessions on a bound branch that
/// have no task join it, and so do later ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchChoice {
    /// The user was not asked. Nothing is bound, and nothing is written while others are on the branch.
    Undecided,
    OnlyThisSession,
    /// Counts only for the branch that the user was asked about, because a running session can switch.
    WholeBranch {
        repo_id: String,
        branch: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filing {
    Filed {
        task_id: String,
    },
    /// Nothing was written. `others` are the keys of the sessions that binding the branch would add now.
    BranchShared {
        repo_id: String,
        branch: String,
        others: Vec<String>,
    },
}

/// An update to an existing task. Notes and blocks require text. An empty intent or next step clears the
/// edit and restores the derived value. Only an unfinished task can be pinned or snoozed.
#[derive(Debug, Clone, Copy)]
pub enum TaskCommand<'a> {
    Note(&'a str),
    Block(&'a str),
    Unblock,
    Done,
    Reopen,
    Archive,
    Unarchive,
    Intent(&'a str),
    NextStep(&'a str),
    Pin,
    Unpin,
    /// Until this time in milliseconds
    Snooze(u64),
    Unsnooze,
    /// Replaces the issue that the task had
    Link(&'a IssueKey),
    /// Links an issue that Kanban suggested. Fails when the task got another one meanwhile.
    LinkSuggested(&'a IssueKey),
    Unlink,
    /// Never suggests the issue for the task again
    Decline(&'a IssueKey),
}

impl TaskCommand<'_> {
    pub fn kind(self) -> TaskOpKind {
        match self {
            Self::Note(_) => TaskOpKind::Note,
            Self::Block(_) => TaskOpKind::Block,
            Self::Unblock => TaskOpKind::Unblock,
            Self::Done => TaskOpKind::Done,
            Self::Reopen => TaskOpKind::Reopen,
            Self::Archive => TaskOpKind::Archive,
            Self::Unarchive => TaskOpKind::Unarchive,
            Self::Intent(_) => TaskOpKind::Intent,
            Self::NextStep(_) => TaskOpKind::NextStep,
            Self::Pin => TaskOpKind::Pin,
            Self::Unpin => TaskOpKind::Unpin,
            Self::Snooze(_) => TaskOpKind::Snooze,
            Self::Unsnooze => TaskOpKind::Unsnooze,
            Self::Link(_) | Self::LinkSuggested(_) => TaskOpKind::Link,
            Self::Unlink => TaskOpKind::Unlink,
            Self::Decline(_) => TaskOpKind::Decline,
        }
    }
}

/// Where a claim gets its Git info from.
struct ClaimGit<'a, F> {
    /// For the session that is claimed. Fails when its folder does not answer.
    claimed: F,
    /// For the other sessions on its branch, and for a claimed session that has no branch in any case.
    others: &'a dyn GitResolver,
}

#[cfg(test)]
fn claim_git<F>(claimed: F) -> ClaimGit<'static, F>
where
    F: FnMut(&str, Option<u64>) -> Result<Option<GitInfo>, BoardError>,
{
    ClaimGit {
        claimed,
        others: &NoGit,
    }
}

impl Kanban {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Kanban {
            dir: dir.into(),
            cfg: StateConfig::default(),
            recaps: RecapPolicy::default(),
        }
    }

    /// `KANBAN_HOME`, else the platform default.
    pub fn open_default() -> Self {
        Self::open(paths::data_dir())
    }

    pub fn with_recaps(mut self, recaps: RecapPolicy) -> Self {
        self.recaps = recaps;
        self
    }

    pub fn recaps(&self) -> &RecapPolicy {
        &self.recaps
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn store(&self) -> TaskStore {
        TaskStore::new(&self.dir)
    }

    pub fn project_store(&self) -> ProjectStore {
        ProjectStore::new(&self.dir)
    }

    pub fn issue_servers(&self) -> IssueServerStore {
        IssueServerStore::new(&self.dir)
    }

    pub fn issue_copies(&self) -> IssueCopyStore {
        IssueCopyStore::new(&self.dir)
    }

    /// Returns the project as the command left it, or as it was before `Delete`.
    pub fn change_project(
        &self,
        command: ProjectCommand<'_>,
        now_ms: u64,
    ) -> Result<Project, BoardError> {
        self.project_store().change(command, now_ms)
    }

    /// Uses real git and the Claude transcript probe.
    pub fn snapshot(&self, now_ms: u64) -> Result<BoardSnapshot, BoardError> {
        self.snapshot_with(
            now_ms,
            &CommandGitResolver::new(),
            &session::claude_transcript_shows_interrupt,
        )
    }

    pub fn snapshot_with(
        &self,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> Result<BoardSnapshot, BoardError> {
        let logs = self.read_board_logs()?;
        Ok(self.project_board(&logs, now_ms, git, interrupt_probe))
    }

    pub fn read_board_logs(&self) -> Result<BoardLogs, BoardError> {
        let parsed = reader::read_all_events(&self.dir)?;
        let (ops, bad_lines) = self.store().load_ops()?;
        let ledger = TaskLedger {
            bad_lines,
            ..task::fold_tasks(&ops)
        };
        let mut sessions = parsed.fold_sessions();
        session::confirm_codex_completions(&mut sessions);
        Ok(BoardLogs {
            sessions,
            ops,
            ledger,
            bad_event_lines: parsed.bad_lines,
        })
    }

    /// Reads `projects.json` for the board, as having no projects when it cannot be read.
    pub fn project_board(
        &self,
        logs: &BoardLogs,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> BoardSnapshot {
        // The board does not depend on reading projects.json: Health warns about a file it cannot read, and every
        // change to the file fails until it can.
        let projects = self.project_store().load().unwrap_or_default();
        let copies = self.issue_copies().load();
        self.project_board_with(logs, &projects, &copies, now_ms, git, interrupt_probe)
    }

    /// `project_board` for a caller that keeps `projects.json` and `issues.json` in memory
    pub fn project_board_with(
        &self,
        logs: &BoardLogs,
        projects: &[Project],
        copies: &IssueCopies,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> BoardSnapshot {
        let mut snapshot = build_board(
            &logs.sessions,
            &logs.ledger,
            projects,
            git,
            now_ms,
            &self.cfg,
            interrupt_probe,
        );
        snapshot.bad_event_lines = logs.bad_event_lines;
        let tasks = snapshot
            .tasks
            .iter_mut()
            .chain(&mut snapshot.archived_tasks);
        for issue in tasks.filter_map(|task| task.issue.as_mut()) {
            issue.fill(copies);
        }
        snapshot
    }

    /// The detail for one task: its view, resume context, and timeline, from one read of the logs.
    /// Unknown IDs are `NotFound`. Uses real git and the Claude transcript probe.
    pub fn task_detail(&self, task_id: &str, now_ms: u64) -> Result<TaskDetail, BoardError> {
        self.task_detail_with(
            task_id,
            now_ms,
            &CommandGitResolver::new(),
            &session::claude_transcript_shows_interrupt,
        )
    }

    pub fn task_detail_with(
        &self,
        task_id: &str,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> Result<TaskDetail, BoardError> {
        let logs = self.read_board_logs()?;
        let snapshot = self.project_board(&logs, now_ms, git, interrupt_probe);
        logs.task_detail(&snapshot, task_id, &self.recaps)
    }

    pub fn session_detail_with(
        &self,
        session_key: &str,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> Result<SessionDetail, BoardError> {
        let logs = self.read_board_logs()?;
        let snapshot = self.project_board(&logs, now_ms, git, interrupt_probe);
        logs.session_detail(&snapshot, session_key, &self.recaps)
    }

    /// `project` is the ID of the project to create the task in. The task leaves it once a session claims it in a
    /// repository of another project. A `binding` in a repository of another project is refused.
    pub fn create_task(
        &self,
        title: &str,
        by: &str,
        binding: Option<&GitInfo>,
        project: Option<&str>,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        let title = task_title(title)?;
        if let Some(id) = project {
            let projects = self.project_store().load()?;
            let project = projects.iter().find(|p| p.id == id);
            let project = project.ok_or_else(|| BoardError::NotFound(format!("project {id}")))?;
            let repo = binding.map(|git| git.repo_id.as_str()).unwrap_or_default();
            let other = projects::project_of(&projects, repo);
            if let Some(other) = other.filter(|other| other.id != project.id) {
                return Err(BoardError::Invalid(format!(
                    "{} is in project {}, so a task created there cannot be in {}",
                    projects::repo_folder(repo).display(),
                    other.name,
                    project.name
                )));
            }
        }
        self.store().transact(|ledger| {
            let id = ledger.next_id();
            let mut op = TaskOp::new(TaskOpKind::Create, now_ms);
            op.task = Some(id.clone());
            op.text = Some(title.to_string());
            op.by = Some(by.to_string());
            op.project = project.map(str::to_owned);
            set_git(&mut op, binding);
            Ok((vec![op], id))
        })
    }

    pub fn claim(
        &self,
        session_key: &str,
        target: ClaimTarget,
        git: Option<&GitInfo>,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        self.store()
            .transact(|ledger| claim_ops(ledger, session_key, &target, git, "agent", now_ms))
    }

    /// Claims the one open task that is linked to `issue`. When no task is, `found` is what the server says about it, and
    /// the task to claim is created with its title and linked to it, all in one write. The caller asks the server first,
    /// without the lock, so this looks for a task again.
    pub fn claim_issue(
        &self,
        session_key: &str,
        issue: &IssueKey,
        found: Option<&IssueValues>,
        git: Option<&GitInfo>,
        now_ms: u64,
    ) -> Result<IssueClaim, BoardError> {
        let copies = self.issue_copies().load();
        let names_issue = |linked: &IssueKey| {
            let mut keys = std::iter::once(issue).chain(found.map(|found| &found.key));
            keys.any(|key| copies.same_issue(linked, key))
        };
        self.store().transact(|ledger| {
            let linked = ledger.tasks.iter().filter_map(|task| {
                let linked = task.issue.as_ref().filter(|linked| names_issue(linked))?;
                Some((task, linked))
            });
            let (done, open): (Vec<_>, Vec<_>) =
                linked.partition(|(task, _)| task.status == TaskStatus::Done);
            let listed = |tasks: Vec<(&Task, &IssueKey)>| {
                let tasks = tasks.into_iter().map(|(task, _)| LinkedTask {
                    id: task.id.clone(),
                    title: task.title.clone(),
                });
                tasks.collect()
            };
            let (target, issue) = match (open.as_slice(), found) {
                ([(task, linked)], _) => {
                    (ClaimTarget::Existing(task.id.clone()), (*linked).clone())
                }
                ([_, ..], _) => return Ok((Vec::new(), IssueClaim::Shared(listed(open)))),
                ([], _) if !done.is_empty() => {
                    return Ok((Vec::new(), IssueClaim::Finished(listed(done))))
                }
                ([], None) => return Ok((Vec::new(), IssueClaim::Unlinked)),
                ([], Some(found)) => (ClaimTarget::New(found.title.clone()), found.key.clone()),
            };
            let created = matches!(target, ClaimTarget::New(_));
            let (mut ops, task_id) = claim_ops(ledger, session_key, &target, git, "agent", now_ms)?;
            if created {
                let mut link = TaskOp::new(TaskOpKind::Link, now_ms);
                link.task = Some(task_id.clone());
                link.session = Some(session_key.to_owned());
                link.by = Some("agent".to_owned());
                link.issue = Some(issue.clone());
                ops.insert(1, link);
            }
            let claimed = IssueClaim::Claimed {
                task_id,
                issue,
                created,
            };
            Ok((ops, claimed))
        })
    }

    pub fn create_task_from_session(
        &self,
        session_key: &str,
        title: &str,
        choice: &BranchChoice,
    ) -> Result<Filing, BoardError> {
        self.create_task_from_session_with(
            session_key,
            title,
            choice,
            now_ms,
            ClaimGit {
                claimed: git::claim_resolver(),
                others: &CommandGitResolver::new(),
            },
            reader::event_log_fingerprint,
        )
    }

    fn create_task_from_session_with(
        &self,
        session_key: &str,
        title: &str,
        choice: &BranchChoice,
        clock: impl FnMut() -> u64,
        git: ClaimGit<'_, impl FnMut(&str, Option<u64>) -> Result<Option<GitInfo>, BoardError>>,
        fingerprint: impl FnMut(&Path) -> Result<EventLogFingerprint, BoardError>,
    ) -> Result<Filing, BoardError> {
        let target = ClaimTarget::New(task_title(title)?.to_owned());
        self.claim_unassigned_with(session_key, target, choice, clock, git, fingerprint)
    }

    /// Assign a session that is still unassigned to an unfinished task, as the user. An ended
    /// session is accepted, so finished work can be filed. Returns the task's canonical ID.
    pub fn assign_session(
        &self,
        session_key: &str,
        task_id: &str,
        choice: &BranchChoice,
    ) -> Result<Filing, BoardError> {
        self.assign_session_with(
            session_key,
            task_id,
            choice,
            now_ms,
            ClaimGit {
                claimed: git::claim_resolver(),
                others: &CommandGitResolver::new(),
            },
            reader::event_log_fingerprint,
        )
    }

    fn assign_session_with(
        &self,
        session_key: &str,
        task_id: &str,
        choice: &BranchChoice,
        clock: impl FnMut() -> u64,
        git: ClaimGit<'_, impl FnMut(&str, Option<u64>) -> Result<Option<GitInfo>, BoardError>>,
        fingerprint: impl FnMut(&Path) -> Result<EventLogFingerprint, BoardError>,
    ) -> Result<Filing, BoardError> {
        let target = ClaimTarget::Existing(task_id.to_owned());
        self.claim_unassigned_with(session_key, target, choice, clock, git, fingerprint)
    }

    /// Claims for the user only while the session is unassigned. Git is resolved outside
    /// `tasks.lock`, so the event logs are fingerprinted around it and the check retries when they
    /// move.
    fn claim_unassigned_with(
        &self,
        session_key: &str,
        target: ClaimTarget,
        choice: &BranchChoice,
        mut clock: impl FnMut() -> u64,
        mut git: ClaimGit<'_, impl FnMut(&str, Option<u64>) -> Result<Option<GitInfo>, BoardError>>,
        mut fingerprint: impl FnMut(&Path) -> Result<EventLogFingerprint, BoardError>,
    ) -> Result<Filing, BoardError> {
        const MAX_ATTEMPTS: usize = 3;
        if session_key.is_empty() {
            return Err(BoardError::Invalid("session key must not be empty".into()));
        }

        let store = self.store();
        for _ in 0..MAX_ATTEMPTS {
            let before = fingerprint(&self.dir)?;
            let parsed = reader::read_all_events(&self.dir)?;
            let sessions = parsed.fold_sessions();
            let session = sessions.iter().find(|session| session.key == session_key);
            let mut info = None;
            if let Some(session) = session {
                let (state, ended) = self.effective_state_and_ended(session, now_ms());
                let mut failure = None;
                info = session.git_info(state, ended, |cwd, recorded_ms| {
                    if session.branch_unknown(state, ended) {
                        return git.others.resolve_over(cwd, recorded_ms);
                    }
                    (git.claimed)(cwd, recorded_ms).unwrap_or_else(|error| {
                        failure = Some(error);
                        None
                    })
                });
                // The record of the hook can stand in for the folder.
                if let (None, Some(failure)) = (&info, failure) {
                    return Err(failure);
                }
            }
            let place = info.as_ref().and_then(feature_branch);
            let binds = place.is_some_and(|(repo, name)| {
                matches!(choice, BranchChoice::WholeBranch { repo_id, branch }
                    if (repo_id.as_str(), branch.as_str()) == (repo, name))
            });
            let mut others = match place {
                Some(place) if !binds && *choice != BranchChoice::OnlyThisSession => {
                    self.others_on(place, session_key, &sessions, git.others)
                }
                _ => Vec::new(),
            };
            if fingerprint(&self.dir)? != before {
                continue;
            }
            let session =
                session.ok_or_else(|| BoardError::NotFound(format!("session {session_key}")))?;
            let last_clear_end = session.clear_ends.iter().map(|mark| mark.ts_ms).max();

            // Handoffs depend on event records. Inherited claims must use the locked ledger.
            let handoffs = clear_handoffs(&sessions);
            let filing = store.transact(|ledger| {
                let assignments = AssignmentLookup::new(ledger);
                let (assigned, _) = assignments.resolve(session_key, info.as_ref(), &handoffs);
                if fingerprint(&self.dir)? != before {
                    // A retry can only happen before TaskStore appends any operations.
                    return Ok((Vec::new(), None));
                }
                if let Some(i) = assigned {
                    let task_id = ledger.tasks[i].id.clone();
                    return Err(BoardError::Conflict {
                        message: format!("session {session_key} is already assigned to {task_id}"),
                        task_id,
                    });
                }
                if let ClaimTarget::Existing(id) = &target {
                    let task = ledger
                        .get(id)
                        .ok_or_else(|| BoardError::NotFound(format!("task {id}")))?;
                    if task.status == TaskStatus::Done {
                        return Err(BoardError::Invalid(format!(
                            "{} is done. Reopen it before assigning a session.",
                            task.id
                        )));
                    }
                }
                // The session itself has no task, so none is bound to the branch. Only a claim can own another one.
                others.retain(|key| assignments.resolve(key, None, &handoffs).0.is_none());
                if let (Some((repo_id, branch)), false) = (place, others.is_empty()) {
                    let shared = Filing::BranchShared {
                        repo_id: repo_id.to_owned(),
                        branch: branch.to_owned(),
                        others: others.iter().map(|key| (*key).to_owned()).collect(),
                    };
                    return Ok((Vec::new(), Some(shared)));
                }
                let mut claimed_at = clock();
                if let Some(ended_at) = last_clear_end {
                    // Timestamp the new claim after the handoff to keep it out of the successor’s inheritance.
                    let after_clear = ended_at.checked_add(1).ok_or_else(|| {
                        BoardError::Invalid(format!(
                            "session {session_key} has a /clear timestamp too large to follow"
                        ))
                    })?;
                    claimed_at = claimed_at.max(after_clear);
                }
                // A claim with a feature branch binds it.
                let recorded = info.clone().map(|git| GitInfo {
                    branch: git.branch.filter(|_| binds || place.is_none()),
                    ..git
                });
                let (ops, task_id) = claim_ops(
                    ledger,
                    session_key,
                    &target,
                    recorded.as_ref(),
                    "user",
                    claimed_at,
                )?;
                Ok((ops, Some(Filing::Filed { task_id })))
            })?;
            if let Some(filing) = filing {
                return Ok(filing);
            }
        }

        Err(BoardError::Unavailable(format!(
            "event logs kept changing while checking session {session_key}. Refresh and try again."
        )))
    }

    /// Drop the session's claim (falls back to the branch rule or unassigned).
    pub fn release(&self, session_key: &str, now_ms: u64) -> Result<(), BoardError> {
        self.store().transact(|_| {
            let mut op = TaskOp::new(TaskOpKind::Release, now_ms);
            op.session = Some(session_key.to_string());
            Ok((vec![op], ()))
        })
    }

    /// Hide sessions that no task owns from the unassigned list. Returns the keys it hid, in the
    /// given order. A key that is unknown, already dismissed, or owned by a task is skipped.
    pub fn dismiss_sessions(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
    ) -> Result<Vec<String>, BoardError> {
        self.dismiss_sessions_with(session_keys, by, now_ms, &CommandGitResolver::new())
    }

    /// Git is resolved outside `tasks.lock`, then ownership is checked against the locked ledger, so
    /// a claim that lands first wins. Events are not fingerprinted as a claim needs: the board
    /// resolves ownership before it looks at a dismissal, so an event this read missed can only
    /// make the dismissal have no effect.
    pub fn dismiss_sessions_with(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
        git: &dyn GitResolver,
    ) -> Result<Vec<String>, BoardError> {
        self.dismiss_checked(session_keys, by, now_ms, git, false)
    }

    /// `dismiss_sessions` for keys picked because their sessions had ended. A session that resumed
    /// since then is skipped too: a dismissal would keep it hidden while it works.
    pub fn dismiss_ended_sessions(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
    ) -> Result<Vec<String>, BoardError> {
        self.dismiss_ended_sessions_with(session_keys, by, now_ms, &CommandGitResolver::new())
    }

    pub fn dismiss_ended_sessions_with(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
        git: &dyn GitResolver,
    ) -> Result<Vec<String>, BoardError> {
        self.dismiss_checked(session_keys, by, now_ms, git, true)
    }

    fn dismiss_checked(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
        git: &dyn GitResolver,
        only_ended: bool,
    ) -> Result<Vec<String>, BoardError> {
        let sessions = reader::read_all_events(&self.dir)?.fold_sessions();
        let by_key: HashMap<_, _> = sessions.iter().map(|s| (s.key.as_str(), s)).collect();
        let mut seen = HashSet::new();
        let known: Vec<_> = session_keys
            .iter()
            .filter(|key| seen.insert(key.as_str()))
            .filter_map(|key| {
                let session = by_key.get(key.as_str())?;
                let (state, ended) = self.effective_state_and_ended(session, now_ms);
                let resolve = |cwd: &str, recorded_ms| git.resolve_over(cwd, recorded_ms);
                Some((key, session.git_info(state, ended, resolve)))
            })
            .collect();
        if known.is_empty() {
            return Ok(Vec::new());
        }
        let handoffs = clear_handoffs(&sessions);
        self.store().transact(|ledger| {
            // Git lookups and the wait for the lock can take long enough for a session to resume.
            let resumed = if only_ended {
                self.running_sessions(&seen, now_ms)?
            } else {
                HashSet::new()
            };
            let assignments = AssignmentLookup::new(ledger);
            let keys: Vec<String> = known
                .iter()
                .filter(|(key, git)| {
                    !ledger.dismissed.contains(*key)
                        && !resumed.contains(*key)
                        && assignments
                            .resolve(key, git.as_ref(), &handoffs)
                            .0
                            .is_none()
                })
                .map(|(key, _)| (*key).clone())
                .collect();
            Ok((session_ops(TaskOpKind::Dismiss, &keys, by, now_ms), keys))
        })
    }

    fn running_sessions(
        &self,
        session_keys: &HashSet<&str>,
        now_ms: u64,
    ) -> Result<HashSet<String>, BoardError> {
        let mut sessions = reader::read_all_events(&self.dir)?.fold_sessions();
        sessions.retain(|session| {
            session_keys.contains(session.key.as_str()) && !self.has_ended(session, now_ms)
        });
        Ok(sessions.into_iter().map(|session| session.key).collect())
    }

    /// The keys of the other sessions on a feature branch, whether or not a task has them.
    fn others_on<'a>(
        &self,
        place: (&str, &str),
        session_key: &str,
        sessions: &'a [Session],
        git: &dyn GitResolver,
    ) -> Vec<&'a str> {
        let now = now_ms();
        let mut on_branch = Vec::new();
        for session in sessions {
            let (state, ended) = self.effective_state_and_ended(session, now);
            // A board can hold hundreds of these, and each lookup runs `git`.
            if session.key == session_key || session.branch_unknown(state, ended) {
                continue;
            }
            let git = session.git_info(state, ended, |cwd, recorded_ms| {
                git.resolve_over(cwd, recorded_ms)
            });
            if git.as_ref().and_then(feature_branch) == Some(place) {
                on_branch.push(session.key.as_str());
            }
        }
        on_branch
    }

    fn has_ended(&self, session: &Session, now_ms: u64) -> bool {
        self.effective_state_and_ended(session, now_ms).1
    }

    fn effective_state_and_ended(&self, session: &Session, now_ms: u64) -> (SessionState, bool) {
        let probe = &session::claude_transcript_shows_interrupt;
        session::effective_state_and_ended(session, now_ms, &self.cfg, probe)
    }

    /// Return dismissed sessions to the unassigned list. Returns the keys it restored, in the given
    /// order. A key that is not dismissed is skipped.
    pub fn undismiss_sessions(
        &self,
        session_keys: &[String],
        by: &str,
        now_ms: u64,
    ) -> Result<Vec<String>, BoardError> {
        let restored = self.store().transact_existing(|ledger| {
            let mut seen = HashSet::new();
            let keys: Vec<String> = session_keys
                .iter()
                .filter(|key| ledger.dismissed.contains(*key) && seen.insert(key.as_str()))
                .cloned()
                .collect();
            Ok((session_ops(TaskOpKind::Undismiss, &keys, by, now_ms), keys))
        })?;
        Ok(restored.unwrap_or_default())
    }

    /// Update an existing task. Returns its canonical ID. Intent and next-step edits, pins, snoozes, and answers to a
    /// suggested issue are yours only, so they must come from the user without a session.
    pub fn task_op(
        &self,
        command: TaskCommand<'_>,
        task_id: &str,
        session_key: Option<&str>,
        by: &str,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        let yours = match command {
            TaskCommand::Intent(_) | TaskCommand::NextStep(_) => Some("intent and next step edits"),
            TaskCommand::Pin
            | TaskCommand::Unpin
            | TaskCommand::Snooze(_)
            | TaskCommand::Unsnooze => Some("pins and snoozes"),
            TaskCommand::LinkSuggested(_) | TaskCommand::Decline(_) => {
                Some("answers to a suggested issue")
            }
            _ => None,
        };
        if let Some(what) = yours.filter(|_| by != "user" || session_key.is_some()) {
            return Err(BoardError::Invalid(format!(
                "{what} come from you, not an agent session"
            )));
        }
        let text = match command {
            TaskCommand::Note(text) | TaskCommand::Block(text) => {
                let text = text.trim();
                if text.is_empty() {
                    return Err(BoardError::Invalid("text must not be empty".into()));
                }
                Some(text)
            }
            TaskCommand::Intent(text) | TaskCommand::NextStep(text) => {
                Some(text.trim()).filter(|text| !text.is_empty())
            }
            TaskCommand::Snooze(until_ms) if until_ms <= now_ms => {
                return Err(BoardError::Invalid(
                    "the time to snooze until has already passed".into(),
                ));
            }
            _ => None,
        };
        self.store().transact(|ledger| {
            let t = ledger
                .get(task_id)
                .ok_or_else(|| BoardError::NotFound(format!("task {task_id}")))?;
            match command {
                TaskCommand::Archive if t.status != TaskStatus::Done => {
                    return Err(BoardError::Invalid(format!(
                        "{} is not done. Mark it done first.",
                        t.id
                    )));
                }
                TaskCommand::Archive if t.archived_ms.is_some() => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Unarchive if t.archived_ms.is_none() => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Pin | TaskCommand::Snooze(_) if t.status == TaskStatus::Done => {
                    return Err(BoardError::Invalid(format!(
                        "{} is done. Only an unfinished task can be pinned or snoozed.",
                        t.id
                    )));
                }
                TaskCommand::Pin | TaskCommand::Unpin
                    if t.pinned == matches!(command, TaskCommand::Pin) =>
                {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Snooze(until_ms) if t.snoozed_until(now_ms) == Some(until_ms) => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Unsnooze if t.snoozed_until(now_ms).is_none() => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Link(key) | TaskCommand::LinkSuggested(key)
                    if t.issue.as_ref() == Some(key) =>
                {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::LinkSuggested(_) if t.issue.is_some() => {
                    return Err(BoardError::Invalid(format!(
                        "{} is already linked to an issue",
                        t.id
                    )));
                }
                TaskCommand::Decline(key) if t.declined_issues.contains(key) => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                TaskCommand::Unlink if t.issue.is_none() => {
                    return Ok((Vec::new(), t.id.clone()));
                }
                _ => {}
            }
            // Replay keeps the last edit in file order, but resolution compares edit times with NEXT: lines, so
            // an edit that waited for the lock must not carry a time older than the edit it follows.
            let previous_edit = match command {
                TaskCommand::Intent(_) | TaskCommand::NextStep(_) => t
                    .activity
                    .iter()
                    .filter(|note| note.op == command.kind())
                    .map(|note| note.ts_ms)
                    .max(),
                _ => None,
            };
            let mut op = TaskOp::new(
                command.kind(),
                previous_edit.map_or(now_ms, |ts| ts.max(now_ms)),
            );
            op.task = Some(t.id.clone());
            op.text = text.map(str::to_owned);
            match command {
                TaskCommand::Snooze(until_ms) => op.until_ms = Some(until_ms),
                TaskCommand::Link(key)
                | TaskCommand::LinkSuggested(key)
                | TaskCommand::Decline(key) => op.issue = Some(key.clone()),
                TaskCommand::Unlink => op.issue.clone_from(&t.issue),
                _ => {}
            }
            op.session = session_key.map(str::to_string);
            op.by = Some(by.to_string());
            Ok((vec![op], t.id.clone()))
        })
    }

    /// Archive every eligible task under one ledger lock, or only those of `among` when the board
    /// shows one project. A caller that showed a confirmation can require the same count before any
    /// operations are appended.
    pub fn archive_all_done(
        &self,
        now_ms: u64,
        among: Option<&[String]>,
        expected_count: Option<u64>,
    ) -> Result<u64, BoardError> {
        self.store().transact(|ledger| {
            let listed = |task: &Task| among.is_none_or(|ids| ids.contains(&task.id));
            let ops = archive_ops(
                ledger
                    .tasks
                    .iter()
                    .filter(|task| task.can_archive() && listed(task)),
                "user",
                now_ms,
            );
            let count = ops.len() as u64;
            if expected_count.is_some_and(|expected| expected != count) {
                return Err(BoardError::Invalid(
                    "The number of done tasks changed. Review the updated list and try again."
                        .into(),
                ));
            }
            Ok((ops, count))
        })
    }

    /// Archive, under one ledger lock, every done task on the board finished before the cutoff.
    /// `cutoff` runs once the lock is held, and None archives nothing, so a caller can follow a
    /// setting that changed while it waited. A task unarchived since it was last finished stays
    /// until it is finished again. A missing data directory is left missing, with nothing archived.
    pub fn archive_done_before(
        &self,
        cutoff: impl FnOnce() -> Option<u64>,
        by: &str,
        now_ms: u64,
    ) -> Result<u64, BoardError> {
        let archived = self.store().transact_existing(|ledger| {
            let Some(cutoff_ms) = cutoff() else {
                return Ok((Vec::new(), 0));
            };
            let ops = archive_ops(
                ledger
                    .tasks
                    .iter()
                    .filter(|task| task.finished_before(cutoff_ms)),
                by,
                now_ms,
            );
            let count = ops.len() as u64;
            Ok((ops, count))
        })?;
        Ok(archived.unwrap_or(0))
    }
}

fn archive_ops<'a>(tasks: impl Iterator<Item = &'a Task>, by: &str, now_ms: u64) -> Vec<TaskOp> {
    tasks
        .map(|task| {
            let mut op = TaskOp::new(TaskOpKind::Archive, now_ms);
            op.task = Some(task.id.clone());
            op.by = Some(by.to_owned());
            op
        })
        .collect()
}

fn session_ops(kind: TaskOpKind, session_keys: &[String], by: &str, now_ms: u64) -> Vec<TaskOp> {
    session_keys
        .iter()
        .map(|key| {
            let mut op = TaskOp::new(kind, now_ms);
            op.session = Some(key.clone());
            op.by = Some(by.to_owned());
            op
        })
        .collect()
}

fn task_title(title: &str) -> Result<&str, BoardError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(BoardError::Invalid("task title must not be empty".into()));
    }
    Ok(title)
}

fn claim_ops(
    ledger: &TaskLedger,
    session_key: &str,
    target: &ClaimTarget,
    git: Option<&GitInfo>,
    by: &str,
    now_ms: u64,
) -> Result<(Vec<TaskOp>, String), BoardError> {
    let mut ops = Vec::new();
    let id = match target {
        ClaimTarget::Existing(id) => {
            ledger.get(id).map(|task| task.id.clone()).ok_or_else(|| {
                BoardError::NotFound(format!(
                    "task {id} (use claim --new \"title\" to create one)"
                ))
            })?
        }
        ClaimTarget::New(title) => {
            let title = task_title(title)?;
            let id = ledger.next_id();
            let mut create = TaskOp::new(TaskOpKind::Create, now_ms);
            create.task = Some(id.clone());
            create.text = Some(title.to_owned());
            create.session = Some(session_key.to_owned());
            create.by = Some(by.to_owned());
            ops.push(create);
            id
        }
    };

    let mut claim = TaskOp::new(TaskOpKind::Claim, now_ms);
    claim.task = Some(id.clone());
    claim.session = Some(session_key.to_owned());
    claim.by = Some(by.to_owned());
    set_git(&mut claim, git);
    ops.push(claim);
    Ok((ops, id))
}

/// The repository and branch that a claim can bind.
fn feature_branch(git: &GitInfo) -> Option<(&str, &str)> {
    let branch = git.branch.as_deref()?;
    (!git::is_default_branch(branch)).then_some((git.repo_id.as_str(), branch))
}

fn set_git(op: &mut TaskOp, g: Option<&GitInfo>) {
    if let Some(g) = g {
        op.repo_id = Some(g.repo_id.clone());
        op.worktree = Some(g.worktree.clone());
        op.branch = g.branch.clone();
    }
}

#[cfg(test)]
mod create_task_tests;

#[cfg(test)]
mod detail_tests;

#[cfg(test)]
mod handoff_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn task_commands_keep_the_log_format() {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let id = board.create_task("test", "user", None, None, 1).unwrap();

        for command in [TaskCommand::Note(" \n"), TaskCommand::Block(" \t")] {
            let err = board.task_op(command, &id, None, "user", 2).unwrap_err();
            assert!(
                matches!(err, BoardError::Invalid(message) if message == "text must not be empty")
            );
        }

        let commands = [
            (TaskCommand::Note("  a note  "), "note", Some("a note")),
            (TaskCommand::Block(" reason "), "block", Some("reason")),
            (TaskCommand::Unblock, "unblock", None),
            (TaskCommand::Done, "done", None),
            (TaskCommand::Reopen, "reopen", None),
        ];
        let mut expected = Vec::new();
        for (command, operation, text) in commands {
            let written_id = board
                .task_op(command, "kan-1", Some("codex:test"), "agent", 2)
                .unwrap();
            assert_eq!(written_id, id);
            let mut line = json!({
                "v": 1, "ts_ms": 2, "op": operation, "task": id,
                "session": "codex:test", "by": "agent"
            });
            if let Some(text) = text {
                line["text"] = json!(text);
            }
            expected.push(line);
        }

        for (command, operation, text) in [
            (
                TaskCommand::Intent("  an intent "),
                "intent",
                Some("an intent"),
            ),
            (TaskCommand::Intent(" \n"), "intent", None),
            (
                TaskCommand::NextStep(" a step "),
                "next_step",
                Some("a step"),
            ),
            (TaskCommand::NextStep(""), "next_step", None),
        ] {
            for (session, by) in [(Some("codex:test"), "user"), (None, "agent")] {
                let err = board.task_op(command, &id, session, by, 2).unwrap_err();
                assert!(matches!(err, BoardError::Invalid(message)
                    if message == "intent and next step edits come from you, not an agent session"));
            }
            board.task_op(command, "kan-1", None, "user", 2).unwrap();
            let mut line = json!({"v": 1, "ts_ms": 2, "op": operation, "task": id, "by": "user"});
            if let Some(text) = text {
                line["text"] = json!(text);
            }
            expected.push(line);
        }

        let text = std::fs::read_to_string(board.store().path()).unwrap();
        let updates: Vec<Value> = text
            .lines()
            .skip(1)
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(updates, expected);
    }

    #[test]
    fn concurrent_notes_and_edits_lose_no_operation() {
        const PER_THREAD: usize = 25;
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let id = board.create_task("test", "user", None, None, 1).unwrap();

        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let board = board.clone();
                let id = id.clone();
                std::thread::spawn(move || {
                    for i in 0..PER_THREAD {
                        let text = format!("{writer}-{i}");
                        let command = match writer % 3 {
                            0 => TaskCommand::Note(&text),
                            1 => TaskCommand::Intent(&text),
                            _ => TaskCommand::NextStep(&text),
                        };
                        board.task_op(command, &id, None, "user", 2).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }

        let (ops, bad_lines) = board.store().load_ops().unwrap();
        assert_eq!(bad_lines, 0);
        assert_eq!(ops.len(), 1 + 4 * PER_THREAD);
        let count = |kind| ops.iter().filter(|op| op.op == kind).count();
        assert_eq!(count(TaskOpKind::Note), 2 * PER_THREAD);
        assert_eq!(count(TaskOpKind::Intent), PER_THREAD);
        assert_eq!(count(TaskOpKind::NextStep), PER_THREAD);
    }

    #[test]
    fn an_edit_that_waited_for_the_lock_is_not_older_than_the_edit_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let id = board.create_task("test", "user", None, None, 1).unwrap();
        board
            .task_op(TaskCommand::NextStep("later"), &id, None, "user", 30)
            .unwrap();
        board
            .task_op(TaskCommand::NextStep("waited"), &id, None, "user", 10)
            .unwrap();
        board
            .task_op(TaskCommand::Intent("own clock"), &id, None, "user", 20)
            .unwrap();
        board
            .task_op(TaskCommand::Note("not an edit"), &id, None, "user", 5)
            .unwrap();

        let (ops, _) = board.store().load_ops().unwrap();
        let times: Vec<_> = ops.iter().skip(1).map(|op| (op.op, op.ts_ms)).collect();
        assert_eq!(
            times,
            [
                (TaskOpKind::NextStep, 30),
                (TaskOpKind::NextStep, 30),
                (TaskOpKind::Intent, 20),
                (TaskOpKind::Note, 5),
            ]
        );
    }
}
