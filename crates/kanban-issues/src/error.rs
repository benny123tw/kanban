use std::fmt;

use kanban_core::issues::IssueAddress;
use kanban_core::{BoardError, IssueKey, IssueProblem, IssueSystem};

use crate::token::TokenError;

/// Why an issue could not be read. The text is for people, and it never holds a token.
#[derive(Debug)]
pub enum IssueError {
    NotConnected(IssueSystem),
    /// It is on no connected server.
    UnknownAddress(IssueAddress),
    /// The server is connected, but the keychain has no token for it.
    NoToken(IssueSystem),
    Token(TokenError),
    Server(ServerError),
    Settings(BoardError),
}

/// What a server did instead of answering
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerError {
    pub system: IssueSystem,
    pub host: String,
    /// None when Kanban checked the connection
    pub key: Option<IssueKey>,
    pub problem: IssueProblem,
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected(system) => {
                let system = system.name();
                write!(
                    f,
                    "Kanban isn’t connected to {system}. Connect it in Settings › Issues."
                )
            }
            Self::UnknownAddress(address) => write!(
                f,
                "{} isn’t an issue on a connected server. Connect the server in Settings › Issues.",
                address.as_str()
            ),
            Self::NoToken(system) => write!(
                f,
                "Kanban has no {} token in the macOS keychain. Set it in Settings › Issues.",
                system.name()
            ),
            Self::Token(error) => error.fmt(f),
            Self::Server(error) => error.fmt(f),
            Self::Settings(error) => write!(f, "{error}."),
        }
    }
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (system, host) = (self.system.name(), &self.host);
        match (self.problem, &self.key) {
            (IssueProblem::NoAnswer, _) => write!(f, "{host} didn’t answer."),
            (IssueProblem::UntrustedCertificate, _) => {
                write!(f, "Your Mac doesn’t trust the certificate of {host}, so Kanban sent it nothing.")
            }
            (IssueProblem::TokenRefused, _) => {
                write!(f, "{system} refused the token. Change it in Settings › Issues.")
            }
            (IssueProblem::NoPermission, _) => {
                write!(f, "{system} accepted the token, but it can’t read issues.")?;
                match self.system {
                    IssueSystem::Jira => Ok(()),
                    IssueSystem::Gitea => f.write_str(" Give it the issue permission set to Read."),
                }
            }
            (IssueProblem::NotFound, Some(key)) => write!(
                f,
                "{system} has no issue {}, or your token can’t see it.",
                key.shown()
            ),
            (IssueProblem::PullRequest, Some(key)) => {
                write!(f, "{} is a pull request, not an issue.", key.shown())
            }
            (IssueProblem::NotFound | IssueProblem::PullRequest, None)
            | (IssueProblem::UnexpectedAnswer, _) => write!(
                f,
                "{host} didn’t answer like a {system} server. The address may be wrong, or it may ask for a sign-in first."
            ),
        }
    }
}

impl std::error::Error for IssueError {}
impl std::error::Error for ServerError {}

impl From<TokenError> for IssueError {
    fn from(error: TokenError) -> Self {
        Self::Token(error)
    }
}

impl From<ServerError> for IssueError {
    fn from(error: ServerError) -> Self {
        Self::Server(error)
    }
}

impl From<BoardError> for IssueError {
    fn from(error: BoardError) -> Self {
        Self::Settings(error)
    }
}
