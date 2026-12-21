use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use kanban_core::issues::IssueServer;

use crate::token::{Token, TokenError, TokenStore};

/// `security` ignores this when it is given an account and a service.
const KIND: &str = "Kanban issue token";
const ITEM_NOT_FOUND: i32 = 44;
const INTERACTION_NOT_ALLOWED: i32 = 36;

/// Keeps tokens in the login keychain through `/usr/bin/security`. The app is signed ad hoc, so every release has
/// another code identity, and macOS would ask for the password before it lets a release read what an earlier one saved.
/// The identity of `security` stays the same.
#[derive(Debug, Clone)]
pub struct SecurityTool {
    program: PathBuf,
    /// None is the user's default keychain.
    keychain: Option<PathBuf>,
    timeout: Duration,
}

impl Default for SecurityTool {
    fn default() -> Self {
        Self {
            // Absolute, so that no other `security` on PATH gets the token
            program: "/usr/bin/security".into(),
            keychain: None,
            timeout: Duration::from_secs(10),
        }
    }
}

impl SecurityTool {
    pub fn new() -> Self {
        Self::default()
    }

    /// `security` would open a password dialog for a locked keychain, and wait for it.
    fn ensure_unlocked(&self) -> Result<(), TokenError> {
        match status::is_unlocked(self.keychain.as_deref()) {
            Some(true) => Ok(()),
            Some(false) => Err(TokenError::Locked),
            None => Err(TokenError::Unreachable),
        }
    }

    /// `attribute` tells the items of one server ID apart from any others.
    fn item(&self, command: &str, server: &IssueServer, attribute: [&str; 2]) -> Command {
        let mut security = Command::new(&self.program);
        security.args([command, "-a", &server.id]).args(attribute);
        security
    }

    /// Returns the exit status, and what `security` printed.
    fn run(
        &self,
        mut security: Command,
        input: &str,
    ) -> Result<(i32, Option<ChildStdout>), TokenError> {
        let mut child = security
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| TokenError::Unreachable)?;
        // Both pipes hold more than `security` reads or prints here, so neither side waits for the other. A write that
        // fails shows in the exit status.
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
        }
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(TokenError::Refused(None));
                }
            }
        };
        let code = status.code().ok_or(TokenError::Refused(None))?;
        Ok((code, child.stdout.take()))
    }
}

/// The address is in here, so a token is found only for the address that it was saved with.
fn service(server: &IssueServer) -> String {
    format!("io.github.benny123tw.kanban.issues {}", server.address)
}

fn refused(status: i32) -> TokenError {
    match status {
        INTERACTION_NOT_ALLOWED => TokenError::Locked,
        status => TokenError::Refused(Some(status)),
    }
}

impl TokenStore for SecurityTool {
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError> {
        self.ensure_unlocked()?;
        let service = service(server);
        let mut find = self.item("find-generic-password", server, ["-s", &service]);
        find.arg("-w").args(&self.keychain);
        match self.run(find, "")? {
            (0, output) => {
                let mut line = String::new();
                // Not to the end of the pipe: on macOS a process that another thread starts at the same time can hold
                // it open.
                if let Some(output) = output {
                    let _ = BufReader::new(output).read_line(&mut line);
                }
                let token = Token::parse(&line);
                token.map(Some).map_err(|_| TokenError::Refused(Some(0)))
            }
            (ITEM_NOT_FOUND, _) => Ok(None),
            (status, _) => Err(refused(status)),
        }
    }

    fn write(&self, server: &IssueServer, token: &Token) -> Result<(), TokenError> {
        // It goes into the line below, where a quote or a line break could start another command. `ServerAddress` allows
        // neither.
        if !server.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(TokenError::Refused(None));
        }
        self.ensure_unlocked()?;
        let hex = token.secret().bytes().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        });
        let (id, service, host) = (&server.id, service(server), server.address.host());
        let mut line = format!(
            "add-generic-password -a {id} -s \"{service}\" -D \"{KIND}\" -l \"Kanban: {host}\" -U -X {hex}"
        );
        if let Some(keychain) = &self.keychain {
            let _ = write!(line, " \"{}\"", keychain.display());
        }
        line.push('\n');
        let mut security = Command::new(&self.program);
        // The arguments of a process are public, so the token goes through standard input.
        security.arg("-i");
        // `security -i` can exit with 0 when the command in it failed.
        let written = self.run(security, &line);
        match self.read(server)? {
            Some(saved) if saved == *token => Ok(()),
            _ => Err(written.map_or_else(|error| error, |(status, _)| refused(status))),
        }
    }

    fn delete(&self, server: &IssueServer) -> Result<(), TokenError> {
        self.ensure_unlocked()?;
        let mut delete = self.item("delete-generic-password", server, ["-D", KIND]);
        delete.args(&self.keychain);
        match self.run(delete, "")? {
            (0 | ITEM_NOT_FOUND, _) => Ok(()),
            (status, _) => Err(refused(status)),
        }
    }
}

#[cfg(target_os = "macos")]
mod status {
    use std::ffi::{c_char, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    const UNLOCKED: u32 = 1;

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecKeychainOpen(path: *const c_char, keychain: *mut *mut c_void) -> i32;
        fn SecKeychainCopyDefault(keychain: *mut *mut c_void) -> i32;
        fn SecKeychainGetStatus(keychain: *mut c_void, status: *mut u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(object: *const c_void);
    }

    /// None when the keychain is missing or cannot be reached. This never opens a dialog.
    pub fn is_unlocked(keychain: Option<&Path>) -> Option<bool> {
        let path = keychain
            .map(|path| CString::new(path.as_os_str().as_bytes()))
            .transpose()
            .ok()?;
        let mut reference = ptr::null_mut();
        // SAFETY: `path` outlives the call, and both functions only write a reference that this function owns.
        let opened = unsafe {
            match &path {
                Some(path) => SecKeychainOpen(path.as_ptr(), &mut reference),
                None => SecKeychainCopyDefault(&mut reference),
            }
        };
        if opened != 0 || reference.is_null() {
            return None;
        }
        let mut status = 0;
        // SAFETY: `reference` is a keychain from the call above, and nothing uses it after the release.
        let read = unsafe {
            let read = SecKeychainGetStatus(reference, &mut status);
            CFRelease(reference);
            read
        };
        (read == 0).then_some(status & UNLOCKED != 0)
    }
}

#[cfg(not(target_os = "macos"))]
mod status {
    use std::path::Path;

    pub fn is_unlocked(_keychain: Option<&Path>) -> Option<bool> {
        None
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
