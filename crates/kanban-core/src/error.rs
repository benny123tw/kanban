//! Error type: string fields only, so it maps cleanly onto a UniFFI error enum later.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardError {
    Io(String),
    /// Task or session not found
    NotFound(String),
    /// Invalid input
    Invalid(String),
    /// cwd does not resolve to a unique session; includes candidates
    Ambiguous {
        message: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for BoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoardError::Io(m) => write!(f, "I/O error: {m}"),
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
        }
    }
}

impl std::error::Error for BoardError {}

impl From<std::io::Error> for BoardError {
    fn from(e: std::io::Error) -> Self {
        BoardError::Io(e.to_string())
    }
}
