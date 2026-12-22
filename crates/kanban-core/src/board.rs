use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::detail::{task_intent, task_next_step, Intent, NextStep};
use crate::git::{GitInfo, GitResolver};
use crate::issues::{BranchIssues, TaskIssue};
use crate::projects::{task_project_ids, Project};
use crate::schema::trunc_chars;
use crate::session::{
    effective_state_and_ended, half_done, ClearMark, Session, SessionChangeKind, SessionState,
    StateConfig,
};
use crate::task::{Binding, Task, TaskLedger, TaskNote, TaskOpKind, TaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignment {
    /// An explicit claim or one inherited across `/clear`
    Claimed,
    /// Inferred from the git branch / worktree
    Branch,
    Unassigned,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    pub key: String,
    pub agent: String,
    pub session_id: String,
    pub cwd: String,
    pub repo: Option<String>,
    pub repo_id: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub state: SessionState,
    pub ended: bool,
    pub half_done: bool,
    pub title: String,
    pub intent: Option<String>,
    pub next_step: Option<String>,
    /// When the turn that wrote `next_step` ended.
    pub next_step_ms: Option<u64>,
    /// When a turn last wrote a `NEXT:` line, even if a later turn cleared `next_step`
    pub next_marker_ms: Option<u64>,
    pub blocked_reason: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    pub resume_command: Option<String>,
    pub task_id: Option<String>,
    pub assignment: Assignment,
    /// True only when the session belongs to an unfinished task and is in needs_input, also while the task is snoozed
    pub notifiable: bool,
    /// When the session began to ask for what it waits for. Unlike `last_event_ms`, a reminder of the question or
    /// another event meanwhile leaves it. Not part of the JSON that `kan` prints.
    #[serde(skip)]
    pub asking_since_ms: Option<u64>,
}

impl SessionView {
    pub fn git_info(&self) -> Option<GitInfo> {
        Some(GitInfo {
            repo_id: self.repo_id.clone()?,
            worktree: self.worktree.clone()?,
            branch: self.branch.clone(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskRollup {
    NeedsYou,
    Blocked,
    Working,
    Stale,
    Idle,
    Open,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub rollup: TaskRollup,
    pub blocked_reason: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub done_ms: Option<u64>,
    pub archived_ms: Option<u64>,
    pub bindings: Vec<Binding>,
    /// The repositories where it was created or claimed
    #[serde(default)]
    pub repo_ids: Vec<String>,
    /// The projects of `repo_ids`, or, while it has none, the project it was created in
    #[serde(default)]
    pub project_ids: Vec<String>,
    /// The Jira or Gitea issue it is linked to
    #[serde(default)]
    pub issue: Option<TaskIssue>,
    /// What its branch may name while it has no issue. Only for a board that suggests issues, and not part of the JSON
    /// that `kan` prints.
    #[serde(skip)]
    pub branch_issues: Option<BranchIssues>,
    pub activity: Vec<TaskNote>,
    pub sessions: Vec<SessionView>,
    /// What the task set out to do: a hand edit, else the first prompt
    pub intent: Option<Intent>,
    /// The next step the resume panel, the half-done list, and `kan show` all show
    pub next_step: Option<NextStep>,
    #[serde(default)]
    pub pinned: bool,
    /// Set only until that time. The task does not ask for your attention meanwhile, and `rollup` still says what is true.
    #[serde(default)]
    pub snoozed_until_ms: Option<u64>,
    /// When the last snooze ended, until the task is snoozed again or done. Not part of the JSON that `kan` prints.
    #[serde(skip)]
    pub snooze_ended_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    SessionNeedsInput,
    TaskBlocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BoardNotification {
    /// Dedup identifier (UNUserNotificationCenter identifier)
    pub id: String,
    pub kind: NotificationKind,
    pub task_id: String,
    pub session_key: Option<String>,
    pub title: String,
    pub body: String,
}

/// The notification you asked for by snoozing a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardReminder {
    /// The same for every snooze of the task
    pub id: String,
    pub task_id: String,
    pub due_ms: u64,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardSnapshot {
    pub now_ms: u64,
    pub tasks: Vec<TaskView>,
    #[serde(default)]
    pub archived_tasks: Vec<TaskView>,
    pub unassigned: Vec<SessionView>,
    /// Sessions that no task owns and the user hid from `unassigned`
    #[serde(default)]
    pub dismissed: Vec<SessionView>,
    /// From `projects.json`, in its order
    #[serde(default)]
    pub projects: Vec<Project>,
    pub bad_event_lines: u64,
    pub bad_task_lines: u64,
}

impl BoardSnapshot {
    pub fn all_sessions(&self) -> impl Iterator<Item = &SessionView> {
        self.tasks
            .iter()
            .chain(&self.archived_tasks)
            .flat_map(|t| t.sessions.iter())
            .chain(&self.unassigned)
            .chain(&self.dismissed)
    }

    pub fn task(&self, id: &str) -> Option<&TaskView> {
        self.tasks
            .iter()
            .chain(&self.archived_tasks)
            .find(|t| t.id.eq_ignore_ascii_case(id))
    }

    pub fn session(&self, key: &str) -> Option<&SessionView> {
        self.all_sessions().find(|s| s.key == key)
    }

    /// Notifications that should be showing now. Unassigned sessions and snoozed tasks are never included.
    pub fn notifications(&self) -> Vec<BoardNotification> {
        self.awake()
            .flat_map(TaskView::conditions)
            .map(|condition| condition.notification)
            .collect()
    }

    /// One for each snooze that has not been cleared, also after its time: macOS delivers the notification by
    /// itself at that time, and only the task being done or snoozed again takes it back.
    pub fn reminders(&self) -> Vec<BoardReminder> {
        self.tasks
            .iter()
            .filter_map(|t| {
                Some(BoardReminder {
                    id: format!("reminder:{}", t.id),
                    task_id: t.id.clone(),
                    due_ms: t.snoozed_until_ms.or(t.snooze_ended_ms)?,
                    title: format!("Reminder: {}", t.id),
                    body: t.title.clone(),
                })
            })
            .collect()
    }

    /// When the next snooze ends, which changes the board without a new line in the logs.
    pub fn next_snooze_end(&self) -> Option<u64> {
        self.tasks.iter().filter_map(|t| t.snoozed_until_ms).min()
    }

    fn awake(&self) -> impl Iterator<Item = &TaskView> {
        self.tasks.iter().filter(|t| t.snoozed_until_ms.is_none())
    }
}

/// A reason to notify, whether or not the task is snoozed.
struct Condition {
    notification: BoardNotification,
    /// When the reason began. Asking or blocking again for the same reason leaves it.
    since_ms: u64,
}

impl TaskView {
    fn conditions(&self) -> Vec<Condition> {
        let mut out = Vec::new();
        if self.status == TaskStatus::Done {
            return out;
        }
        if self.status == TaskStatus::Blocked {
            out.push(Condition {
                notification: BoardNotification {
                    id: format!("task-blocked:{}", self.id),
                    kind: NotificationKind::TaskBlocked,
                    task_id: self.id.clone(),
                    session_key: None,
                    title: format!("{} is blocked", self.id),
                    body: self.reason_or_title(&self.blocked_reason),
                },
                since_ms: self.blocked_since().unwrap_or(0),
            });
        }
        out.extend(
            self.sessions
                .iter()
                .filter(|s| s.notifiable)
                .map(|s| Condition {
                    notification: BoardNotification {
                        id: format!("needs-input:{}", s.key),
                        kind: NotificationKind::SessionNeedsInput,
                        task_id: self.id.clone(),
                        session_key: Some(s.key.clone()),
                        title: format!("{} needs you ({})", s.agent, self.id),
                        body: self.reason_or_title(&s.blocked_reason),
                    },
                    since_ms: s.asking_since_ms.unwrap_or(s.last_event_ms),
                }),
        );
        out
    }

    fn blocked_since(&self) -> Option<u64> {
        let decides = |note: &&TaskNote| {
            matches!(
                note.op,
                TaskOpKind::Block | TaskOpKind::Unblock | TaskOpKind::Done | TaskOpKind::Reopen
            )
        };
        self.activity
            .iter()
            .rev()
            .filter(decides)
            .take_while(|note| note.op == TaskOpKind::Block && note.text == self.blocked_reason)
            .last()
            .map(|note| note.ts_ms)
    }

    fn reason_or_title(&self, reason: &Option<String>) -> String {
        reason.clone().unwrap_or_else(|| self.title.clone())
    }
}

/// Return only newly appeared notifications (once, on entering needs_input / blocked). Where a snooze that `prev`
/// showed has ended, the reminder covers what began before the end, and only what began after it is new. The IDs
/// cannot tell, because a question that was answered and the next one of the same session share theirs. A snooze that
/// came and went between the two never had a reminder, so it covers nothing.
pub fn new_notifications(
    prev: Option<&BoardSnapshot>,
    next: &BoardSnapshot,
) -> Vec<BoardNotification> {
    let mut before = HashSet::new();
    let mut snoozes = HashMap::new();
    for task in prev.into_iter().flat_map(|prev| &prev.tasks) {
        before.extend(task.conditions().into_iter().map(|c| c.notification.id));
        if let Some(until_ms) = task.snoozed_until_ms {
            snoozes.insert(task.id.as_str(), until_ms);
        }
    }
    let mut new = Vec::new();
    for task in next.awake() {
        let reminded_ms = task
            .snooze_ended_ms
            .filter(|end| snoozes.get(task.id.as_str()) == Some(end));
        let is_new = |condition: &Condition| match reminded_ms {
            Some(end) => condition.since_ms >= end,
            None => !before.contains(&condition.notification.id),
        };
        let conditions = task.conditions().into_iter().filter(is_new);
        new.extend(conditions.map(|condition| condition.notification));
    }
    new
}

fn session_title(s: &Session) -> String {
    if let Some(t) = s.session_title.as_ref().filter(|t| !t.trim().is_empty()) {
        return trunc_chars(t.trim(), 80);
    }
    if let Some(p) = s.first_prompt.as_ref() {
        let one_line = p.split_whitespace().collect::<Vec<_>>().join(" ");
        return trunc_chars(&one_line, 80);
    }
    let base = std::path::Path::new(&s.cwd)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if base.is_empty() {
        "(untitled)".into()
    } else {
        format!("({base})")
    }
}

/// Claude's `/clear` starts a new session ID. Pair it only with a nearby end.
const CLEAR_CONTINUITY_MS: u64 = 60_000;

struct Boundary<'a> {
    key: &'a str,
    agent: crate::schema::Agent,
    mark: &'a ClearMark,
}

impl Boundary<'_> {
    fn follows(&self, end: &Self) -> bool {
        let (start, end_mark) = (self.mark, end.mark);
        let follows = start.ts_ms > end_mark.ts_ms
            || (start.ts_ms == end_mark.ts_ms
                && matches!((end_mark.event_order, start.event_order), (Some(e), Some(s)) if e < s));
        let same_place = match (&start.worktree, &end_mark.worktree) {
            (Some(a), Some(b)) => Path::new(a) == Path::new(b),
            _ => !start.cwd.is_empty() && Path::new(&start.cwd) == Path::new(&end_mark.cwd),
        };
        let different_panes =
            matches!((&start.tmux_pane, &end_mark.tmux_pane), (Some(a), Some(b)) if a != b);
        follows
            && start.ts_ms - end_mark.ts_ms <= CLEAR_CONTINUITY_MS
            && self.key != end.key
            && self.agent == end.agent
            && same_place
            && !different_panes
    }
}

/// Pair saved `/clear` boundaries so later session activity and filesystem changes cannot affect replay.
/// Log order breaks timestamp ties. Each successor maps to its predecessor and that session's end time.
pub fn clear_handoffs(sessions: &[Session]) -> HashMap<&str, (&str, u64)> {
    let mut ends: Vec<Boundary> = Vec::new();
    let mut starts: Vec<Boundary> = Vec::new();
    for s in sessions {
        let mark = |m| Boundary {
            key: &s.key,
            agent: s.agent,
            mark: m,
        };
        ends.extend(s.clear_ends.iter().map(mark));
        starts.extend(s.clear_start.iter().map(mark));
    }
    starts.sort_unstable_by_key(|b| b.mark.ts_ms);
    let mut used = vec![false; ends.len()];
    let mut out = HashMap::new();
    for group in starts.chunk_by(|a, b| a.mark.ts_ms == b.mark.ts_ms) {
        let mut contenders = vec![0; ends.len()];
        let mut pairs = Vec::new();
        for start in group {
            let mut fits = ends
                .iter()
                .enumerate()
                .filter(|(i, end)| !used[*i] && start.follows(end))
                .inspect(|(i, _)| contenders[*i] += 1);
            if let Some((i, _)) = fits.next() {
                if fits.count() == 0 {
                    pairs.push((start.key, i));
                }
            }
        }
        for (start, i) in pairs {
            if contenders[i] == 1 {
                used[i] = true;
                out.insert(start, (ends[i].key, ends[i].mark.ts_ms));
            }
        }
    }
    out
}

fn claim_as_of<'a>(
    key: &str,
    at_ms: u64,
    ledger: &'a TaskLedger,
    handoffs: &HashMap<&str, (&str, u64)>,
    depth: usize,
) -> Option<&'a str> {
    if let Some((_, claim)) = ledger
        .history
        .get(key)
        .and_then(|h| h.iter().rev().find(|(ts, _)| *ts <= at_ms))
    {
        return claim.as_deref();
    }
    let (pred, end_ms) = handoffs.get(key)?;
    if depth == 0 {
        return None;
    }
    claim_as_of(pred, *end_ms, ledger, handoffs, depth - 1)
}

fn effective_claim<'a>(
    key: &str,
    ledger: &'a TaskLedger,
    handoffs: &HashMap<&str, (&str, u64)>,
) -> Option<&'a str> {
    if let Some(claim) = ledger.claims.get(key) {
        return Some(claim);
    }
    if ledger.released.contains(key) {
        return None;
    }
    let (predecessor, ended_at) = handoffs.get(key)?;
    claim_as_of(predecessor, *ended_at, ledger, handoffs, handoffs.len())
}

/// Shared assignment rules for the board projection, checked task creation, and dismissal.
pub(crate) struct AssignmentLookup<'a> {
    ledger: &'a TaskLedger,
    task_index: HashMap<String, usize>,
    by_branch: HashMap<(&'a str, &'a str), (u64, usize)>,
}

