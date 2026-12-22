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
mod reading;
mod setup;
mod snapshot;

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
    now_ms, projects::find_repository, task::BY_AUTO, Kanban, ProjectCommand, RecapPolicy,
    SeenStore, TaskCommand, DAY_MS,
};

pub use catch_up::{
    CatchUpChange, CatchUpChangeKind, CatchUpEntry, CatchUpGroup, SeenMark, SeenSource, SeenSubject,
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
    IssueTry, IssueValues, IssuesToRefresh, ReadIssue, RefusedCertificate, TaskIssue,
    TrustedCertificate,
};
pub use observer::{BoardIssue, BoardNotification, BoardObserver, ObserverError};
pub use projects::{BoardScope, Project, Repository, ScopeMembers};
pub use setup::{
    assess_tools, hook_status, install_hooks, install_tools, update_tools_at_launch,
    AgentHookStatus, AgentInstallResult, BundleVersion, HookAgent, HookState, ToolFile,
    ToolInstallResult, ToolInstallState, ToolRecord, ToolsAssessment, ToolsLaunchUpdate,
    ToolsRecovery, ToolsState,
};
pub use snapshot::{
    Assignment, BoardReminder, BoardSnapshot, SessionState, SessionView, TaskBinding, TaskNote,
    TaskOpKind, TaskRollup, TaskStatus, TaskView,
};

use kanban_issues::{Candidates, IssueError, Issues, RefreshGate, SecurityTool, TokenStore};
use reading::{Reading, Suggestions};

uniffi::setup_scaffolding!();

