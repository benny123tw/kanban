use kanban_core::issues::{IssueServer, ServerAddress};
use kanban_core::{
    now_ms, FailedRead, IssueKey, IssueProblem, IssueSystem, IssueValues, Kanban, TaskCommand,
    TypedKey,
};
use serde_json::{json, Value};
use std::process::{Command, Output, Stdio};

#[cfg(target_os = "macos")]
#[path = "../../kanban-issues/src/connection/tests/server.rs"]
#[allow(dead_code)]
mod server;

const SESSION: &str = "claude:7f3a9c2e";

struct Fixture {
    root: tempfile::TempDir,
    board: Kanban,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let board = Kanban::open(root.path().join("data"));
        let event = json!({"ts_ms": now_ms(), "agent": "claude", "session_id": "7f3a9c2e",
            "event": "SessionStart", "cwd": root.path()});
        std::fs::create_dir(board.dir()).unwrap();
        std::fs::write(board.dir().join("events.jsonl"), format!("{event}\n")).unwrap();
        Self { root, board }
    }

    /// `kan` with a home folder of its own, so that it finds no keychain of the user.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kan"));
        command.args(args).current_dir(self.root.path());
        command
            .env("HOME", self.root.path())
            .env("KANBAN_HOME", self.board.dir())
            .env("KANBAN_SESSION", SESSION);
        for name in [
            "CLAUDE_CODE_SESSION_ID",
            "CODEX_SESSION_ID",
            "ALL_PROXY",
            "all_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "NO_PROXY",
            "no_proxy",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn kan(&self, args: &[&str]) -> Ran {
        Ran::of(self.command(args).stdin(Stdio::null()).output().unwrap())
    }

    fn json(&self, args: &[&str]) -> Value {
        let ran = self.kan(&[args, &["--json"]].concat());
        serde_json::from_str(&ran.out).unwrap()
    }

    fn connect(&self, system: IssueSystem, address: &str) -> IssueServer {
        let server = IssueServer::new(ServerAddress::parse(address).unwrap());
        let store = self.board.issue_servers();
        store.connect(system, server.clone()).unwrap();
        server
    }

    fn create(&self, title: &str) -> String {
        self.board
            .create_task(title, "user", None, None, 1)
            .unwrap()
    }

    fn run(&self, id: &str, command: TaskCommand<'_>) {
        self.board.task_op(command, id, None, "user", 2).unwrap();
    }

    fn linked(&self, title: &str, issue: &str) -> String {
        let id = self.create(title);
        self.run(&id, TaskCommand::Link(&key(issue)));
        id
    }

    fn ops(&self) -> Vec<Value> {
        let log = std::fs::read_to_string(self.board.dir().join("tasks.jsonl"));
        let log = log.unwrap_or_default();
        log.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

/// What `kan` did: its exit status and its output without the line break at the end
#[derive(Debug)]
struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn of(output: Output) -> Self {
        let text = |bytes| String::from_utf8(bytes).unwrap().trim_end().to_owned();
        Self {
            code: output.status.code().unwrap(),
            out: text(output.stdout),
            err: text(output.stderr),
        }
    }

    #[track_caller]
    fn printed(&self, expected: &str) {
        assert_eq!(
            (self.code, self.out.as_str(), self.err.as_str()),
            (0, expected, "")
        );
    }

    #[track_caller]
    fn failed(&self, expected: &str) {
        assert_eq!(
            (self.code, self.out.as_str(), self.err.as_str()),
            (1, "", expected)
        );
    }
}

fn key(text: &str) -> IssueKey {
    match TypedKey::parse(text) {
        Ok(TypedKey::Issue(key)) => key,
        other => panic!("{text}: {other:?}"),
    }
}

fn values(issue: &str, read_ms: u64) -> IssueValues {
    IssueValues {
        key: key(issue),
        title: "Login redirect drops the query string".into(),
        status: "In Progress".into(),
        assignee: Some("Dana Reyes".into()),
        url: "https://jira.acme.test/browse/AUTH-123".into(),
        read_ms,
    }
}

/// No server is connected and the keychain is out of reach, so a request would fail.
#[test]
fn an_open_task_with_the_issue_is_claimed_offline() {
    let f = Fixture::new();
    f.linked("Fix login", "AUTH-123");
    f.linked("Fix print", "acme/web#45");
    let ran = f.kan(&["claim", "auth-123"]);
    ran.printed("claude:7f3a9c2e claimed KAN-1 (AUTH-123)");
    let claim = f.ops().pop().unwrap();
    assert_eq!(
        (&claim["op"], &claim["task"]),
        (&json!("claim"), &json!("KAN-1"))
    );
    assert_eq!(
        f.json(&["claim", "Acme/Web#45"]),
        json!({"ok": true, "task": "KAN-2", "session": SESSION, "branch": null,
            "issue": "gitea:acme/web#45", "created": false})
    );

    f.connect(IssueSystem::Jira, "https://jira.acme.test/jira");
    let address = "https://jira.acme.test/jira/browse/AUTH-123?focusedId=1#comment-1";
    let ran = f.kan(&["claim", address]);
    ran.printed("claude:7f3a9c2e claimed KAN-1 (AUTH-123)");
}

#[test]
fn an_issue_that_several_open_tasks_share_needs_the_task() {
    let f = Fixture::new();
    f.linked("Fix login", "AUTH-123");
    f.linked("Test login", "AUTH-123");
    let before = f.ops();
    f.kan(&["claim", "AUTH-123"]).failed(
        "kan: several open tasks have AUTH-123. Claim one of them by its ID:\n  - KAN-1  Fix login\n  - KAN-2  Test login",
    );
    assert_eq!(f.ops(), before);
}

#[test]
fn an_issue_that_only_done_tasks_have_creates_nothing() {
    let f = Fixture::new();
    f.linked("Fix login", "AUTH-123");
    f.run("KAN-1", TaskCommand::Done);
    let before = f.ops();
    f.kan(&["claim", "AUTH-123"]).failed(
        "kan: only done tasks have AUTH-123. Nothing was created. Run kan reopen on the one to continue, then claim it:\n  - KAN-1  Fix login",
    );
    assert_eq!(f.ops(), before);
}

#[test]
fn a_key_for_a_server_that_is_not_connected_names_the_settings() {
    let f = Fixture::new();
    f.create("Fix login");
    f.connect(IssueSystem::Gitea, "https://gitea.acme.test");
    for (args, message) in [
        (&["claim", "AUTH-123"][..], "Kanban isn’t connected to Jira. Connect it in Settings › Issues. Nothing was created."),
        (&["claim", "jira:KAN-12"], "Kanban isn’t connected to Jira. Connect it in Settings › Issues. Nothing was created."),
        (&["link", "AUTH-123", "--task", "KAN-1"], "Kanban isn’t connected to Jira. Connect it in Settings › Issues. Nothing was linked."),
        (&["claim", "https://jira.acme.test/browse/AUTH-1"], "https://jira.acme.test/browse/AUTH-1 isn’t an issue on a connected server. Connect the server in Settings › Issues."),
    ] {
        f.kan(args).failed(&format!("kan: {message}"));
    }
    assert_eq!(f.ops().len(), 1);
    let error = f.json(&["claim", "AUTH-123"]);
    assert_eq!(error["ok"], false);
    assert!(error["error"]
        .as_str()
        .unwrap()
        .contains("Settings › Issues"));
}

#[test]
fn the_form_of_a_key_decides_before_anything_is_asked() {
    let f = Fixture::new();
    f.kan(&["claim", "kan-99"])
        .failed("kan: not found: task kan-99 (use claim --new \"title\" to create one)");
    for args in [["claim", "45"], ["link", "45"]] {
        let ran = f.kan(&args);
        assert_eq!(ran.code, 1);
        for form in ["KAN-35", "AUTH-123", "acme/web#45", "address"] {
            assert!(ran.err.contains(form), "{ran:?}");
        }
    }
    for typed in [
        "https://dana:secret@jira.acme.test/browse/AUTH-1",
        "https://dana:12/secret@jira.acme.test/browse/AUTH-1",
        "https://jira.acme.test/browse/AUTH-1?os_password=secret",
    ] {
        let ran = f.kan(&["claim", typed]);
        assert_eq!(ran.code, 1);
        assert!(!format!("{ran:?}").contains("secret"), "{ran:?}");
    }
    let ran = f.kan(&["link", "KAN-12"]);
    assert!(
        ran.err.starts_with("kan: KAN-12 is a task, not an issue."),
        "{ran:?}"
    );
    f.kan(&["link"])
        .failed("kan: invalid input: missing issue key or address");
    assert!(f.ops().is_empty());
}

#[test]
fn a_task_is_unlinked_without_a_request() {
    let f = Fixture::new();
    f.linked("Fix login", "AUTH-123");
    f.linked("Fix print", "acme/web#45");
    f.kan(&["unlink", "--task", "kan-1"])
        .printed("unlinked KAN-1 from AUTH-123");
    f.kan(&["unlink", "--task", "KAN-1"])
        .printed("KAN-1 has no issue");
    f.kan(&["claim", "KAN-2"])
        .printed("claude:7f3a9c2e claimed KAN-2");
    assert_eq!(
        f.json(&["unlink"]),
        json!({"ok": true, "task": "KAN-2", "op": "unlink", "session": SESSION,
            "issue": "gitea:acme/web#45"})
    );
    let unlink = f.ops().pop().unwrap();
    assert_eq!(
        (&unlink["op"], &unlink["by"]),
        (&json!("unlink"), &json!("agent"))
    );
}

#[test]
fn list_show_and_handoff_have_the_issue_and_ask_no_server() {
    let f = Fixture::new();
    f.linked("Fix login", "AUTH-123");
    let list = f.kan(&["list"]).out;
    assert!(
        list.contains("\n        issue: AUTH-123\n") || list.ends_with("\n        issue: AUTH-123"),
        "{list}"
    );
    let show = f.kan(&["show", "KAN-1"]).out;
    assert!(
        show.contains("\n  issue: AUTH-123  (not read yet)\n"),
        "{show}"
    );

    let read_ms = now_ms() - 125_000;
    let copies = f.board.issue_copies();
    let auth = key("AUTH-123");
    let mut read = values("AUTH-123", read_ms);
    read.title.push_str("\u{1b}[2J");
    copies.record(&[(auth.clone(), Ok(read))]).unwrap();
    let list = f.kan(&["list"]).out;
    assert!(
        list.contains("\n        issue: AUTH-123 (In Progress)"),
        "{list}"
    );
    let show = f.kan(&["show", "KAN-1"]).out;
    let issue = "\n  issue: AUTH-123  Login redirect drops the query string\\u{1b}[2J  (In Progress, Dana Reyes, read 2m ago)\n         https://jira.acme.test/browse/AUTH-123\n";
    assert!(show.contains(issue), "{show}");

    let refused = FailedRead {
        ts_ms: now_ms(),
        problem: IssueProblem::TokenRefused,
    };
    copies.record(&[(auth, Err(refused))]).unwrap();
    let show = f.kan(&["show", "KAN-1"]).out;
    assert!(show.contains("read 2m ago)"), "{show}");
    assert!(
        show.contains("\n         last try just now: the server refused the token\n"),
        "{show}"
    );
    assert!(show.contains("linked  AUTH-123"), "{show}");
    let handoff = f.kan(&["handoff", "KAN-1"]).out;
    assert!(
        handoff.contains(
            "(In Progress, read 2m ago)\n       https://jira.acme.test/browse/AUTH-123\n"
        ),
        "{handoff}"
    );

    let shown = f.json(&["show", "KAN-1"]);
    let issue = &shown["task"]["issue"];
    assert_eq!(issue["key"], "jira:AUTH-123");
    assert_eq!(issue["shown_key"], "AUTH-123");
    assert_eq!(issue["values"]["status"], "In Progress");
    assert_eq!(issue["values"]["assignee"], "Dana Reyes");
    assert_eq!(issue["values"]["read_ms"], read_ms);
    assert_eq!(issue["last_try"]["problem"], "token_refused");
    assert_eq!(f.json(&["list"])["tasks"][0]["issue"], *issue);

    let changed = FailedRead {
        ts_ms: now_ms(),
        problem: IssueProblem::CertificateChanged,
    };
    copies.record(&[(key("AUTH-123"), Err(changed))]).unwrap();
    let show = f.kan(&["show", "KAN-1"]).out;
    assert!(
        show.contains("\n         last try just now: the server’s certificate changed\n"),
        "{show}"
    );
    let shown = f.json(&["show", "KAN-1"]);
    assert_eq!(
        shown["task"]["issue"]["last_try"]["problem"],
        "certificate_changed"
    );
}

/// The token is in a keychain file of the test. macOS finds it because the home folder of `kan` is the test's, too, so
/// nothing here touches the keychains of the user.
#[cfg(target_os = "macos")]
mod with_a_server {
    use super::*;
    use crate::server::{respond, Server, TlsServer};
    use kanban_core::issues::{Fingerprint, TrustedCertificate};
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier, Mutex};
    use std::thread;

    const TOKEN: &str = "fake-token-for-tests";

    struct Keychain {
        keychain: PathBuf,
        home: PathBuf,
        user_keychains: String,
    }

    impl Keychain {
        fn new(f: &Fixture) -> Self {
            let home = f.root.path().to_owned();
            std::fs::create_dir_all(home.join("Library/Preferences")).unwrap();
            let keychain = Self {
                keychain: home.join("test.keychain-db"),
                home,
                user_keychains: user_keychains(),
            };
            let path = keychain.keychain.to_str().unwrap();
            keychain.security(&["create-keychain", "-p", "test-password", path]);
            keychain.security(&["set-keychain-settings", path]);
            keychain.security(&["default-keychain", "-s", path]);
            keychain
        }

        fn security(&self, args: &[&str]) {
            let mut security = Command::new("/usr/bin/security");
            let output = security
                .args(args)
                .env("HOME", &self.home)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
        }

        fn connect(&self, f: &Fixture, system: IssueSystem, address: &str) {
            let server = f.connect(system, address);
            let service = format!("io.github.benny123tw.kanban.issues {}", server.address);
            self.security(&[
                "add-generic-password",
                "-a",
                &server.id,
                "-s",
                &service,
                "-w",
                TOKEN,
            ]);
        }
    }

    impl Drop for Keychain {
        fn drop(&mut self) {
            if !thread::panicking() {
                assert_eq!(user_keychains(), self.user_keychains);
            }
        }
    }

    fn user_keychains() -> String {
        let list = |command| {
            let mut security = Command::new("/usr/bin/security");
            String::from_utf8(security.arg(command).output().unwrap().stdout).unwrap()
        };
        list("list-keychains") + &list("default-keychain")
    }

    fn jira_issue(key: &str) -> String {
        json!({"key": key, "fields": {"summary": "Login redirect drops the query string",
            "status": {"name": "In Progress"}, "assignee": {"displayName": "Dana Reyes"}}})
        .to_string()
    }

    /// A Jira that has one issue, AUTH-123
    fn jira(path: &str, stream: &mut TcpStream) {
        if path.starts_with("/rest/api/2/issue/AUTH-123?") {
            respond(stream, "200 OK", &jira_issue("AUTH-123"));
        } else {
            respond(stream, "404 Not Found", "{}");
        }
    }

    fn assert_no_token(f: &Fixture, ran: &Ran) {
        assert!(!format!("{ran:?}").contains(TOKEN), "{ran:?}");
        for entry in std::fs::read_dir(f.board.dir()).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains(TOKEN));
        }
    }

    #[test]
    fn an_issue_without_a_task_gets_one() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let server = Server::new(jira);
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        let ran = f.kan(&["claim", "AUTH-123"]);
        ran.printed(
            "created KAN-1: Login redirect drops the query string\nlinked KAN-1 to AUTH-123 (In Progress, Dana Reyes)\nclaude:7f3a9c2e claimed KAN-1",
        );
        assert_no_token(&f, &ran);
        let ops = f.ops();
        let names: Vec<_> = ops.iter().map(|op| op["op"].as_str().unwrap()).collect();
        assert_eq!(names, ["create", "link", "claim"]);
        let request = &server.requests()[0];
        assert!(
            request.contains(&format!("authorization: Bearer {TOKEN}\r\n")),
            "{request}"
        );

        let ran = f.kan(&["claim", "AUTH-123"]);
        ran.printed("claude:7f3a9c2e claimed KAN-1 (AUTH-123)");
        assert_eq!(server.requests().len(), 1);
        let handoff = f.kan(&["handoff", "KAN-1"]).out;
        let issue = format!(
            "\nIssue: AUTH-123 Login redirect drops the query string (In Progress, read just now)\n       {}/browse/AUTH-123\n",
            server.address
        );
        assert!(handoff.contains(&issue), "{handoff}");
        assert_eq!(server.requests().len(), 1, "the handoff asks nothing");
    }

    /// The certificate of `localhost` signs itself, so macOS refuses it.
    fn tls_server(body: &str) -> TlsServer {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let certificate =
            include_bytes!("../../kanban-issues/src/connection/tests/localhost.cert.der");
        let key = include_bytes!("../../kanban-issues/src/connection/tests/localhost.key.der");
        let certificate = CertificateDer::from_slice(certificate).into_owned();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec()));
        TlsServer::new(certificate, key, body)
    }

    fn trust(f: &Fixture, sha256: &str) {
        let store = f.board.issue_servers();
        let mut jira = store.load().unwrap().jira.unwrap();
        jira.trusted_certificate = Some(TrustedCertificate {
            sha256: Fingerprint::parse(sha256).unwrap(),
            not_before_ms: 0,
            not_after_ms: u64::MAX,
        });
        store.connect(IssueSystem::Jira, jira).unwrap();
    }

    #[test]
    fn kan_trusts_the_certificate_that_the_connection_trusts() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let server = tls_server(&jira_issue("AUTH-123"));
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        let host = server.address.trim_start_matches("https://");
        f.kan(&["claim", "AUTH-123"]).failed(&format!(
            "kan: Your Mac doesn’t trust the certificate of {host}: it was issued by an authority that your Mac doesn’t trust, and it is valid for longer than macOS allows. Kanban sent it nothing. Nothing was created."
        ));
        let certificate =
            include_bytes!("../../kanban-issues/src/connection/tests/localhost.cert.der");
        trust(&f, &Fingerprint::of(certificate).to_string());
        let ran = f.kan(&["claim", "AUTH-123"]);
        assert!(ran.out.starts_with("created KAN-1: "), "{ran:?}");
        assert_eq!(server.requests().len(), 1);

        trust(&f, &"0".repeat(64));
        f.kan(&["link", "AUTH-124", "--task", "KAN-1"]).failed(&format!(
            "kan: The certificate of {host} changed, so Kanban sent it nothing. Review it in Settings › Issues. Nothing was linked."
        ));
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn an_issue_that_cannot_be_read_creates_and_links_nothing() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let server = Server::new(jira);
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        f.create("Fix login");
        let ran = f.kan(&["claim", "AUTH-999"]);
        ran.failed(
            "kan: Jira has no issue AUTH-999, or your token can’t see it. Nothing was created.",
        );
        assert_no_token(&f, &ran);
        let ran = f.kan(&["link", "AUTH-999", "--task", "KAN-1"]);
        ran.failed(
            "kan: Jira has no issue AUTH-999, or your token can’t see it. Nothing was linked.",
        );
        let error = f.json(&["claim", "AUTH-999"]);
        assert_eq!(
            error["error"],
            "Jira has no issue AUTH-999, or your token can’t see it. Nothing was created."
        );

        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = closed.local_addr().unwrap();
        drop(closed);
        keychain.connect(&f, IssueSystem::Jira, &format!("http://{host}"));
        let message = format!("kan: {host} didn’t answer. Nothing was created.");
        f.kan(&["claim", "AUTH-123"]).failed(&message);
        let mut agent = f.command(&["claim", "AUTH-123"]);
        let ran = Ran::of(
            agent
                .env("CLAUDE_CODE_SESSION_ID", "7f3a9c2e")
                .output()
                .unwrap(),
        );
        ran.failed(&format!(
            "{message} A sandbox can block the network and the keychain. If this command ran in one, ask the user to allow it."
        ));
        assert_eq!(f.ops().len(), 1);
    }

    #[test]
    fn an_address_that_was_edited_gets_no_token() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let (server, other) = (Server::new(jira), Server::new(jira));
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        let settings = f.board.dir().join("issue-servers.json");
        let text = std::fs::read_to_string(&settings).unwrap();
        std::fs::write(&settings, text.replace(&server.address, &other.address)).unwrap();
        let message = format!(
            "kan: Kanban has no Jira token for {} in the macOS keychain. Connect it again in Settings › Issues. Nothing was created.",
            other.address
        );
        f.kan(&["claim", "AUTH-123"]).failed(&message);
        assert!(other.requests().is_empty());
    }

    /// Claude Code's sandbox names its proxy in the environment, and blocks every other way out.
    #[test]
    fn a_proxy_from_the_environment_is_used() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let proxy = Server::proxy_to(&Server::new(jira));
        keychain.connect(&f, IssueSystem::Jira, "http://jira.acme.test");
        let mut kan = f.command(&["claim", "AUTH-123"]);
        let ran = Ran::of(kan.env("HTTPS_PROXY", &proxy.address).output().unwrap());
        assert!(ran.out.starts_with("created KAN-1: "), "{ran:?}");
        let asked = proxy.requests();
        assert!(
            asked[0].starts_with("CONNECT jira.acme.test:80 "),
            "{asked:?}"
        );
    }

    #[test]
    fn a_locked_keychain_is_an_error_and_not_a_dialog() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let server = Server::new(jira);
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        keychain.security(&["lock-keychain", keychain.keychain.to_str().unwrap()]);
        f.kan(&["claim", "AUTH-123"]).failed(
            "kan: Your macOS keychain is locked. Unlock it in Keychain Access, then try again. Nothing was created.",
        );
        assert!(server.requests().is_empty());
    }

    #[test]
    fn a_task_is_linked_by_hand() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let issue = json!({"number": 45, "title": "Print view cuts off the last page", "state": "open",
            "assignees": null, "pull_request": null, "repository": {"full_name": "Acme/web"}});
        let server = Server::json(issue.to_string());
        keychain.connect(&f, IssueSystem::Gitea, &server.address);
        f.create("Fix print");
        f.linked("Fix login", "AUTH-123");
        let ran = f.kan(&["link", "acme/web#45", "--task", "KAN-1"]);
        ran.printed("linked KAN-1 to Acme/web#45 (Open)");
        f.kan(&["claim", "KAN-2"]);
        let address = format!("{}/acme/web/issues/45", server.address);
        assert_eq!(
            f.json(&["link", &address]),
            json!({"ok": true, "task": "KAN-2", "op": "link", "session": SESSION,
                "issue": "gitea:Acme/web#45"})
        );
        let show = f.kan(&["show", "KAN-2"]).out;
        assert!(
            show.contains(
                "  issue: Acme/web#45  Print view cuts off the last page  (Open, read just now)"
            ),
            "{show}"
        );
    }

    /// Both have looked for a task before either gets the issue.
    #[test]
    fn two_claims_of_a_new_issue_at_once_make_one_task() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let both = Barrier::new(2);
        let server = Server::new(move |path, stream| {
            both.wait();
            jira(path, stream);
        });
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        let sessions = ["claude:one", "codex:two"];
        let started = sessions.map(|session| {
            let mut kan = f.command(&["claim", "AUTH-123", "--session", session]);
            let output = kan.stdout(Stdio::piped()).stderr(Stdio::piped());
            output.spawn().unwrap()
        });
        let ran = started.map(|kan| Ran::of(kan.wait_with_output().unwrap()));
        assert_eq!(ran.each_ref().map(|ran| ran.code), [0, 0], "{ran:?}");
        assert_eq!(server.requests().len(), 2);
        let ops = f.ops();
        let mut names: Vec<_> = ops.iter().map(|op| op["op"].as_str().unwrap()).collect();
        assert_eq!(names.pop(), Some("claim"));
        assert_eq!(names, ["create", "link", "claim"]);
        let created = ran
            .iter()
            .filter(|ran| ran.out.starts_with("created KAN-1: "));
        assert_eq!(created.count(), 1, "{ran:?}");
        let joined = ran
            .iter()
            .filter(|ran| ran.out.ends_with("claimed KAN-1 (AUTH-123)"));
        assert_eq!(joined.count(), 1, "{ran:?}");
    }

    #[test]
    fn a_request_holds_no_lock_of_the_board() {
        let f = Fixture::new();
        let keychain = Keychain::new(&f);
        let (board, created) = (f.board.clone(), Arc::new(Mutex::new(None)));
        let from_server = created.clone();
        let server = Server::new(move |path, stream| {
            let title = "Created during the request";
            let id = board.create_task(title, "user", None, None, 5);
            *from_server.lock().unwrap() = Some(id.map_err(|e| e.to_string()));
            jira(path, stream);
        });
        keychain.connect(&f, IssueSystem::Jira, &server.address);
        let ran = f.kan(&["claim", "AUTH-123"]);
        assert!(ran.out.starts_with("created KAN-2: "), "{ran:?}");
        assert_eq!(created.lock().unwrap().take(), Some(Ok("KAN-1".into())));
    }
}
