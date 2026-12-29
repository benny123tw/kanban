mod catch_up;
mod detail;
mod error;
mod filing;
mod health;
mod instructions;
mod issues;
mod live;
mod observer;
mod projects;
mod pulls;
mod reading;
mod setup;
mod snapshot;
mod warnings;

use std::{
    collections::HashMap,
    ffi::OsString,
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
};

use kanban_core::{
    now_ms, projects::find_repository, pulls::PullHolds, task::BY_AUTO, Kanban, ProjectCommand,
    RecapPolicy, SeenStore, TaskCommand, DAY_MS,
};

pub use catch_up::{
    CatchUpChange, CatchUpChangeKind, CatchUpEntry, CatchUpGroup, PullChange, PullNews, SeenMark,
    SeenSource, SeenSubject,
};
pub use detail::{
    Intent, IntentSource, LatestNote, NextStep, NextStepSource, Recap, RecapSource, ResumeContext,
    SessionDetail, TaskDetail, TimelineEntry, TimelineEntryKind,
};
pub use error::BoardError;
pub use filing::{BranchChoice, Filing};
pub use health::{
    event_log_bytes, health_report, AgentHealth, HealthFinding, HealthLevel, HealthReport,
    LogFileSize, PathHealth, ToolHealth,
};
pub use instructions::{
    install_instructions, instructions_status, uninstall_instructions, AgentInstructions,
    InstalledInstructions, InstructionsChange, InstructionsChangeKind, InstructionsResult,
    InstructionsState, InstructionsWarning,
};
pub use issues::{
    issue_server_address, CheckedIssueServer, IssueConnectionError, IssueConnections, IssuePreview,
    IssueProblem, IssueReadError, IssueServer, IssueServerAddress, IssueSuggestion, IssueSystem,
    IssueTry, IssueValues, IssuesToRefresh, ReadIssue, RefusedCertificate, ServerSystem, TaskIssue,
    TrustedCertificate,
};
pub use observer::{BoardIssue, BoardNotification, BoardObserver, ObserverError};
pub use projects::{BoardScope, Project, Repository, ScopeMembers};
pub use pulls::{
    CheckState, PullCheck, PullHost, PullReviewer, PullState, PullStatus, PullValues,
    PullsToRefresh, TaskPull, Verdict,
};
pub use setup::{
    assess_tools, hook_status, install_hooks, install_tools, update_tools_at_launch,
    AgentHookStatus, AgentInstallResult, BundleVersion, HookAgent, HookState, ToolFile,
    ToolInstallResult, ToolInstallState, ToolRecord, ToolsAssessment, ToolsLaunchUpdate,
    ToolsRecovery, ToolsState,
};
pub use snapshot::{
    Assignment, BoardReminder, BoardSnapshot, KeptByPull, SessionState, SessionView, TaskBinding,
    TaskNote, TaskOpKind, TaskRollup, TaskStatus, TaskView,
};
pub use warnings::{
    ChangedFile, FileChange, TaskWarning, UncommittedWorktree, WarningNews, WarningSession,
};

use kanban_issues::{Candidates, IssueError, Issues, RefreshGate, SecurityTool, TokenStore};
use reading::{Reading, Suggestions};

uniffi::setup_scaffolding!();

/// Calls that read or write files, run Git, or ask a server block, so make them off the UI thread.
#[derive(uniffi::Object)]
pub struct Board {
    kanban: Kanban,
    seen: Arc<SeenStore>,
    suggestions: Arc<Suggestions>,
    explicit_directory: bool,
    live: live::LiveBoard,
    auto_archive_days: AtomicU32,
    issues: Issues<Arc<dyn TokenStore>>,
    issue_refreshes: RefreshGate,
}