impl<'a> AssignmentLookup<'a> {
    pub(crate) fn new(ledger: &'a TaskLedger) -> Self {
        let mut by_branch = HashMap::new();
        for (i, task) in ledger.tasks.iter().enumerate() {
            if task.status == TaskStatus::Done {
                continue;
            }
            for binding in &task.bindings {
                let key = (binding.repo_id.as_str(), binding.branch.as_str());
                if by_branch
                    .get(&key)
                    .is_none_or(|(ms, _)| binding.bound_ms >= *ms)
                {
                    by_branch.insert(key, (binding.bound_ms, i));
                }
            }
        }
        let task_index = ledger
            .tasks
            .iter()
            .enumerate()
            .map(|(i, task)| (task.id.to_ascii_uppercase(), i))
            .collect();
        Self {
            ledger,
            task_index,
            by_branch,
        }
    }

    pub(crate) fn resolve(
        &self,
        session_key: &str,
        git: Option<&GitInfo>,
        handoffs: &HashMap<&str, (&str, u64)>,
    ) -> (Option<usize>, Assignment) {
        let claimed = effective_claim(session_key, self.ledger, handoffs)
            .and_then(|id| self.task_index.get(&id.to_ascii_uppercase()).copied());
        if let Some(i) = claimed {
            return (Some(i), Assignment::Claimed);
        }

        let bound = git.and_then(|info| {
            let branch = info.branch.as_deref()?;
            self.by_branch
                .get(&(info.repo_id.as_str(), branch))
                .map(|(_, i)| *i)
        });
        match bound {
            Some(i) => (Some(i), Assignment::Branch),
            None => (None, Assignment::Unassigned),
        }
    }
}

