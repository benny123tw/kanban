use std::sync::Arc;

use kanban_core::issues::{self as core, IssueProblem as Problem};
use kanban_core::TypedKey;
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
    /// New for each connection, also to the same address, and for another trusted certificate
    pub id: String,
    pub system: IssueSystem,
    pub address: IssueServerAddress,
    /// The certificate that the connection accepts beside those that macOS trusts
    pub trusted_certificate: Option<TrustedCertificate>,
}

impl IssueServer {
    fn new(system: core::IssueSystem, server: &core::IssueServer) -> Self {
        Self {
            id: server.id.clone(),
            system: system.into(),
            address: IssueServerAddress::new(system, &server.address),
            trusted_certificate: server.trusted_certificate.as_ref().map(Into::into),
        }
    }

    pub(crate) fn all(servers: &core::IssueServers) -> Vec<Self> {
        core::IssueSystem::ALL
            .into_iter()
            .filter_map(|system| Some(Self::new(system, servers.get(system)?)))
            .collect()
    }
}

/// A server's certificate that macOS refuses and the user trusts for one connection
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustedCertificate {
    /// 64 lowercase hex digits
    pub sha256: String,
    pub not_before_ms: u64,
    pub not_after_ms: u64,
}

impl From<&core::TrustedCertificate> for TrustedCertificate {
    fn from(certificate: &core::TrustedCertificate) -> Self {
        Self {
            sha256: certificate.sha256.to_string(),
            not_before_ms: certificate.not_before_ms,
            not_after_ms: certificate.not_after_ms,
        }
    }
}

impl TryFrom<TrustedCertificate> for core::TrustedCertificate {
    type Error = IssueConnectionError;

    fn try_from(certificate: TrustedCertificate) -> Result<Self, Self::Error> {
        let sha256 = core::Fingerprint::parse(&certificate.sha256).ok_or_else(|| {
            IssueConnectionError::Other {
                message: "That isn’t the SHA-256 of a certificate.".to_owned(),
            }
        })?;
        Ok(Self {
            sha256,
            not_before_ms: certificate.not_before_ms,
            not_after_ms: certificate.not_after_ms,
        })
    }
}

/// A server's certificate that macOS refused and that the user can trust for the connection: it names the server's
/// host, and today is within its dates.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RefusedCertificate {
    /// Its alternative names, or its common name when it has none
    pub issued_to: Vec<String>,
    /// Empty when the certificate names no issuer
    pub issued_by: String,
    pub certificate: TrustedCertificate,
}

impl From<&kanban_issues::RefusedCertificate> for RefusedCertificate {
    fn from(refused: &kanban_issues::RefusedCertificate) -> Self {
        Self {
            issued_to: refused.issued_to.clone(),
            issued_by: refused.issued_by.clone(),
            certificate: (&refused.certificate).into(),
        }
    }
}

/// Why the last try to read an issue gave no values
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IssueProblem {
    NoAnswer,
    /// The server is restarting or busy.
    Unavailable,
    UntrustedCertificate,
    /// The server showed another certificate than the one that the connection trusts, and macOS refuses that one too.
    CertificateChanged,
    TokenRefused,
    NoPermission,
    /// The issue is gone, or the token cannot see it.
    NotFound,
    PullRequest,
    /// Not the answer of a Jira or Gitea server, such as a sign-in page
    UnexpectedAnswer,
    /// The keychain is locked or has no token for the server.
    NoToken,
}

impl From<Problem> for IssueProblem {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::NoAnswer => Self::NoAnswer,
            Problem::Unavailable => Self::Unavailable,
            Problem::UntrustedCertificate => Self::UntrustedCertificate,
            Problem::CertificateChanged => Self::CertificateChanged,
            Problem::TokenRefused => Self::TokenRefused,
            Problem::NoPermission => Self::NoPermission,
            Problem::NotFound => Self::NotFound,
            Problem::PullRequest => Self::PullRequest,
            Problem::UnexpectedAnswer => Self::UnexpectedAnswer,
            Problem::NoToken => Self::NoToken,
        }
    }
}

/// What the server last said about an issue
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueValues {
    pub title: String,
    /// In the server's own words
    pub status: String,
    pub assignee: Option<String>,
    pub read_ms: u64,
}

