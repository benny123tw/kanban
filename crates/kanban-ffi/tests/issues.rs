use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use kanban_core::issues::{IssueServer as SavedServer, IssueServerStore, ServerAddress};
use kanban_core::{IssueKey, IssueSystem as CoreSystem, Kanban, TaskCommand};
use kanban_ffi::{
    issue_server_address, Board, IssueConnectionError, IssueConnections, IssueServerAddress,
    IssueSystem, TrustedCertificate,
};

#[path = "../../kanban-issues/src/connection/tests/server.rs"]
#[allow(dead_code)]
mod server;

const TOKEN: &str = "fake-token-for-tests";

/// Nothing here saves a token, reads one, or deletes one, because `IssueConnections` uses the login keychain.
struct Fixture {
    dir: tempfile::TempDir,
    board: Arc<Board>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap().to_owned();
        let board = Board::new(Some(path), Default::default()).unwrap();
        Self { dir, board }
    }

    fn connections(&self) -> Arc<IssueConnections> {
        self.board.issue_connections()
    }

    fn save_address(&self, system: CoreSystem, address: &str) -> String {
        let server = SavedServer::new(ServerAddress::parse(address).unwrap());
        let store = IssueServerStore::new(self.dir.path());
        store.connect(system, server.clone()).unwrap();
        server.id
    }

    fn connect(&self, address: &str, token: &str) -> Option<IssueConnectionError> {
        self.connect_trusting(address, token, None)
    }

    fn connect_trusting(
        &self,
        address: &str,
        token: &str,
        trusted: Option<TrustedCertificate>,
    ) -> Option<IssueConnectionError> {
        let connections = self.connections();
        let (address, token) = (address.into(), token.into());
        let result = connections.connect(IssueSystem::Gitea, address, token, trusted);
        assert!(
            !self.dir.path().join("issue-servers.json").exists(),
            "connect saves nothing"
        );
        result.err()
    }
}

/// Answers every request with `status` and `body`.
fn server(status: &'static str, body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    address
}

#[test]
fn the_connections_are_those_of_the_data_directory() {
    let (one, other) = (Fixture::new(), Fixture::new());
    let id = one.save_address(CoreSystem::Jira, "https://Jira.acme.test:443/tracker/");
    let servers = one.connections().servers().unwrap();
    let [jira] = &servers[..] else {
        panic!("{servers:?}")
    };
    assert_eq!((&jira.id, jira.system), (&id, IssueSystem::Jira));
    let page = "https://jira.acme.test/tracker/secure/ViewProfile.jspa?selectedTab=com.atlassian.pats.pats-plugin:jira-user-personal-access-tokens";
    assert_eq!(
        jira.address,
        IssueServerAddress {
            url: "https://jira.acme.test/tracker".into(),
            host: "jira.acme.test".into(),
            is_exposed: false,
            token_page: page.into(),
        }
    );
    assert_eq!(other.connections().servers().unwrap(), []);

    let again = one.save_address(CoreSystem::Gitea, "http://git.acme.test:3000");
    let servers = one.connections().servers().unwrap();
    assert_eq!(servers[1].id, again);
    assert_eq!(servers[1].address.host, "git.acme.test:3000");
    assert!(servers[1].address.is_exposed);
}

#[test]
fn an_address_is_read_while_it_is_typed() {
    let read = |text: &str| issue_server_address(IssueSystem::Gitea, text.into());
    for text in ["", "http://", "two words", "https://dana@git.acme.test"] {
        assert_eq!(read(text), None, "{text}");
    }
    let here = read("http://localhost:3000").unwrap();
    assert!(!here.is_exposed);
    let address = read(" git.acme.test/ ").unwrap();
    assert_eq!(address.url, "https://git.acme.test");
    assert_eq!(
        address.token_page,
        "https://git.acme.test/user/settings/applications"
    );
}

