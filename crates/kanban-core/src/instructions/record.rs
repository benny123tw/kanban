//! `~/.kanban/instructions.json`: which text Kanban installed, and where. It is the only proof that a text is
//! Kanban's.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::config_dir;
use crate::archive::sync_directory;
use crate::config_file::{
    dangling_link, entry_at, invalid_config, remove_if_present, sidecar, StagedFile, STAGED_SUFFIX,
};
use crate::error::BoardError;
use crate::hooks::Agent;
use crate::lock::lock_exclusive;
use crate::tools::sha256_hex;

const RECORD_FILE: &str = ".kanban/instructions.json";
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Installed {
    /// Of the exact text: the whole rule file, or the block with its markers.
    pub(super) sha256: String,
    pub(super) revision: u32,
    /// The bytes Kanban added around a block to set it apart from the user's text.
    pub(super) separator_before: String,
    pub(super) separator_after: String,
    pub(super) created_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub(super) agent: Agent,
    /// Where the agent looks for the file.
    pub(super) path: PathBuf,
    /// The file that `path` led to.
    pub(super) resolved_path: PathBuf,
    #[serde(flatten)]
    pub(super) installed: Installed,
    /// The copy that an update is replacing, until the update is finished. Either can be in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) replacing: Option<Installed>,
    /// Identifies the staged file of a write that has not finished. See `staged_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) staged: Option<u64>,
}

impl Entry {
    /// The recorded copy that `text` is, if the user has not changed it.
    pub(super) fn copy_matching(&self, text: &[u8]) -> Option<&Installed> {
        let sha256 = sha256_hex(text);
        [Some(&self.installed), self.replacing.as_ref()]
            .into_iter()
            .flatten()
            .find(|copy| copy.sha256 == sha256)
    }

    /// The file that an unfinished write creates before it replaces `resolved_path`. Its name leaves out the
    /// target's, which can already be as long as the file system allows.
    pub(super) fn staged_path(&self) -> Option<PathBuf> {
        let id = self.staged?;
        Some(
            self.resolved_path
                .with_file_name(format!("{STAGED_SUFFIX}-{id}")),
        )
    }

    pub(super) fn is_for(&self, other: &Entry) -> bool {
        self.agent == other.agent
            && (self.path == other.path || self.resolved_path == other.resolved_path)
    }
}

#[derive(Serialize, Deserialize)]
struct RecordFile {
    version: u32,
    entries: Vec<Entry>,
}

pub(super) fn path(home: &Path) -> PathBuf {
    home.join(RECORD_FILE)
}

/// An error never means that there is no record.
pub(super) fn read(home: &Path) -> Result<Vec<Entry>, BoardError> {
    let path = path(home);
    if let Some(link) = dangling_link(&path)? {
        return Err(invalid_config(link, "link to a missing target"));
    }
    match entry_at(&path)? {
        Some(metadata) if metadata.is_file() => {}
        Some(_) => return Err(invalid_config(&path, "expected a regular file")),
        None => return Ok(Vec::new()),
    }
    let bytes = fs::read(&path).map_err(|error| BoardError::io(&path, error))?;
    parse(&path, &bytes)
}

fn parse(path: &Path, bytes: &[u8]) -> Result<Vec<Entry>, BoardError> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let damaged = |error: &dyn std::fmt::Display| {
        invalid_config(
            path,
            format!(
                "{error}. This file records which agent instructions Kanban installed. Repair it, or delete it \
                 and remove the instructions by hand"
            ),
        )
    };
    let Version { version } = serde_json::from_slice(bytes).map_err(|error| damaged(&error))?;
    if version != VERSION {
        return Err(invalid_config(
            path,
            format!(
                "version {version} is from another Kanban version. Update Kanban, then try again"
            ),
        ));
    }
    let record: RecordFile = serde_json::from_slice(bytes).map_err(|error| damaged(&error))?;
    for entry in &record.entries {
        if !entry.path.is_absolute() || config_dir(entry.agent, &entry.path).is_none() {
            let agent = entry.agent.display_name();
            let path = entry.path.display();
            return Err(damaged(&format!("{path} is not a path for {agent}")));
        }
        if !entry.resolved_path.is_absolute() || entry.resolved_path.file_name().is_none() {
            let path = entry.resolved_path.display();
            return Err(damaged(&format!("{path} is not the full path of a file")));
        }
    }
    Ok(record.entries)
}

/// The record, locked against other writers.
pub(super) struct Store {
    path: PathBuf,
    pub(super) entries: Vec<Entry>,
    /// Locks the directory, because Homebrew's zap would leave a lock file behind.
    _lock: File,
}

impl Store {
    pub(super) fn open(home: &Path) -> Result<Self, BoardError> {
        let path = path(home);
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir).map_err(|error| BoardError::io(dir, error))?;
        let lock = File::open(dir).map_err(|error| BoardError::io(dir, error))?;
        lock_exclusive(&lock, dir)?;
        Ok(Self {
            entries: read(home)?,
            path,
            _lock: lock,
        })
    }

    /// `None` when there is no record. Creates nothing.
    pub(super) fn open_existing(home: &Path) -> Result<Option<Self>, BoardError> {
        let path = path(home);
        let unfinished = sidecar(&path, STAGED_SUFFIX);
        let nothing = read(home)?.is_empty()
            && entry_at(&path)?.is_none()
            && entry_at(&unfinished)?.is_none();
        if nothing {
            return Ok(None);
        }
        Self::open(home).map(Some)
    }

    pub(super) fn put(&mut self, entry: Entry) -> Result<(), BoardError> {
        let mut entries = self.entries.clone();
        let place = entries
            .iter()
            .position(|existing| existing.is_for(&entry))
            .unwrap_or(entries.len());
        entries.retain(|existing| !existing.is_for(&entry));
        entries.insert(place, entry);
        self.save(entries)
    }

    pub(super) fn remove(&mut self, entry: &Entry) -> Result<(), BoardError> {
        let mut entries = self.entries.clone();
        entries.retain(|existing| !existing.is_for(entry));
        self.save(entries)
    }

    /// Removes what an interrupted write left, and a record without entries.
    pub(super) fn clean_up(&mut self) -> Result<(), BoardError> {
        if self.entries.is_empty() {
            return self.save(Vec::new());
        }
        remove_if_present(&sidecar(&self.path, STAGED_SUFFIX))
    }

    /// Writes `entries`, or deletes the file when there are none.
    pub(super) fn save(&mut self, entries: Vec<Entry>) -> Result<(), BoardError> {
        let staged = sidecar(&self.path, STAGED_SUFFIX);
        // Every writer holds the lock, so a staged file that is already there was abandoned.
        remove_if_present(&staged)?;
        if entries.is_empty() {
            remove_if_present(&self.path)?;
        } else {
            let record = RecordFile {
                version: VERSION,
                entries: entries.clone(),
            };
            let mut bytes = serde_json::to_vec_pretty(&record)
                .map_err(|error| invalid_config(&self.path, error))?;
            bytes.push(b'\n');
            StagedFile::write(staged, &bytes, None)?.rename(&self.path)?;
        }
        // The record must reach the disk before the change it describes.
        sync_directory(self.path.parent().unwrap())?;
        self.entries = entries;
        Ok(())
    }
}
