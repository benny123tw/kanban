pub(crate) mod server;

use super::*;
use crate::certificate::tests::{TestAuthority, TestCertificate, Validity};
use crate::token::TokenError;
use kanban_core::issues::TaskIssue;
use kanban_core::{BoardError, Kanban, TaskCommand, TypedKey};
use server::{redirect, respond, Server, TlsServer};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

const TOKEN: &str = "fake-token-for-tests";

fn token() -> Token {
    Token::parse(TOKEN).unwrap()
}

fn key(text: &str) -> IssueKey {
    match TypedKey::parse(text) {
        Ok(TypedKey::Issue(key)) => key,
        other => panic!("{text}: {other:?}"),
    }
}

impl Server {
    fn connection(&self, system: IssueSystem) -> Connection {
        connection(system, &self.address)
    }
}

fn connection(system: IssueSystem, address: &str) -> Connection {
    connection_with(system, address, None, TIMEOUT)
}

fn connection_with(
    system: IssueSystem,
    address: &str,
    proxy: Option<Proxy>,
    timeout: Duration,
) -> Connection {
    let address = ServerAddress::parse(address).unwrap();
    Connection::with(system, address, &token(), None, proxy, timeout)
}

const JIRA_ISSUE: &str = r#"{"id": "1", "key": "AUTH-123", "fields": {
    "summary": "Login redirect drops the query string",
    "status": {"name": "In Progress", "id": "3"},
    "assignee": {"name": "dana", "displayName": "Dana Reyes"}}}"#;

fn gitea_issue(change: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut issue = serde_json::json!({
        "id": 1, "number": 45, "title": "Print view cuts off the last page", "state": "open",
        "assignee": null, "assignees": null, "pull_request": null,
        "repository": {"id": 1, "name": "web", "owner": "acme", "full_name": "acme/web"}
    });
    change(&mut issue);
    issue.to_string()
}

fn problem(connection: &Connection, issue: &str) -> IssueProblem {
    let error = connection.read(&key(issue)).unwrap_err();
    assert_hides_the_token(&error);
    error.problem
}

fn assert_hides_the_token(error: &(impl std::fmt::Display + std::fmt::Debug)) {
    let text = format!("{error} {error:?} {error:#?}");
    assert!(!text.contains(TOKEN), "{text}");
}

