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

/// What Kanban connects to: the servers of issues, and GitHub, which it reads pull requests from
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ServerSystem {
    Jira,
    Gitea,
    Github,
}

impl From<ServerSystem> for core::ServerSystem {
    fn from(system: ServerSystem) -> Self {
        match system {
            ServerSystem::Jira => Self::Jira,
            ServerSystem::Gitea => Self::Gitea,
            ServerSystem::Github => Self::GitHub,
        }
    }
}

impl From<core::ServerSystem> for ServerSystem {
    fn from(system: core::ServerSystem) -> Self {
        match system {
            core::ServerSystem::Jira => Self::Jira,
            core::ServerSystem::Gitea => Self::Gitea,
            core::ServerSystem::GitHub => Self::Github,
        }
    }
}

impl From<IssueSystem> for ServerSystem {
    fn from(system: IssueSystem) -> Self {
        core::ServerSystem::from(core::IssueSystem::from(system)).into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueServerAddress {
    pub url: String,
    /// With the port when it is not the default one
    pub host: String,
    pub is_exposed: bool,
    pub token_page: String,
}

impl IssueServerAddress {
    fn new(system: core::ServerSystem, address: &core::ServerAddress) -> Self {
        Self {
            url: address.to_string(),
            host: address.host().to_owned(),
            is_exposed: address.is_exposed(),
            token_page: token_page(system, address),
        }
    }
}

/// GitHub's is always `https://github.com`, whatever `text` says.
#[uniffi::export]
pub fn issue_server_address(system: ServerSystem, text: String) -> Option<IssueServerAddress> {
    let address = match system {
        ServerSystem::Github => core::ServerAddress::github(),
        ServerSystem::Jira | ServerSystem::Gitea => core::ServerAddress::parse(&text).ok()?,
    };
    Some(IssueServerAddress::new(system.into(), &address))
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueServer {
    pub id: String,
    pub system: ServerSystem,
    pub address: IssueServerAddress,
    pub trusted_certificate: Option<TrustedCertificate>,
}

impl IssueServer {
    fn new(system: core::ServerSystem, server: &core::IssueServer) -> Self {
        Self {
            id: server.id.clone(),
            system: system.into(),
            address: IssueServerAddress::new(system, &server.address),
            trusted_certificate: server.trusted_certificate.as_ref().map(Into::into),
        }
    }

    pub(crate) fn all(servers: &core::IssueServers) -> Vec<Self> {
        core::ServerSystem::ALL
            .into_iter()
            .filter_map(|system| Some(Self::new(system, servers.get(system)?)))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustedCertificate {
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RefusedCertificate {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IssueProblem {
    NoAnswer,
    Unavailable,
    UntrustedCertificate,
    CertificateChanged,
    TokenRefused,
    NoPermission,
    NotFound,
    PullRequest,
    UnexpectedAnswer,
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueValues {
    pub title: String,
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
    pub problem: Option<IssueProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskIssue {
    pub system: IssueSystem,
    pub key: String,
    pub values: Option<IssueValues>,
    pub last_try: Option<IssueTry>,
    /// Always http or https.
    pub url: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueSuggestion {
    pub system: IssueSystem,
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

#[derive(uniffi::Object)]
pub struct ReadIssue(pub(crate) core::IssueValues);

#[derive(uniffi::Record)]
pub struct IssuePreview {
    pub system: IssueSystem,
    pub key: String,
    pub values: IssueValues,
    pub read: Arc<ReadIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum IssuesToRefresh {
    /// Leaves out archived tasks.
    All,
    OpenTasks,
    Unanswered,
    Task {
        id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum IssueReadError {
    Typed { message: String },
    Settings { message: String },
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum IssueConnectionError {
    Address {
        message: String,
    },
    Token {
        message: String,
    },
    Other {
        message: String,
    },
    UntrustedCertificate {
        message: String,
        certificate: RefusedCertificate,
    },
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
        error => error.app_message(),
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

/// Every call but `servers` can wait 10 seconds or more for a server or the keychain. Call them off the UI thread.
#[derive(uniffi::Object)]
pub struct IssueConnections {
    issues: Issues<SecurityTool>,
    store: core::IssueServerStore,
}

impl IssueConnections {
    pub(crate) fn new(servers: core::IssueServerStore) -> Self {
        Self {
            issues: Issues::new(servers.clone(), SecurityTool::new()),
            store: servers,
        }
    }
}

#[uniffi::export]
impl IssueConnections {
    pub fn servers(&self) -> Result<Vec<IssueServer>, IssueConnectionError> {
        Ok(IssueServer::all(&self.issues.servers()?))
    }

    pub fn check(&self, system: ServerSystem) -> Result<(), IssueConnectionError> {
        Ok(self
            .issues
            .open(core::ServerSystem::from(system))?
            .check()?)
    }

    /// Saves nothing until `save`. GitHub takes no address and no certificate to trust.
    pub fn connect(
        &self,
        system: ServerSystem,
        address: String,
        token: String,
        trusted: Option<TrustedCertificate>,
    ) -> Result<Arc<CheckedIssueServer>, IssueConnectionError> {
        let address = match system {
            ServerSystem::Github => Ok(core::ServerAddress::github()),
            ServerSystem::Jira | ServerSystem::Gitea => core::ServerAddress::parse(&address),
        };
        let address = address.map_err(|error| IssueConnectionError::Address {
            message: format!(
                "{} Use one such as https://{}.example.com, without a user name or a query.",
                sentence(&error),
                core::ServerSystem::from(system).name().to_lowercase()
            ),
        })?;
        let token = Token::parse(&token).map_err(|error| IssueConnectionError::Token {
            message: sentence(&error),
        })?;
        let trusted = trusted
            .map(core::TrustedCertificate::try_from)
            .transpose()?;
        let checked =
            CheckedServer::check(core::ServerSystem::from(system), address, token, trusted)?;
        Ok(Arc::new(CheckedIssueServer(checked)))
    }

    /// Asks the connected server with its token, trusting `certificate` in place of the one that the connection
    /// trusts, and saves nothing. `save` then makes it a new connection.
    pub fn check_certificate(
        &self,
        system: ServerSystem,
        reviewed_server_id: String,
        certificate: TrustedCertificate,
    ) -> Result<Arc<CheckedIssueServer>, IssueConnectionError> {
        let certificate = certificate.try_into()?;
        let checked = self.issues.check_certificate(
            core::ServerSystem::from(system),
            &reviewed_server_id,
            certificate,
        )?;
        Ok(Arc::new(CheckedIssueServer(checked)))
    }

    pub fn stop_trusting(&self, system: ServerSystem) -> Result<(), IssueConnectionError> {
        Ok(self
            .issues
            .stop_trusting(core::ServerSystem::from(system))?)
    }

    pub fn save(
        &self,
        checked: Arc<CheckedIssueServer>,
    ) -> Result<IssueServer, IssueConnectionError> {
        let server = self.issues.save(&checked.0)?;
        Ok(IssueServer::new(checked.0.system(), &server))
    }

    pub fn disconnect(&self, system: ServerSystem) -> Result<(), IssueConnectionError> {
        Ok(self.issues.disconnect(core::ServerSystem::from(system))?)
    }

    /// "Show pull requests from the task's branches", on until it is turned off. The board follows a change on its
    /// next reading.
    pub fn pulls_from_branches(&self) -> Result<bool, IssueConnectionError> {
        self.store
            .pulls_from_branches()
            .map_err(|error| IssueError::Settings(error).into())
    }

    pub fn set_pulls_from_branches(&self, on: bool) -> Result<(), IssueConnectionError> {
        self.store
            .set_pulls_from_branches(on)
            .map_err(|error| IssueError::Settings(error).into())
    }
}

#[derive(uniffi::Object)]
pub struct CheckedIssueServer(CheckedServer);

#[cfg(test)]
mod tests;
