//! AgentBoard 核心（不含 UI）。
//!
//! 設計重點：
//! - `events.jsonl`（hook 寫）+ `tasks.jsonl`（CLI 寫）兩個 append-only log 是唯一真相來源；
//!   快照是純函式 `build_board(fold(events), fold(task_ops))`。
//! - 對外型別都是「純資料」（String／u64／bool／Option／Vec／enum），沒有 lifetime，
//!   之後加 UniFFI 時只要補 derive。目前**尚未**加 UniFFI（依指示）。

pub mod board;
pub mod error;
pub mod git;
pub mod paths;
pub mod reader;
pub mod resolve;
pub mod schema;
pub mod session;
pub mod task;

pub use board::{
    build_board, new_notifications, Assignment, BoardSnapshot, BoardNotification, NotificationKind,
    SessionView, TaskRollup, TaskView,
};
pub use error::BoardError;
pub use git::{CommandGitResolver, GitInfo, GitResolver, NoGit, StaticGitResolver};
pub use schema::{Agent, Event, Kind};
pub use session::{SessionState, StateConfig};
pub use task::{Task, TaskOp, TaskOpKind, TaskStatus, TaskStore};

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 對外的主要入口（之後對應 UniFFI 的 `Board` object；方法都是 `&self`）。
#[derive(Debug, Clone)]
pub struct AgentBoard {
    dir: PathBuf,
    cfg: StateConfig,
}

/// claim 的目標。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimTarget {
    Existing(String),
    New(String),
}

impl AgentBoard {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        AgentBoard { dir: dir.into(), cfg: StateConfig::default() }
    }

    /// `AGENTBOARD_HOME` → 平台預設。
    pub fn open_default() -> Self {
        Self::open(paths::data_dir())
    }

    pub fn with_config(mut self, cfg: StateConfig) -> Self {
        self.cfg = cfg;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn store(&self) -> TaskStore {
        TaskStore::new(&self.dir)
    }

    /// 用真的 git 與 Claude transcript 偵測。
    pub fn snapshot(&self, now_ms: u64) -> Result<BoardSnapshot, BoardError> {
        self.snapshot_with(now_ms, &CommandGitResolver::new(), &session::claude_transcript_shows_interrupt)
    }

    pub fn snapshot_with(
        &self,
        now_ms: u64,
        git: &dyn GitResolver,
        interrupt_probe: &dyn Fn(&str) -> bool,
    ) -> Result<BoardSnapshot, BoardError> {
        let parsed = reader::read_all_events(&self.dir)?;
        let sessions = session::fold_sessions(&parsed.events);
        let ledger = self.store().load()?;
        let mut snap = build_board(&sessions, &ledger, git, now_ms, &self.cfg, interrupt_probe);
        snap.bad_event_lines = parsed.bad_lines;
        Ok(snap)
    }

    /// 使用者開任務。回傳新 id。
    pub fn create_task(
        &self,
        title: &str,
        by: &str,
        binding: Option<&GitInfo>,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(BoardError::Invalid("任務標題不能是空的".into()));
        }
        self.store().transact(|ledger| {
            let id = ledger.next_id();
            let mut op = TaskOp::new(TaskOpKind::Create, now_ms);
            op.task = Some(id.clone());
            op.text = Some(title.to_string());
            op.by = Some(by.to_string());
            set_git(&mut op, binding);
            Ok((vec![op], id))
        })
    }

    /// session 認領任務。`git` 是該 session 的 worktree（用來綁 branch）。
    pub fn claim(
        &self,
        session_key: &str,
        target: ClaimTarget,
        git: Option<&GitInfo>,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        self.store().transact(|ledger| {
            let mut ops = Vec::new();
            let id = match &target {
                ClaimTarget::Existing(id) => ledger
                    .get(id)
                    .map(|t| t.id.clone())
                    .ok_or_else(|| BoardError::NotFound(format!("任務 {id}（要新開請用 claim --new \"標題\"）")))?,
                ClaimTarget::New(title) => {
                    let title = title.trim();
                    if title.is_empty() {
                        return Err(BoardError::Invalid("任務標題不能是空的".into()));
                    }
                    let id = ledger.next_id();
                    let mut c = TaskOp::new(TaskOpKind::Create, now_ms);
                    c.task = Some(id.clone());
                    c.text = Some(title.to_string());
                    c.by = Some("agent".into());
                    c.session = Some(session_key.to_string());
                    ops.push(c);
                    id
                }
            };
            let mut op = TaskOp::new(TaskOpKind::Claim, now_ms);
            op.task = Some(id.clone());
            op.session = Some(session_key.to_string());
            op.by = Some("agent".into());
            set_git(&mut op, git);
            ops.push(op);
            Ok((ops, id))
        })
    }

    /// 取消 session 的 claim（之後回到 branch 規則或未指派）。
    pub fn release(&self, session_key: &str, now_ms: u64) -> Result<(), BoardError> {
        self.store().transact(|_| {
            let mut op = TaskOp::new(TaskOpKind::Release, now_ms);
            op.session = Some(session_key.to_string());
            Ok((vec![op], ()))
        })
    }

    /// note／block／unblock／done／reopen 共用。
    pub fn task_op(
        &self,
        kind: TaskOpKind,
        task_id: &str,
        text: Option<&str>,
        session_key: Option<&str>,
        by: &str,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        if matches!(kind, TaskOpKind::Create | TaskOpKind::Claim | TaskOpKind::Release) {
            return Err(BoardError::Invalid("請用 create_task／claim／release".into()));
        }
        if matches!(kind, TaskOpKind::Note | TaskOpKind::Block)
            && text.map(|t| t.trim().is_empty()).unwrap_or(true)
        {
            return Err(BoardError::Invalid("內容不能是空的".into()));
        }
        self.store().transact(|ledger| {
            let t = ledger.get(task_id).ok_or_else(|| BoardError::NotFound(format!("任務 {task_id}")))?;
            let mut op = TaskOp::new(kind, now_ms);
            op.task = Some(t.id.clone());
            op.text = text.map(|s| s.trim().to_string());
            op.session = session_key.map(str::to_string);
            op.by = Some(by.to_string());
            Ok((vec![op], t.id.clone()))
        })
    }
}

fn set_git(op: &mut TaskOp, g: Option<&GitInfo>) {
    if let Some(g) = g {
        op.repo_id = Some(g.repo_id.clone());
        op.worktree = Some(g.worktree.clone());
        op.branch = g.branch.clone();
    }
}
