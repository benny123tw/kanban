use std::fmt;

use kanban_core::issues::{IssueAddress, ServerAddress};
use kanban_core::{BoardError, FailedRead, IssueKey, IssueProblem, IssueSystem};

use crate::tls::{CertificateRefusal, RefusalReason};
use crate::token::TokenError;

/// Why an issue could not be read. The text is for people, and it never holds a token.
#[derive(Debug)]
pub enum IssueError {
    /// Someone typed the ID of a task. Nothing was asked.
    Task(String),
    NotConnected(IssueSystem),
    /// It is on no connected server.
    UnknownAddress(IssueAddress),
    /// The server is in the settings, but the keychain has no token for it at this address.
    NoToken(IssueSystem, ServerAddress),
    Token(TokenError),
    Server(ServerError),
    Settings(BoardError),
}

/// What a server did instead of answering
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerError {
    pub system: IssueSystem,
    pub address: ServerAddress,
    /// None when Kanban checked the connection
    pub key: Option<IssueKey>,
    pub problem: IssueProblem,
    pub ts_ms: u64,
    /// Why macOS refused the certificate, when it did and Kanban could read the certificate
    pub refusal: Option<Box<CertificateRefusal>>,
}

impl ServerError {
    /// For [`kanban_core::issues::IssueCopyStore::record`]
    pub fn failed_read(&self) -> FailedRead {
        FailedRead {
            ts_ms: self.ts_ms,
            problem: self.problem,
        }
    }
}

impl IssueError {
    /// The text for the app, whose own Settings › Issues shows it
    pub fn reason(&self) -> String {
        match self {
            Self::Server(error) => format!("{}{}", error.statement(), error.app_remedy()),
            _ => self.statement(),
        }
    }

    fn statement(&self) -> String {
        match self {
            Self::Task(id) => format!(
                "{id} is a task, not an issue. Name an issue such as AUTH-123 or acme/web#45, and write jira:{id} for an issue of a Jira project named KAN."
            ),
            Self::NotConnected(system) => {
                format!("Kanban isn’t connected to {}.", system.name())
            }
            Self::UnknownAddress(address) => {
                format!("{address} isn’t an issue on a connected server.")
            }
            Self::NoToken(system, address) => format!(
                "Kanban has no {} token for {address} in the macOS keychain.",
                system.name()
            ),
            Self::Token(error) => error.to_string(),
            Self::Server(error) => error.statement(),
            Self::Settings(error) => format!("{error}."),
        }
    }
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.statement())?;
        f.write_str(match self {
            Self::NotConnected(_) => " Connect it in Settings › Issues.",
            Self::UnknownAddress(_) => " Connect the server in Settings › Issues.",
            Self::NoToken(..) => " Connect it again in Settings › Issues.",
            Self::Server(error) => error.remedy(),
            Self::Task(_) | Self::Token(_) | Self::Settings(_) => "",
        })
    }
}

/// Such as `a.test, b.test and c.test`, or `a.test, b.test, c.test and 2 more`
fn listed(names: &[String]) -> String {
    const SHOWN: usize = 3;
    match names {
        [] => String::new(),
        [name] => name.clone(),
        [first @ .., last] if names.len() <= SHOWN => format!("{} and {last}", first.join(", ")),
        _ => format!(
            "{} and {} more",
            names[..SHOWN].join(", "),
            names.len() - SHOWN
        ),
    }
}

impl ServerError {
    fn statement(&self) -> String {
        let (system, host) = (self.system.name(), self.address.host());
        match (self.problem, &self.key) {
            (IssueProblem::NoAnswer, _) => format!("{host} didn’t answer."),
            (IssueProblem::Unavailable, _) => format!(
                "{host} can’t answer right now. It may be restarting or busy, so try again in a few minutes."
            ),
            (IssueProblem::UntrustedCertificate, _) => match self.refusal_clause() {
                Some(why) => format!(
                    "Your Mac doesn’t trust the certificate of {host}: {why}. Kanban sent it nothing."
                ),
                None => format!(
                    "Your Mac doesn’t trust the certificate of {host}, so Kanban sent it nothing."
                ),
            },
            (IssueProblem::CertificateChanged, _) => {
                format!("The certificate of {host} changed, so Kanban sent it nothing.")
            }
            (IssueProblem::TokenRefused, _) => format!("{system} refused the token."),
            (IssueProblem::NoPermission, None) => {
                let hint = match self.system {
                    IssueSystem::Jira => "",
                    IssueSystem::Gitea => " Give it the issue permission set to Read.",
                };
                format!("{system} accepted the token, but it can’t read issues.{hint}")
            }
            (IssueProblem::NoPermission, Some(key)) => {
                let hint = match self.system {
                    IssueSystem::Jira => "",
                    IssueSystem::Gitea => " It needs the issue permission set to Read.",
                };
                format!(
                    "{system} accepted the token, but it can’t read {}.{hint}",
                    key.shown()
                )
            }
            (IssueProblem::NotFound, Some(key)) => format!(
                "{system} has no issue {}, or your token can’t see it.",
                key.shown()
            ),
            (IssueProblem::PullRequest, Some(key)) => {
                format!("{} is a pull request, not an issue.", key.shown())
            }
            (IssueProblem::NoToken, _) => {
                format!("Kanban couldn’t read the token for {host} from the macOS keychain.")
            }
            (IssueProblem::NotFound | IssueProblem::PullRequest, None)
            | (IssueProblem::UnexpectedAnswer, _) => format!(
                "{host} didn’t answer like a {system} server. The address may be wrong, or it may ask for a sign-in first."
            ),
        }
    }

    fn refusal_clause(&self) -> Option<String> {
        const UNKNOWN_ISSUER: &str = "it was issued by an authority that your Mac doesn’t trust";
        const TOO_LONG: &str = "it is valid for longer than macOS allows";
        Some(match &self.refusal.as_ref()?.reason {
            RefusalReason::OtherHost { issued_for, host } if issued_for.is_empty() => {
                format!("it doesn’t name {host}")
            }
            RefusalReason::OtherHost { issued_for, host } => {
                format!("it was issued for {}, not {host}", listed(issued_for))
            }
            RefusalReason::Expired => "it has expired".into(),
            RefusalReason::NotValidYet => "it isn’t valid yet".into(),
            RefusalReason::UnknownIssuer { too_long: false } => UNKNOWN_ISSUER.into(),
            RefusalReason::UnknownIssuer { too_long: true } => {
                format!("{UNKNOWN_ISSUER}, and {TOO_LONG}")
            }
            RefusalReason::TooLong => TOO_LONG.into(),
            RefusalReason::Other => return None,
        })
    }

    fn remedy(&self) -> &'static str {
        match self.problem {
            IssueProblem::TokenRefused => " Change it in Settings › Issues.",
            IssueProblem::CertificateChanged => " Review it in Settings › Issues.",
            _ => "",
        }
    }

    /// macOS keeps an app from the local network until the user allows it, and gives no reason to the app. A command in a
    /// terminal needs no permission, and neither does a server on this Mac.
    fn app_remedy(&self) -> &'static str {
        match self.problem {
            IssueProblem::NoAnswer if !self.address.is_loopback() => {
                " If it’s on your local network, turn on Kanban in System Settings › Privacy & Security › Local Network, then try again."
            }
            _ => "",
        }
    }
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.statement())?;
        f.write_str(self.remedy())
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
