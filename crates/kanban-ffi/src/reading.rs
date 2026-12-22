use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kanban_core::issues::{
    read_branches, remotes_to_read, Candidate, GitRemotes, IssueCopies, IssueCopyStore,
};
use kanban_core::{
    self as core, BoardLogs, CatchUpEntry, IssueServers, IssueValues, Kanban, RecapPolicy, Seen,
    SeenMark, SeenStore, SeenSubject, TaskIssue, TaskView,
};

use crate::{BoardError, BoardSnapshot, IssuesToRefresh, SessionDetail, TaskDetail};

#[derive(Default)]
pub(crate) struct Suggestions {
    on: AtomicBool,
    remotes: Mutex<GitRemotes>,
}

impl Suggestions {
    pub(crate) fn turn(&self, on: bool) {
        self.on.store(on, Ordering::SeqCst);
    }

    pub(crate) fn are_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    /// There can be thousands of candidates, and reading them takes time.
    pub(crate) fn copies(&self, store: &IssueCopyStore) -> IssueCopies {
        match self.are_on() {
            true => store.load_with_candidates(),
            false => store.load(),
        }
    }

    pub(crate) fn add_to(
        &self,
        snapshot: &mut core::BoardSnapshot,
        logs: &BoardLogs,
        servers: &IssueServers,
        copies: &IssueCopies,
    ) {
        if self.are_on() {
            let mut remotes = self.remotes.lock().unwrap_or_else(PoisonError::into_inner);
            remotes.start(&remotes_to_read(snapshot, servers));
            read_branches(snapshot, logs, servers, copies, |repo_id| {
                remotes.origin(repo_id)
            });
        }
    }
}

pub(crate) struct Reading {
    pub(crate) snapshot: core::BoardSnapshot,
    pub(crate) logs: Arc<BoardLogs>,
    seen: Option<Seen>,
    catch_up: Option<Vec<CatchUpEntry>>,
    pub(crate) servers: IssueServers,
}

impl Reading {
    pub(crate) fn new(
        snapshot: core::BoardSnapshot,
        logs: Arc<BoardLogs>,
        seen: &SeenStore,
        servers: IssueServers,
    ) -> Self {
        let seen = seen.read_or_create(snapshot.now_ms).ok();
        let catch_up = seen.as_ref().map(|seen| logs.catch_up(&snapshot, seen));
        Self {
            snapshot,
            logs,
            seen,
            catch_up,
            servers,
        }
    }

    pub(crate) fn on_demand(
        kanban: &Kanban,
        seen: &SeenStore,
        suggestions: &Suggestions,
    ) -> Result<Self, BoardError> {
        let logs = kanban.read_board_logs()?;
        let copies = suggestions.copies(&kanban.issue_copies());
        let mut snapshot = kanban.project_board_with(
            &logs,
            // Health says why the file cannot be read.
            &kanban.project_store().load().unwrap_or_default(),
            &copies,
            core::now_ms(),
            &core::CommandGitResolver::new(),
            &core::session::claude_transcript_shows_interrupt,
        );
        // Settings › Issues says why the file cannot be read.
        let servers = kanban.issue_servers().load().unwrap_or_default();
        suggestions.add_to(&mut snapshot, &logs, &servers, &copies);
        Ok(Self::new(snapshot, Arc::new(logs), seen, servers))
    }

    pub(crate) fn same_seen(&self, other: &Self) -> bool {
        self.seen == other.seen
    }

    pub(crate) fn linked_issues(&self, which: &IssuesToRefresh) -> Vec<TaskIssue> {
        let core::BoardSnapshot {
            tasks,
            archived_tasks,
            ..
        } = &self.snapshot;
        let linked = |task: &TaskView| task.issue.clone();
        let unanswered = |issue: &TaskIssue| {
            let problem = issue.last_try.and_then(|last| last.problem);
            problem == Some(core::IssueProblem::NoAnswer)
        };
        match which {
            IssuesToRefresh::All => tasks.iter().filter_map(linked).collect(),
            IssuesToRefresh::OpenTasks => tasks
                .iter()
                .filter(|task| task.status != core::TaskStatus::Done)
                .filter_map(linked)
                .collect(),
            IssuesToRefresh::Unanswered => {
                let issues = tasks.iter().filter_map(linked);
                issues.filter(unanswered).collect()
            }
            IssuesToRefresh::Task { id } => {
                let task = tasks.iter().chain(archived_tasks).find(|t| t.id == *id);
                task.and_then(linked).into_iter().collect()
            }
        }
    }

    /// Declined issues belong in it, because a refresh drops the saved copy of a candidate that is not.
    pub(crate) fn candidates(&self) -> Vec<Candidate> {
        let named = self.snapshot.tasks.iter().filter_map(|task| {
            let issues = task.branch_issues.as_ref()?;
            Some(issues.candidates.iter().cloned())
        });
        named.flatten().collect()
    }

    pub(crate) fn suggested(&self, task_id: &str, key: &str) -> Result<IssueValues, BoardError> {
        let task = self.snapshot.tasks.iter().find(|task| task.id == task_id);
        let suggested = task.and_then(|task| task.branch_issues.as_ref()?.suggested());
        let suggested = suggested.filter(|values| values.key.shown() == key);
        suggested.cloned().ok_or_else(|| BoardError::Invalid {
            message: format!("{key} is no longer suggested for {task_id}"),
        })
    }

    pub(crate) fn board(&self) -> BoardSnapshot {
        let entries = self.catch_up.iter().flatten().cloned();
        BoardSnapshot {
            catch_up: entries.map(Into::into).collect(),
            catch_up_unavailable: self.catch_up.is_none(),
            ..BoardSnapshot::new(self.snapshot.clone(), &self.servers)
        }
    }

    pub(crate) fn task_detail(
        &self,
        task_id: &str,
        recaps: &RecapPolicy,
    ) -> Result<TaskDetail, BoardError> {
        let detail = self.logs.task_detail(&self.snapshot, task_id, recaps)?;
        let unseen = self.unseen(SeenSubject::Task(detail.task.id.clone()));
        Ok(TaskDetail::new(detail, unseen, &self.servers))
    }

    pub(crate) fn session_detail(
        &self,
        session_key: &str,
        recaps: &RecapPolicy,
    ) -> Result<SessionDetail, BoardError> {
        let detail = self
            .logs
            .session_detail(&self.snapshot, session_key, recaps)?;
        let unseen = self.unseen(SeenSubject::Session(session_key.into()));
        Ok(SessionDetail::new(detail, unseen))
    }

    fn unseen(&self, subject: SeenSubject) -> Vec<SeenMark> {
        self.seen
            .as_ref()
            .map(|seen| self.logs.unseen_marks(&self.snapshot, seen, &subject))
            .unwrap_or_default()
    }
}
