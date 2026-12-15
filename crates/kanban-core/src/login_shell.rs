//! Asks the user's login shell for variables that only its startup files set.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug)]
pub struct LoginShell {
    /// The value of `KANBAN_LOGIN_SHELL`. It replaces the shell in the account record, so that a test
    /// or a manual check never runs the real startup files.
    pub override_path: Option<PathBuf>,
    /// How long the startup files may take before the shell is killed.
    pub timeout: Duration,
}

impl LoginShell {
    /// The values `names` have in a new login shell, empty when unset. The caller's own values are
    /// hidden from the shell, because a startup file may set a variable only when it is unset.
    #[cfg(unix)]
    pub fn variables<const N: usize>(&self, names: [&str; N]) -> io::Result<[OsString; N]> {
        unix::variables(self, names)
    }

    #[cfg(not(unix))]
    pub fn variables<const N: usize>(&self, _names: [&str; N]) -> io::Result<[OsString; N]> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::{CStr, OsStr, OsString};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Seek, SeekFrom};
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::LoginShell;

    const MARKER: &[u8] = b"\0KANBAN-SETUP\0";
    const OUTPUT_TAIL: u64 = 64 * 1024;

    pub(super) fn variables<const N: usize>(
        login_shell: &LoginShell,
        names: [&str; N],
    ) -> io::Result<[OsString; N]> {
        let (shell, problem) = match &login_shell.override_path {
            Some(path) => (path.clone(), "KANBAN_LOGIN_SHELL must be an absolute path"),
            None => (account_shell()?, "your account has no login shell"),
        };
        if !shell.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
        }
        let name = shell.display();
        let (output, mut captured) = unlinked_file()?;

        let is = |name: &str| shell.file_name().is_some_and(|file| file == name);
        // Only an interactive zsh reads .zshrc.
        let flags = if is("zsh") { "-lic" } else { "-lc" };
        // A startup file can make `$NAME` an error when it is unset. fish has no such option, and rejects `${NAME-}`.
        let expand = |name| {
            if is("fish") {
                format!("\"${name}\"")
            } else {
                format!("\"${{{name}-}}\"")
            }
        };
        let mut command = Command::new(&shell);
        command
            .arg(flags)
            .arg(print_command(names.map(expand)))
            .env("SHELL", &shell)
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(Stdio::null());
        for name in names {
            command.env_remove(name);
        }
        // An interactive zsh would take the terminal's foreground from this process. A new session has no terminal.
        // SAFETY: setsid is async-signal-safe, and the closure allocates nothing.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            });
        }

        let mut child = command
            .spawn()
            .map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
        let Some(status) = wait(&mut child, login_shell.timeout)? else {
            // SAFETY: the child is not reaped yet, so its ID still names the process group that setsid gave it.
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = wait(&mut child, Duration::from_secs(1));
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{name} did not finish within {:?}", login_shell.timeout),
            ));
        };
        if !status.success() {
            return Err(io::Error::other(format!("{name} failed ({status})")));
        }

        let size = captured.metadata()?.len();
        captured.seek(SeekFrom::Start(size.saturating_sub(OUTPUT_TAIL)))?;
        let mut bytes = Vec::new();
        captured.take(OUTPUT_TAIL).read_to_end(&mut bytes)?;
        parse(&bytes).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{name} did not print them"),
            )
        })
    }

    /// The shell the app's setup guide asks. `SHELL` can name another one, with other startup files.
    fn account_shell() -> io::Result<PathBuf> {
        let mut record = MaybeUninit::<libc::passwd>::uninit();
        let mut found = std::ptr::null_mut();
        let mut strings: Vec<libc::c_char> = vec![0; 1024];
        loop {
            // SAFETY: every pointer is valid for the call, and `strings` is as long as the length says.
            let status = unsafe {
                libc::getpwuid_r(
                    libc::getuid(),
                    record.as_mut_ptr(),
                    strings.as_mut_ptr(),
                    strings.len(),
                    &mut found,
                )
            };
            match status {
                0 => break,
                libc::EINTR => {}
                libc::ERANGE if strings.len() < 1024 * 1024 => strings.resize(strings.len() * 2, 0),
                code => return Err(io::Error::from_raw_os_error(code)),
            }
        }
        // SAFETY: a found record is initialized, and its strings are in `strings`, which is still alive.
        let shell = unsafe {
            match found.as_ref() {
                Some(record) if !record.pw_shell.is_null() => CStr::from_ptr(record.pw_shell),
                _ => c"",
            }
        };
        Ok(OsStr::from_bytes(shell.to_bytes()).into())
    }

    fn print_command<const N: usize>(values: [String; N]) -> String {
        let marker = String::from_utf8_lossy(MARKER).replace('\0', "\\0");
        let formats = "%s\\0".repeat(N);
        format!("printf '{marker}{formats}' {}", values.join(" "))
    }

    /// Startup and logout files can print before and after the values.
    fn parse<const N: usize>(output: &[u8]) -> Option<[OsString; N]> {
        let marker = output
            .windows(MARKER.len())
            .rposition(|window| window == MARKER)?;
        let mut fields = output[marker + MARKER.len()..].split(|byte| *byte == 0);
        let values: Vec<_> = fields
            .by_ref()
            .take(N)
            .map(|value| OsString::from_vec(value.into()))
            .collect();
        fields.next()?;
        values.try_into().ok()
    }

    /// A writer and a reader of one file. A background child of a startup file can hold a pipe open,
    /// and can still write while the reader reads, so each handle has its own offset.
    fn unlinked_file() -> io::Result<(File, File)> {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "kanban-login-shell-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            let created = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
            match created {
                Ok(writer) => {
                    let reader = File::open(&path);
                    fs::remove_file(&path)?;
                    return Ok((writer, reader?));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn wait(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_account_record_names_the_shell() {
            let (program, argument) = if cfg!(target_os = "macos") {
                ("id", "-P".to_owned())
            } else {
                // SAFETY: getuid cannot fail.
                ("getent", format!("passwd {}", unsafe { libc::getuid() }))
            };
            let output = Command::new(program)
                .args(argument.split(' '))
                .output()
                .unwrap();
            let record = String::from_utf8(output.stdout).unwrap();
            let shell = record.trim_end().rsplit(':').next().unwrap();
            assert!(shell.starts_with('/'), "{record}");
            assert_eq!(account_shell().unwrap(), PathBuf::from(shell));
        }
    }
}