#[test]
fn a_jira_issue_is_read_with_the_bearer_token() {
    let server = Server::json(JIRA_ISSUE);
    let jira = connection(IssueSystem::Jira, &format!("{}/jira/", server.address));
    let before = now_ms();
    let issue = jira.read(&key("AUTH-123")).unwrap();
    assert!((before..=now_ms()).contains(&issue.read_ms));
    assert_eq!(
        issue,
        IssueValues {
            key: key("AUTH-123"),
            title: "Login redirect drops the query string".into(),
            status: "In Progress".into(),
            assignee: Some("Dana Reyes".into()),
            url: format!("{}/jira/browse/AUTH-123", server.address),
            read_ms: issue.read_ms,
        }
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    let path = "/jira/rest/api/2/issue/AUTH-123?fields=summary,status,assignee";
    assert!(
        request.starts_with(&format!("GET {path} HTTP/1.1\r\n")),
        "{request}"
    );
    let header = format!("\r\nauthorization: Bearer {TOKEN}\r\n");
    assert!(request.contains(&header), "{request}");
}

#[test]
fn a_gitea_issue_is_read_with_its_own_token_scheme() {
    let server = Server::json(gitea_issue(|_| ()));
    let gitea = server.connection(IssueSystem::Gitea);
    let issue = gitea.read(&key("acme/web#45")).unwrap();
    assert_eq!(issue.key.stored(), "gitea:acme/web#45");
    assert_eq!(issue.title, "Print view cuts off the last page");
    assert_eq!((issue.status.as_str(), issue.assignee), ("Open", None));
    assert_eq!(issue.url, format!("{}/acme/web/issues/45", server.address));
    let request = &server.requests()[0];
    assert!(
        request.starts_with("GET /api/v1/repos/acme/web/issues/45 HTTP/1.1\r\n"),
        "{request}"
    );
    let header = format!("\r\nauthorization: token {TOKEN}\r\n");
    assert!(request.contains(&header), "{request}");
}

#[test]
fn gitea_names_every_assignee() {
    let server = Server::json(gitea_issue(|issue| {
        issue["state"] = "closed".into();
        issue["assignees"] = serde_json::json!([
            {"login": "dana", "full_name": "Dana Reyes"}, {"login": "sam", "full_name": ""}
        ]);
    }));
    let issue = server
        .connection(IssueSystem::Gitea)
        .read(&key("acme/web#45"));
    let issue = issue.unwrap();
    assert_eq!(issue.status, "Closed");
    assert_eq!(issue.assignee.as_deref(), Some("Dana Reyes, sam"));
}

#[test]
fn a_pull_request_is_not_an_issue() {
    let server = Server::json(gitea_issue(|issue| {
        issue["pull_request"] = serde_json::json!({"merged": false});
    }));
    let gitea = server.connection(IssueSystem::Gitea);
    let error = gitea.read(&key("acme/web#45")).unwrap_err();
    assert_eq!(error.problem, IssueProblem::PullRequest);
    assert_eq!(
        error.to_string(),
        "acme/web#45 is a pull request, not an issue."
    );
}

#[test]
fn an_issue_that_moved_has_the_key_of_its_new_place() {
    let server = Server::json(JIRA_ISSUE);
    let jira = server.connection(IssueSystem::Jira);
    let issue = jira.read(&key("OLD-7")).unwrap();
    assert_eq!(issue.key, key("AUTH-123"));
    assert!(issue.url.ends_with("/browse/AUTH-123"));

    let renamed = gitea_issue(|issue| issue["repository"]["full_name"] = "acme/site".into());
    let server = Server::new(move |path, stream| match path {
        "/api/v1/repos/acme/web/issues/45" => {
            redirect(stream, "/api/v1/repos/acme/site/issues/45");
        }
        _ => respond(stream, "200 OK", &renamed),
    });
    let gitea = server.connection(IssueSystem::Gitea);
    let issue = gitea.read(&key("acme/web#45")).unwrap();
    assert_eq!(issue.key, key("acme/site#45"));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn text_from_a_server_is_one_plain_line() {
    for (title, expected) in [
        ("a\\u001b[31mb\\u0007\\u009bc", "a[31mbc"),
        (" two\\r\\n\\tlines\\u2028here ", "two lines here"),
        ("\\u202egnp.exe\\u2066\\u200f", "gnp.exe"),
        ("\\u0000\\n", "AUTH-123"),
        ("Zażółć 日本", "Zażółć 日本"),
        // Tag characters spell out text that nobody sees.
        ("Fix\u{e0001}\u{e0053}\u{e0065}\u{e007f} it", "Fix it"),
        ("a\u{200b}b\u{2060}c\u{2064}d\u{feff}e", "abcde"),
        ("a\u{ad}b\u{34f}c\u{180e}d\u{3164}e\u{ffa0}f", "abcdef"),
        ("a\u{fe00}b\u{fe0e}c\u{e0100}d\u{e01ef}e\u{206f}f", "abcdef"),
        ("👩\u{200d}💻 ❤\u{fe0f}", "👩\u{200d}💻 ❤\u{fe0f}"),
        ("می\u{200c}خواهم", "می\u{200c}خواهم"),
        ("\u{200d}\u{fe0f}\u{200c}", "AUTH-123"),
    ] {
        let body = JIRA_ISSUE.replace("Login redirect drops the query string", title);
        let server = Server::json(body);
        let issue = server.connection(IssueSystem::Jira).read(&key("AUTH-123"));
        assert_eq!(issue.unwrap().title, expected);
    }
    let long = JIRA_ISSUE.replace("In Progress", &"é".repeat(5_000));
    let server = Server::json(long.replace("Dana Reyes", "\\u001b"));
    let issue = server.connection(IssueSystem::Jira).read(&key("AUTH-123"));
    let issue = issue.unwrap();
    assert_eq!(issue.status, "é".repeat(300));
    assert_eq!(issue.assignee, None);
}

#[test]
fn each_answer_that_is_no_issue_has_its_own_problem() {
    use IssueProblem::*;
    for (status, body, expected) in [
        ("401 Unauthorized", "{}", TokenRefused),
        ("403 Forbidden", "{}", NoPermission),
        ("404 Not Found", "{}", NotFound),
        ("429 Too Many Requests", "{}", Unavailable),
        ("500 Internal Server Error", JIRA_ISSUE, Unavailable),
        ("502 Bad Gateway", "<html>", Unavailable),
        ("503 Service Unavailable", "", Unavailable),
        ("204 No Content", "", UnexpectedAnswer),
        ("200 OK", "<html>Sign in</html>", UnexpectedAnswer),
        ("200 OK", "", UnexpectedAnswer),
        ("200 OK", "{}", UnexpectedAnswer),
        ("200 OK", "[]", UnexpectedAnswer),
        (
            "200 OK",
            r#"{"key": "x", "fields": {"summary": "", "status": {"name": ""}}}"#,
            UnexpectedAnswer,
        ),
    ] {
        let server = Server::new(move |_, stream| respond(stream, status, body));
        for (system, issue) in [
            (IssueSystem::Jira, "AUTH-1"),
            (IssueSystem::Gitea, "acme/web#1"),
        ] {
            let found = problem(&server.connection(system), issue);
            assert_eq!(found, expected, "{system:?} {status} {body}");
        }
    }
    let before = now_ms();
    let busy = Server::new(|_, stream| respond(stream, "503 Service Unavailable", ""));
    let error = busy.connection(IssueSystem::Jira).read(&key("AUTH-1"));
    let failed = error.unwrap_err().failed_read();
    assert_eq!(failed.problem, Unavailable);
    assert!((before..=now_ms()).contains(&failed.ts_ms));

    let not_http = Server::new(|_, stream| {
        let _ = stream.write_all(b"SSH-2.0-OpenSSH_9.9\r\n\r\n");
    });
    let jira = not_http.connection(IssueSystem::Jira);
    assert_eq!(problem(&jira, "AUTH-1"), UnexpectedAnswer);
}

#[test]
fn no_answer_is_no_answer() {
    let hangs_up = Server::new(|_, _| ());
    let jira = hangs_up.connection(IssueSystem::Jira);
    assert_eq!(problem(&jira, "AUTH-1"), IssueProblem::NoAnswer);

    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    for address in [
        format!("http://{}", free.unwrap()),
        "http://jira.invalid".into(),
    ] {
        let jira = connection(IssueSystem::Jira, &address);
        assert_eq!(
            problem(&jira, "AUTH-1"),
            IssueProblem::NoAnswer,
            "{address}"
        );
    }
}

#[test]
fn a_redirect_to_another_origin_is_not_followed() {
    let other = Server::json(JIRA_ISSUE);
    let port = other.address.rsplit(':').next().unwrap().to_owned();
    for location in [
        format!("{}/rest/api/2/issue/AUTH-123", other.address),
        format!("//127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        format!("https://127.0.0.1:{port}/"),
    ] {
        let to = location.clone();
        let server = Server::new(move |_, stream| redirect(stream, &to));
        let jira = server.connection(IssueSystem::Jira);
        let found = problem(&jira, "AUTH-123");
        assert_eq!(found, IssueProblem::UnexpectedAnswer, "{location}");
        assert_eq!(server.requests().len(), 1);
    }
    let received = other.requests();
    assert!(
        received.is_empty(),
        "the token went to another origin: {received:?}"
    );
}

#[test]
fn a_redirect_on_the_same_origin_is_followed_a_few_times() {
    let server = Server::new(|path, stream| match path {
        "/moved" => respond(stream, "200 OK", JIRA_ISSUE),
        "/loop" => redirect(stream, "/loop"),
        path if path.contains("LOOP-1") => redirect(stream, "/loop"),
        _ => redirect(stream, "/moved"),
    });
    let jira = server.connection(IssueSystem::Jira);
    assert!(jira.read(&key("AUTH-123")).is_ok());
    let requests = server.requests();
    assert!(requests.iter().all(|request| request.contains(TOKEN)));
    assert_eq!(requests.len(), 2);
    assert_eq!(problem(&jira, "LOOP-1"), IssueProblem::UnexpectedAnswer);
    assert_eq!(server.requests().len(), 2 + 1 + 3);

    let nowhere = Server::new(|_, stream| respond(stream, "302 Found", ""));
    let jira = nowhere.connection(IssueSystem::Jira);
    assert_eq!(problem(&jira, "AUTH-1"), IssueProblem::UnexpectedAnswer);
}

#[test]
fn one_deadline_covers_the_whole_read() {
    let pause = || thread::sleep(Duration::from_millis(100));
    let silent = Server::new(|_, _| thread::sleep(Duration::from_secs(30)));
    let drips = Server::new(move |_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
        while stream.write_all(b" ").is_ok() {
            pause();
        }
    });
    let drips_headers = Server::new(move |_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nX: ");
        while stream.write_all(b"x").is_ok() {
            pause();
        }
    });
    let slow_redirects = Server::new(move |_, stream| {
        thread::sleep(Duration::from_millis(300));
        redirect(stream, "/again");
    });
    for server in [silent, drips, drips_headers, slow_redirects] {
        let timeout = Duration::from_millis(500);
        let jira = connection_with(IssueSystem::Jira, &server.address, None, timeout);
        let started = Instant::now();
        assert_eq!(problem(&jira, "AUTH-1"), IssueProblem::NoAnswer);
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    }
}

#[test]
fn a_large_answer_is_dropped() {
    let padding = |bytes| format!("{}{JIRA_ISSUE}", " ".repeat(bytes));
    let fits = Server::json(padding(1024 * 1024));
    assert!(fits
        .connection(IssueSystem::Jira)
        .read(&key("AUTH-123"))
        .is_ok());

    let large = Server::json(padding(2 * 1024 * 1024));
    let jira = large.connection(IssueSystem::Jira);
    assert_eq!(problem(&jira, "AUTH-123"), IssueProblem::UnexpectedAnswer);

    let endless = Server::new(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        while stream.write_all(&[b' '; 64 * 1024]).is_ok() {}
    });
    let jira = endless.connection(IssueSystem::Jira);
    assert_eq!(problem(&jira, "AUTH-123"), IssueProblem::UnexpectedAnswer);
}

