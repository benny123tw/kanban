use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use kanban_core::issues::{IssueServer as SavedServer, IssueServerStore, ServerAddress};
use kanban_core::{IssueKey, IssueSystem as CoreSystem, Kanban, TaskCommand};
use kanban_ffi::{
    issue_server_address, Board, IssueConnectionError, IssueConnections, IssueServerAddress,
    IssueSystem,
};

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
        let connections = self.connections();
        let result = connections.connect(IssueSystem::Gitea, address.into(), token.into());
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
            .connect(system, "two words".into(), TOKEN.into());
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
