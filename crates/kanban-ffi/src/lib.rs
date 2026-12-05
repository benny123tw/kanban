//! Read-only board API for the desktop app.

mod error;
mod snapshot;

use std::sync::Arc;

use kanban_core::{now_ms, Kanban};

pub use error::BoardError;
pub use snapshot::{
    Assignment, Binding, BoardSnapshot, SessionState, SessionView, TaskNote, TaskOpKind,
    TaskRollup, TaskStatus, TaskView,
};

uniffi::setup_scaffolding!();

/// Reads the same local logs as `kan`.
#[derive(uniffi::Object)]
pub struct Board {
    kanban: Kanban,
}

#[uniffi::export]
impl Board {
    /// Open an explicit directory or use `KANBAN_HOME` and the platform default.
    #[uniffi::constructor]
    pub fn new(data_dir: Option<String>) -> Arc<Self> {
        let kanban = match data_dir {
            Some(dir) => Kanban::open(dir),
            None => Kanban::open_default(),
        };
        Arc::new(Self { kanban })
    }

    /// The configured data directory, for display. Non-UTF-8 bytes use replacement characters.
    pub fn data_dir(&self) -> String {
        self.kanban.dir().to_string_lossy().into_owned()
    }

    /// Read and project the logs on demand. Call off the UI thread.
    pub fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        Ok(self.kanban.snapshot(now_ms())?.into())
    }
}
