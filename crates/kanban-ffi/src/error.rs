use std::{error::Error, fmt};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum BoardError {
    Io {
        path: String,
        message: String,
    },
    NotFound {
        message: String,
    },
    Invalid {
        message: String,
    },
    Ambiguous {
        message: String,
        candidates: Vec<String>,
    },
    Conflict {
        message: String,
        task_id: String,
    },
    Unavailable {
        message: String,
    },
    Superseded {
        current: u64,
    },
    RefreshTimedOut {
        message: String,
    },
}

impl From<kanban_core::BoardError> for BoardError {
    fn from(error: kanban_core::BoardError) -> Self {
        use kanban_core::BoardError as CoreError;

        match error {
            CoreError::Io { path, source } => Self::Io {
                path: path.to_string_lossy().into_owned(),
                message: source.to_string(),
            },
            CoreError::NotFound(message) => Self::NotFound { message },
            CoreError::Invalid(message) => Self::Invalid { message },
            CoreError::Ambiguous {
                message,
                candidates,
            } => Self::Ambiguous {
                message,
                candidates,
            },
            CoreError::Conflict { message, task_id } => Self::Conflict { message, task_id },
            CoreError::Unavailable(message) => Self::Unavailable { message },
        }
    }
}

impl fmt::Display for BoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "I/O error: {path}: {message}"),
            Self::NotFound { message } => write!(f, "not found: {message}"),
            Self::Invalid { message } => write!(f, "invalid input: {message}"),
            Self::Ambiguous {
                message,
                candidates,
            } => {
                f.write_str(message)?;
                for candidate in candidates {
                    write!(f, "\n  - {candidate}")?;
                }
                Ok(())
            }
            Self::Conflict { message, .. } => write!(f, "conflict: {message}"),
            Self::Unavailable { message } => write!(f, "unavailable: {message}"),
            Self::Superseded { current } => write!(f, "board revision superseded by {current}"),
            Self::RefreshTimedOut { message } => f.write_str(message),
        }
    }
}

impl Error for BoardError {}