#[uniffi::export]
impl Board {
    /// Without the app's `environment`, a detail ignores its `KANBAN_NO_TEXT` and `CODEX_HOME`.
    #[uniffi::constructor(default(environment))]
    pub fn new(
        data_dir: Option<String>,
        environment: HashMap<String, String>,
    ) -> Result<Arc<Self>, BoardError> {
        let data_dir = data_dir.filter(|dir| !dir.is_empty());
        let explicit_directory = data_dir.is_some();
        let kanban = match data_dir {
            Some(dir) if !Path::new(&dir).is_absolute() => {
                return Err(BoardError::Invalid {
                    message: format!("data directory must be an absolute path: {dir}"),
                });
            }
            Some(dir) => Kanban::open(dir),
            None => Kanban::open_default(),
        }
        .with_recaps(RecapPolicy::from_env(|name| {
            environment.get(name).map(OsString::from)
        }));
        let tokens = Arc::new(SecurityTool::new());
        Ok(Arc::new(Self::with(kanban, explicit_directory, tokens)))
    }

    pub fn data_dir(&self) -> String {
        self.kanban.dir().to_string_lossy().into_owned()
    }

    /// Waits for the keychain and the server, up to 10 seconds for each.
    pub fn read_issue(&self, text: String) -> Result<IssuePreview, IssueReadError> {
        issues::preview(&self.issues, &text)
    }

    pub fn link_issue(&self, task_id: String, issue: Arc<ReadIssue>) -> Result<String, BoardError> {
        let ReadIssue(values) = &*issue;
        self.link(TaskCommand::Link(&values.key), &task_id, values)
    }

    /// Off at first. The board follows a change on its next reading.
    pub fn set_suggests_issues(&self, on: bool) {
        self.suggestions.turn(on);
    }

    pub fn link_suggested_issue(&self, task_id: String, key: String) -> Result<String, BoardError> {
        let issue = self.ask(|reading| reading.suggested(&task_id, &key))??;
        self.link(TaskCommand::LinkSuggested(&issue.key), &task_id, &issue)
    }

    pub fn decline_suggested_issue(
        &self,
        task_id: String,
        key: String,
    ) -> Result<String, BoardError> {
        let issue = self.ask(|reading| reading.suggested(&task_id, &key))??;
        self.user_op(TaskCommand::Decline(&issue.key), &task_id)
    }

