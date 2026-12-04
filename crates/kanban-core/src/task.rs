//! Task layer (new direction): humans open tasks; agents call the CLI to claim / note / block / done.
//!
//! Storage: append-only `tasks.jsonl`, one [`TaskOp`] per line. Replaying it rebuilds every task and
//! the claim map — the same idea as `events.jsonl` (easy to test and debug; old data is never overwritten).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::BoardError;
use crate::paths::{TASKS_FILE, TASKS_LOCK_FILE};

pub const TASK_SCHEMA_VERSION: u32 = 1;
pub const TASK_ID_PREFIX: &str = "KAN-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOpKind {
    Create,
    Claim,
    Release,
    Note,
    Block,
    Unblock,
    Done,
    Reopen,
}

/// One line of `tasks.jsonl`. Fields are optional depending on the op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskOp {
    #[serde(default)]
    pub v: u32,
    pub ts_ms: u64,
    pub op: TaskOpKind,
    /// Task id (optional for release)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Session key that performed the op, "claude:<id>"; None when a human ran it from a terminal
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// create title, note body, or block reason
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// "agent" | "user"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl TaskOp {
    pub fn new(op: TaskOpKind, ts_ms: u64) -> Self {
        TaskOp {
            v: TASK_SCHEMA_VERSION,
            ts_ms,
            op,
            task: None,
            session: None,
            text: None,
            by: None,
            repo_id: None,
            worktree: None,
            branch: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Open,
    Blocked,
    Done,
}

/// (repo, branch) binding. Sessions on the same repo and branch are auto-assigned to this task.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Binding {
    pub repo_id: String,
    pub branch: String,
    pub bound_ms: u64,
}

/// Task activity (note, block, claim, …) for `show` and the UI timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskNote {
    pub ts_ms: u64,
    pub op: TaskOpKind,
    pub text: Option<String>,
    pub session: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub created_by: String,
    pub blocked_reason: Option<String>,
    pub done_ms: Option<u64>,
    pub bindings: Vec<Binding>,
    pub activity: Vec<TaskNote>,
}

/// Result of replaying the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskLedger {
    /// In creation order
    pub tasks: Vec<Task>,
    /// session key → task id (last claim wins)
    pub claims: HashMap<String, String>,
    /// Sessions that ran `release` after their last claim. An explicit release must stick: it also stops
    /// a `/clear` successor from inheriting a claim (see `board::effective_claims`).
    pub released: HashSet<String>,
    /// Per session, every explicit claim (`Some(task id)`) and release (`None`) with its time, in order. Lets a
    /// `/clear` handoff read the old session's claim as it was at the handoff, unaffected by later ops.
    pub history: HashMap<String, Vec<(u64, Option<String>)>>,
    pub bad_lines: u64,
}

impl TaskLedger {
    pub fn get(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }

    /// Next `KAN-n`.
    pub fn next_id(&self) -> String {
        let max = self
            .tasks
            .iter()
            .filter_map(|t| t.id.strip_prefix(TASK_ID_PREFIX)?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        format!("{TASK_ID_PREFIX}{}", max + 1)
    }
}

pub fn parse_task_ops(text: &str) -> (Vec<TaskOp>, u64) {
    let mut ops = Vec::new();
    let mut bad = 0;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match serde_json::from_str::<TaskOp>(t) {
            Ok(op) => ops.push(op),
            Err(_) => bad += 1,
        }
    }
    (ops, bad)
}