#[test]
fn an_untrusted_certificate_ends_the_connection_before_the_token() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    let certificate = CertificateDer::from_slice(include_bytes!("tests/localhost.cert.der"));
    let private_key = PrivatePkcs8KeyDer::from(&include_bytes!("tests/localhost.key.der")[..]);
    #[expect(deprecated, reason = "the client uses the same provider")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], PrivateKeyDer::Pkcs8(private_key))
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut stream = rustls::StreamOwned::new(tls, stream);
        let mut received = Vec::new();
        let error = stream.read_to_end(&mut received).unwrap_err();
        (received, error.kind())
    });
    let jira = connection(IssueSystem::Jira, &format!("https://localhost:{port}"));
    assert_eq!(problem(&jira, "AUTH-1"), IssueProblem::UntrustedCertificate);
    let (received, error) = server.join().unwrap();
    assert!(received.is_empty());
    assert_ne!(error, ErrorKind::WouldBlock);
}

/// Claude Code's sandbox lets a command reach the network through a proxy only.
#[test]
fn a_proxy_gets_a_tunnel_and_not_the_token() {
    let server = Server::json(JIRA_ISSUE);
    let proxy = Server::proxy_to(&server);
    let jira = connection_with(
        IssueSystem::Jira,
        "http://jira.acme.test",
        Some(Proxy::new(&proxy.address).unwrap()),
        TIMEOUT,
    );
    assert!(jira.read(&key("AUTH-123")).is_ok());
    let asked = proxy.requests();
    assert!(
        asked[0].starts_with("CONNECT jira.acme.test:80 "),
        "{asked:?}"
    );
    assert!(!asked[0].contains(TOKEN), "{asked:?}");
}

#[derive(Clone, Default)]
struct FakeTokens {
    saved: Arc<Mutex<BTreeMap<String, (ServerAddress, Token)>>>,
    broken: Option<TokenError>,
}

