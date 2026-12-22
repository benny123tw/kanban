//! Reads and replaces config files that also hold the user's own text.

use std::ffi::OsString;
use std::fs::{self, Metadata, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use crate::error::BoardError;

pub(crate) const STAGED_SUFFIX: &str = ".kanban-tmp";

/// Follows links. Unlike `Path::exists`, it does not take a path that cannot be checked for a missing one.
pub(crate) fn exists(path: &Path) -> Result<bool, BoardError> {
    path.try_exists()
        .map_err(|error| BoardError::io(path, error))
}

/// What is at `path` itself, without following a link there.
pub(crate) fn entry_at(path: &Path) -> Result<Option<Metadata>, BoardError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

pub(crate) fn directory_exists(path: &Path) -> Result<bool, BoardError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(BoardError::io(path, io::ErrorKind::NotADirectory.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

/// The link that keeps a missing path from resolving: the path itself or a directory above it.
pub(crate) fn dangling_link(path: &Path) -> Result<Option<&Path>, BoardError> {
    // A path that ends in a slash names the link's target. `as_path` drops the slash.
    let path = path.components().as_path();
    for ancestor in path.ancestors() {
        let is_link = entry_at(ancestor)?.is_some_and(|entry| entry.is_symlink());
        if is_link && !exists(ancestor)? {
            return Ok(Some(ancestor));
        }
    }
    Ok(None)
}

pub(crate) fn invalid_config(path: &Path, message: impl std::fmt::Display) -> BoardError {
    BoardError::Invalid(format!("{}: {message}", path.display()))
}

pub(crate) fn config_target(path: &Path) -> Result<PathBuf, BoardError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => {
            fs::canonicalize(path).map_err(|error| BoardError::io(path, error))
        }
        Ok(_) => Ok(path.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.into()),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct FileContents {
    pub(crate) bytes: Vec<u8>,
    pub(crate) permissions: Permissions,
}

pub(crate) fn read_file(path: &Path) -> Result<Option<FileContents>, BoardError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err(invalid_config(path, "expected a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BoardError::io(path, error)),
    };
    let bytes = fs::read(path).map_err(|error| BoardError::io(path, error))?;
    Ok(Some(FileContents {
        bytes,
        permissions: metadata.permissions(),
    }))
}

/// Reads one of Kanban's own settings files. A missing one is None, and one from a newer version is an error.
pub(crate) fn read_versioned<T: DeserializeOwned>(
    path: &Path,
    version: u64,
) -> Result<Option<T>, BoardError> {
    #[derive(Deserialize)]
    struct Header {
        version: u64,
    }
    let Some(file) = read_file(path)? else {
        return Ok(None);
    };
    let header: Header =
        serde_json::from_slice(&file.bytes).map_err(|e| invalid_config(path, e))?;
    if header.version > version {
        return Err(BoardError::Unavailable(format!(
            "{} comes from a newer version of Kanban",
            path.display()
        )));
    }
    serde_json::from_slice(&file.bytes)
        .map(Some)
        .map_err(|e| invalid_config(path, e))
}

/// Replaces one of Kanban's own files. The caller holds the lock that its writers share, so only a writer that was
/// killed leaves a staged file.
pub(crate) fn replace_json(path: &Path, value: &impl Serialize) -> Result<(), BoardError> {
    let staged = sidecar(path, STAGED_SUFFIX);
    remove_if_present(&staged)?;
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|e| BoardError::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    StagedFile::write(staged, &bytes, None)?.rename(path)
}

/// One change to a config file that can also hold the user's own text. `path` is where the agent looks for the
/// file and where its backup goes. `target` is the file `resolve` found there, and the one that changes.
pub(crate) struct FileEdit<'a> {
    pub(crate) path: &'a Path,
    pub(crate) target: &'a Path,
    pub(crate) original: Option<&'a FileContents>,
    pub(crate) resolve: fn(&Path) -> Result<PathBuf, BoardError>,
    pub(crate) timestamp_ms: u64,
}

impl FileEdit<'_> {
    /// Writes `bytes` to `staged` first, which must be next to `target` and must not exist. Sets `backup_path` as
    /// soon as the backup exists, so that a later failure can still name it.
    pub(crate) fn write(
        &self,
        staged: PathBuf,
        bytes: &[u8],
        backup_path: &mut Option<PathBuf>,
    ) -> Result<(), BoardError> {
        let permissions = self.original.map(|file| file.permissions.clone());
        let staged = StagedFile::write(staged, bytes, permissions)?;
        // This also reads the file again just before the replacement, to detect an edit from outside Kanban.
        self.back_up(backup_path)?;
        staged.rename(self.target)
    }

    /// Makes no backup, so it is only for a file without any text of the user's.
    pub(crate) fn delete(&self) -> Result<(), BoardError> {
        self.ensure_original()?;
        fs::remove_file(self.target).map_err(|error| BoardError::io(self.target, error))
    }

    fn back_up(&self, backup_path: &mut Option<PathBuf>) -> Result<(), BoardError> {
        self.ensure_original()?;
        let Some(original) = self.original else {
            return Ok(());
        };
        let backup = next_backup_path(self.path, self.timestamp_ms)?;
        static BACKUP_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let sequence = BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = sidecar(&backup, &format!(".tmp-{}-{sequence}", std::process::id()));
        let copy = StagedFile::write(
            temporary,
            &original.bytes,
            Some(original.permissions.clone()),
        )?;
        fs::hard_link(copy.path(), &backup).map_err(|error| BoardError::io(&backup, error))?;
        *backup_path = Some(backup);
        self.ensure_original()
    }

    fn ensure_original(&self) -> Result<(), BoardError> {
        if (self.resolve)(self.path)? != self.target
            || read_file(self.target)?.as_ref() != self.original
        {
            return Err(BoardError::Unavailable(format!(
                "{} changed during the edit; retry the command",
                self.path.display()
            )));
        }
        Ok(())
    }
}

pub(crate) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.file_name().unwrap());
    name.push(suffix);
    path.with_file_name(name)
}

