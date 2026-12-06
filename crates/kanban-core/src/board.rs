//! Board snapshot: sessions + tasks → sessions under each task, the unassigned list, and notifiable items.
//!
//! Assignment rules (highest priority first):
//! 1. The task this session last explicitly `claim`ed. A session that starts with `source: "clear"` inherits the
//!    claim that the session just closed by `/clear` (same agent, same worktree, unambiguous match) held at that
//!    moment, unless the new session claimed or released on its own (see [`clear_handoffs`]).
//! 2. The session's (repo, branch) matches an open task binding (most recent binding wins)
//! 3. Unassigned: shown collapsed, **never notifies**

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::git::{GitInfo, GitResolver};
use crate::schema::trunc_chars;
use crate::session::{effective_state, half_done, ClearMark, Session, SessionState, StateConfig};
use crate::task::{Binding, Task, TaskLedger, TaskNote, TaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignment {
    /// An explicit claim or one inherited across `/clear`
    Claimed,
    /// Inferred from the git branch / worktree
    Branch,
    Unassigned,
}

/// Session as seen by the UI / CLI (plain data; can later be marked as a UniFFI Record).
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
    pub blocked_reason: Option<String>,
    pub last_error: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    pub resume_command: Option<String>,
    pub task_id: Option<String>,
    pub assignment: Assignment,
    /// True only when the session belongs to an unfinished task and is in needs_input
    pub notifiable: bool,
}

/// Rolled-up task status (used for sort order and color).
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

impl TaskRollup {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskRollup::NeedsYou => "needs_you",
            TaskRollup::Blocked => "blocked",
            TaskRollup::Working => "working",
            TaskRollup::Stale => "stale",
            TaskRollup::Idle => "idle",
            TaskRollup::Open => "open",
            TaskRollup::Done => "done",
        }
    }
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
    pub bindings: Vec<Binding>,
    pub activity: Vec<TaskNote>,
    pub sessions: Vec<SessionView>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardSnapshot {
    pub now_ms: u64,
    pub tasks: Vec<TaskView>,
    pub unassigned: Vec<SessionView>,
    pub bad_event_lines: u64,
    pub bad_task_lines: u64,
}

impl BoardSnapshot {
    pub fn all_sessions(&self) -> impl Iterator<Item = &SessionView> {
        self.tasks
            .iter()
            .flat_map(|t| t.sessions.iter())
            .chain(self.unassigned.iter())
    }

    pub fn task(&self, id: &str) -> Option<&TaskView> {
        self.tasks.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }

    /// Notifications that should be showing now. Unassigned sessions are never included.
    pub fn notifications(&self) -> Vec<BoardNotification> {
        let mut out = Vec::new();
        for t in &self.tasks {
            if t.status == TaskStatus::Done {
                continue;
            }
            if t.status == TaskStatus::Blocked {
                out.push(BoardNotification {
                    id: format!("task-blocked:{}", t.id),
                    kind: NotificationKind::TaskBlocked,
                    task_id: t.id.clone(),
                    session_key: None,
                    title: format!("{} is blocked", t.id),
                    body: t.blocked_reason.clone().unwrap_or_else(|| t.title.clone()),
                });
            }
            for s in t.sessions.iter().filter(|s| s.notifiable) {
                out.push(BoardNotification {
                    id: format!("needs-input:{}", s.key),
                    kind: NotificationKind::SessionNeedsInput,
                    task_id: t.id.clone(),
                    session_key: Some(s.key.clone()),
                    title: format!("{} needs you ({})", s.agent, t.id),
                    body: s.blocked_reason.clone().unwrap_or_else(|| t.title.clone()),
                });
            }
        }
        out
    }
}

