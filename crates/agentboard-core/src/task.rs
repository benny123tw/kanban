//! 任務層（新方向）：使用者開任務、agent 用 CLI claim／note／block／done。
//!
//! 儲存：`tasks.jsonl`，append-only，每行一個 [`TaskOp`]。重播即可得到所有任務與
//! claim 對照表，跟 `events.jsonl` 同一套思路（容易測、容易除錯、不會寫壞舊資料）。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::BoardError;
use crate::paths::{TASKS_FILE, TASKS_LOCK_FILE};

pub const TASK_SCHEMA_VERSION: u32 = 1;
pub const TASK_ID_PREFIX: &str = "AB-";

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

/// `tasks.jsonl` 的一行。欄位依 op 不同而選填。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskOp {
    #[serde(default)]
    pub v: u32,
    pub ts_ms: u64,
    pub op: TaskOpKind,
    /// 任務 id（release 可以沒有）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// 執行的 session 鍵 "claude:<id>"；人從終端機下指令時為 None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// create 的標題、note 內文、block 理由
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

/// 任務綁定的 (repo, branch)。同 repo 同 branch 的 session 自動歸到這個任務。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Binding {
    pub repo_id: String,
    pub branch: String,
    pub bound_ms: u64,
}

/// 任務的活動紀錄（note、block、claim…），給 `show` 和 UI 時間軸用。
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

/// 重播結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskLedger {
    /// 依建立順序
    pub tasks: Vec<Task>,
    /// session 鍵 → 任務 id（最後一次 claim 為準）
    pub claims: HashMap<String, String>,
    pub bad_lines: u64,
}

impl TaskLedger {
    pub fn get(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }

    /// 下一個 `AB-n`。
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

/// 重播 ops（檔案順序即時間順序：CLI 在鎖內 append）。
pub fn fold_tasks(ops: &[TaskOp]) -> TaskLedger {
    let mut ledger = TaskLedger::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    for op in ops {
        let key = op.task.as_deref().map(|t| t.to_ascii_uppercase());
        if op.op == TaskOpKind::Create {
            let (Some(id), Some(k)) = (op.task.clone(), key) else { continue };
            if index.contains_key(&k) {
                continue; // 重複建立：第一個為準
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
            }
            continue;
        }
        let Some(i) = key.and_then(|k| index.get(&k).copied()) else { continue };
        let task = &mut ledger.tasks[i];
        task.updated_ms = task.updated_ms.max(op.ts_ms);
        match op.op {
            TaskOpKind::Claim => {
                if let Some(s) = &op.session {
                    ledger.claims.insert(s.clone(), task.id.clone());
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
    let (Some(repo), Some(branch)) = (&op.repo_id, &op.branch) else { return };
    if crate::git::is_default_branch(branch) {
        return;
    }
    if !task.bindings.iter().any(|b| &b.repo_id == repo && &b.branch == branch) {
        task.bindings.push(Binding { repo_id: repo.clone(), branch: branch.clone(), bound_ms: op.ts_ms });
    }
}

/// `tasks.jsonl` 的讀寫。所有寫入都拿 `tasks.lock`（O_EXCL 建檔當鎖，標準庫即可）。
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

    /// 在鎖內讀出目前狀態、用 `f` 決定要寫哪些 op、append。回傳 `f` 的結果。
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
                buf.push_str(&serde_json::to_string(op).map_err(|e| BoardError::Invalid(e.to_string()))?);
                buf.push('\n');
            }
            let mut file = open_append(&self.path())?;
            file.write_all(buf.as_bytes())?;
        }
        Ok(out)
    }
}

/// 以 append 開檔，新檔權限 0600（DESIGN §11 隱私）。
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
                    return Ok(FileLock { path: path.to_path_buf() });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    // 超過 10 秒的鎖視為殘留（程序被殺）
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
                        return Err(BoardError::Io(format!("拿不到鎖：{}", path.display())));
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
