//! Board snapshot: sessions + tasks → sessions under each task, the unassigned list, and notifiable items.
//!
//! Assignment rules (highest priority first):
//! 1. The task this session last explicitly `claim`ed. A session that starts with `source: "clear"` inherits the
//!    claim of the session that was just closed by `/clear` (same agent, same worktree), unless it released it.
//! 2. The session's (repo, branch) matches an open task binding (most recent binding wins)
//! 3. Unassigned: shown collapsed, **never notifies**

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::git::GitResolver;
use crate::schema::trunc_chars;
use crate::session::{effective_state, half_done, Session, SessionState, StateConfig};
use crate::task::{Binding, Task, TaskLedger, TaskNote, TaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignment {
    /// The agent ran `kan claim`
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
        self.tasks.iter().flat_map(|t| t.sessions.iter()).chain(self.unassigned.iter())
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
pub fn new_notifications(prev: Option<&BoardSnapshot>, next: &BoardSnapshot) -> Vec<BoardNotification> {
    let before: std::collections::HashSet<String> = prev
        .map(|p| p.notifications().into_iter().map(|n| n.id).collect())
        .unwrap_or_default();
    next.notifications().into_iter().filter(|n| !before.contains(&n.id)).collect()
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
    if base.is_empty() { "(untitled)".into() } else { format!("({base})") }
}

/// A `/clear` continues the same piece of work under a brand-new `session_id` (✅ M0: the old session ends with
/// reason `clear`, then a new session starts with source `clear`). The new session must keep the old one's task.
/// Window in which a `clear` start follows the `clear` end it continues.
pub const CLEAR_CONTINUITY_MS: u64 = 60_000;

/// Effective claims: explicit claims, plus claims inherited across `/clear`. Chains work (`/clear` twice).
pub fn effective_claims(
    sessions: &[Session],
    ledger: &TaskLedger,
    git: &dyn GitResolver,
) -> HashMap<String, String> {
    let place: HashMap<&str, String> = sessions
        .iter()
        .map(|s| {
            let p = git.resolve(&s.cwd).map(|g| g.worktree).unwrap_or_else(|| s.cwd.trim_end_matches('/').to_string());
            (s.key.as_str(), p)
        })
        .collect();
    let mut order: Vec<&Session> = sessions.iter().collect();
    order.sort_by_key(|s| s.started_ms);
    let mut eff: HashMap<String, String> = ledger.claims.clone();
    for s in order {
        if eff.contains_key(&s.key)
            || ledger.released.contains(&s.key)
            || s.start_source.as_deref() != Some("clear")
        {
            continue;
        }
        let pred = sessions
            .iter()
            .filter(|p| {
                p.key != s.key
                    && p.agent == s.agent
                    && p.ended
                    && p.end_reason.as_deref() == Some("clear")
                    && place.get(p.key.as_str()) == place.get(s.key.as_str())
                    && p.ended_ms.is_some_and(|e| {
                        e <= s.started_ms + CLEAR_CONTINUITY_MS && s.started_ms <= e + CLEAR_CONTINUITY_MS
                    })
            })
            .max_by_key(|p| p.ended_ms);
        if let Some(task) = pred.and_then(|p| eff.get(&p.key)).cloned() {
            eff.insert(s.key.clone(), task);
        }
    }
    eff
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
    // (repo_id, branch) → open task (most recent binding)
    let mut by_branch: HashMap<(String, String), (u64, usize)> = HashMap::new();
    for (i, t) in ledger.tasks.iter().enumerate() {
        if t.status == TaskStatus::Done {
            continue;
        }
        for b in &t.bindings {
            let k = (b.repo_id.clone(), b.branch.clone());
            let better = by_branch.get(&k).map(|(ms, _)| b.bound_ms >= *ms).unwrap_or(true);
            if better {
                by_branch.insert(k, (b.bound_ms, i));
            }
        }
    }
    let task_index: HashMap<String, usize> = ledger
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.to_ascii_uppercase(), i))
        .collect();

    let claims = effective_claims(sessions, ledger, git);
    let mut per_task: Vec<Vec<SessionView>> = vec![Vec::new(); ledger.tasks.len()];
    let mut unassigned = Vec::new();

    for s in sessions {
        let gi = git.resolve(&s.cwd);
        let state = effective_state(s, now_ms, cfg, interrupt_probe);
        let claimed = claims
            .get(&s.key)
            .and_then(|id| task_index.get(&id.to_ascii_uppercase()).copied());
        let (task_idx, assignment) = match claimed {
            Some(i) => (Some(i), Assignment::Claimed),
            None => {
                let hit = gi.as_ref().and_then(|g| {
                    let br = g.branch.clone()?;
                    by_branch.get(&(g.repo_id.clone(), br)).map(|(_, i)| *i)
                });
                match hit {
                    Some(i) => (Some(i), Assignment::Branch),
                    None => (None, Assignment::Unassigned),
                }
            }
        };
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
            blocked_reason: if state == SessionState::NeedsInput { s.blocked_reason.clone() } else { None },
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
            let updated_ms = sessions.iter().map(|s| s.last_event_ms).fold(t.updated_ms, u64::max);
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
    tasks.sort_by(|a, b| a.rollup.cmp(&b.rollup).then(b.updated_ms.cmp(&a.updated_ms)));
    unassigned.sort_by_key(|session| std::cmp::Reverse(session.last_event_ms));

    BoardSnapshot { now_ms, tasks, unassigned, bad_event_lines: 0, bad_task_lines: ledger.bad_lines }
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
