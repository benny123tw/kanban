use std::num::NonZeroU64;
use std::time::Duration;

use kanban_core::issues::{
    Fingerprint, IssueServer, IssueServerStore, IssueServers, ServerAddress, ServerSystem,
    TrustedCertificate,
};
use kanban_core::{now_ms, BoardError, IssueKey, IssueProblem, IssueSystem, IssueValues, TypedKey};
use serde::de::IgnoredAny;
use serde::Deserialize;
use ureq::http::header::{HeaderName, ACCEPT};
use ureq::http::HeaderValue;
use ureq::Proxy;

use crate::error::{IssueError, ServerError};
use crate::http::{Client, Failure};
use crate::token::{Token, TokenStore};

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TEXT_CHARS: usize = 300;

/// A call can wait for a server or the keychain, so a caller holds no lock.
pub struct Issues<S> {
    pub(crate) servers: IssueServerStore,
    tokens: S,
    github_api: ServerAddress,
}

impl<S: TokenStore> Issues<S> {
    pub fn new(servers: IssueServerStore, tokens: S) -> Self {
        Self {
            servers,
            tokens,
            github_api: ServerAddress::github_api(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_github_api(self, github_api: ServerAddress) -> Self {
        Self { github_api, ..self }
    }

    pub fn servers(&self) -> Result<IssueServers, IssueError> {
        Ok(self.servers.load()?)
    }

    pub fn save(&self, checked: &CheckedServer) -> Result<IssueServer, IssueError> {
        let CheckedServer {
            system,
            address,
            token,
            trusted,
        } = checked;
        let server = IssueServer {
            trusted_certificate: trusted.clone(),
            ..IssueServer::new(address.clone())
        };
        let system = *system;
        let written = self.tokens.write(&server, token);
        let saved = written.map_err(IssueError::from).and_then(|()| {
            let replaced = self.servers.connect(system, server.clone())?;
            Ok(replaced)
        });
        // Nothing can find a token without the ID of its server, so the one that is no longer in the settings goes. The
        // outcome stands even when the keychain refuses that.
        let unused = match &saved {
            Ok(replaced) => replaced.as_ref(),
            Err(_) => Some(&server),
        };
        if let Some(unused) = unused {
            let _ = self.tokens.delete(unused);
        }
        saved.map(|_| server)
    }

    /// Asks the connected server with its token, trusting `certificate` in place of the one that the connection trusts,
    /// and saves nothing. [`Issues::save`] then makes it a new connection.
    pub fn check_certificate(
        &self,
        system: impl Into<ServerSystem>,
        reviewed_server_id: &str,
        certificate: TrustedCertificate,
    ) -> Result<CheckedServer, IssueError> {
        let system = system.into();
        let servers = self.servers()?;
        let server = servers
            .get(system)
            .ok_or(IssueError::NotConnected(system))?;
        if server.id != reviewed_server_id {
            return Err(BoardError::Invalid(format!(
                "The connection to {} changed while you reviewed the certificate",
                system.name()
            ))
            .into());
        }
        let token = self.token(system, server)?;
        CheckedServer::check(system, server.address.clone(), token, Some(certificate))
    }

    pub fn stop_trusting(&self, system: impl Into<ServerSystem>) -> Result<(), IssueError> {
        let system = system.into();
        if let Some(server) = self.servers()?.get(system) {
            self.servers.stop_trusting(system, &server.id)?;
        }
        Ok(())
    }

    pub fn disconnect(&self, system: impl Into<ServerSystem>) -> Result<(), IssueError> {
        let system = system.into();
        if let Some(server) = self.servers()?.get(system) {
            self.tokens.delete(server)?;
            self.servers.disconnect(system, &server.id)?;
        }
        Ok(())
    }

    pub fn key(&self, typed: TypedKey) -> Result<IssueKey, IssueError> {
        match typed {
            TypedKey::Issue(key) => Ok(key),
            TypedKey::Address(address) => {
                let key = self.servers()?.key_at(&address);
                key.ok_or(IssueError::UnknownAddress(address))
            }
            TypedKey::Task(id) => Err(IssueError::Task(id)),
        }
    }

    pub fn open(&self, system: impl Into<ServerSystem>) -> Result<Connection, IssueError> {
        let system = system.into();
        let servers = self.servers()?;
        let server = servers
            .get(system)
            .ok_or(IssueError::NotConnected(system))?;
        self.open_server(system, server)
    }

    pub(crate) fn open_server(
        &self,
        system: ServerSystem,
        server: &IssueServer,
    ) -> Result<Connection, IssueError> {
        let token = self.token(system, server)?;
        let trusted = server.trusted_certificate.as_ref();
        let trusted = trusted.map(|certificate| certificate.sha256);
        let api = match system {
            ServerSystem::GitHub => self.github_api.clone(),
            ServerSystem::Jira | ServerSystem::Gitea => server.address.clone(),
        };
        let address = server.address.clone();
        Ok(Connection::new(system, address, api, &token, trusted))
    }

    fn token(&self, system: ServerSystem, server: &IssueServer) -> Result<Token, IssueError> {
        let token = self.tokens.read(server)?;
        token.ok_or_else(|| IssueError::NoToken(system, server.address.clone()))
    }
}

pub struct CheckedServer {
    system: ServerSystem,
    address: ServerAddress,
    token: Token,
    trusted: Option<TrustedCertificate>,
}

impl CheckedServer {
    /// GitHub is always at `https://github.com`, whatever `address` says, and has a certificate that macOS trusts.
    pub fn check(
        system: impl Into<ServerSystem>,
        address: ServerAddress,
        token: Token,
        trusted: Option<TrustedCertificate>,
    ) -> Result<Self, IssueError> {
        let system = system.into();
        let api = match system {
            ServerSystem::GitHub => ServerAddress::github_api(),
            ServerSystem::Jira | ServerSystem::Gitea => address.clone(),
        };
        Self::check_at(system, address, api, token, trusted)
    }

    pub(crate) fn check_at(
        system: ServerSystem,
        address: ServerAddress,
        api: ServerAddress,
        token: Token,
        trusted: Option<TrustedCertificate>,
    ) -> Result<Self, IssueError> {
        let address = match system {
            ServerSystem::GitHub => ServerAddress::github(),
            ServerSystem::Jira | ServerSystem::Gitea => address,
        };
        let fingerprint = trusted.as_ref().map(|certificate| certificate.sha256);
        let connection = Connection::new(system, address.clone(), api, &token, fingerprint);
        connection.check()?;
        Ok(Self {
            system,
            address,
            token,
            trusted: trusted.filter(|_| connection.client.used_trusted_certificate()),
        })
    }

    pub fn system(&self) -> ServerSystem {
        self.system
    }
}

pub fn token_page(system: impl Into<ServerSystem>, address: &ServerAddress) -> String {
    let path = match system.into() {
        ServerSystem::Jira => {
            "/secure/ViewProfile.jspa?selectedTab=com.atlassian.pats.pats-plugin:jira-user-personal-access-tokens"
        }
        ServerSystem::Gitea => "/user/settings/applications",
        // A classic token, because GitHub doesn't let a fine-grained one read checks.
        ServerSystem::GitHub => {
            return format!("{}/settings/tokens/new?description=Kanban&scopes=repo", ServerAddress::github())
        }
    };
    format!("{address}{path}")
}

pub struct Connection {
    system: ServerSystem,
    /// The address of the server, which GitHub's API is not at
    address: ServerAddress,
    client: Client,
}

impl Connection {
    fn new(
        system: ServerSystem,
        address: ServerAddress,
        api: ServerAddress,
        token: &Token,
        trusted: Option<Fingerprint>,
    ) -> Self {
        let proxy = Proxy::try_from_env();
        Self::at(system, address, api, token, trusted, proxy, TIMEOUT)
    }

    #[cfg(test)]
    pub(crate) fn with(
        system: impl Into<ServerSystem>,
        address: ServerAddress,
        token: &Token,
        trusted: Option<Fingerprint>,
        proxy: Option<Proxy>,
        timeout: Duration,
    ) -> Self {
        let system = system.into();
        Self::at(
            system,
            address.clone(),
            address,
            token,
            trusted,
            proxy,
            timeout,
        )
    }

    /// `api` is where the requests go, which is `address` but for GitHub.
    pub(crate) fn at(
        system: ServerSystem,
        address: ServerAddress,
        api: ServerAddress,
        token: &Token,
        trusted: Option<Fingerprint>,
        proxy: Option<Proxy>,
        timeout: Duration,
    ) -> Self {
        let scheme = match system {
            ServerSystem::Jira | ServerSystem::GitHub => "Bearer",
            ServerSystem::Gitea => "token",
        };
        let authorization = HeaderValue::from_str(&format!("{scheme} {}", token.secret()))
            .expect("a token is visible ASCII");
        let headers = match system {
            ServerSystem::Jira | ServerSystem::Gitea => Vec::new(),
            ServerSystem::GitHub => vec![
                (
                    ACCEPT,
                    HeaderValue::from_static("application/vnd.github+json"),
                ),
                (
                    HeaderName::from_static("x-github-api-version"),
                    HeaderValue::from_static("2022-11-28"),
                ),
            ],
        };
        // macOS trusts github.com's certificate, so one trusted in Kanban could only be someone else's.
        let trusted = trusted.filter(|_| system != ServerSystem::GitHub);
        Self {
            system,
            address,
            client: Client::new(api, authorization, headers, trusted, proxy, timeout),
        }
    }

    pub(crate) fn system(&self) -> ServerSystem {
        self.system
    }

    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    pub(crate) fn address(&self) -> &ServerAddress {
        &self.address
    }

    pub fn check(&self) -> Result<(), IssueError> {
        let answer = match self.system {
            ServerSystem::Jira => {
                #[derive(Deserialize)]
                struct Myself {
                    #[serde(rename = "displayName")]
                    _display_name: String,
                }
                self.client.get("/rest/api/2/myself").map(|_: Myself| ())
            }
            // It needs the issue permission alone. The other endpoints that take a token need more.
            ServerSystem::Gitea => self
                .client
                .get("/api/v1/repos/issues/search?limit=1")
                .map(|_: Vec<IgnoredAny>| ()),
            // Any token that GitHub takes may ask it.
            ServerSystem::GitHub => {
                #[derive(Deserialize)]
                struct User {
                    #[serde(rename = "login")]
                    _login: String,
                }
                self.client.get("/user").map(|_: User| ())
            }
        };
        answer.map_err(|failure| self.error(None, failure).into())
    }

    /// `key` is of this connection's system.
    pub fn read(&self, key: &IssueKey) -> Result<IssueValues, ServerError> {
        let answer = match key.system() {
            IssueSystem::Jira => self.jira(key),
            IssueSystem::Gitea => self.gitea(key),
        };
        answer.map_err(|failure| self.error(Some(key), failure))
    }

    pub(crate) fn error(&self, key: Option<&IssueKey>, failure: Failure) -> ServerError {
        let mut refusal = failure.refusal;
        if self.system == ServerSystem::GitHub {
            // github.com has a certificate that macOS trusts, so one that it refuses is never offered.
            refusal.iter_mut().for_each(|refusal| refusal.offer = None);
        }
        ServerError {
            system: self.system,
            address: self.address.clone(),
            key: key.cloned(),
            problem: failure.problem,
            ts_ms: now_ms(),
            refusal,
            retry_at_ms: failure.retry_at_ms.and_then(NonZeroU64::new),
        }
    }

    fn jira(&self, key: &IssueKey) -> Result<IssueValues, Failure> {
        #[derive(Deserialize)]
        struct Issue {
            key: String,
            fields: Fields,
        }
        #[derive(Deserialize)]
        struct Fields {
            summary: String,
            status: Status,
            assignee: Option<User>,
        }
        #[derive(Deserialize)]
        struct Status {
            name: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct User {
            display_name: String,
        }
        let key = key.bare();
        let issue: Issue = self.client.get(&format!(
            "/rest/api/2/issue/{key}?fields=summary,status,assignee"
        ))?;
        let key = IssueKey::jira(&issue.key).ok_or(IssueProblem::UnexpectedAnswer)?;
        let assignee = issue.fields.assignee.map(|user| user.display_name);
        Ok(self.values(
            key,
            &issue.fields.summary,
            &issue.fields.status.name,
            assignee,
        ))
    }

    fn gitea(&self, key: &IssueKey) -> Result<IssueValues, Failure> {
        #[derive(Deserialize)]
        struct Issue {
            number: u64,
            title: String,
            state: State,
            assignees: Option<Vec<User>>,
            pull_request: Option<IgnoredAny>,
            repository: Repository,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum State {
            Open,
            Closed,
        }
        #[derive(Deserialize)]
        struct User {
            login: String,
            #[serde(default)]
            full_name: String,
        }
        #[derive(Deserialize)]
        struct Repository {
            full_name: String,
        }
        let (repository, number) = (key.name(), key.number());
        let issue: Issue = self
            .client
            .get(&format!("/api/v1/repos/{repository}/issues/{number}"))?;
        if issue.pull_request.is_some() {
            return Err(IssueProblem::PullRequest.into());
        }
        let key = IssueKey::gitea_issue(&issue.repository.full_name, issue.number)
            .ok_or(IssueProblem::UnexpectedAnswer)?;
        let status = match issue.state {
            State::Open => "Open",
            State::Closed => "Closed",
        };
        let names = issue.assignees.unwrap_or_default().into_iter();
        let names = names.map(|user| match user.full_name.trim() {
            "" => user.login,
            name => name.to_owned(),
        });
        let assignee = names.collect::<Vec<_>>().join(", ");
        Ok(self.values(key, &issue.title, status, Some(assignee)))
    }

    fn values(
        &self,
        key: IssueKey,
        title: &str,
        status: &str,
        assignee: Option<String>,
    ) -> IssueValues {
        let title = match one_line(title) {
            title if title.is_empty() => key.shown(),
            title => title,
        };
        IssueValues {
            title,
            status: one_line(status),
            assignee: assignee
                .map(|name| one_line(&name))
                .filter(|name| !name.is_empty()),
            // Built from the configured address, because the answer could name any other one.
            url: self.address.issue_url(&key),
            key,
            read_ms: now_ms(),
        }
    }
}

/// These texts are printed in a terminal and put in a handoff. A control character could drive the terminal, and an
/// invisible one could give an agent text that nobody sees, or make a line read as something else.
pub(crate) fn one_line(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|&c| c.is_whitespace() || is_joiner(c) || !(c.is_control() || is_invisible(c)))
        .collect();
    if text.chars().all(|c| c.is_whitespace() || is_joiner(c)) {
        return String::new();
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(MAX_TEXT_CHARS).collect()
}

/// Emoji need U+200D and U+FE0F. Persian and some scripts of India need U+200C.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe0f}')
}

/// `Default_Ignorable_Code_Point` of Unicode, with the marks for annotations (U+FFF9 to U+FFFB)
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
pub(crate) mod tests;
