//! What you have seen of the board. Only the app keeps it, in the data directory its task IDs belong to
//! (docs/DESIGN.md §7.1).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config_file::{remove_if_present, sidecar, StagedFile, STAGED_SUFFIX};
use crate::error::BoardError;
use crate::paths::SEEN_FILE;
use crate::BoardLogs;

const VERSION: u64 = 1;

/// What an entry of the Catch Up page is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SeenSubject {
    /// By the ID that created it
    Task(String),
    Session(String),
}

/// Where changes come from. The times of one source say nothing about another: both logs get a line a moment after
/// the time in it, and a snooze ends at the time you chose.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SeenSource {
    /// What was done to the task
    Task(String),
    Session(String),
    /// The end of the task's snooze
    Snooze(String),
}

/// Everything from `source` up to the time of the newest change you were shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenMark {
    pub source: SeenSource,
    pub through_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    version: u64,
    /// Nothing up to this time is ever new.
    baseline_ms: u64,
    tasks: BTreeMap<String, u64>,
    sessions: BTreeMap<String, u64>,
    /// By task ID
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    snoozes: BTreeMap<String, u64>,
}

impl Seen {
    pub fn since(baseline_ms: u64) -> Self {
        Self {
            version: VERSION,
            baseline_ms,
            tasks: BTreeMap::new(),
            sessions: BTreeMap::new(),
            snoozes: BTreeMap::new(),
        }
    }

    pub(crate) fn task_through(&self, id: &str) -> u64 {
        self.through(self.tasks.get(id))
    }

    pub(crate) fn session_through(&self, key: &str) -> u64 {
        self.through(self.sessions.get(key))
    }

    pub(crate) fn snooze_through(&self, task_id: &str) -> u64 {
        self.through(self.snoozes.get(task_id))
    }

    fn through(&self, entry: Option<&u64>) -> u64 {
        entry.map_or(self.baseline_ms, |ms| self.baseline_ms.max(*ms))
    }

    fn advance(&mut self, mark: &SeenMark) -> bool {
        let (entries, key, through) = match &mark.source {
            SeenSource::Task(id) => {
                let through = self.task_through(id);
                (&mut self.tasks, id, through)
            }
            SeenSource::Session(key) => {
                let through = self.session_through(key);
                (&mut self.sessions, key, through)
            }
            SeenSource::Snooze(id) => {
                let through = self.snooze_through(id);
                (&mut self.snoozes, id, through)
            }
        };
        let advances = mark.through_ms > through;
        if advances {
            entries.insert(key.clone(), mark.through_ms);
        }
        advances
    }
}

/// Reads and writes `seen.json`. Its threads take turns, so no write loses what another one added.
pub struct SeenStore {
    path: PathBuf,
    turn: Mutex<()>,
}

impl SeenStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            path: dir.into().join(SEEN_FILE),
            turn: Mutex::new(()),
        }
    }

    /// Starts from `now_ms` when the file is missing or damaged. Fails on a file that a newer version wrote.
    /// Nothing is new while the data directory is missing, and it is left missing.
    pub fn read_or_create(&self, now_ms: u64) -> Result<Seen, BoardError> {
        let _turn = self.turn.lock().unwrap();
        if let Some(seen) = self.read()? {
            return Ok(seen);
        }
        let seen = Seen::since(now_ms);
        match self.write(&seen) {
            Err(BoardError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Ok(Seen::since(u64::MAX))
            }
            written => written.map(|()| seen),
        }
    }

    /// Writes only if a mark goes past what you had seen, and then drops the sessions that `logs` no longer has.
    pub fn mark(
        &self,
        marks: &[SeenMark],
        logs: &BoardLogs,
        now_ms: u64,
    ) -> Result<(), BoardError> {
        let _turn = self.turn.lock().unwrap();
        let mut seen = self.read()?.unwrap_or_else(|| Seen::since(now_ms));
        let mut advanced = false;
        for mark in marks {
            advanced |= seen.advance(mark);
        }
        if !advanced {
            return Ok(());
        }
        let known: HashSet<&str> = logs.sessions.iter().map(|s| s.key.as_str()).collect();
        seen.sessions.retain(|key, _| known.contains(key.as_str()));
        self.write(&seen)
    }

    fn read(&self) -> Result<Option<Seen>, BoardError> {
        #[derive(Deserialize)]
        struct Header {
            version: u64,
        }
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(BoardError::io(&self.path, error)),
        };
        match serde_json::from_slice::<Header>(&bytes) {
            Ok(header) if header.version > VERSION => Err(BoardError::Unavailable(format!(
                "{} comes from a newer version of Kanban",
                self.path.display()
            ))),
            Ok(header) if header.version == VERSION => Ok(serde_json::from_slice(&bytes).ok()),
            _ => Ok(None),
        }
    }

    fn write(&self, seen: &Seen) -> Result<(), BoardError> {
        let staged = sidecar(&self.path, STAGED_SUFFIX);
        // A writer that was killed leaves its staged file, and staging never replaces one.
        remove_if_present(&staged)?;
        let mut bytes =
            serde_json::to_vec(seen).map_err(|error| BoardError::Invalid(error.to_string()))?;
        bytes.push(b'\n');
        StagedFile::write(staged, &bytes, None)?.rename(&self.path)
    }
}
