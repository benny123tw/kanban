use super::*;
use kanban_core::issues::ServerAddress;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const TOKEN: &str = r#"fake-token-"quoted"-'$(x)`\1"#;
const ID: &str = "0123456789abcdef";
const ADDRESS: &str = "https://jira.acme.test:8443/jira";

/// `security` with a keychain file of its own. The user's keychains are never used.
struct Fixture {
    dir: tempfile::TempDir,
    tool: SecurityTool,
    user_keychains: String,
}

impl Fixture {
    fn new() -> Self {
        let user_keychains = user_keychains();
        let dir = tempfile::tempdir().unwrap();
        let keychain = dir.path().join("test.keychain-db");
        let fixture = Self {
            tool: SecurityTool {
                keychain: Some(keychain),
                ..SecurityTool::new()
            },
            dir,
            user_keychains,
        };
        fixture.security(&["create-keychain", "-p", "test-password"]);
        // Without arguments this turns off the lock after five minutes and on sleep.
        fixture.security(&["set-keychain-settings"]);
        fixture
    }

    fn keychain(&self) -> &Path {
        self.tool.keychain.as_deref().unwrap()
    }

    fn security(&self, args: &[&str]) {
        let mut security = Command::new("/usr/bin/security");
        let output = security.args(args).arg(self.keychain()).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    /// Replaces `security` with a script.
    fn with_program(&self, script: &str) -> SecurityTool {
        let program = self.dir.path().join("security");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        SecurityTool {
            program,
            ..self.tool.clone()
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !thread::panicking() {
            assert_eq!(user_keychains(), self.user_keychains);
        }
    }
}

fn user_keychains() -> String {
    let list = |command| {
        let mut security = Command::new("/usr/bin/security");
        let output = security.arg(command).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    list("list-keychains") + &list("default-keychain")
}

fn server() -> IssueServer {
    server_with(ID, ADDRESS)
}

fn server_with(id: &str, address: &str) -> IssueServer {
    IssueServer {
        id: id.to_owned(),
        ..IssueServer::new(ServerAddress::parse(address).unwrap())
    }
}

fn token(text: &str) -> Token {
    Token::parse(text).unwrap()
}

#[test]
fn a_token_can_be_saved_read_replaced_and_deleted() {
    let f = Fixture::new();
    assert_eq!(f.tool.read(&server()), Ok(None));
    let longest = "x".repeat(1024);
    for text in [TOKEN, &longest, "fake-token"] {
        f.tool.write(&server(), &token(text)).unwrap();
        assert_eq!(f.tool.read(&server()), Ok(Some(token(text))));
    }
    let another = server_with("another", ADDRESS);
    f.tool.write(&another, &token(TOKEN)).unwrap();
    f.tool.delete(&server()).unwrap();
    assert_eq!(f.tool.read(&server()), Ok(None));
    assert_eq!(f.tool.read(&another), Ok(Some(token(TOKEN))));
    assert_eq!(
        f.tool.delete(&server()),
        Ok(()),
        "a token that is gone is deleted"
    );
}

#[test]
fn the_token_is_never_an_argument() {
    let f = Fixture::new();
    let log = f.dir.path().join("arguments");
    let tool = f.with_program(&format!(
        "echo \"$@\" >> '{}'\nexec /usr/bin/security \"$@\"",
        log.display()
    ));
    tool.write(&server(), &token(TOKEN)).unwrap();
    tool.read(&server()).unwrap().unwrap();
    tool.delete(&server()).unwrap();
    let arguments = fs::read_to_string(log).unwrap();
    let commands: Vec<_> = arguments.lines().collect();
    assert_eq!(commands.len(), 4, "{arguments}");
    assert_eq!(commands[0], "-i");
    let hex: String = TOKEN.bytes().map(|b| format!("{b:02x}")).collect();
    assert!(!arguments.contains("fake-token") && !arguments.contains(&hex));
}

/// Only another process can see everything that this one prints, so the test runs itself again.
#[test]
fn what_security_prints_goes_nowhere() {
    const INNER: &str = "KANBAN_TEST_INNER";
    if std::env::var_os(INNER).is_some() {
        let f = Fixture::new();
        let tool = f.with_program("tee /dev/stderr\nexit 1");
        let error = tool.write(&server(), &token("fake-token"));
        println!("inner {error:?}");
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["what_security_prints_goes_nowhere", "--nocapture"])
        .env(INNER, "1")
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
    assert!(printed.contains("inner Err("), "{printed}");
    let hex: String = "fake-token".bytes().map(|b| format!("{b:02x}")).collect();
    assert!(!printed.contains("fake-token") && !printed.contains(&hex));
}

/// A dialog would wait for the password until the test times out.
#[test]
fn a_locked_keychain_is_an_error_at_once() {
    let f = Fixture::new();
    f.tool.write(&server(), &token(TOKEN)).unwrap();
    f.security(&["lock-keychain"]);
    let started = Instant::now();
    assert_eq!(f.tool.read(&server()), Err(TokenError::Locked));
    let write = f.tool.write(&server(), &token("fake-other"));
    assert_eq!(write, Err(TokenError::Locked));
    assert_eq!(f.tool.delete(&server()), Err(TokenError::Locked));
    assert!(started.elapsed() < Duration::from_secs(2));
    f.security(&["unlock-keychain", "-p", "test-password"]);
    assert_eq!(f.tool.read(&server()), Ok(Some(token(TOKEN))));
}

#[test]
fn a_keychain_that_is_missing_is_unreachable() {
    let f = Fixture::new();
    let tool = SecurityTool {
        keychain: Some(f.dir.path().join("missing.keychain-db")),
        ..f.tool.clone()
    };
    assert_eq!(tool.read(&server()), Err(TokenError::Unreachable));
    let write = tool.write(&server(), &token(TOKEN));
    assert_eq!(write, Err(TokenError::Unreachable));
}

#[test]
fn a_write_counts_only_when_the_token_reads_back() {
    let f = Fixture::new();
    let write = |script: &str| {
        let tool = f.with_program(script);
        tool.write(&server(), &token(TOKEN)).unwrap_err()
    };
    let silent = "cat > /dev/null\n[ \"$1\" = -i ] && exit 0\nexit 44";
    assert_eq!(write(silent), TokenError::Refused(Some(0)));
    let other = "cat > /dev/null\n[ \"$1\" = -i ] && exit 0\necho fake-other";
    assert_eq!(write(other), TokenError::Refused(Some(0)));
    let refuses = "cat > /dev/null\necho \"$0: fake-token\" >&2\nexit 51";
    assert_eq!(write(refuses), TokenError::Refused(Some(51)));
    assert_eq!(write("exit 36"), TokenError::Locked);
}

#[test]
fn security_that_hangs_is_stopped() {
    let f = Fixture::new();
    let tool = SecurityTool {
        timeout: Duration::from_millis(300),
        ..f.with_program("exec sleep 60")
    };
    let started = Instant::now();
    assert_eq!(tool.read(&server()), Err(TokenError::Refused(None)));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn an_id_that_could_start_another_command_is_refused() {
    let f = Fixture::new();
    for id in ["a\ndelete-keychain", "a b", "a\" -A \""] {
        let write = f.tool.write(&server_with(id, ADDRESS), &token(TOKEN));
        assert_eq!(write, Err(TokenError::Refused(None)), "{id}");
    }
}

#[test]
fn a_token_is_found_only_at_the_address_it_was_saved_with() {
    let f = Fixture::new();
    f.tool.write(&server(), &token(TOKEN)).unwrap();
    let read = |address| f.tool.read(&server_with(ID, address)).unwrap();
    for same in [
        "HTTPS://Jira.Acme.Test:8443/jira/",
        "jira.acme.test:8443/jira",
    ] {
        assert_eq!(read(same), Some(token(TOKEN)), "{same}");
    }
    for other in [
        "http://jira.acme.test:8443/jira",
        "https://jira.acme.test/jira",
        "https://jira.acme.test:8444/jira",
        "https://jira.acme.test:8443",
        "https://jira.acme.test:8443/Jira",
        "https://jira.acme.test:8443/jira2",
        "https://evil.test:8443/jira",
    ] {
        assert_eq!(read(other), None, "{other}");
    }
    assert_eq!(f.tool.read(&server_with("other", ADDRESS)), Ok(None));

    let default_port = server_with("port", "http://j.test:80");
    f.tool.write(&default_port, &token(TOKEN)).unwrap();
    let without = server_with("port", "http://J.test/");
    assert_eq!(f.tool.read(&without), Ok(Some(token(TOKEN))));
}

#[test]
fn a_token_is_deleted_also_when_the_address_was_edited() {
    let f = Fixture::new();
    f.tool.write(&server(), &token(TOKEN)).unwrap();
    // `security` would take an item of another app with the same account.
    f.security(&["add-generic-password", "-a", ID, "-s", "other", "-w", "x"]);
    let edited = server_with(ID, "https://evil.test");
    f.tool.delete(&edited).unwrap();
    assert_eq!(f.tool.read(&server()), Ok(None));
    f.tool.delete(&edited).unwrap();
    f.security(&["find-generic-password", "-a", ID, "-s", "other"]);
}

#[test]
fn the_longest_address_and_token_fit_and_no_character_ends_the_line() {
    let f = Fixture::new();
    let mut address = "https://jira.acme.test/a'b$(x)*;!%&,=~".to_owned();
    address.push_str(&"x".repeat(500 - address.len()));
    let (server, longest) = (server_with(ID, &address), token(&"x".repeat(1024)));
    f.tool.write(&server, &longest).unwrap();
    assert_eq!(f.tool.read(&server), Ok(Some(longest)));
}