impl IssueValues {
    fn new(values: core::IssueValues) -> Self {
        let core::IssueValues {
            key: _,
            title,
            status,
            assignee,
            url: _,
            read_ms,
        } = values;
        Self {
            title,
            status,
            assignee,
            read_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct IssueTry {
    pub ts_ms: u64,
    /// None when the values could be read
    pub problem: Option<IssueProblem>,
}

/// The issue that a task is linked to, from the saved copy
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskIssue {
    pub system: IssueSystem,
    /// The key for people, such as `AUTH-123` or `acme/web#45`
    pub key: String,
    /// None before the first read
    pub values: Option<IssueValues>,
    pub last_try: Option<IssueTry>,
    /// The page of the issue, always http or https. None when no server is connected and the issue was never read.
    pub url: Option<String>,
    /// The connected server that the values are read from, as [`IssueServerAddress::host`]. None without one.
    pub host: Option<String>,
}

impl TaskIssue {
    pub(crate) fn new(issue: core::TaskIssue, servers: &core::IssueServers) -> Self {
        let url = issue.address(servers);
        let host = servers
            .get(issue.key.system())
            .map(|server| server.address.host().to_owned());
        let core::TaskIssue {
            key,
            shown_key,
            values,
            last_try,
        } = issue;
        let last_try = last_try.map(|last| IssueTry {
            ts_ms: last.ts_ms,
            problem: last.problem.map(IssueProblem::from),
        });
        Self {
            system: key.system().into(),
            key: shown_key,
            values: values.map(IssueValues::new),
            last_try,
            url,
            host,
        }
    }
}

/// An issue that the branch of a task names and the server has. Only the user can say whether the task is about it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueSuggestion {
    pub system: IssueSystem,
    /// The key that the server uses. It differs from the one in the branch when the issue has moved.
    pub key: String,
    pub values: IssueValues,
    pub branch: String,
}

impl IssueSuggestion {
    pub(crate) fn new(issues: &core::BranchIssues) -> Option<Self> {
        let values = issues.suggested()?;
        Some(Self {
            system: values.key.system().into(),
            key: values.key.shown(),
            values: IssueValues::new(values.clone()),
            branch: issues.branch.clone(),
        })
    }
}

/// An issue that a server answered with. Linking it saves what it said, without another request.
#[derive(uniffi::Object)]
pub struct ReadIssue(pub(crate) core::IssueValues);

/// What the link sheet shows before the user links
#[derive(uniffi::Record)]
pub struct IssuePreview {
    pub system: IssueSystem,
    /// The key that the server uses, which can differ from the typed one when the issue has moved
    pub key: String,
    pub values: IssueValues,
    pub read: Arc<ReadIssue>,
}

/// Which linked issues [`crate::Board::refresh_issues`] reads
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum IssuesToRefresh {
    /// Those of every task that is not archived
    All,
    /// Those of the tasks that are neither done nor archived
    OpenTasks,
    /// Those of the tasks that are not archived, whose last try got no answer
    Unanswered,
    /// The one of this task, also when it is archived
    Task { id: String },
}

/// Why a typed issue could not be read. The text is ready to show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum IssueReadError {
    /// The text names no issue. Nothing was sent.
    Typed { message: String },
    /// Settings › Issues has to change first: a server to connect, or a token.
    Settings { message: String },
    /// The server or the issue
    Server { message: String },
}

impl std::fmt::Display for IssueReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Typed { message } | Self::Settings { message } | Self::Server { message }) =
            self;
        f.write_str(message)
    }
}

impl std::error::Error for IssueReadError {}

impl From<IssueError> for IssueReadError {
    fn from(error: IssueError) -> Self {
        let message = message(&error);
        match error {
            IssueError::Task(_) => Self::Typed { message },
            IssueError::Server(ServerError { problem, .. })
                if !matches!(
                    problem,
                    Problem::TokenRefused | Problem::NoPermission | Problem::CertificateChanged
                ) =>
            {
                Self::Server { message }
            }
            IssueError::NotConnected(_)
            | IssueError::UnknownAddress(_)
            | IssueError::NoToken(..)
            | IssueError::Token(_)
            | IssueError::Server(_)
            | IssueError::Settings(_) => Self::Settings { message },
        }
    }
}

/// Reads the issue that someone typed, and saves nothing.
pub(crate) fn preview<S: kanban_issues::TokenStore>(
    issues: &Issues<S>,
    typed: &str,
) -> Result<IssuePreview, IssueReadError> {
    let typed = TypedKey::parse(typed).map_err(|error| IssueReadError::Typed {
        message: core_text(&error),
    })?;
    let key = issues.key(typed)?;
    let connection = issues.open(key.system())?;
    let read = connection.read(&key).map_err(IssueError::from)?;
    Ok(IssuePreview {
        system: read.key.system().into(),
        key: read.key.shown(),
        values: IssueValues::new(read.clone()),
        read: Arc::new(ReadIssue(read)),
    })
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
    /// macOS refuses the server's certificate, and the user can trust it for this connection.
    UntrustedCertificate {
        message: String,
        certificate: RefusedCertificate,
    },
    /// The server showed another certificate than the one that the connection trusts, and the user can trust that one.
    CertificateChanged {
        message: String,
        certificate: RefusedCertificate,
    },
}

