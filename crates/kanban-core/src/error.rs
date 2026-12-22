use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum BoardError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    NotFound(String),
    Invalid(String),
    Ambiguous {
        message: String,
        candidates: Vec<String>,
    },
    Conflict {
        message: String,
        task_id: String,
    },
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