    pub fn unlink_issue(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unlink, &task_id)
    }

    /// While the board is live, the result is published before the call returns. True means that a server did not
    /// answer at all. Two calls at once would read each issue twice.
    pub fn refresh_issues(&self, which: IssuesToRefresh) -> Result<bool, BoardError> {
        let asks_candidates = matches!(which, IssuesToRefresh::All | IssuesToRefresh::OpenTasks);
        let (linked, named) = self.ask(|reading| {
            let named = asks_candidates.then(|| reading.candidates());
            (reading.linked_issues(&which), named)
        })?;
        let wanted = || self.suggestions.are_on();
        let candidates = named.map(|named| Candidates {
            named,
            wanted: &wanted,
        });
        let copies = self.kanban.issue_copies();
        let unanswered = self
            .issues
            .refresh(&linked, candidates.as_ref(), &copies, &self.issue_refreshes)
            .map_err(refresh_error)?;
        let _ = self.live.reproject();
        Ok(unanswered)
    }

    /// Takes the address of a pull request on the connected Gitea server or on GitHub, also one from a fork, which no
    /// branch of the task finds. Asks no server, and returns the pull request's `id`, such as `github:acme/web#482`.
    pub fn add_pull(&self, task_id: String, address: String) -> Result<String, BoardError> {
        let servers = self.kanban.issue_servers().load()?;
        let key = pulls::pull_at(&servers, &address)
            .map_err(|message| BoardError::Invalid { message })?;
        self.user_op(TaskCommand::AddPull(&key), &task_id)?;
        Ok(key.stored())
    }

    /// Hides one of the task's pull requests for good, also when a later listing finds it again. `id` is the pull
    /// request's.
    pub fn decline_pull(&self, task_id: String, id: String) -> Result<String, BoardError> {
        let pull = self.ask(|reading| reading.task_pull(&task_id, &id))??;
        self.user_op(TaskCommand::DeclinePull(&pull), &task_id)
    }

    /// Run it after `refresh_issues` and not beside it, so that one server gets at most 4 requests at once. While the
    /// board is live, the result is published before the call returns. True means that a host did not answer at all.
    pub fn refresh_pulls(&self, which: PullsToRefresh) -> Result<bool, BoardError> {
        let Some(to_read) = self.ask(|reading| reading.pulls_to_refresh(&which))? else {
            return Ok(false);
        };
        let copies = self.kanban.pull_copies();
        let unanswered = self
            .issues
            .refresh_pulls(&to_read, &copies, &self.issue_refreshes)
            .map_err(refresh_error)?;
        let _ = self.live.reproject();
        Ok(unanswered)
    }

    /// Refreshes of issues and pull requests cannot start again afterwards.
    pub fn stop_refreshing_issues(&self) {
        self.issue_refreshes.close();
    }

    pub fn issue_connections(&self) -> Arc<IssueConnections> {
        Arc::new(IssueConnections::new(self.kanban.issue_servers()))
    }

    pub fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        if let Some(current) = self.live.publication()? {
            return Ok(current.reading.board());
        }
        Ok(self.read()?.board())
    }

    pub fn task_detail(&self, task_id: String) -> Result<TaskDetail, BoardError> {
        if let Some(current) = self.live.publication()? {
            return current.reading.task_detail(&task_id, self.kanban.recaps());
        }
        self.read()?.task_detail(&task_id, self.kanban.recaps())
    }

    pub fn session_detail(&self, session_key: String) -> Result<SessionDetail, BoardError> {
        if let Some(current) = self.live.publication()? {
            return current
                .reading
                .session_detail(&session_key, self.kanban.recaps());
        }
        self.read()?
            .session_detail(&session_key, self.kanban.recaps())
    }

    pub fn start(&self, observer: Arc<dyn BoardObserver>) -> Result<(), BoardError> {
        self.live.start(
            self.kanban.dir(),
            self.explicit_directory,
            (self.seen.clone(), self.suggestions.clone()),
            observer,
        )
    }

    /// Waits for in-flight callbacks.
    pub fn stop(&self) {
        self.live.stop();
    }

    /// Successful reads and read errors reach the observer before the caller resumes.
    pub fn refresh(&self) -> Result<u64, BoardError> {
        self.live.refresh()
    }

    pub fn task_detail_at(&self, task_id: String, revision: u64) -> Result<TaskDetail, BoardError> {
        self.live
            .publication_at(revision)?
            .reading
            .task_detail(&task_id, self.kanban.recaps())
    }

    pub fn session_detail_at(
        &self,
        session_key: String,
        revision: u64,
    ) -> Result<SessionDetail, BoardError> {
        self.live
            .publication_at(revision)?
            .reading
            .session_detail(&session_key, self.kanban.recaps())
    }

    /// Returns the revision without the marks while the board is live, and None when the caller has to read the board
    /// again.
    pub fn mark_seen(&self, marks: Vec<SeenMark>) -> Result<Option<u64>, BoardError> {
        let marks: Vec<_> = marks.into_iter().map(Into::into).collect();
        let logs = match self.live.publication() {
            Ok(Some(current)) => current.reading.logs.clone(),
            _ => Arc::new(self.kanban.read_board_logs()?),
        };
        self.seen.mark(&marks, &logs, now_ms())?;
        Ok(self.live.reproject().ok())
    }

    #[uniffi::method(default(project_id))]
    pub fn create_task(
        &self,
        title: String,
        project_id: Option<String>,
    ) -> Result<String, BoardError> {
        let project = project_id.as_deref();
        Ok(self
            .kanban
            .create_task(&title, "user", None, project, now_ms())?)
    }

    /// While the board is live, each change to the projects is published before the call returns.
    pub fn create_project(&self, name: String) -> Result<String, BoardError> {
        Ok(self
            .change_project(ProjectCommand::Create { name: &name })?
            .id)
    }

    pub fn rename_project(&self, id: String, name: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::Rename {
            id: &id,
            name: &name,
        })
        .map(drop)
    }

    pub fn delete_project(&self, id: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::Delete { id: &id })
            .map(drop)
    }

    pub fn set_project_favorite(&self, id: String, favorite: bool) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::SetFavorite { id: &id, favorite })
            .map(drop)
    }

    pub fn add_repository(&self, project_id: String, repo_id: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::AddRepository {
            id: &project_id,
            repo_id: &repo_id,
        })
        .map(drop)
    }

    /// Git can take seconds to answer.
    pub fn repository_for_folder(&self, path: String) -> Result<Repository, BoardError> {
        let id = find_repository(Path::new(&path), std::iter::empty())?;
        let projects = self.kanban.project_store().load()?;
        Ok(kanban_core::Repository::of(&id, &projects).into())
    }

    pub fn remove_repository(&self, project_id: String, repo_id: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::RemoveRepository {
            id: &project_id,
            repo_id: &repo_id,
        })
        .map(drop)
    }

    /// Empty text clears the edit.
    pub fn set_intent(&self, task_id: String, text: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Intent(&text), &task_id)
    }

    /// Empty text clears the edit, and a later `NEXT:` line replaces it.
    pub fn set_next_step(&self, task_id: String, text: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::NextStep(&text), &task_id)
    }

    /// `uncommitted` is what [`Self::uncommitted_changes`] found, which the `done` op records.
    #[uniffi::method(default(uncommitted = []))]
    pub fn mark_done(
        &self,
        task_id: String,
        uncommitted: Vec<UncommittedWorktree>,
    ) -> Result<String, BoardError> {
        let uncommitted: Vec<kanban_core::UncommittedWorktree> =
            uncommitted.into_iter().map(Into::into).collect();
        self.user_op(TaskCommand::Done(&uncommitted), &task_id)
    }

    /// Runs `git status` once in each worktree that a session of the task last used, and leaves out the clean ones. A
    /// folder gets 3 seconds, and every other one 0.3 seconds once one did not answer.
    pub fn uncommitted_changes(
        &self,
        task_id: String,
    ) -> Result<Vec<UncommittedWorktree>, BoardError> {
        let task = self
            .ask(|reading| reading.snapshot.task(&task_id).cloned())?
            .ok_or_else(|| BoardError::NotFound {
                message: format!("task {task_id}"),
            })?;
        let git = kanban_core::CommandGitResolver::new();
        let found = kanban_core::uncommitted_changes(&task, &git);
        Ok(found.into_iter().map(Into::into).collect())
    }

    pub fn reopen(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Reopen, &task_id)
    }

    pub fn archive(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Archive, &task_id)
    }

    pub fn unarchive(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unarchive, &task_id)
    }

    pub fn pin(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Pin, &task_id)
    }

    pub fn unpin(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unpin, &task_id)
    }

    pub fn snooze(&self, task_id: String, until_ms: u64) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Snooze { until_ms }, &task_id)
    }

    pub fn unsnooze(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unsnooze, &task_id)
    }

    #[uniffi::method(default(task_ids))]
    pub fn archive_all_done(
        &self,
        expected_count: u64,
        task_ids: Option<Vec<String>>,
    ) -> Result<u64, BoardError> {
        Ok(self
            .kanban
            .archive_all_done(now_ms(), task_ids.as_deref(), Some(expected_count))?)
    }

    /// `auto_archive_done` reads it once it holds the ledger lock, so a pass that waited follows a change.
    pub fn set_auto_archive_days(&self, days: Option<u32>) {
        self.auto_archive_days
            .store(days.unwrap_or(0), Ordering::SeqCst);
    }

    pub fn auto_archive_done(&self) -> Result<u64, BoardError> {
        let now = now_ms();
        // Not the live board: the pass runs at launch, before its first snapshot.
        let reading = self.read()?;
        let pulls = PullHolds::of(&reading.snapshot, &reading.servers, now);
        let cutoff = || {
            let days = self.auto_archive_days.load(Ordering::SeqCst);
            (days > 0).then(|| now.saturating_sub(u64::from(days) * DAY_MS))
        };
        Ok(self
            .kanban
            .archive_done_before(cutoff, &pulls, BY_AUTO, now)?)
    }

    pub fn create_task_from_session(
        &self,
        session_key: String,
        title: String,
        choice: BranchChoice,
    ) -> Result<Filing, BoardError> {
        let filing = self
            .kanban
            .create_task_from_session(&session_key, &title, &choice.into())?;
        Ok(filing.into())
    }

    pub fn assign_session(
        &self,
        session_key: String,
        task_id: String,
        choice: BranchChoice,
    ) -> Result<Filing, BoardError> {
        let filing = self
            .kanban
            .assign_session(&session_key, &task_id, &choice.into())?;
        Ok(filing.into())
    }

    /// Returns only the keys that it hid.
    pub fn dismiss_sessions(&self, session_keys: Vec<String>) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .dismiss_sessions(&session_keys, "user", now_ms())?)
    }

    /// Skips a session that has resumed since the keys were picked.
    pub fn dismiss_ended_sessions(
        &self,
        session_keys: Vec<String>,
    ) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .dismiss_ended_sessions(&session_keys, "user", now_ms())?)
    }

    /// Returns only the keys that it restored.
    pub fn undismiss_sessions(&self, session_keys: Vec<String>) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .undismiss_sessions(&session_keys, "user", now_ms())?)
    }
}

