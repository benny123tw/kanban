use std::collections::HashMap;

use kanban_core::{board as core, session, task, IssueServers};

use crate::catch_up::CatchUpEntry;
use crate::detail::{Intent, NextStep};
use crate::issues::{IssueProblem, IssueServer, IssueSuggestion, IssueSystem, TaskIssue};
use crate::projects::{scope_members, Project, Repository, ScopeMembers};
use crate::pulls::{PullHost, TaskPull};
use crate::warnings::TaskWarning;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardSnapshot {
    pub now_ms: u64,
    pub tasks: Vec<TaskView>,
    pub unassigned: Vec<SessionView>,
    pub bad_event_lines: u64,
    pub bad_task_lines: u64,
    #[uniffi(default)]
    pub notification_ids: Vec<String>,
    /// A reminder whose time has passed stays until the task is done or snoozed again, so its notification may stay.
    #[uniffi(default)]
    pub reminders: Vec<BoardReminder>,
    #[uniffi(default)]
    pub archived_tasks: Vec<TaskView>,
    #[uniffi(default)]
    pub dismissed: Vec<SessionView>,
    #[uniffi(default)]
    pub catch_up: Vec<CatchUpEntry>,
    #[uniffi(default = false)]
    pub catch_up_unavailable: bool,
    #[uniffi(default)]
    pub projects: Vec<Project>,
    #[uniffi(default)]
    pub repositories: Vec<Repository>,
    #[uniffi(default)]
    pub scopes: Vec<ScopeMembers>,
    #[uniffi(default)]
    pub linked_tasks: HashMap<IssueSystem, u64>,
    #[uniffi(default)]
    pub candidate_tasks: HashMap<IssueSystem, u64>,
    #[uniffi(default)]
    pub issue_servers: Vec<IssueServer>,
    /// The problem of the last pull request round with each connected host, such as `NoPermission` for a Gitea token
    /// without repository: Read
    #[uniffi(default)]
    pub pull_problems: HashMap<PullHost, IssueProblem>,
    /// A pull request round would read something. The app runs none without it.
    #[uniffi(default = false)]
    pub reads_pulls: bool,
}

impl BoardSnapshot {
    pub fn new(snapshot: core::BoardSnapshot, servers: &IssueServers) -> Self {
        let notification_ids = snapshot.notifications().into_iter().map(|n| n.id).collect();
        let reminders = snapshot.reminders().into_iter();
        let reminders = reminders.map(BoardReminder::from).collect();
        let repositories = snapshot.repositories();
        let scopes = scope_members(&snapshot, &repositories);
        let linked_tasks = by_system(&snapshot.tasks, |task, system| {
            task.issue.iter().any(|issue| issue.key.system() == system)
        });
        let candidate_tasks = by_system(&snapshot.tasks, |task, system| {
            let mut named = task.branch_issues.iter().flat_map(|issues| issues.open());
            named.any(|issue| issue.key.system() == system)
        });
        let core::BoardSnapshot {
            now_ms,
            tasks,
            archived_tasks,
            unassigned,
            dismissed,
            projects,
            bad_event_lines,
            bad_task_lines,
        } = snapshot;
        let views = |tasks: Vec<core::TaskView>| {
            let views = tasks
                .into_iter()
                .map(|task| TaskView::new(task, servers, now_ms));
            views.collect()
        };
        Self {
            now_ms,
            tasks: views(tasks),
            archived_tasks: views(archived_tasks),
            unassigned: unassigned.into_iter().map(SessionView::from).collect(),
            dismissed: dismissed.into_iter().map(SessionView::from).collect(),
            bad_event_lines,
            bad_task_lines,
            notification_ids,
            reminders,
            catch_up: Vec::new(),
            catch_up_unavailable: false,
            projects: projects.into_iter().map(Project::from).collect(),
            repositories: repositories.into_iter().map(Repository::from).collect(),
            scopes,
            linked_tasks,
            candidate_tasks,
            issue_servers: IssueServer::all(servers),
            pull_problems: HashMap::new(),
            reads_pulls: false,
        }
    }
}

