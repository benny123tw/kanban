use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::error::BoardError;
use crate::issues::IssueKey;
use crate::lock::FileLock;
use crate::paths::{TASKS_FILE, TASKS_LOCK_FILE};
use crate::pulls::PullKey;

const TASK_SCHEMA_VERSION: u32 = 1;
pub const TASK_ID_PREFIX: &str = "KAN-";
pub const BY_AUTO: &str = "auto";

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskOp {
    #[serde(default)]
    pub v: u32,
    pub ts_ms: u64,
    pub op: TaskOpKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// "agent" | "user" | [`BY_AUTO`]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<IssueKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<PullKey>,
    /// On `done`: each worktree that had changes that were not committed
    #[serde(
        default,
        deserialize_with = "lenient_records",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub uncommitted: Vec<UncommittedRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UncommittedRecord {
    pub worktree: String,
    /// Empty when a later version recorded none
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub files: u32,
    /// The commit that HEAD named, so that a commit after the `done` ends the warning
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

/// An entry that this version cannot read is left out, so that the `done` of a later version still counts.
fn lenient_records<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<UncommittedRecord>, D::Error> {
    let serde_json::Value::Array(entries) = serde_json::Value::deserialize(deserializer)? else {
        return Ok(Vec::new());
    };
    Ok(entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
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
            until_ms: None,
            project: None,
            issue: None,
            pull: None,
            uncommitted: Vec::new(),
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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Binding {
    pub repo_id: String,
    pub branch: String,
    pub bound_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskNote {
    pub ts_ms: u64,
    pub op: TaskOpKind,
    pub text: Option<String>,
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<IssueKey>,
    #[serde(
        default,
        deserialize_with = "lenient_records",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub uncommitted: Vec<UncommittedRecord>,
    #[serde(skip)]
    pub by: Option<String>,
}

impl TaskNote {
    fn of(op: &TaskOp) -> Self {
        Self {
            ts_ms: op.ts_ms,
            op: op.op,
            text: op.text.clone(),
            session: op.session.clone(),
            issue: op.issue.clone(),
            uncommitted: op.uncommitted.clone(),
            by: op.by.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEdit {
    pub text: String,
    pub ts_ms: u64,
    pub session: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub blocked_reason: Option<String>,
    pub done_ms: Option<u64>,
    pub archived_ms: Option<u64>,
    pub archived_by: Option<String>,
    pub bindings: Vec<Binding>,
    pub repo_ids: Vec<String>,
    pub project: Option<String>,
    pub issue: Option<IssueKey>,
    pub declined_issues: Vec<IssueKey>,
    /// Each in one of the two at most: the last `add_pull` or `decline_pull` decides.
    pub added_pulls: Vec<PullKey>,
    pub declined_pulls: Vec<PullKey>,
    /// When each of `added_pulls` was added
    #[serde(skip)]
    pub pulls_added_ms: HashMap<PullKey, u64>,
    pub creation: TaskNote,
    pub activity: Vec<TaskNote>,
    pub intent_edit: Option<TaskEdit>,
    pub next_step_edit: Option<TaskEdit>,
    pub pinned: bool,
    /// Stays set after that time has passed.
    pub snooze_until_ms: Option<u64>,
    /// What the last `done` recorded, until the task is reopened
    pub uncommitted: Vec<UncommittedRecord>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskLedger {
    pub tasks: Vec<Task>,
    pub claims: HashMap<String, String>,
    /// An explicit release must stick: it also stops a `/clear` successor from inheriting a claim.
    pub released: HashSet<String>,
    /// Each claim (`Some(task id)`) and release (`None`) with its time, so that a `/clear` handoff can read the old
    /// session's claim as it was at the handoff.
    pub history: HashMap<String, Vec<(u64, Option<String>)>>,
    pub dismissed: HashSet<String>,
    pub bad_lines: u64,
}

impl TaskLedger {
    pub fn get(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }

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

impl Task {
    pub(crate) fn snoozed_until(&self, now_ms: u64) -> Option<u64> {
        self.snooze_until_ms.filter(|until| *until > now_ms)
    }

    pub(crate) fn snooze_ended(&self, now_ms: u64) -> Option<u64> {
        self.snooze_until_ms.filter(|until| *until <= now_ms)
    }

    pub(crate) fn can_archive(&self) -> bool {
        self.status == TaskStatus::Done && self.archived_ms.is_none()
    }

    pub(crate) fn finished_before(&self, cutoff_ms: u64) -> bool {
        self.can_archive()
            && self.done_ms.is_some_and(|done_ms| done_ms < cutoff_ms)
            && !self.unarchived_since_done()
    }

    fn answer_pull(&mut self, key: &PullKey, added: bool, ts_ms: u64) {
        self.added_pulls.retain(|added| added != key);
        self.declined_pulls.retain(|declined| declined != key);
        self.pulls_added_ms.remove(key);
        match added {
            true => {
                self.added_pulls.push(key.clone());
                self.pulls_added_ms.insert(key.clone(), ts_ms);
            }
            false => self.declined_pulls.push(key.clone()),
        }
    }

    fn unarchived_since_done(&self) -> bool {
        self.activity
            .iter()
            .rev()
            .take_while(|note| note.op != TaskOpKind::Done)
            .any(|note| note.op == TaskOpKind::Unarchive)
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

/// File order is time order, because every writer appends under the lock.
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
                continue;
            }
            let mut task = Task {
                id,
                title: op.text.clone().unwrap_or_default(),
                status: TaskStatus::Open,
                created_ms: op.ts_ms,
                updated_ms: op.ts_ms,
                blocked_reason: None,
                done_ms: None,
                archived_ms: None,
                archived_by: None,
                bindings: Vec::new(),
                repo_ids: Vec::new(),
                project: op.project.clone(),
                issue: None,
                declined_issues: Vec::new(),
                added_pulls: Vec::new(),
                declined_pulls: Vec::new(),
                pulls_added_ms: HashMap::new(),
                creation: TaskNote::of(op),
                activity: Vec::new(),
                intent_edit: None,
                next_step_edit: None,
                pinned: false,
                snooze_until_ms: None,
                uncommitted: Vec::new(),
            };
            record_git(&mut task, op);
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
        if matches!(op.op, TaskOpKind::Dismiss | TaskOpKind::Undismiss) {
            if let Some(s) = &op.session {
                if op.op == TaskOpKind::Dismiss {
                    ledger.dismissed.insert(s.clone());
                } else {
                    ledger.dismissed.remove(s);
                }
            }
            continue;
        }
        let Some(i) = key.and_then(|k| index.get(&k).copied()) else {
            continue;
        };
        let task = &mut ledger.tasks[i];
        if op.op == TaskOpKind::Archive && !task.can_archive()
            || op.op == TaskOpKind::Link && op.issue.is_none()
        {
            continue;
        }
        let unfinished = task.status != TaskStatus::Done;
        match op.op {
            TaskOpKind::Pin => {
                task.pinned = unfinished;
                continue;
            }
            TaskOpKind::Unpin => {
                task.pinned = false;
                continue;
            }
            TaskOpKind::Snooze => {
                task.snooze_until_ms = op.until_ms.filter(|_| unfinished);
                continue;
            }
            TaskOpKind::Unsnooze => {
                task.snooze_until_ms = None;
                continue;
            }
            TaskOpKind::Decline => {
                task.declined_issues.extend(op.issue.clone());
                continue;
            }
            TaskOpKind::AddPull | TaskOpKind::DeclinePull => {
                if let Some(key) = &op.pull {
                    task.answer_pull(key, op.op == TaskOpKind::AddPull, op.ts_ms);
                }
                continue;
            }
            TaskOpKind::Claim => {
                if let Some(s) = &op.session {
                    ledger.claims.insert(s.clone(), task.id.clone());
                    ledger.released.remove(s);
                    ledger.dismissed.remove(s);
                    ledger
                        .history
                        .entry(s.clone())
                        .or_default()
                        .push((op.ts_ms, Some(task.id.clone())));
                }
                record_git(task, op);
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
                task.pinned = false;
                task.snooze_until_ms = None;
                task.uncommitted.clone_from(&op.uncommitted);
            }
            TaskOpKind::Reopen => {
                task.status = TaskStatus::Open;
                task.done_ms = None;
                task.uncommitted.clear();
                task.archived_ms = None;
                task.archived_by = None;
            }
            TaskOpKind::Archive => {
                task.archived_ms = Some(op.ts_ms);
                task.archived_by = op.by.clone();
            }
            TaskOpKind::Unarchive => {
                task.archived_ms = None;
                task.archived_by = None;
            }
            TaskOpKind::Intent => task.intent_edit = task_edit(op),
            TaskOpKind::NextStep => task.next_step_edit = task_edit(op),
            TaskOpKind::Link => task.issue.clone_from(&op.issue),
            TaskOpKind::Unlink => {
                task.issue = None;
                task.declined_issues.extend(op.issue.clone());
            }
            TaskOpKind::Create
            | TaskOpKind::Release
            | TaskOpKind::Dismiss
            | TaskOpKind::Undismiss => unreachable!(),
        }
        task.updated_ms = task.updated_ms.max(op.ts_ms);
        task.activity.push(TaskNote::of(op));
    }
    ledger
}

fn task_edit(op: &TaskOp) -> Option<TaskEdit> {
    let text = op
        .text
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())?;
    Some(TaskEdit {
        text: text.to_owned(),
        ts_ms: op.ts_ms,
        session: op.session.clone(),
    })
}

fn record_git(task: &mut Task, op: &TaskOp) {
    if let Some(repo) = op.repo_id.as_ref().filter(|r| !task.repo_ids.contains(r)) {
        task.repo_ids.push(repo.clone());
    }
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
        let log = read_task_log(&self.path())?;
        Ok(parse_task_ops(&String::from_utf8_lossy(&log)))
    }

    pub fn load(&self) -> Result<TaskLedger, BoardError> {
        Ok(replay_task_log(&read_task_log(&self.path())?))
    }

    pub fn transact<T>(
        &self,
        f: impl FnOnce(&TaskLedger) -> Result<(Vec<TaskOp>, T), BoardError>,
    ) -> Result<T, BoardError> {
        std::fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(TASKS_LOCK_FILE))?;
        self.append_locked(f)
    }

    pub fn transact_existing<T>(
        &self,
        f: impl FnOnce(&TaskLedger) -> Result<(Vec<TaskOp>, T), BoardError>,
    ) -> Result<Option<T>, BoardError> {
        let _lock = match FileLock::acquire(&self.dir.join(TASKS_LOCK_FILE)) {
            Ok(lock) => lock,
            Err(BoardError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(None)
            }
            Err(error) => return Err(error),
        };
        self.append_locked(f).map(Some)
    }

    fn append_locked<T>(
        &self,
        f: impl FnOnce(&TaskLedger) -> Result<(Vec<TaskOp>, T), BoardError>,
    ) -> Result<T, BoardError> {
        let path = self.path();
        let (ledger, needs_separator) = {
            let log = read_task_log(&path)?;
            let needs_separator = !log.is_empty() && !log.ends_with(b"\n");
            (replay_task_log(&log), needs_separator)
        };
        let (ops, out) = f(&ledger)?;
        if !ops.is_empty() {
            let mut buf = String::new();
            if needs_separator {
                // Keep an unterminated line separate from the first new operation.
                buf.push('\n');
            }
            for op in &ops {
                buf.push_str(
                    &serde_json::to_string(op).map_err(|e| BoardError::Invalid(e.to_string()))?,
                );
                buf.push('\n');
            }
            let mut file = open_append(&path).map_err(|source| BoardError::io(&path, source))?;
            file.write_all(buf.as_bytes())
                .map_err(|source| BoardError::io(path, source))?;
        }
        Ok(out)
    }
}

fn read_task_log(path: &Path) -> Result<Vec<u8>, BoardError> {
    match std::fs::read(path) {
        Ok(log) => Ok(log),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

fn replay_task_log(log: &[u8]) -> TaskLedger {
    let (ops, bad_lines) = parse_task_ops(&String::from_utf8_lossy(log));
    let mut ledger = fold_tasks(&ops);
    ledger.bad_lines = bad_lines;
    ledger
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kanban;
    use std::time::SystemTime;

    #[test]
    fn task_writes_survive_a_log_without_a_final_newline() {
        for (tail, expected_id, bad_lines) in [
            (
                r#"{"v":1,"ts_ms":1,"op":"create","task":"KAN-1","text":"old task"}"#,
                "KAN-2",
                0,
            ),
            (r#"{"v":1,"ts_ms":1,"op":"cre"#, "KAN-1", 1),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let board = Kanban::open(dir.path());
            std::fs::write(board.store().path(), tail).unwrap();

            let id = board
                .create_task("new task", "user", None, None, 2)
                .unwrap();
            assert_eq!(id, expected_id);
            let ledger = board.store().load().unwrap();
            assert_eq!(ledger.get(&id).unwrap().title, "new task");
            assert_eq!(ledger.bad_lines, bad_lines);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_lock_that_cannot_be_removed_reports_the_io_failure() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(TASKS_LOCK_FILE);
        std::fs::create_dir(&lock_path).unwrap();
        std::fs::File::open(&lock_path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let original = std::fs::remove_file(&lock_path).unwrap_err();

        let error = Kanban::open(dir.path())
            .create_task("new task", "user", None, None, 1)
            .unwrap_err();

        assert!(matches!(error, BoardError::Io { path, source }
            if path == lock_path && source.raw_os_error() == original.raw_os_error()));
        assert!(!dir.path().join(TASKS_FILE).exists());
    }
}
