use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::BoardError;

/// A lock file created with `O_EXCL`, removed on drop. Writers of `tasks.jsonl` and rotators of the
/// event log each use their own, so a task write never waits for a rotation.
pub(crate) struct FileLock {
    path: PathBuf,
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
    /// Takes the lock without waiting. A lock older than the stale age is removed once and taken.
    pub(crate) fn try_acquire(path: &Path) -> Result<Option<FileLock>, BoardError> {
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(Some(FileLock {
                        path: path.to_path_buf(),
                    }));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if !is_stale(path) {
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

/// Age is the only signal that a crashed holder may have left the lock behind.
fn is_stale(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age > STALE_AFTER)
}

const STALE_AFTER: Duration = Duration::from_secs(10);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