fn by_system(
    tasks: &[core::TaskView],
    counts: impl Fn(&core::TaskView, kanban_core::IssueSystem) -> bool,
) -> HashMap<IssueSystem, u64> {
    let systems = kanban_core::IssueSystem::ALL.into_iter();
    let counted = systems.map(|system| {
        let tasks = tasks.iter().filter(|task| counts(task, system));
        (system.into(), tasks.count() as u64)
    });
    counted.filter(|(_, tasks)| *tasks > 0).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardReminder {
    pub id: String,
    pub task_id: String,
    pub due_ms: u64,
    pub title: String,
    pub body: String,
}

impl From<core::BoardReminder> for BoardReminder {
    fn from(reminder: core::BoardReminder) -> Self {
        let core::BoardReminder {
            id,
            task_id,
            due_ms,
            title,
            body,
        } = reminder;
        Self {
            id,
            task_id,
            due_ms,
            title,
            body,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub rollup: TaskRollup,
    pub blocked_reason: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub done_ms: Option<u64>,
    pub bindings: Vec<TaskBinding>,
    pub activity: Vec<TaskNote>,
    pub sessions: Vec<SessionView>,
    #[uniffi(default)]
    pub intent: Option<Intent>,
    #[uniffi(default)]
    pub next_step: Option<NextStep>,
    #[uniffi(default)]
    pub archived_ms: Option<u64>,
    #[uniffi(default = false)]
    pub pinned: bool,
    #[uniffi(default)]
    pub snoozed_until_ms: Option<u64>,
    #[uniffi(default)]
    pub project_ids: Vec<String>,
    #[uniffi(default)]
    pub issue: Option<TaskIssue>,
    #[uniffi(default)]
    pub suggestion: Option<IssueSuggestion>,
    /// The one that the card shows first
    #[uniffi(default)]
    pub pulls: Vec<TaskPull>,
    /// The pull request that keeps a done task out of automatic archiving
    #[uniffi(default)]
    pub kept_by_pull: Option<KeptByPull>,
    /// Newest first
    #[uniffi(default)]
    pub warnings: Vec<TaskWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeptByPull {
    pub number: u64,
    /// When it was last read, if the read after that failed
    pub stale_read_ms: Option<u64>,
}

impl TaskView {
    pub(crate) fn new(view: core::TaskView, servers: &IssueServers, now_ms: u64) -> Self {
        let kept_by_pull = view.kept_by_pull(servers, now_ms).map(|pull| {
            let failed = pull.last_try.is_some_and(|last| last.problem.is_some());
            KeptByPull {
                number: pull.key.number(),
                stale_read_ms: pull.values.as_ref().map(|v| v.read_ms).filter(|_| failed),
            }
        });
        let core::TaskView {
            id,
            title,
            status,
            rollup,
            blocked_reason,
            created_ms,
            updated_ms,
            done_ms,
            archived_ms,
            bindings,
            repo_ids: _,
            project_ids,
            activity,
            sessions,
            intent,
            next_step,
            pinned,
            snoozed_until_ms,
            snooze_ended_ms: _,
            issue,
            branch_issues,
            pulls,
            warnings,
        } = view;
        let shared: Vec<bool> = pulls.iter().map(|p| p.shares_number(&pulls)).collect();
        let pulls = pulls.into_iter().zip(shared);
        let pulls = pulls
            .map(|(pull, shared)| TaskPull::new(pull, shared, servers))
            .collect();
        Self {
            id,
            title,
            status: status.into(),
            rollup: rollup.into(),
            blocked_reason,
            created_ms,
            updated_ms,
            done_ms,
            archived_ms,
            bindings: bindings.into_iter().map(TaskBinding::from).collect(),
            activity: activity.into_iter().map(TaskNote::from).collect(),
            sessions: sessions.into_iter().map(SessionView::from).collect(),
            intent: intent.map(Intent::from),
            next_step: next_step.map(NextStep::from),
            pinned,
            snoozed_until_ms,
            project_ids,
            issue: issue.map(|issue| TaskIssue::new(issue, servers)),
            suggestion: branch_issues.as_ref().and_then(IssueSuggestion::new),
            pulls,
            kept_by_pull,
            warnings: warnings.into_iter().map(TaskWarning::from).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionView {
    pub key: String,
    pub agent: String,
    pub cwd: String,
    pub repo: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub state: SessionState,
    pub ended: bool,
    pub half_done: bool,
    pub title: String,
    pub intent: Option<String>,
    pub next_step: Option<String>,
    pub blocked_reason: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    pub resume_command: Option<String>,
    pub task_id: Option<String>,
    pub assignment: Assignment,
    #[uniffi(default)]
    pub repo_id: Option<String>,
}

impl From<core::SessionView> for SessionView {
    fn from(view: core::SessionView) -> Self {
        let core::SessionView {
            key,
            agent,
            session_id: _,
            cwd,
            repo,
            repo_id,
            worktree,
            branch,
            state,
            ended,
            half_done,
            title,
            intent,
            next_step,
            next_step_ms: _,
            next_marker_ms: _,
            blocked_reason,
            started_ms,
            last_event_ms,
            resume_command,
            task_id,
            assignment,
            notifiable: _,
            asking_since_ms: _,
            recorded_git: _,
        } = view;
        Self {
            key,
            agent,
            cwd,
            repo,
            worktree,
            branch,
            state: state.into(),
            ended,
            half_done,
            title,
            intent,
            next_step,
            blocked_reason,
            started_ms,
            last_event_ms,
            resume_command,
            task_id,
            assignment: assignment.into(),
            repo_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskBinding {
    pub branch: String,
    pub bound_ms: u64,
}

impl From<task::Binding> for TaskBinding {
    fn from(binding: task::Binding) -> Self {
        let task::Binding {
            repo_id: _,
            branch,
            bound_ms,
        } = binding;
        Self { branch, bound_ms }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskNote {
    pub ts_ms: u64,
    pub op: TaskOpKind,
    pub text: Option<String>,
    pub session: Option<String>,
}

impl From<task::TaskNote> for TaskNote {
    fn from(note: task::TaskNote) -> Self {
        let task::TaskNote {
            ts_ms,
            op,
            text,
            session,
            issue: _,
            uncommitted: _,
            by: _,
        } = note;
        Self {
            ts_ms,
            op: op.into(),
            text,
            session,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SessionState {
    Working,
    NeedsInput,
    Idle,
    Completed,
    Stale,
}

impl From<session::SessionState> for SessionState {
    fn from(value: session::SessionState) -> Self {
        use session::SessionState as CoreState;
        match value {
            CoreState::Working => Self::Working,
            CoreState::NeedsInput => Self::NeedsInput,
            CoreState::Idle => Self::Idle,
            CoreState::Completed => Self::Completed,
            CoreState::Stale => Self::Stale,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Assignment {
    Claimed,
    Branch,
    Unassigned,
}

impl From<core::Assignment> for Assignment {
    fn from(value: core::Assignment) -> Self {
        match value {
            core::Assignment::Claimed => Self::Claimed,
            core::Assignment::Branch => Self::Branch,
            core::Assignment::Unassigned => Self::Unassigned,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskStatus {
    Open,
    Blocked,
    Done,
}

impl From<task::TaskStatus> for TaskStatus {
    fn from(value: task::TaskStatus) -> Self {
        match value {
            task::TaskStatus::Open => Self::Open,
            task::TaskStatus::Blocked => Self::Blocked,
            task::TaskStatus::Done => Self::Done,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskRollup {
    NeedsYou,
    Blocked,
    Working,
    Stale,
    Idle,
    Open,
    Done,
}

impl From<core::TaskRollup> for TaskRollup {
    fn from(value: core::TaskRollup) -> Self {
        match value {
            core::TaskRollup::NeedsYou => Self::NeedsYou,
            core::TaskRollup::Blocked => Self::Blocked,
            core::TaskRollup::Working => Self::Working,
            core::TaskRollup::Stale => Self::Stale,
            core::TaskRollup::Idle => Self::Idle,
            core::TaskRollup::Open => Self::Open,
            core::TaskRollup::Done => Self::Done,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskOpKind {
    Create,
    Claim,
    Release,
    Note,
    Block,
    Unblock,
    Done,
    Reopen,
    Archive,
    Unarchive,
    Intent,
    NextStep,
    Dismiss,
    Undismiss,
    Pin,
    Unpin,
    Snooze,
    Unsnooze,
    Link,
    Unlink,
    Decline,
    AddPull,
    DeclinePull,
}

impl From<task::TaskOpKind> for TaskOpKind {
    fn from(value: task::TaskOpKind) -> Self {
        match value {
            task::TaskOpKind::Create => Self::Create,
            task::TaskOpKind::Claim => Self::Claim,
            task::TaskOpKind::Release => Self::Release,
            task::TaskOpKind::Note => Self::Note,
            task::TaskOpKind::Block => Self::Block,
            task::TaskOpKind::Unblock => Self::Unblock,
            task::TaskOpKind::Done => Self::Done,
            task::TaskOpKind::Reopen => Self::Reopen,
            task::TaskOpKind::Archive => Self::Archive,
            task::TaskOpKind::Unarchive => Self::Unarchive,
            task::TaskOpKind::Intent => Self::Intent,
            task::TaskOpKind::NextStep => Self::NextStep,
            task::TaskOpKind::Dismiss => Self::Dismiss,
            task::TaskOpKind::Undismiss => Self::Undismiss,
            task::TaskOpKind::Pin => Self::Pin,
            task::TaskOpKind::Unpin => Self::Unpin,
            task::TaskOpKind::Snooze => Self::Snooze,
            task::TaskOpKind::Unsnooze => Self::Unsnooze,
            task::TaskOpKind::Link => Self::Link,
            task::TaskOpKind::Unlink => Self::Unlink,
            task::TaskOpKind::Decline => Self::Decline,
            task::TaskOpKind::AddPull => Self::AddPull,
            task::TaskOpKind::DeclinePull => Self::DeclinePull,
        }
    }
}
