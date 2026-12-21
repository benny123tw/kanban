use std::sync::Arc;

use kanban_core::{
    self as core, BoardLogs, CatchUpEntry, IssueServers, Kanban, RecapPolicy, Seen, SeenMark,
    SeenStore, SeenSubject, TaskIssue, TaskView,
};

use crate::{BoardError, BoardSnapshot, IssuesToRefresh, SessionDetail, TaskDetail};

/// Everything the app shows comes from one of these: one read of the logs, with what the user had seen at the time.
pub(crate) struct Reading {
    pub(crate) snapshot: core::BoardSnapshot,
    pub(crate) logs: Arc<BoardLogs>,
    /// None when `seen.json` cannot be read, so that nothing can be called new.
    seen: Option<Seen>,
    catch_up: Option<Vec<CatchUpEntry>>,
    pub(crate) servers: IssueServers,
}

impl Reading {
    /// `snapshot` projects `logs`.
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

    pub(crate) fn on_demand(kanban: &Kanban, seen: &SeenStore) -> Result<Self, BoardError> {
        let logs = kanban.read_board_logs()?;
        let snapshot = kanban.project_board(
            &logs,
            core::now_ms(),
            &core::CommandGitResolver::new(),
            &core::session::claude_transcript_shows_interrupt,
        );
        // Settings › Issues says why the file cannot be read.
        let servers = kanban.issue_servers().load().unwrap_or_default();
        Ok(Self::new(snapshot, Arc::new(logs), seen, servers))
    }

    /// The entries and the `unseen` of every page follow from this, the board, and the logs.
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