pub(crate) fn remove_if_present(path: &Path) -> Result<(), BoardError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

pub(crate) fn next_backup_path(path: &Path, timestamp_ms: u64) -> Result<PathBuf, BoardError> {
    let mut seconds = timestamp_ms / 1000;
    loop {
        let suffix = utc_suffix(seconds)
            .ok_or_else(|| invalid_config(path, "backup timestamp exceeds year 9999"))?;
        let backup = sidecar(path, &format!(".kanban-backup-{suffix}"));
        match fs::symlink_metadata(&backup) {
            Ok(_) => seconds += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(backup),
            Err(error) => return Err(BoardError::io(backup, error)),
        }
    }
}

fn utc_suffix(seconds: u64) -> Option<String> {
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let month_days = |year| {
        [
            31,
            if leap_year(year) { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ]
    };
    while year <= 9999 {
        for (month, length) in month_days(year).into_iter().enumerate() {
            if days < length {
                let day = days + 1;
                let month = month + 1;
                let hour = seconds / 3600 % 24;
                let minute = seconds / 60 % 60;
                let second = seconds % 60;
                return Some(format!(
                    "{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}"
                ));
            }
            days -= length;
        }
        year += 1;
    }
    None
}

fn leap_year(year: u32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

pub(crate) struct StagedFile(Option<PathBuf>);

impl StagedFile {
    pub(crate) fn write(
        path: PathBuf,
        bytes: &[u8],
        permissions: Option<Permissions>,
    ) -> Result<Self, BoardError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options
            .open(&path)
            .map_err(|error| BoardError::io(&path, error))?;
        let staged = Self(Some(path));
        file.write_all(bytes)
            .map_err(|error| BoardError::io(staged.path(), error))?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)
                .map_err(|error| BoardError::io(staged.path(), error))?;
        }
        file.sync_all()
            .map_err(|error| BoardError::io(staged.path(), error))?;
        Ok(staged)
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap()
    }

    pub(crate) fn rename(mut self, destination: &Path) -> Result<(), BoardError> {
        fs::rename(self.path(), destination).map_err(|error| BoardError::io(destination, error))?;
        self.0 = None;
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}
