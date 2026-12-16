use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::BoardError;

/// A lock file created with `O_EXCL`, removed on drop. Writers of `tasks.jsonl` and rotators of the
/// event log each use their own, so a task write never waits for a rotation.
pub(crate) struct FileLock {
    path: PathBuf,
    _guard: Option<File>,
}

impl FileLock {
    pub(crate) fn acquire(path: &Path) -> Result<FileLock, BoardError> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(FileLock {
                        path: path.to_path_buf(),
                        _guard: None,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if Instant::now() >= deadline {
                        let source =
                            io::Error::new(io::ErrorKind::TimedOut, "could not acquire lock");
                        return Err(BoardError::io(path, source));
                    }
                    if is_stale(path) {
                        match std::fs::remove_file(path) {
                            Ok(()) => continue,
                            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                            Err(source) => return Err(BoardError::io(path, source)),
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(source) => return Err(BoardError::io(path, source)),
            }
        }
    }
}

impl FileLock {
    /// Takes the lock without waiting. An abandoned lock older than the stale age can be replaced.
    pub(crate) fn try_acquire(path: &Path) -> Result<Option<FileLock>, BoardError> {
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    if !try_guard(&f, path)? {
                        return Ok(None);
                    }
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(Some(FileLock {
                        path: path.to_path_buf(),
                        _guard: Some(f),
                    }));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if !is_stale(path) {
                        return Ok(None);
                    }
                    let stale = match File::open(path) {
                        Ok(file) => file,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        Err(source) => return Err(BoardError::io(path, source)),
                    };
                    if !try_guard(&stale, path)? || !is_stale(path) {
                        return Ok(None);
                    }
                    match std::fs::remove_file(path) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(source) => return Err(BoardError::io(path, source)),
                    }
                }
                Err(source) => return Err(BoardError::io(path, source)),
            }
        }
        Ok(None)
    }
}

#[cfg(unix)]
fn try_guard(file: &File, path: &Path) -> Result<bool, BoardError> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;

    // An archive fsync can outlast the stale age. Only the still-linked lock inode protects it.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let source = io::Error::last_os_error();
        return if source.kind() == io::ErrorKind::WouldBlock {
            Ok(false)
        } else {
            Err(BoardError::io(path, source))
        };
    }
    let held = file
        .metadata()
        .map_err(|source| BoardError::io(path, source))?;
    match std::fs::metadata(path) {
        Ok(current) => Ok((held.dev(), held.ino()) == (current.dev(), current.ino())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

#[cfg(not(unix))]
fn try_guard(_file: &File, _path: &Path) -> Result<bool, BoardError> {
    Ok(true)
}

/// Waits for an advisory lock on an open file or directory. The system releases it when the process exits, so a
/// crash never leaves it behind, and it is never taken from a live holder.
pub(crate) fn lock_exclusive(file: &File, path: &Path) -> Result<(), BoardError> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor stays open for as long as `file` is borrowed.
        while unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(BoardError::io(path, error));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (file, path);
    Ok(())
}

/// Age is the only signal that a crashed holder may have left the lock behind.
fn is_stale(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age > LOCK_STALE_AFTER)
}

/// Past this age, the next writer removes a lock file as one that a writer left when it exited.
pub const LOCK_STALE_AFTER: Duration = Duration::from_secs(10);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