/// Uses the same local logs as `kan`.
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
    /// Open an absolute directory. An omitted or empty path uses the core default.
    /// `environment` is the app's: a detail then follows its `KANBAN_NO_TEXT` and
    /// `CODEX_HOME` as `kan` does. Without it, the detail reads recaps with no Codex home.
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

    /// The configured data directory, for display. Non-UTF-8 bytes use replacement characters.
    pub fn data_dir(&self) -> String {
        self.kanban.dir().to_string_lossy().into_owned()
    }

    /// Reads the issue that `text` names, a key or an address, and saves nothing. It waits for the keychain and the
    /// server, up to 10 seconds for each, and holds no lock. Call off the UI thread.
    pub fn read_issue(&self, text: String) -> Result<IssuePreview, IssueReadError> {
        issues::preview(&self.issues, &text)
    }

    /// Links the task to an issue that was read, in place of the one it had, and saves what the server said. Returns
    /// the canonical ID. Call off the UI thread.
    pub fn link_issue(&self, task_id: String, issue: Arc<ReadIssue>) -> Result<String, BoardError> {
        let ReadIssue(values) = &*issue;
        self.link(TaskCommand::Link(&values.key), &task_id, values)
    }

    /// Whether the board suggests the issues that branches name, which is off at first. The next reading of the board
    /// follows it, and a running `refresh_issues` asks for no more of them.
    pub fn set_suggests_issues(&self, on: bool) {
        self.suggestions.turn(on);
    }

    /// Links the task to the issue that the board suggests for it, with the values that the board shows. `key` is
    /// `IssueSuggestion.key`. Fails when the board no longer suggests that issue. Returns the canonical ID. Call off
    /// the UI thread.
    pub fn link_suggested_issue(&self, task_id: String, key: String) -> Result<String, BoardError> {
        let issue = self.ask(|reading| reading.suggested(&task_id, &key))??;
        self.link(TaskCommand::LinkSuggested(&issue.key), &task_id, &issue)
    }

    /// Never suggests the issue for the task again. It fails as `link_suggested_issue` does. Returns the canonical ID.
    /// Call off the UI thread.
    pub fn decline_suggested_issue(
        &self,
        task_id: String,
        key: String,
    ) -> Result<String, BoardError> {
        let issue = self.ask(|reading| reading.suggested(&task_id, &key))??;
        self.user_op(TaskCommand::Decline(&issue.key), &task_id)
    }

    /// Returns the canonical ID. Call off the UI thread.
    pub fn unlink_issue(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unlink, &task_id)
    }

    /// Reads the issues from the connected servers and saves what came of it. While the board suggests issues, `All` and
    /// `OpenTasks` also ask for those that branches name, each at most once an hour. While the board is live, the
    /// result is published before the call returns. It can take 20 seconds or more, and holds no lock while it waits.
    /// Two calls at once would read each issue twice. Call off the UI thread.
    ///
    /// True means that a server did not answer at all, so a try with `Unanswered` can go better soon.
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
            .map_err(|error| match error {
                IssueError::Settings(error) => error.into(),
                error => BoardError::Unavailable {
                    message: error.to_string(),
                },
            })?;
        let _ = self.live.reproject();
        Ok(unanswered)
    }

    /// Ends `refresh_issues` for good, for an app that quits. Nothing is sent or saved after it returns. It waits for a
    /// save in progress, and not for a server. Call off the UI thread.
    pub fn stop_refreshing_issues(&self) {
        self.issue_refreshes.close();
    }

    /// The Jira and Gitea servers of the same data directory
    pub fn issue_connections(&self) -> Arc<IssueConnections> {
        Arc::new(IssueConnections::new(self.kanban.issue_servers()))
    }

    /// Read on demand or return the current live publication. Call off the UI thread.
    pub fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        if let Some(current) = self.live.publication()? {
            return Ok(current.reading.board());
        }
        Ok(self.read()?.board())
    }

    /// One task's view, resume context, and timeline from one read. Unknown IDs are `NotFound`.
    /// Call off the UI thread.
    pub fn task_detail(&self, task_id: String) -> Result<TaskDetail, BoardError> {
        if let Some(current) = self.live.publication()? {
            return current.reading.task_detail(&task_id, self.kanban.recaps());
        }
        self.read()?.task_detail(&task_id, self.kanban.recaps())
    }

    /// One session's view, next step, recap, and own timeline from one read, with or without a task.
    /// Unknown keys are `NotFound`. Call off the UI thread.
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

    /// Wait for in-flight callbacks and watcher teardown. Call off the UI thread.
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

    /// Marks what the user has seen, through the newest change that was on screen: the `marks` of a Catch Up entry
    /// or the `unseen` of a detail. Returns the revision without it while the board is live, and None when the
    /// caller has to read the board again. Call off the UI thread.
    pub fn mark_seen(&self, marks: Vec<SeenMark>) -> Result<Option<u64>, BoardError> {
        let marks: Vec<_> = marks.into_iter().map(Into::into).collect();
        let logs = match self.live.publication() {
            Ok(Some(current)) => current.reading.logs.clone(),
            _ => Arc::new(self.kanban.read_board_logs()?),
        };
        self.seen.mark(&marks, &logs, now_ms())?;
        Ok(self.live.reproject().ok())
    }

    /// Create an unassigned task for the user and return its ID. A task created in a project belongs to it until
    /// a session claims it in a repository. Call off the UI thread.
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

    /// Create a project and return its ID. Names are trimmed and unique ignoring case. While the board is live,
    /// each change to the projects is published before the call returns. Call off the UI thread.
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

    /// Its tasks and repositories stay. A task created in it shows in every project until a session claims it.
    pub fn delete_project(&self, id: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::Delete { id: &id })
            .map(drop)
    }

    /// A favorite project has a place in the sidebar.
    pub fn set_project_favorite(&self, id: String, favorite: bool) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::SetFavorite { id: &id, favorite })
            .map(drop)
    }

    /// Moves the repository out of the project that had it.
    pub fn add_repository(&self, project_id: String, repo_id: String) -> Result<(), BoardError> {
        self.change_project(ProjectCommand::AddRepository {
            id: &project_id,
            repo_id: &repo_id,
        })
        .map(drop)
    }

    /// The repository that a folder is in, by the rule of `kan project add-repo`, also one that no session has run in.
    /// A folder outside Git is `Invalid`, and the message names it with the home folder as `~`. Call off the UI
    /// thread, because Git can take seconds to answer.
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

    /// Replace the task's intent; empty text clears the edit. Returns the canonical ID. Call off the UI thread.
    pub fn set_intent(&self, task_id: String, text: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Intent(&text), &task_id)
    }

    /// Replace the task's next step until a later `NEXT:` line; empty text clears the edit. Returns the
    /// canonical ID. Call off the UI thread.
    pub fn set_next_step(&self, task_id: String, text: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::NextStep(&text), &task_id)
    }

    /// Returns the canonical ID. Call off the UI thread.
    pub fn mark_done(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Done, &task_id)
    }

    /// Returns the canonical ID. Call off the UI thread.
    pub fn reopen(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Reopen, &task_id)
    }

    pub fn archive(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Archive, &task_id)
    }

    pub fn unarchive(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unarchive, &task_id)
    }

    /// Keep an unfinished task at the top of its state. Returns the canonical ID. Call off the UI thread.
    pub fn pin(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Pin, &task_id)
    }

    pub fn unpin(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unpin, &task_id)
    }

    /// Keep an unfinished task from asking for attention until a time in the future. Returns the canonical ID.
    /// Call off the UI thread.
    pub fn snooze(&self, task_id: String, until_ms: u64) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Snooze(until_ms), &task_id)
    }

    pub fn unsnooze(&self, task_id: String) -> Result<String, BoardError> {
        self.user_op(TaskCommand::Unsnooze, &task_id)
    }

    /// `task_ids` limits it to the done tasks that a project's Done list shows.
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

    /// The threshold `auto_archive_done` reads once it holds the ledger lock. None turns it off.
    pub fn set_auto_archive_days(&self, days: Option<u32>) {
        self.auto_archive_days
            .store(days.unwrap_or(0), Ordering::SeqCst);
    }

    /// The app's automatic pass, written as Kanban rather than as the user. A pass that waited
    /// for the lock follows the threshold set meanwhile. Returns how many tasks it archived.
    /// Call off the UI thread.
    pub fn auto_archive_done(&self) -> Result<u64, BoardError> {
        let now = now_ms();
        let cutoff = || {
            let days = self.auto_archive_days.load(Ordering::SeqCst);
            (days > 0).then(|| now.saturating_sub(u64::from(days) * DAY_MS))
        };
        Ok(self.kanban.archive_done_before(cutoff, BY_AUTO, now)?)
    }

    /// Create and claim a task for a session that is still unassigned. Call off the UI thread.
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

    /// Assign an unassigned session, running or ended, to an unfinished task. Call off the UI thread.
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

    /// Hide sessions that no task owns from the unassigned list. Returns the keys it hid, which undo
    /// passes to `undismiss_sessions`. Keys it could not hide are skipped. Call off the UI thread.
    pub fn dismiss_sessions(&self, session_keys: Vec<String>) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .dismiss_sessions(&session_keys, "user", now_ms())?)
    }

    /// `dismiss_sessions` for keys picked because their sessions had ended. It also skips a session
    /// that has resumed since. Call off the UI thread.
    pub fn dismiss_ended_sessions(
        &self,
        session_keys: Vec<String>,
    ) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .dismiss_ended_sessions(&session_keys, "user", now_ms())?)
    }

    /// Return dismissed sessions to the unassigned list. Returns the keys it restored. Call off the
    /// UI thread.
    pub fn undismiss_sessions(&self, session_keys: Vec<String>) -> Result<Vec<String>, BoardError> {
        Ok(self
            .kanban
            .undismiss_sessions(&session_keys, "user", now_ms())?)
    }
}

/// Past this age, the next writer removes `tasks.lock` as one that a writer left when it exited.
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

    /// Asks the current publication, or a new reading while the board is not live
    fn ask<T>(&self, question: impl FnOnce(&Reading) -> T) -> Result<T, BoardError> {
        Ok(match self.live.publication()? {
            Some(current) => question(&current.reading),
            None => question(&self.read()?),
        })
    }

    /// Links the task to an issue with what the server said about it.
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
