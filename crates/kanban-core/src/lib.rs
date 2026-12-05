//! kanban core (no UI).
//!
//! Design notes:
//! - Two append-only logs are the source of truth: `events.jsonl` (written by the hook) and `tasks.jsonl` (written by the CLI);
//!   the snapshot is the pure function `build_board(fold(events), fold(task_ops))`.
//! - Snapshots use owned data for the planned UniFFI adapter. Rust callers can borrow command input.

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
    build_board, new_notifications, Assignment, BoardNotification, BoardSnapshot, NotificationKind,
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
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Main public entry point (later maps to the UniFFI `Board` object; methods are all `&self`).
#[derive(Debug, Clone)]
pub struct Kanban {
    dir: PathBuf,
    cfg: StateConfig,
}

/// Target of a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimTarget {
    Existing(String),
    New(String),
}

/// An update to an existing task. Notes and blocks require text.
#[derive(Debug, Clone, Copy)]
pub enum TaskCommand<'a> {
    Note(&'a str),
    Block(&'a str),
    Unblock,
    Done,
    Reopen,
}

impl TaskCommand<'_> {
    /// The operation written to the task log.
    pub fn kind(self) -> TaskOpKind {
        match self {
            Self::Note(_) => TaskOpKind::Note,
            Self::Block(_) => TaskOpKind::Block,
            Self::Unblock => TaskOpKind::Unblock,
            Self::Done => TaskOpKind::Done,
            Self::Reopen => TaskOpKind::Reopen,
        }
    }
}

impl Kanban {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Kanban {
            dir: dir.into(),
            cfg: StateConfig::default(),
        }
    }

    /// `KANBAN_HOME`, else the platform default.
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

    /// Uses real git and the Claude transcript probe.
    pub fn snapshot(&self, now_ms: u64) -> Result<BoardSnapshot, BoardError> {
        self.snapshot_with(
            now_ms,
            &CommandGitResolver::new(),
            &session::claude_transcript_shows_interrupt,
        )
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

    /// Create a task (human). Returns the new id.
    pub fn create_task(
        &self,
        title: &str,
        by: &str,
        binding: Option<&GitInfo>,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(BoardError::Invalid("task title must not be empty".into()));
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

    /// Session claims a task. `git` is that session's worktree (used to bind the branch).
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
                ClaimTarget::Existing(id) => {
                    ledger.get(id).map(|t| t.id.clone()).ok_or_else(|| {
                        BoardError::NotFound(format!(
                            "task {id} (use claim --new \"title\" to create one)"
                        ))
                    })?
                }
                ClaimTarget::New(title) => {
                    let title = title.trim();
                    if title.is_empty() {
                        return Err(BoardError::Invalid("task title must not be empty".into()));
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

    /// Drop the session's claim (falls back to the branch rule or unassigned).
    pub fn release(&self, session_key: &str, now_ms: u64) -> Result<(), BoardError> {
        self.store().transact(|_| {
            let mut op = TaskOp::new(TaskOpKind::Release, now_ms);
            op.session = Some(session_key.to_string());
            Ok((vec![op], ()))
        })
    }

    /// Update an existing task. Returns its canonical ID.
    pub fn task_op(
        &self,
        command: TaskCommand<'_>,
        task_id: &str,
        session_key: Option<&str>,
        by: &str,
        now_ms: u64,
    ) -> Result<String, BoardError> {
        let text = match command {
            TaskCommand::Note(text) | TaskCommand::Block(text) => {
                let text = text.trim();
                if text.is_empty() {
                    return Err(BoardError::Invalid("text must not be empty".into()));
                }
                Some(text)
            }
            TaskCommand::Unblock | TaskCommand::Done | TaskCommand::Reopen => None,
        };
        self.store().transact(|ledger| {
            let t = ledger
                .get(task_id)
                .ok_or_else(|| BoardError::NotFound(format!("task {task_id}")))?;
            let mut op = TaskOp::new(command.kind(), now_ms);
            op.task = Some(t.id.clone());
            op.text = text.map(str::to_owned);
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn task_commands_keep_the_log_format() {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let id = board.create_task("test", "user", None, 1).unwrap();

        for command in [TaskCommand::Note(" \n"), TaskCommand::Block(" \t")] {
            let err = board.task_op(command, &id, None, "user", 2).unwrap_err();
            assert!(
                matches!(err, BoardError::Invalid(message) if message == "text must not be empty")
            );
        }

        let commands = [
            (TaskCommand::Note("  a note  "), "note", Some("a note")),
            (TaskCommand::Block(" reason "), "block", Some("reason")),
            (TaskCommand::Unblock, "unblock", None),
            (TaskCommand::Done, "done", None),
            (TaskCommand::Reopen, "reopen", None),
        ];
        let mut expected = Vec::new();
        for (command, operation, text) in commands {
            let written_id = board
                .task_op(command, "kan-1", Some("codex:test"), "agent", 2)
                .unwrap();
            assert_eq!(written_id, id);
            let mut line = json!({
                "v": 1, "ts_ms": 2, "op": operation, "task": id,
                "session": "codex:test", "by": "agent"
            });
            if let Some(text) = text {
                line["text"] = json!(text);
            }
            expected.push(line);
        }

        let text = std::fs::read_to_string(board.store().path()).unwrap();
        let updates: Vec<Value> = text
            .lines()
            .skip(1)
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(updates, expected);
    }
}