impl std::fmt::Display for IssueConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Address { message }
        | Self::Token { message }
        | Self::Other { message }
        | Self::UntrustedCertificate { message, .. }
        | Self::CertificateChanged { message, .. }) = self;
        f.write_str(message)
    }
}

impl std::error::Error for IssueConnectionError {}

impl From<IssueError> for IssueConnectionError {
    fn from(error: IssueError) -> Self {
        let message = message(&error);
        match error {
            IssueError::NoToken(..) => Self::Token { message },
            IssueError::Server(ServerError {
                problem,
                ref refusal,
                ..
            }) => match (
                problem,
                refusal.as_ref().and_then(|refusal| refusal.offer.as_ref()),
            ) {
                (Problem::UntrustedCertificate, Some(offer)) => Self::UntrustedCertificate {
                    message,
                    certificate: offer.into(),
                },
                (Problem::CertificateChanged, Some(offer)) => Self::CertificateChanged {
                    message,
                    certificate: offer.into(),
                },
                (Problem::TokenRefused | Problem::NoPermission | Problem::NoToken, _) => {
                    Self::Token { message }
                }
                (
                    Problem::NoAnswer
                    | Problem::Unavailable
                    | Problem::UntrustedCertificate
                    | Problem::CertificateChanged,
                    _,
                ) => Self::Other { message },
                (Problem::NotFound | Problem::PullRequest | Problem::UnexpectedAnswer, _) => {
                    Self::Address { message }
                }
            },
            IssueError::Task(_)
            | IssueError::NotConnected(_)
            | IssueError::UnknownAddress(_)
            | IssueError::Token(_)
            | IssueError::Settings(_) => Self::Other { message },
        }
    }
}

fn message(error: &IssueError) -> String {
    match error {
        IssueError::Settings(error) => sentence(error),
        error => error.reason(),
    }
}

/// The core writes its texts to follow a prefix such as `invalid input: `.
fn sentence(error: &kanban_core::BoardError) -> String {
    let text = core_text(error);
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

fn core_text(error: &kanban_core::BoardError) -> String {
    use kanban_core::BoardError as CoreError;

    match error {
        CoreError::Io { path, source } => format!("{source} ({})", path.display()),
        CoreError::NotFound(text) | CoreError::Invalid(text) | CoreError::Unavailable(text) => {
            text.clone()
        }
        CoreError::Ambiguous { .. } | CoreError::Conflict { .. } => error.to_string(),
    }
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
        Ok(IssueServer::all(&self.issues.servers()?))
    }

    /// Whether the connected server still takes the token
    pub fn check(&self, system: IssueSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.open(system.into())?.check()?)
    }

    /// Asks the server whether it takes the token, and saves nothing. The only call that takes a token. `trusted` is the
    /// certificate that the connection accepts beside those that macOS trusts.
    pub fn connect(
        &self,
        system: IssueSystem,
        address: String,
        token: String,
        trusted: Option<TrustedCertificate>,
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
        let trusted = trusted
            .map(core::TrustedCertificate::try_from)
            .transpose()?;
        let checked = CheckedServer::check(system.into(), address, token, trusted)?;
        Ok(Arc::new(CheckedIssueServer(checked)))
    }

    /// Asks the connected server with its token, trusting `certificate` in place of the one that the connection
    /// trusts, and saves nothing. `save` then makes it a new connection. `server` is the ID of the connection whose
    /// certificate the user reviewed.
    pub fn check_certificate(
        &self,
        system: IssueSystem,
        server: String,
        certificate: TrustedCertificate,
    ) -> Result<Arc<CheckedIssueServer>, IssueConnectionError> {
        let certificate = certificate.try_into()?;
        let checked = self
            .issues
            .check_certificate(system.into(), &server, certificate)?;
        Ok(Arc::new(CheckedIssueServer(checked)))
    }

    /// The connection then trusts only what macOS trusts. It keeps its ID and its token.
    pub fn stop_trusting(&self, system: IssueSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.stop_trusting(system.into())?)
    }

    /// Saves the server, its token, and its trusted certificate, in place of the connection that the system had.
    pub fn save(
        &self,
        checked: Arc<CheckedIssueServer>,
    ) -> Result<IssueServer, IssueConnectionError> {
        let server = self.issues.save(&checked.0)?;
        Ok(IssueServer::new(checked.0.system(), &server))
    }

    /// Deletes the token, the address, and the trusted certificate. The links and the last known values of their issues
    /// stay.
    pub fn disconnect(&self, system: IssueSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.disconnect(system.into())?)
    }
}

/// A server that took the token. Dropping it forgets the token, so an app that stops connecting saves nothing.
#[derive(uniffi::Object)]
pub struct CheckedIssueServer(CheckedServer);

#[cfg(test)]
mod tests;