impl FakeTokens {
    fn ids(&self) -> Vec<String> {
        self.saved.lock().unwrap().keys().cloned().collect()
    }
}

impl TokenStore for FakeTokens {
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError> {
        self.broken.map_or(Ok(()), Err)?;
        let saved = self.saved.lock().unwrap().get(&server.id).cloned();
        let saved = saved.filter(|(address, _)| *address == server.address);
        Ok(saved.map(|(_, token)| token))
    }

    fn write(&self, server: &IssueServer, token: &Token) -> Result<(), TokenError> {
        self.broken.map_or(Ok(()), Err)?;
        let mut saved = self.saved.lock().unwrap();
        saved.insert(server.id.clone(), (server.address.clone(), token.clone()));
        Ok(())
    }

    fn delete(&self, server: &IssueServer) -> Result<(), TokenError> {
        self.broken.map_or(Ok(()), Err)?;
        self.saved.lock().unwrap().remove(&server.id);
        Ok(())
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    board: Kanban,
    tokens: FakeTokens,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            board: Kanban::open(dir.path()),
            dir,
            tokens: FakeTokens::default(),
        }
    }

    fn issues(&self) -> Issues<FakeTokens> {
        Issues::new(self.board.issue_servers(), self.tokens.clone())
    }

    fn connect(&self, system: IssueSystem, server: &Server) -> Result<IssueServer, IssueError> {
        self.issues().save(&checked(system, server)?)
    }

    fn servers(&self) -> IssueServers {
        self.board.issue_servers().load().unwrap()
    }
}

fn checked(system: IssueSystem, server: &Server) -> Result<CheckedServer, IssueError> {
    let address = ServerAddress::parse(&server.address).unwrap();
    CheckedServer::check(system, address, token(), None)
}

fn accepting_server() -> Server {
    Server::new(|path, stream| {
        let body = match path {
            "/rest/api/2/myself" => r#"{"name": "dana", "displayName": "Dana Reyes"}"#,
            "/api/v1/repos/issues/search?limit=1" => r#"[{"number": 1}]"#,
            _ => JIRA_ISSUE,
        };
        respond(stream, "200 OK", body);
    })
}

#[test]
fn a_connection_is_saved_after_the_server_took_the_token() {
    let f = Fixture::new();
    let server = accepting_server();
    let jira = f.connect(IssueSystem::Jira, &server).unwrap();
    let gitea = f.connect(IssueSystem::Gitea, &server).unwrap();
    assert_eq!(f.servers().jira, Some(jira.clone()));
    assert_eq!(f.servers().gitea, Some(gitea.clone()));
    assert_eq!(f.tokens.ids().len(), 2);
    let issue = f.issues().open(IssueSystem::Jira).unwrap();
    assert!(issue.read(&key("AUTH-123")).is_ok());

    let settings = f.dir.path().join("issue-servers.json");
    let settings = std::fs::read_to_string(settings).unwrap();
    assert!(!settings.contains(TOKEN), "{settings}");

    let again = f.connect(IssueSystem::Jira, &server).unwrap();
    assert_ne!(again.id, jira.id);
    let mut expected = [again.id, gitea.id];
    expected.sort();
    assert_eq!(f.tokens.ids(), expected, "the replaced token is deleted");
}

#[test]
fn a_check_saves_nothing() {
    let f = Fixture::new();
    let server = accepting_server();
    drop(checked(IssueSystem::Jira, &server).unwrap());
    assert_eq!(server.requests().len(), 1);
    assert_eq!(f.servers(), IssueServers::default());
    assert!(f.tokens.ids().is_empty());
}

#[test]
fn the_page_for_a_token_is_under_the_address_of_the_server() {
    let address = ServerAddress::parse("https://acme.test/tracker/").unwrap();
    assert_eq!(
        token_page(IssueSystem::Jira, &address),
        "https://acme.test/tracker/secure/ViewProfile.jspa?selectedTab=com.atlassian.pats.pats-plugin:jira-user-personal-access-tokens"
    );
    assert_eq!(
        token_page(IssueSystem::Gitea, &address),
        "https://acme.test/tracker/user/settings/applications"
    );
}

