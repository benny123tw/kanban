use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const TOKEN: &str = r#"fake-token-"quoted"-'$(x)`\1"#;
const ID: &str = "0123456789abcdef";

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

fn token(text: &str) -> Token {
    Token::parse(text).unwrap()
}

#[test]
fn a_token_can_be_saved_read_replaced_and_deleted() {
    let f = Fixture::new();
    assert_eq!(f.tool.read(ID), Ok(None));
    let longest = "x".repeat(1024);
    for text in [TOKEN, &longest, "fake-token"] {
        f.tool
            .write(ID, "jira.acme.test:8443", &token(text))
            .unwrap();
        assert_eq!(f.tool.read(ID), Ok(Some(token(text))));
    }
    f.tool.write("another", "[::1]", &token(TOKEN)).unwrap();
    f.tool.delete(ID).unwrap();
    assert_eq!(f.tool.read(ID), Ok(None));
    assert_eq!(f.tool.read("another"), Ok(Some(token(TOKEN))));
    assert_eq!(f.tool.delete(ID), Ok(()), "a token that is gone is deleted");
}

#[test]
fn the_token_is_never_an_argument() {
    let f = Fixture::new();
    let log = f.dir.path().join("arguments");
    let tool = f.with_program(&format!(
        "echo \"$@\" >> '{}'\nexec /usr/bin/security \"$@\"",
        log.display()
    ));
    tool.write(ID, "jira.acme.test", &token(TOKEN)).unwrap();
    tool.read(ID).unwrap().unwrap();
    tool.delete(ID).unwrap();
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
        let error = tool.write(ID, "jira.acme.test", &token("fake-token"));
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
    f.tool.write(ID, "jira.acme.test", &token(TOKEN)).unwrap();
    f.security(&["lock-keychain"]);
    let started = Instant::now();
    assert_eq!(f.tool.read(ID), Err(TokenError::Locked));
    let write = f.tool.write(ID, "jira.acme.test", &token("fake-other"));
    assert_eq!(write, Err(TokenError::Locked));
    assert_eq!(f.tool.delete(ID), Err(TokenError::Locked));
    assert!(started.elapsed() < Duration::from_secs(2));
    f.security(&["unlock-keychain", "-p", "test-password"]);
    assert_eq!(f.tool.read(ID), Ok(Some(token(TOKEN))));
}

#[test]
fn a_keychain_that_is_missing_is_unreachable() {
    let f = Fixture::new();
    let tool = SecurityTool {
        keychain: Some(f.dir.path().join("missing.keychain-db")),
        ..f.tool.clone()
    };
    assert_eq!(tool.read(ID), Err(TokenError::Unreachable));
    let write = tool.write(ID, "jira.acme.test", &token(TOKEN));
    assert_eq!(write, Err(TokenError::Unreachable));
}

#[test]
fn a_write_counts_only_when_the_token_reads_back() {
    let f = Fixture::new();
    let write = |script: &str| {
        let tool = f.with_program(script);
        tool.write(ID, "jira.acme.test", &token(TOKEN)).unwrap_err()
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
    assert_eq!(tool.read(ID), Err(TokenError::Refused(None)));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_name_that_could_start_another_command_is_refused() {
    let f = Fixture::new();
    for (id, host) in [
        ("a\ndelete-keychain", "h"),
        ("a b", "h"),
        ("a", "h\" -A \""),
    ] {
        let write = f.tool.write(id, host, &token(TOKEN));
        assert_eq!(write, Err(TokenError::Refused(None)), "{id} {host}");
    }
}