#[test]
fn connect_saves_nothing_and_says_what_to_change() {
    use IssueConnectionError::{Address, Other, Token};

    // Nothing in the address or the token is wrong when the server does not answer.
    let f = Fixture::new();
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    let host = nowhere.trim_start_matches("http://").to_owned();
    let error = f.connect(&nowhere, TOKEN).unwrap();
    assert_eq!(
        error,
        Other {
            message: format!("{host} didn’t answer.")
        }
    );

    for (status, about, text) in [
        ("401 Unauthorized", "token", "Gitea refused the token."),
        (
            "403 Forbidden",
            "token",
            "Gitea accepted the token, but it can’t read issues. Give it the issue permission set to Read.",
        ),
        ("404 Not Found", "address", "didn’t answer like a Gitea server."),
        ("503 Service Unavailable", "other", "can’t answer right now."),
    ] {
        let error = f.connect(&server(status, "{}"), TOKEN).unwrap();
        let (found, message) = match &error {
            Address { message } => ("address", message),
            Token { message } => ("token", message),
            Other { message } => ("other", message),
            _ => panic!("a certificate error for status {status}"),
        };
        assert_eq!(found, about, "{error}");
        assert!(message.contains(text), "{message}");
        assert!(!message.contains("Settings ›"), "{message}");
        assert!(!format!("{error} {error:?}").contains(TOKEN));
    }
    assert_eq!(f.connect(&server("200 OK", "[]"), TOKEN), None);
}

#[test]
fn what_was_typed_is_checked_before_any_request() {
    let f = Fixture::new();
    for (system, name) in [(IssueSystem::Jira, "jira"), (IssueSystem::Gitea, "gitea")] {
        let result = f
            .connections()
            .connect(system, "two words".into(), TOKEN.into(), None);
        let message = format!(
            "“two words” isn’t the address of a server. Use one such as https://{name}.example.com, without a user name or a query."
        );
        assert_eq!(
            result.err(),
            Some(IssueConnectionError::Address { message })
        );
    }
    let error = f.connect("https://git.acme.test", "fake token").unwrap();
    assert_eq!(
        error,
        IssueConnectionError::Token {
            message: "This isn’t an access token. A token has 1 to 1024 characters without spaces."
                .into()
        }
    );
}

#[test]
fn a_settings_file_that_cannot_be_read_says_so() {
    let f = Fixture::new();
    let file = f.dir.path().join("issue-servers.json");
    std::fs::write(&file, r#"{"version": 99}"#).unwrap();
    let message = format!("{} comes from a newer version of Kanban.", file.display());
    let error = f.connections().servers().unwrap_err();
    assert_eq!(error, IssueConnectionError::Other { message });
}

#[test]
fn a_system_without_a_connection_needs_no_keychain() {
    let f = Fixture::new();
    let error = f.connections().check(IssueSystem::Jira).unwrap_err();
    assert_eq!(error.to_string(), "Kanban isn’t connected to Jira.");
    f.connections().disconnect(IssueSystem::Jira).unwrap();
}

#[test]
fn the_snapshot_counts_the_linked_tasks_that_are_not_archived() {
    let f = Fixture::new();
    let kanban = Kanban::open(f.dir.path());
    let jira = IssueKey::jira("AUTH-123").unwrap();
    let gitea = IssueKey::gitea("acme/web#45").unwrap();
    let mut ids = Vec::new();
    for issue in [Some(&jira), Some(&jira), Some(&jira), Some(&gitea), None] {
        let id = kanban.create_task("A task", "user", None, None, 1).unwrap();
        if let Some(issue) = issue {
            kanban
                .task_op(TaskCommand::Link(issue), &id, None, "user", 2)
                .unwrap();
        }
        ids.push(id);
    }
    for id in &ids[..2] {
        kanban
            .task_op(TaskCommand::Done, id, None, "user", 3)
            .unwrap();
    }
    kanban
        .task_op(TaskCommand::Archive, &ids[1], None, "user", 4)
        .unwrap();
    let linked = f.board.snapshot().unwrap().linked_tasks;
    assert_eq!(linked[&IssueSystem::Jira], 2, "one is done");
    assert_eq!(linked[&IssueSystem::Gitea], 1);

    kanban
        .task_op(TaskCommand::Unlink, &ids[3], None, "user", 5)
        .unwrap();
    let linked = f.board.snapshot().unwrap().linked_tasks;
    assert_eq!(linked.get(&IssueSystem::Gitea), None);
}

/// The certificate of `localhost` and `127.0.0.1` that signs itself, which nothing on the Mac trusts
const CERTIFICATE: &[u8] =
    include_bytes!("../../kanban-issues/src/connection/tests/localhost.cert.der");
const KEY: &[u8] = include_bytes!("../../kanban-issues/src/connection/tests/localhost.key.der");

/// A server that shows the committed certificate of `localhost`
fn tls_server(body: &str) -> server::TlsServer {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    let certificate = CertificateDer::from_slice(CERTIFICATE).into_owned();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY.to_vec()));
    server::TlsServer::new(certificate, key, body)
}