fn refresh_error(error: IssueError) -> BoardError {
    match error {
        IssueError::Settings(error) => error.into(),
        error => BoardError::Unavailable {
            message: error.to_string(),
        },
    }
}

#[uniffi::export]
pub fn lock_stale_after_ms() -> u64 {
    kanban_core::LOCK_STALE_AFTER.as_millis() as u64
}

impl Board {
    fn with(kanban: Kanban, explicit_directory: bool, tokens: Arc<dyn TokenStore>) -> Self {
        Self {
            seen: Arc::new(SeenStore::new(kanban.dir())),
            suggestions: Arc::default(),
            issues: Issues::new(kanban.issue_servers(), tokens),
            kanban,
            explicit_directory,
            live: live::LiveBoard::default(),
            auto_archive_days: AtomicU32::new(0),
            issue_refreshes: RefreshGate::default(),
        }
    }

    fn read(&self) -> Result<Reading, BoardError> {
        Reading::on_demand(&self.kanban, &self.seen, &self.suggestions)
    }

    fn ask<T>(&self, question: impl FnOnce(&Reading) -> T) -> Result<T, BoardError> {
        Ok(match self.live.publication()? {
            Some(current) => question(&current.reading),
            None => question(&self.read()?),
        })
    }

    fn link(
        &self,
        command: TaskCommand<'_>,
        task_id: &str,
        issue: &kanban_core::IssueValues,
    ) -> Result<String, BoardError> {
        let id = self.user_op(command, task_id)?;
        // The link stands without the copy, which the next refresh reads again.
        let copy = [(issue.key.clone(), Ok(issue.clone()))];
        let _ = self.kanban.issue_copies().record(&copy);
        Ok(id)
    }

    fn change_project(
        &self,
        command: ProjectCommand<'_>,
    ) -> Result<kanban_core::Project, BoardError> {
        let project = self.kanban.change_project(command, now_ms())?;
        // Without the live board, the next read shows the change.
        let _ = self.live.reproject();
        Ok(project)
    }

    fn user_op(&self, command: TaskCommand<'_>, task_id: &str) -> Result<String, BoardError> {
        Ok(self
            .kanban
            .task_op(command, task_id, None, "user", now_ms())?)
    }
}
