use std::sync::Arc;

use kanban_core::issues as core;
use kanban_core::IssueProblem;
use kanban_issues::{
    token_page, CheckedServer, IssueError, Issues, SecurityTool, ServerError, Token,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum IssueSystem {
    Jira,
    Gitea,
}

impl From<IssueSystem> for core::IssueSystem {
    fn from(system: IssueSystem) -> Self {
        match system {
            IssueSystem::Jira => Self::Jira,
            IssueSystem::Gitea => Self::Gitea,
        }
    }
}

impl From<core::IssueSystem> for IssueSystem {
    fn from(system: core::IssueSystem) -> Self {
        match system {
            core::IssueSystem::Jira => Self::Jira,
            core::IssueSystem::Gitea => Self::Gitea,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueServerAddress {
    /// The whole base address, such as `https://host/jira`
    pub url: String,
    /// With the port when it is not the default one
    pub host: String,
    /// Whether others on the network could read the token: neither encrypted nor on this Mac
    pub is_exposed: bool,
    /// Where the user creates a token
    pub token_page: String,
}

impl IssueServerAddress {
    fn new(system: core::IssueSystem, address: &core::ServerAddress) -> Self {
        Self {
            url: address.to_string(),
            host: address.host().to_owned(),
            is_exposed: address.is_exposed(),
            token_page: token_page(system, address),
        }
    }
}

/// None when `text` is not the address of a server. `connect` says why. This only reads the text, so any thread can
/// call it.
#[uniffi::export]
pub fn issue_server_address(system: IssueSystem, text: String) -> Option<IssueServerAddress> {
    let address = core::ServerAddress::parse(&text).ok()?;
    Some(IssueServerAddress::new(system.into(), &address))
}

/// A connected server. Its token is never part of it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueServer {
    /// New for each connection, also to the same address
    pub id: String,
    pub system: IssueSystem,
    pub address: IssueServerAddress,
}

impl IssueServer {
    fn new(system: core::IssueSystem, server: &core::IssueServer) -> Self {
        Self {
            id: server.id.clone(),
            system: system.into(),
            address: IssueServerAddress::new(system, &server.address),
        }
    }
}

/// The text is ready to show, and it never holds a token. The case says which of the two is wrong.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum IssueConnectionError {
    Address {
        message: String,
    },
    Token {
        message: String,
    },
    /// Both can be right, such as when the server didn't answer or the keychain is locked.
    Other {
        message: String,
    },
}

impl std::fmt::Display for IssueConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Address { message } | Self::Token { message } | Self::Other { message }) = self;
        f.write_str(message)
    }
}

impl std::error::Error for IssueConnectionError {}

impl From<IssueError> for IssueConnectionError {
    fn from(error: IssueError) -> Self {
        let message = match &error {
            IssueError::Settings(error) => sentence(error),
            error => error.reason(),
        };
        match error {
            IssueError::NoToken(..) => Self::Token { message },
            IssueError::Server(ServerError { problem, .. }) => match problem {
                IssueProblem::TokenRefused | IssueProblem::NoPermission | IssueProblem::NoToken => {
                    Self::Token { message }
                }
                IssueProblem::NoAnswer
                | IssueProblem::Unavailable
                | IssueProblem::UntrustedCertificate => Self::Other { message },
                IssueProblem::NotFound
                | IssueProblem::PullRequest
                | IssueProblem::UnexpectedAnswer => Self::Address { message },
            },
            IssueError::Task(_)
            | IssueError::NotConnected(_)
            | IssueError::UnknownAddress(_)
            | IssueError::Token(_)
            | IssueError::Settings(_) => Self::Other { message },
        }
    }
}

/// The core writes its texts to follow a prefix such as `invalid input: `.
fn sentence(error: &kanban_core::BoardError) -> String {
    use kanban_core::BoardError as CoreError;

    let text = match error {
        CoreError::Io { path, source } => format!("{source} ({})", path.display()),
        CoreError::NotFound(text) | CoreError::Invalid(text) | CoreError::Unavailable(text) => {
            text.clone()
        }
        CoreError::Ambiguous { .. } | CoreError::Conflict { .. } => error.to_string(),
    };
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

/// The Jira and Gitea servers of one data folder, from [`crate::Board::issue_connections`]. Every call that waits for a
/// server or the keychain can take 10 seconds or more, and none holds a lock of the board. Call them off the UI thread.
#[derive(uniffi::Object)]
pub struct IssueConnections {
    issues: Issues<SecurityTool>,
}

impl IssueConnections {
    pub(crate) fn new(servers: core::IssueServerStore) -> Self {
        Self {
            issues: Issues::new(servers, SecurityTool::new()),
        }
    }
}

#[uniffi::export]
impl IssueConnections {
    /// Reads the settings file only.
    pub fn servers(&self) -> Result<Vec<IssueServer>, IssueConnectionError> {
        let servers = self.issues.servers()?;
        let connected = core::IssueSystem::ALL
            .into_iter()
            .filter_map(|system| Some(IssueServer::new(system, servers.get(system)?)));
        Ok(connected.collect())
    }

    /// Whether the connected server still takes the token
    pub fn check(&self, system: IssueSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.open(system.into())?.check()?)
    }

    /// Asks the server whether it takes the token, and saves nothing. The only call that takes a token.
    pub fn connect(
        &self,
        system: IssueSystem,
        address: String,
        token: String,
    ) -> Result<Arc<CheckedIssueServer>, IssueConnectionError> {
        let address = core::ServerAddress::parse(&address).map_err(|error| {
            IssueConnectionError::Address {
                message: format!(
                    "{} Use one such as https://{}.example.com, without a user name or a query.",
                    sentence(&error),
                    core::IssueSystem::from(system).name().to_lowercase()
                ),
            }
        })?;
        let token = Token::parse(&token).map_err(|error| IssueConnectionError::Token {
            message: sentence(&error),
        })?;
        let checked = CheckedServer::check(system.into(), address, token)?;
        Ok(Arc::new(CheckedIssueServer(checked)))
    }

    /// Saves the server and its token, in place of the connection that the system had.
    pub fn save(
        &self,
        checked: Arc<CheckedIssueServer>,
    ) -> Result<IssueServer, IssueConnectionError> {
        let server = self.issues.save(&checked.0)?;
        Ok(IssueServer::new(checked.0.system(), &server))
    }

    /// Deletes the token and the address. The links and the last known values of their issues stay.
    pub fn disconnect(&self, system: IssueSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.disconnect(system.into())?)
    }
}

/// A server that took the token. Dropping it forgets the token, so an app that stops connecting saves nothing.
#[derive(uniffi::Object)]
pub struct CheckedIssueServer(CheckedServer);
