use std::{error::Error, fmt};

use crate::BoardSnapshot;

/// Callbacks for the planned live board subscription.
#[uniffi::export(foreign)]
pub trait BoardObserver: Send + Sync {
    fn on_change(&self, revision: u64, snapshot: BoardSnapshot) -> Result<(), ObserverError>;
    fn on_notification(&self, notification: BoardNotification) -> Result<(), ObserverError>;
    fn on_error(&self, issue: BoardIssue) -> Result<(), ObserverError>;
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardIssue {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardNotification {
    pub id: String,
    pub kind: NotificationKind,
    pub task_id: String,
    pub session_key: Option<String>,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationKind {
    SessionNeedsInput,
    TaskBlocked,
}

#[derive(Debug, PartialEq, Eq, uniffi::Error)]
pub enum ObserverError {
    Failed { message: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ObserverError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            message: error.to_string(),
        }
    }
}

impl fmt::Display for ObserverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed { message } => f.write_str(message),
        }
    }
}

impl Error for ObserverError {}