pub fn build_board(
    sessions: &[Session],
    ledger: &TaskLedger,
    projects: &[Project],
    git: &dyn GitResolver,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> BoardSnapshot {
    let handoffs = clear_handoffs(sessions);
    let assignments = AssignmentLookup::new(ledger);
    let mut per_task: Vec<Vec<SessionView>> = vec![Vec::new(); ledger.tasks.len()];
    let mut unassigned = Vec::new();
    let mut dismissed = Vec::new();

    for s in sessions {
        let (state, ended) = effective_state_and_ended(s, now_ms, cfg, interrupt_probe);
        let gi = s.git_info(state, ended, |cwd, recorded_ms| {
            git.resolve_over(cwd, recorded_ms)
        });
        let (task_idx, assignment) = assignments.resolve(&s.key, gi.as_ref(), &handoffs);
        let task: Option<&Task> = task_idx.map(|i| &ledger.tasks[i]);
        let notifiable = state == SessionState::NeedsInput
            && task.map(|t| t.status != TaskStatus::Done).unwrap_or(false);
        let view = SessionView {
            key: s.key.clone(),
            agent: s.agent.as_str().to_string(),
            session_id: s.session_id.clone(),
            cwd: s.cwd.clone(),
            repo: gi.as_ref().map(|g| g.repo_name()),
            repo_id: gi.as_ref().map(|g| g.repo_id.clone()),
            worktree: gi.as_ref().map(|g| g.worktree.clone()),
            branch: gi.as_ref().and_then(|g| g.branch.clone()),
            state,
            ended,
            half_done: half_done(s),
            title: session_title(s),
            intent: s.first_prompt.clone(),
            next_step: s.next_step.clone(),
            next_step_ms: s.next_step_ms,
            next_marker_ms: s.next_marker_ms,
            blocked_reason: if state == SessionState::NeedsInput {
                s.blocked_reason.clone()
            } else {
                None
            },
            started_ms: s.started_ms,
            last_event_ms: s.last_event_ms,
            resume_command: s.resume_command(),
            task_id: task.map(|t| t.id.clone()),
            assignment,
            notifiable,
            asking_since_ms: s
                .last_change
                .filter(|change| {
                    state == SessionState::NeedsInput
                        && change.kind == SessionChangeKind::NeedsInput
                })
                .map(|change| change.ts_ms),
        };
        match task_idx {
            Some(i) => per_task[i].push(view),
            None if ledger.dismissed.contains(&s.key) => dismissed.push(view),
            None => unassigned.push(view),
        }
    }

    let (mut tasks, mut archived_tasks): (Vec<_>, Vec<_>) = ledger
        .tasks
        .iter()
        .zip(per_task)
        .map(|(t, mut sessions)| {
            sessions.sort_by_key(|session| std::cmp::Reverse(session.last_event_ms));
            let rollup = rollup(t, &sessions);
            let updated_ms = sessions
                .iter()
                .map(|s| s.last_event_ms)
                .fold(t.updated_ms, u64::max);
            TaskView {
                id: t.id.clone(),
                title: t.title.clone(),
                status: t.status,
                rollup,
                blocked_reason: t.blocked_reason.clone(),
                created_ms: t.created_ms,
                updated_ms,
                done_ms: t.done_ms,
                archived_ms: t.archived_ms,
                bindings: t.bindings.clone(),
                repo_ids: t.repo_ids.clone(),
                project_ids: task_project_ids(projects, &t.repo_ids, t.project.as_deref()),
                issue: t.issue.clone().map(TaskIssue::unread),
                branch_issues: None,
                activity: t.activity.clone(),
                intent: task_intent(t, &sessions),
                next_step: task_next_step(t, &sessions),
                pinned: t.pinned,
                snoozed_until_ms: t.snoozed_until(now_ms),
                snooze_ended_ms: t.snooze_ended(now_ms),
                sessions,
            }
        })
        .partition(|task| task.archived_ms.is_none());
    tasks.sort_by(|a, b| {
        a.rollup
            .cmp(&b.rollup)
            .then(b.pinned.cmp(&a.pinned))
            .then(b.updated_ms.cmp(&a.updated_ms))
    });
    archived_tasks.sort_by(|a, b| b.archived_ms.cmp(&a.archived_ms).then(a.id.cmp(&b.id)));
    for sessions in [&mut unassigned, &mut dismissed] {
        sessions.sort_by_key(|session| std::cmp::Reverse(session.last_event_ms));
    }

    BoardSnapshot {
        now_ms,
        tasks,
        archived_tasks,
        unassigned,
        dismissed,
        projects: projects.to_vec(),
        bad_event_lines: 0,
        bad_task_lines: ledger.bad_lines,
    }
}

fn rollup(t: &Task, sessions: &[SessionView]) -> TaskRollup {
    if t.status == TaskStatus::Done {
        return TaskRollup::Done;
    }
    let has = |st: SessionState| sessions.iter().any(|s| s.state == st);
    if has(SessionState::NeedsInput) {
        TaskRollup::NeedsYou
    } else if t.status == TaskStatus::Blocked {
        TaskRollup::Blocked
    } else if has(SessionState::Working) {
        TaskRollup::Working
    } else if has(SessionState::Stale) {
        TaskRollup::Stale
    } else if sessions.iter().any(|s| !s.ended) {
        TaskRollup::Idle
    } else {
        TaskRollup::Open
    }
}