/// Replay ops (file order is time order: the CLI appends under the lock).
pub fn fold_tasks(ops: &[TaskOp]) -> TaskLedger {
    let mut ledger = TaskLedger::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    for op in ops {
        let key = op.task.as_deref().map(|t| t.to_ascii_uppercase());
        if op.op == TaskOpKind::Create {
            let (Some(id), Some(k)) = (op.task.clone(), key) else {
                continue;
            };
            if index.contains_key(&k) {
                continue; // Duplicate create: the first one wins
            }
            let mut task = Task {
                id,
                title: op.text.clone().unwrap_or_default(),
                status: TaskStatus::Open,
                created_ms: op.ts_ms,
                updated_ms: op.ts_ms,
                created_by: op.by.clone().unwrap_or_else(|| "user".into()),
                blocked_reason: None,
                done_ms: None,
                bindings: Vec::new(),
                activity: Vec::new(),
            };
            add_binding(&mut task, op);
            index.insert(k, ledger.tasks.len());
            ledger.tasks.push(task);
            continue;
        }
        if op.op == TaskOpKind::Release {
            if let Some(s) = &op.session {
                ledger.claims.remove(s);
                ledger.released.insert(s.clone());
                ledger
                    .history
                    .entry(s.clone())
                    .or_default()
                    .push((op.ts_ms, None));
            }
            continue;
        }
        let Some(i) = key.and_then(|k| index.get(&k).copied()) else {
            continue;
        };
        let task = &mut ledger.tasks[i];
        task.updated_ms = task.updated_ms.max(op.ts_ms);
        match op.op {
            TaskOpKind::Claim => {
                if let Some(s) = &op.session {
                    ledger.claims.insert(s.clone(), task.id.clone());
                    ledger.released.remove(s);
                    ledger
                        .history
                        .entry(s.clone())
                        .or_default()
                        .push((op.ts_ms, Some(task.id.clone())));
                }
                add_binding(task, op);
            }
            TaskOpKind::Note => {}
            TaskOpKind::Block => {
                if task.status != TaskStatus::Done {
                    task.status = TaskStatus::Blocked;
                }
                task.blocked_reason = op.text.clone();
            }
            TaskOpKind::Unblock => {
                if task.status == TaskStatus::Blocked {
                    task.status = TaskStatus::Open;
                }
                task.blocked_reason = None;
            }
            TaskOpKind::Done => {
                task.status = TaskStatus::Done;
                task.blocked_reason = None;
                task.done_ms = Some(op.ts_ms);
            }
            TaskOpKind::Reopen => {
                task.status = TaskStatus::Open;
                task.done_ms = None;
            }
            TaskOpKind::Create | TaskOpKind::Release => unreachable!(),
        }
        task.activity.push(TaskNote {
            ts_ms: op.ts_ms,
            op: op.op,
            text: op.text.clone(),
            session: op.session.clone(),
        });
    }
    ledger
}

fn add_binding(task: &mut Task, op: &TaskOp) {
    let (Some(repo), Some(branch)) = (&op.repo_id, &op.branch) else {
        return;
    };
    if crate::git::is_default_branch(branch) {
        return;
    }
    if !task
        .bindings
        .iter()
        .any(|b| &b.repo_id == repo && &b.branch == branch)
    {
        task.bindings.push(Binding {
            repo_id: repo.clone(),
            branch: branch.clone(),
            bound_ms: op.ts_ms,
        });
    }
}

/// Read/write `tasks.jsonl`. Every write takes `tasks.lock` (O_EXCL create as a lock; std only).
#[derive(Debug, Clone)]
pub struct TaskStore {
    dir: PathBuf,
}

impl TaskStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        TaskStore { dir: dir.into() }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(TASKS_FILE)
    }

    pub fn load_ops(&self) -> Result<(Vec<TaskOp>, u64), BoardError> {
        match std::fs::read(self.path()) {
            Ok(b) => Ok(parse_task_ops(&String::from_utf8_lossy(&b))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Vec::new(), 0)),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load(&self) -> Result<TaskLedger, BoardError> {
        let (ops, bad) = self.load_ops()?;
        let mut l = fold_tasks(&ops);
        l.bad_lines = bad;
        Ok(l)
    }

    /// Under the lock, read current state, let `f` decide which ops to append, then append. Returns `f`'s result.
    pub fn transact<T>(
        &self,
        f: impl FnOnce(&TaskLedger) -> Result<(Vec<TaskOp>, T), BoardError>,
    ) -> Result<T, BoardError> {
        std::fs::create_dir_all(&self.dir)?;
        let _lock = FileLock::acquire(&self.dir.join(TASKS_LOCK_FILE))?;
        let ledger = self.load()?;
        let (ops, out) = f(&ledger)?;
        if !ops.is_empty() {
            let mut buf = String::new();
            for op in &ops {
                buf.push_str(
                    &serde_json::to_string(op).map_err(|e| BoardError::Invalid(e.to_string()))?,
                );
                buf.push('\n');
            }
            let mut file = open_append(&self.path())?;
            file.write_all(buf.as_bytes())?;
        }
        Ok(out)
    }
}

/// Open for append; new files are mode 0600 (DESIGN §11 privacy).
pub fn open_append(path: &Path) -> io::Result<std::fs::File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

struct FileLock {
    path: PathBuf,
}

impl FileLock {
    fn acquire(path: &Path) -> Result<FileLock, BoardError> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(FileLock {
                        path: path.to_path_buf(),
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    // A lock older than 10 seconds is treated as stale (process was killed)
                    let stale = std::fs::metadata(path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| SystemTime::now().duration_since(t).ok())
                        .map(|age| age > Duration::from_secs(10))
                        .unwrap_or(false);
                    if stale {
                        let _ = std::fs::remove_file(path);
                        continue;
                    }
                    if Instant::now() > deadline {
                        return Err(BoardError::Io(format!(
                            "could not acquire lock: {}",
                            path.display()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