#[test]
fn github_is_always_github_com_and_its_token_page_makes_a_classic_token() {
    let f = Fixture::new();
    let api = Server::new(|path, stream| match path {
        "/user" => respond(stream, "200 OK", r#"{"login": "kim", "id": 1}"#),
        _ => respond(stream, "404 Not Found", "{}"),
    });
    let elsewhere = ServerAddress::parse("https://git.acme.test").unwrap();
    let at = ServerAddress::parse(&api.address).unwrap();
    let checked = CheckedServer::check_at(ServerSystem::GitHub, elsewhere, at, token(), None);
    let github = f.issues().save(&checked.unwrap()).unwrap();
    assert_eq!(github.address, ServerAddress::github());
    assert_eq!(f.servers().github, Some(github));
    assert_eq!(f.servers().gitea, None);
    let head = api.requests().remove(0).to_ascii_lowercase();
    assert!(head.starts_with("get /user "), "{head}");
    assert!(
        head.contains(&format!("authorization: bearer {TOKEN}")),
        "{head}"
    );

    let refusing = Server::new(|_, stream| respond(stream, "401 Unauthorized", "{}"));
    let at = ServerAddress::parse(&refusing.address).unwrap();
    let refused = CheckedServer::check_at(
        ServerSystem::GitHub,
        ServerAddress::github(),
        at,
        token(),
        None,
    );
    let message = refused.err().unwrap().to_string();
    assert_eq!(
        message,
        "GitHub refused the token. Change it in Settings › Issues & Pull Requests."
    );

    assert_eq!(
        token_page(ServerSystem::GitHub, &ServerAddress::github()),
        "https://github.com/settings/tokens/new?description=Kanban&scopes=repo"
    );
}

#[test]
fn github_never_uses_a_certificate_trusted_in_kanban() {
    let f = Fixture::new();
    let authority = TestAuthority::new();
    let posing = authority.issue(&["localhost"], Validity::long());
    let api = posing.serve(r#"{"login": "kim", "id": 1}"#);
    let at = ServerAddress::parse(&api.address).unwrap();
    let github = IssueServer {
        trusted_certificate: Some(posing.trusted()),
        ..IssueServer::new(ServerAddress::github())
    };
    let store = f.board.issue_servers();
    store.connect(ServerSystem::GitHub, github.clone()).unwrap();
    f.tokens.write(&github, &token()).unwrap();

    let round = f.issues().with_github_api(at.clone());
    let error = round.open(ServerSystem::GitHub).unwrap().check();
    let Err(IssueError::Server(error)) = error else {
        panic!("{error:?}")
    };
    assert_eq!(error.problem, IssueProblem::UntrustedCertificate);
    let checked = CheckedServer::check_at(
        ServerSystem::GitHub,
        ServerAddress::github(),
        at,
        token(),
        Some(posing.trusted()),
    );
    assert!(checked.is_err());
    assert!(api.requests().is_empty(), "the token never left");
}

#[test]
fn a_connection_that_does_not_work_changes_nothing() {
    let f = Fixture::new();
    let saved = f.connect(IssueSystem::Gitea, &accepting_server()).unwrap();
    for (status, body, message) in [
        ("401 Unauthorized", "{}", "Gitea refused the token."),
        (
            "403 Forbidden",
            "{}",
            "Gitea accepted the token, but it can’t read issues. Give it the issue permission set to Read.",
        ),
        ("404 Not Found", "{}", "didn’t answer like a Gitea server."),
        (
            "503 Service Unavailable",
            "",
            "can’t answer right now. It may be restarting or busy, so try again in a few minutes.",
        ),
        ("200 OK", "<html>", "didn’t answer like a Gitea server."),
        ("200 OK", "{}", "didn’t answer like a Gitea server."),
    ] {
        let server = Server::new(move |_, stream| respond(stream, status, body));
        let error = f.connect(IssueSystem::Gitea, &server).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        assert!(error.app_message().contains(message));
        assert!(!error.app_message().contains("Settings"), "{}", error.app_message());
        assert_hides_the_token(&error);
        assert_eq!(f.servers().gitea.as_ref(), Some(&saved));
        assert_eq!(f.tokens.ids(), std::slice::from_ref(&saved.id));
    }
    let not_jira = Server::json("{}");
    assert!(f.connect(IssueSystem::Jira, &not_jira).is_err());
    assert_eq!(f.servers().jira, None);
}

#[test]
fn only_the_app_names_the_permission_for_the_local_network() {
    let error = |address: &str, problem| {
        IssueError::from(ServerError {
            system: ServerSystem::Gitea,
            address: ServerAddress::parse(address).unwrap(),
            key: None,
            problem,
            ts_ms: 1,
            refusal: None,
            retry_at_ms: None,
        })
    };
    let silent = error("http://gitea.local:3000", IssueProblem::NoAnswer);
    assert_eq!(silent.to_string(), "gitea.local:3000 didn’t answer.");
    assert_eq!(
        silent.app_message(),
        "gitea.local:3000 didn’t answer. If it’s on your local network, turn on Kanban in System Settings › Privacy & Security › Local Network, then try again."
    );
    let here = error("http://localhost:3000", IssueProblem::NoAnswer);
    assert_eq!(here.app_message(), "localhost:3000 didn’t answer.");
    let busy = error("http://gitea.local:3000", IssueProblem::Unavailable);
    assert_eq!(busy.app_message(), busy.to_string());
}

#[test]
fn no_permission_for_one_issue_says_nothing_about_the_others() {
    let error = |system, key| {
        let address = ServerAddress::parse("https://acme.test").unwrap();
        let problem = IssueProblem::NoPermission;
        let error = ServerError {
            system,
            address,
            key,
            problem,
            ts_ms: 1,
            refusal: None,
            retry_at_ms: None,
        };
        IssueError::from(error).app_message()
    };
    let (jira, gitea) = (ServerSystem::Jira, ServerSystem::Gitea);
    assert_eq!(
        error(jira, IssueKey::jira("AUTH-123")),
        "Jira accepted the token, but it can’t read AUTH-123."
    );
    assert_eq!(
        error(gitea, IssueKey::gitea("acme/web#45")),
        "Gitea accepted the token, but it can’t read acme/web#45. It needs the issue permission set to Read."
    );
    assert_eq!(
        error(gitea, None),
        "Gitea accepted the token, but it can’t read issues. Give it the issue permission set to Read."
    );
}

#[test]
fn a_token_and_its_server_are_saved_together_or_not_at_all() {
    let mut f = Fixture::new();
    f.tokens.broken = Some(TokenError::Locked);
    let error = f.connect(IssueSystem::Jira, &accepting_server());
    assert!(matches!(error, Err(IssueError::Token(TokenError::Locked))));
    assert_eq!(f.servers(), IssueServers::default());

    f.tokens.broken = None;
    let settings = f.dir.path().join("issue-servers.json");
    std::fs::write(settings, r#"{"version": 99}"#).unwrap();
    let error = f.connect(IssueSystem::Jira, &accepting_server());
    assert!(matches!(
        error,
        Err(IssueError::Settings(BoardError::Unavailable(_)))
    ));
    assert!(f.tokens.ids().is_empty());
}

#[test]
fn disconnecting_deletes_the_token_and_keeps_the_links() {
    let mut f = Fixture::new();
    f.connect(IssueSystem::Jira, &accepting_server()).unwrap();
    let id = f
        .board
        .create_task("Fix login", "user", None, None, 1)
        .unwrap();
    let auth = key("AUTH-123");
    f.board
        .task_op(TaskCommand::Link(&auth), &id, None, "user", 2)
        .unwrap();
    let values = f
        .issues()
        .open(IssueSystem::Jira)
        .unwrap()
        .read(&auth)
        .unwrap();
    f.board
        .issue_copies()
        .record(&[(auth, Ok(values.clone()))])
        .unwrap();

    f.tokens.broken = Some(TokenError::Locked);
    let error = f.issues().disconnect(IssueSystem::Jira).unwrap_err();
    assert!(matches!(error, IssueError::Token(TokenError::Locked)));
    assert!(
        f.servers().jira.is_some(),
        "the token is still there, so the server is too"
    );

    f.tokens.broken = None;
    f.issues().disconnect(IssueSystem::Jira).unwrap();
    f.issues().disconnect(IssueSystem::Jira).unwrap();
    assert!(f.tokens.ids().is_empty());
    assert_eq!(f.servers(), IssueServers::default());
    let task = f.board.task_detail(&id, 10).unwrap().task;
    let TaskIssue { values: kept, .. } = task.issue.unwrap();
    assert_eq!(kept, Some(values));
}

#[test]
fn an_address_that_was_edited_gets_no_token() {
    let f = Fixture::new();
    let saved = f.connect(IssueSystem::Jira, &accepting_server()).unwrap();
    let other = accepting_server();
    let settings = f.dir.path().join("issue-servers.json");
    let text = std::fs::read_to_string(&settings).unwrap();
    let edited = text.replace(&saved.address.to_string(), &other.address);
    assert_ne!(edited, text);
    std::fs::write(&settings, edited).unwrap();
    let error = f.issues().open(IssueSystem::Jira).err().unwrap();
    assert!(
        matches!(&error, IssueError::NoToken(ServerSystem::Jira, at) if at.to_string() == other.address)
    );
    assert!(other.requests().is_empty());

    let again = f.connect(IssueSystem::Jira, &other).unwrap();
    assert_eq!(f.tokens.ids(), [again.id], "the old token is deleted too");
}

#[test]
fn a_server_without_a_connection_or_a_token_is_not_asked() {
    let f = Fixture::new();
    let error = |f: &Fixture| f.issues().open(IssueSystem::Jira).err().unwrap();
    assert_eq!(
        error(&f).to_string(),
        "Kanban isn’t connected to Jira. Connect it in Settings › Issues & Pull Requests."
    );
    assert_eq!(error(&f).app_message(), "Kanban isn’t connected to Jira.");
    let server = accepting_server();
    f.connect(IssueSystem::Jira, &server).unwrap();
    f.tokens.saved.lock().unwrap().clear();
    let reason = format!(
        "Kanban has no Jira token for {} in the macOS keychain.",
        server.address
    );
    assert_eq!(error(&f).app_message(), reason);
    assert_eq!(
        error(&f).to_string(),
        format!("{reason} Connect it again in Settings › Issues & Pull Requests.")
    );
    assert_eq!(
        server.requests().len(),
        1,
        "only the check of the connection"
    );
}

fn jira_answer() -> String {
    JIRA_ISSUE.replacen('{', r#"{"displayName": "Dana Reyes", "#, 1)
}

fn tls_connection(server: &TlsServer, trusted: Option<&TestCertificate>) -> Connection {
    let address = ServerAddress::parse(&server.address).unwrap();
    let trusted = trusted.map(TestCertificate::fingerprint);
    Connection::with(IssueSystem::Jira, address, &token(), trusted, None, TIMEOUT)
}

fn offer(error: &ServerError) -> TrustedCertificate {
    let refusal = error.refusal.as_ref().expect("a refused certificate");
    refusal
        .offer
        .as_ref()
        .expect("an offer")
        .certificate
        .clone()
}

#[test]
fn a_certificate_that_macos_refuses_can_be_trusted_for_one_connection() {
    let authority = TestAuthority::new();
    let long = authority.issue(&["localhost"], Validity::long());
    let server = long.serve(&jira_answer());
    let error = tls_connection(&server, None)
        .read(&key("AUTH-123"))
        .unwrap_err();
    assert_eq!(error.problem, IssueProblem::UntrustedCertificate);
    let refusal = error.refusal.as_deref().unwrap();
    let offered = refusal.offer.as_ref().unwrap();
    assert_eq!(offered.issued_to, ["localhost"]);
    assert_eq!(offered.issued_by, TestAuthority::NAME);
    assert_eq!(offered.certificate, long.trusted());
    let host = server.address.trim_start_matches("https://");
    // Linux has no limit on the days.
    let too_long = match cfg!(target_vendor = "apple") {
        true => ", and it is valid for longer than macOS allows",
        false => "",
    };
    let text = format!("Your Mac doesn’t trust the certificate of {host}: it was issued by an authority that your Mac doesn’t trust{too_long}. Kanban sent it nothing.");
    assert_eq!(error.to_string(), text);
    assert_eq!(IssueError::from(error.clone()).app_message(), text);
    assert_eq!((server.connections(), server.requests().len()), (1, 0));

    let jira = tls_connection(&server, Some(&long));
    jira.check().unwrap();
    let issue = jira.read(&key("AUTH-123")).unwrap();
    assert_eq!(issue.title, "Login redirect drops the query string");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|request| request.contains(TOKEN)));
}

#[test]
fn another_certificate_than_the_trusted_one_is_a_changed_one() {
    let authority = TestAuthority::new();
    let (trusted, shown) = (
        authority.issue(&["localhost"], Validity::long()),
        authority.issue(&["localhost"], Validity::long()),
    );
    let server = shown.serve(&jira_answer());
    let jira = tls_connection(&server, Some(&trusted));
    let error = jira.read(&key("AUTH-123")).unwrap_err();
    assert_eq!(error.problem, IssueProblem::CertificateChanged);
    assert_eq!(offer(&error), shown.trusted());
    let host = server.address.trim_start_matches("https://");
    let text = format!("The certificate of {host} changed, so Kanban sent it nothing.");
    assert_eq!(
        error.to_string(),
        format!("{text} Review it in Settings › Issues & Pull Requests.")
    );
    assert_eq!(IssueError::from(error).app_message(), text);
    assert!(server.requests().is_empty());
}

#[test]
fn a_certificate_for_another_name_or_out_of_its_dates_is_not_offered() {
    let authority = TestAuthority::new();
    let expired = Validity {
        from_secs: crate::certificate::tests::days(-800),
        to_secs: crate::certificate::tests::days(-400),
    };
    let many = ["a.test", "b.test", "c.test", "d.test", "e.test"];
    for (certificate, reason) in [
        (
            authority.issue(&["other.test"], Validity::long()),
            ": it was issued for other.test, not localhost. Kanban sent it nothing.",
        ),
        (
            authority.issue(&["a.test", "b.test"], Validity::long()),
            ": it was issued for a.test and b.test, not localhost. Kanban sent it nothing.",
        ),
        (
            authority.issue(&many, Validity::long()),
            ": it was issued for a.test, b.test, c.test and 2 more, not localhost. Kanban sent it nothing.",
        ),
        (
            authority.issue(&["localhost"], expired),
            ": it has expired. Kanban sent it nothing.",
        ),
    ] {
        let server = certificate.serve(&jira_answer());
        for trusted in [None, Some(&certificate)] {
            let error = tls_connection(&server, trusted)
                .read(&key("AUTH-1"))
                .unwrap_err();
            assert_eq!(error.problem, IssueProblem::UntrustedCertificate);
            assert_eq!(error.refusal.as_ref().unwrap().offer, None);
            assert!(error.to_string().ends_with(reason), "{error}");
        }
        assert!(server.requests().is_empty());
    }
}

#[test]
fn the_server_has_to_hold_the_key_of_the_trusted_certificate() {
    let authority = TestAuthority::new();
    let trusted = authority.issue(&["localhost"], Validity::long());
    let another = authority.issue(&["localhost"], Validity::long());
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        for (signing, works) in [(&trusted.key, true), (&another.key, false)] {
            let (certificate, signing) = (trusted.der.clone(), signing.clone_key());
            let server = TlsServer::speaking(&[version], certificate, signing, &jira_answer());
            let read = tls_connection(&server, Some(&trusted)).read(&key("AUTH-123"));
            assert_eq!(read.is_ok(), works, "{version:?}");
            assert_eq!(server.requests().len(), usize::from(works), "{version:?}");
        }
    }
}

#[test]
fn a_trusted_certificate_works_through_a_proxy() {
    let long = TestAuthority::new().issue(&["localhost"], Validity::long());
    let server = long.serve(&jira_answer());
    let proxy = Server::tunnel_to(&server.address);
    let address = ServerAddress::parse(&server.address).unwrap();
    let proxied = Some(Proxy::new(&proxy.address).unwrap());
    let trusted = Some(long.fingerprint());
    let jira = Connection::with(
        IssueSystem::Jira,
        address,
        &token(),
        trusted,
        proxied,
        TIMEOUT,
    );
    assert!(jira.read(&key("AUTH-123")).is_ok());
    let host = server.address.trim_start_matches("https://");
    let asked = proxy.requests();
    assert!(
        asked[0].starts_with(&format!("CONNECT {host} ")),
        "{asked:?}"
    );
    assert!(!asked[0].contains(TOKEN), "{asked:?}");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn http_and_a_server_that_does_not_answer_offer_nothing() {
    let certificate = TestAuthority::new().issue(&["localhost"], Validity::long());
    let server = Server::json(JIRA_ISSUE);
    let address = ServerAddress::parse(&server.address).unwrap();
    let trusted = Some(certificate.fingerprint());
    let jira = Connection::with(IssueSystem::Jira, address, &token(), trusted, None, TIMEOUT);
    assert!(jira.read(&key("AUTH-123")).is_ok());

    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let address = ServerAddress::parse(&format!("https://localhost:{}", free.port())).unwrap();
    let jira = Connection::with(IssueSystem::Jira, address, &token(), trusted, None, TIMEOUT);
    let error = jira.read(&key("AUTH-123")).unwrap_err();
    assert_eq!(
        (error.problem, error.refusal),
        (IssueProblem::NoAnswer, None)
    );
}

impl Fixture {
    fn connect_trusting(&self, server: &TlsServer, trusted: &TestCertificate) -> IssueServer {
        let saved = IssueServer {
            trusted_certificate: Some(trusted.trusted()),
            ..IssueServer::new(ServerAddress::parse(&server.address).unwrap())
        };
        self.tokens.write(&saved, &token()).unwrap();
        self.board
            .issue_servers()
            .connect(IssueSystem::Jira, saved.clone())
            .unwrap();
        saved
    }
}

fn server_error(error: IssueError) -> ServerError {
    match error {
        IssueError::Server(error) => error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn trust_and_connect_keeps_the_certificate_with_that_connection_alone() {
    let f = Fixture::new();
    let long = TestAuthority::new().issue(&["localhost"], Validity::long());
    let server = long.serve(&jira_answer());
    let address = ServerAddress::parse(&server.address).unwrap();
    let check =
        |trusted| CheckedServer::check(IssueSystem::Jira, address.clone(), token(), trusted);
    let refused = server_error(check(None).err().unwrap());
    let checked = check(Some(offer(&refused))).unwrap();
    let saved = f.issues().save(&checked).unwrap();
    assert_eq!(saved.trusted_certificate, Some(long.trusted()));
    assert_eq!(f.servers().jira, Some(saved.clone()));
    let jira = f.issues().open(IssueSystem::Jira).unwrap();
    assert!(jira.read(&key("AUTH-123")).is_ok());

    let other = accepting_server();
    f.connect(IssueSystem::Gitea, &other).unwrap();
    assert_eq!(f.servers().gitea.unwrap().trusted_certificate, None);
    let address = ServerAddress::parse(&other.address).unwrap();
    let unneeded = CheckedServer::check(IssueSystem::Gitea, address, token(), Some(long.trusted()));
    let unneeded = f.issues().save(&unneeded.unwrap()).unwrap();
    assert_eq!(unneeded.trusted_certificate, None, "not needed for http");
    let again = check(None).err().unwrap();
    assert_eq!(
        server_error(again).problem,
        IssueProblem::UntrustedCertificate
    );
    assert_eq!(f.servers().jira, Some(saved));
}

#[test]
fn stop_trusting_and_disconnect_delete_the_trusted_certificate() {
    let f = Fixture::new();
    let long = TestAuthority::new().issue(&["localhost"], Validity::long());
    let server = long.serve(&jira_answer());
    let saved = f.connect_trusting(&server, &long);
    f.issues().stop_trusting(IssueSystem::Gitea).unwrap();
    assert_eq!(f.servers().jira, Some(saved.clone()));
    f.issues().stop_trusting(IssueSystem::Jira).unwrap();
    let kept = f.servers().jira.unwrap();
    assert_eq!(
        (&kept.id, kept.trusted_certificate.as_ref()),
        (&saved.id, None)
    );
    let error = f
        .issues()
        .open(IssueSystem::Jira)
        .unwrap()
        .check()
        .err()
        .unwrap();
    assert_eq!(
        server_error(error).problem,
        IssueProblem::UntrustedCertificate
    );

    f.connect_trusting(&server, &long);
    f.issues().disconnect(IssueSystem::Jira).unwrap();
    assert_eq!(f.servers(), IssueServers::default());
    assert!(
        !std::fs::read_to_string(f.dir.path().join("issue-servers.json"))
            .unwrap()
            .contains(&long.fingerprint().to_string())
    );
}

#[test]
fn a_new_certificate_is_checked_before_the_connection_trusts_it() {
    let f = Fixture::new();
    let authority = TestAuthority::new();
    let (old, new) = (
        authority.issue(&["localhost"], Validity::long()),
        authority.issue(&["localhost"], Validity::long()),
    );
    let server = new.serve(&jira_answer());
    let saved = f.connect_trusting(&server, &old);
    let changed = f
        .issues()
        .open(IssueSystem::Jira)
        .unwrap()
        .check()
        .err()
        .unwrap();
    let changed = server_error(changed);
    assert_eq!(changed.problem, IssueProblem::CertificateChanged);

    let other = authority.issue(&["localhost"], Validity::long());
    let wrong = f
        .issues()
        .check_certificate(IssueSystem::Jira, &saved.id, other.trusted());
    let wrong = server_error(wrong.err().unwrap());
    assert_eq!(wrong.problem, IssueProblem::CertificateChanged);
    assert_eq!(f.servers().jira, Some(saved.clone()));
    let replaced = f
        .issues()
        .check_certificate(IssueSystem::Jira, "replaced", offer(&changed));
    assert!(
        matches!(&replaced, Err(IssueError::Settings(BoardError::Invalid(why)))
            if why == "The connection to Jira changed while you reviewed the certificate"),
        "{:?}",
        replaced.err()
    );

    let checked = f
        .issues()
        .check_certificate(IssueSystem::Jira, &saved.id, offer(&changed));
    let trusted = f.issues().save(&checked.unwrap()).unwrap();
    assert_ne!(trusted.id, saved.id);
    assert_eq!(trusted.trusted_certificate, Some(new.trusted()));
    assert_eq!(f.tokens.ids(), std::slice::from_ref(&trusted.id));
    let jira = f.issues().open(IssueSystem::Jira).unwrap();
    assert!(jira.read(&key("AUTH-123")).is_ok());

    f.issues().disconnect(IssueSystem::Jira).unwrap();
    let error = f
        .issues()
        .check_certificate(IssueSystem::Jira, &trusted.id, new.trusted());
    assert!(matches!(
        error,
        Err(IssueError::NotConnected(ServerSystem::Jira))
    ));
}