#[test]
fn a_certificate_that_macos_refuses_can_be_trusted_for_the_connection() {
    use IssueConnectionError::{CertificateChanged, Other, UntrustedCertificate};

    let f = Fixture::new();
    let server = tls_server("[]");
    let address = server.address.clone();
    let host = address.trim_start_matches("https://");
    let Some(UntrustedCertificate {
        message,
        certificate,
    }) = f.connect(&address, TOKEN)
    else {
        panic!("not offered");
    };
    let text = format!("Your Mac doesn’t trust the certificate of {host}");
    assert!(message.starts_with(&text), "{message}");
    assert!(!message.contains("Settings ›"), "{message}");
    assert_eq!(certificate.issued_to, ["localhost", "127.0.0.1"]);
    assert_eq!(certificate.issued_by, "Kanban test certificate");
    let trusted = &certificate.certificate;
    let sha256 = kanban_core::issues::Fingerprint::of(CERTIFICATE).to_string();
    assert_eq!(trusted.sha256, sha256);
    // 2026-12-21 16:04:13 and 2126-11-27 16:04:13
    assert_eq!(
        (trusted.not_before_ms, trusted.not_after_ms),
        (1_797_869_053_000, 4_951_469_053_000)
    );

    assert_eq!(
        f.connect_trusting(&address, TOKEN, Some(trusted.clone())),
        None
    );
    let upper = TrustedCertificate {
        sha256: sha256.to_uppercase(),
        ..trusted.clone()
    };
    assert_eq!(f.connect_trusting(&address, TOKEN, Some(upper)), None);
    let another = TrustedCertificate {
        sha256: "0".repeat(64),
        ..trusted.clone()
    };
    let changed = f.connect_trusting(&address, TOKEN, Some(another));
    let changed_text = format!("The certificate of {host} changed, so Kanban sent it nothing.");
    assert_eq!(
        changed,
        Some(CertificateChanged {
            message: changed_text,
            certificate: certificate.clone()
        })
    );
    let wrong = TrustedCertificate {
        sha256: "3fa2".into(),
        ..trusted.clone()
    };
    let wrong = f.connect_trusting(&address, TOKEN, Some(wrong));
    let message = "That isn’t the SHA-256 of a certificate.".to_owned();
    assert_eq!(wrong, Some(Other { message }));
}

#[test]
fn the_settings_show_the_trusted_certificate_until_it_is_no_longer_trusted() {
    let f = Fixture::new();
    let mut server = SavedServer::new(ServerAddress::parse("https://jira.acme.test").unwrap());
    let sha256 = kanban_core::issues::Fingerprint::of(CERTIFICATE);
    server.trusted_certificate = Some(kanban_core::issues::TrustedCertificate {
        sha256,
        not_before_ms: 1,
        not_after_ms: 2,
    });
    let store = IssueServerStore::new(f.dir.path());
    store.connect(CoreSystem::Jira, server.clone()).unwrap();
    let connections = f.connections();
    let shown = connections.servers().unwrap();
    let expected = TrustedCertificate {
        sha256: sha256.to_string(),
        not_before_ms: 1,
        not_after_ms: 2,
    };
    assert_eq!(shown[0].trusted_certificate, Some(expected));
    connections.stop_trusting(IssueSystem::Gitea).unwrap();
    assert!(connections.servers().unwrap()[0]
        .trusted_certificate
        .is_some());
    connections.stop_trusting(IssueSystem::Jira).unwrap();
    let shown = connections.servers().unwrap();
    assert_eq!(
        (shown[0].id.as_str(), &shown[0].trusted_certificate),
        (server.id.as_str(), &None)
    );
}
