//! Board API for the desktop app.

mod detail;
mod error;
mod observer;
mod snapshot;

use std::{path::Path, sync::Arc};

use kanban_core::{now_ms, Kanban};

pub use detail::{
    LatestNote, NextStep, NextStepSource, ResumeContext, TaskDetail, TimelineEntry,
    TimelineEntryKind,
};
pub use error::BoardError;
pub use observer::{BoardIssue, BoardNotification, BoardObserver, NotificationKind, ObserverError};
pub use snapshot::{
    Assignment, BoardSnapshot, SessionState, SessionView, TaskBinding, TaskNote, TaskOpKind,
    TaskRollup, TaskStatus, TaskView,
};

uniffi::setup_scaffolding!();

/// Uses the same local logs as `kan`.
#[derive(uniffi::Object)]
pub struct Board {
    kanban: Kanban,
}

#[uniffi::export]
impl Board {
    /// Open an absolute directory. An omitted or empty path uses the core default.
    #[uniffi::constructor]
    pub fn new(data_dir: Option<String>) -> Result<Arc<Self>, BoardError> {
        let kanban = match data_dir.filter(|dir| !dir.is_empty()) {
            Some(dir) if !Path::new(&dir).is_absolute() => {
                return Err(BoardError::Invalid {
                    message: format!("data directory must be an absolute path: {dir}"),
                });
            }
            Some(dir) => Kanban::open(dir),
            None => Kanban::open_default(),
        };
        Ok(Arc::new(Self { kanban }))
    }

    /// The configured data directory, for display. Non-UTF-8 bytes use replacement characters.
    pub fn data_dir(&self) -> String {
        self.kanban.dir().to_string_lossy().into_owned()
    }

    /// Read and project the logs on demand. Call off the UI thread.
    pub fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        Ok(self.kanban.snapshot(now_ms())?.into())
    }

    /// One task's view, resume context, and timeline from one read. Unknown IDs are `NotFound`.
    /// Call off the UI thread.
    pub fn task_detail(&self, task_id: String) -> Result<TaskDetail, BoardError> {
        Ok(self.kanban.task_detail(&task_id, now_ms())?.into())
    }

    /// Create an unassigned task for the user and return its ID. Call off the UI thread.
    pub fn create_task(&self, title: String) -> Result<String, BoardError> {
        Ok(self.kanban.create_task(&title, "user", None, now_ms())?)
    }

    /// Create and claim a task for a session that is still unassigned. Call off the UI thread.
    pub fn create_task_from_session(
        &self,
        session_key: String,
        title: String,
    ) -> Result<String, BoardError> {
        Ok(self.kanban.create_task_from_session(&session_key, &title)?)
    }
}