/// Return only newly appeared notifications (once, on entering needs_input / blocked).
pub fn new_notifications(
    prev: Option<&BoardSnapshot>,
    next: &BoardSnapshot,
) -> Vec<BoardNotification> {
    let before: std::collections::HashSet<String> = prev
        .map(|p| p.notifications().into_iter().map(|n| n.id).collect())
        .unwrap_or_default();
    next.notifications()
        .into_iter()
        .filter(|n| !before.contains(&n.id))
        .collect()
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

/// A `/clear` continues the same piece of work under a brand-new `session_id` (✅ M0: the old session ends with
/// reason `clear`, then a new session starts with source `clear`). The new session must keep the old one's task.
/// Window in which a `clear` start follows the `clear` end it continues.
pub const CLEAR_CONTINUITY_MS: u64 = 60_000;

/// One recorded `/clear` boundary of one session.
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

/// `/clear` handoffs: successor key → (predecessor key, the predecessor's `clear` end time).
///
/// Process starts in timestamp order and use log order to tell whether a same-millisecond end preceded a start.
/// A pair must be unique among unused ends and all starts in the same millisecond. Both sides use the saved
/// `/clear` records, so neither later session activity nor the current filesystem changes a pairing.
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

/// A session's claim as it stood at `at_ms`: its last explicit claim / release at or before then, otherwise what it
/// had inherited across its own `/clear` (read at that handoff's time, recursively).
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

/// Effective claims: explicit claims, plus claims inherited across `/clear`. Chains work (`/clear` twice).
/// The successor's own claim or release always wins; the inherited task is the predecessor's claim **as of the
/// handoff**, so releasing, reclaiming or resuming the predecessor later does not change the successor's task.
pub fn effective_claims(sessions: &[Session], ledger: &TaskLedger) -> HashMap<String, String> {
    let handoffs = clear_handoffs(sessions);
    let mut claims = ledger.claims.clone();
    for &key in handoffs.keys() {
        if let Some(task) = effective_claim(key, ledger, &handoffs) {
            claims.insert(key.to_owned(), task.to_owned());
        }
    }
    claims
}

/// Shared assignment rules for the board projection and checked task creation.
pub(crate) struct AssignmentLookup<'a> {
    ledger: &'a TaskLedger,
    task_index: HashMap<String, usize>,
    by_branch: HashMap<(&'a str, &'a str), (u64, usize)>,
}

impl<'a> AssignmentLookup<'a> {
    pub(crate) fn new(ledger: &'a TaskLedger) -> Self {
        // (repo_id, branch) → open task (most recent binding).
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

/// Build the snapshot.
pub fn build_board(
    sessions: &[Session],
    ledger: &TaskLedger,
    git: &dyn GitResolver,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> BoardSnapshot {
    let handoffs = clear_handoffs(sessions);
    let assignments = AssignmentLookup::new(ledger);
    let mut per_task: Vec<Vec<SessionView>> = vec![Vec::new(); ledger.tasks.len()];
    let mut unassigned = Vec::new();

    for s in sessions {
        let gi = git.resolve(&s.cwd);
        let state = effective_state(s, now_ms, cfg, interrupt_probe);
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
            ended: s.ended,
            half_done: half_done(s),
            title: session_title(s),
            intent: s.first_prompt.clone(),
            next_step: s.next_step.clone(),
            next_step_ms: s.next_step_ms,
            blocked_reason: if state == SessionState::NeedsInput {
                s.blocked_reason.clone()
            } else {
                None
            },
            last_error: s.last_error.clone(),
            started_ms: s.started_ms,
            last_event_ms: s.last_event_ms,
            resume_command: s.resume_command(),
            task_id: task.map(|t| t.id.clone()),
            assignment,
            notifiable,
        };
        match task_idx {
            Some(i) => per_task[i].push(view),
            None => unassigned.push(view),
        }
    }

    let mut tasks: Vec<TaskView> = ledger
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
                bindings: t.bindings.clone(),
                activity: t.activity.clone(),
                sessions,
            }
        })
        .collect();
    tasks.sort_by(|a, b| {
        a.rollup
            .cmp(&b.rollup)
            .then(b.updated_ms.cmp(&a.updated_ms))
    });
    unassigned.sort_by_key(|session| std::cmp::Reverse(session.last_event_ms));

    BoardSnapshot {
        now_ms,
        tasks,
        unassigned,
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
