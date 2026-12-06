//! Errors returned by the Rust board API.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum BoardError {
    /// An I/O failure at a data directory or file.
    Io { path: PathBuf, source: io::Error },
    /// Task or session not found
    NotFound(String),
    /// Invalid input
    Invalid(String),
    /// cwd does not resolve to a unique session; includes candidates
    Ambiguous {
        message: String,
        candidates: Vec<String>,
    },
    /// The selected session is already assigned to a task.
    Conflict { message: String, task_id: String },
    /// The board inputs changed throughout a checked operation.
    Unavailable(String),
}

impl BoardError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl fmt::Display for BoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoardError::Io { path, source } => write!(f, "I/O error: {}: {source}", path.display()),
            BoardError::NotFound(m) => write!(f, "not found: {m}"),
            BoardError::Invalid(m) => write!(f, "invalid input: {m}"),
            BoardError::Ambiguous {
                message,
                candidates,
            } => {
                write!(f, "{message}")?;
                for c in candidates {
                    write!(f, "\n  - {c}")?;
                }
                Ok(())
            }
            BoardError::Conflict { message, .. } => write!(f, "conflict: {message}"),
            BoardError::Unavailable(message) => write!(f, "unavailable: {message}"),
        }
    }
}

impl Error for BoardError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
