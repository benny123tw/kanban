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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SeenSubject {
    Task(String),
    Session(String),
}

/// The times of one source say nothing about another: both logs get a line a moment after the time in it, a snooze
/// ends at the time you chose, and a round saves the pull requests it read a moment after it read them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SeenSource {
    Task(String),
    Session(String),
    Snooze(String),
    /// The pull requests of the task
    Pulls(String),
    /// The task's warnings, from the times in the logs that start and end them
    Warnings(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenMark {
    pub source: SeenSource,
    pub through_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    version: u64,
    baseline_ms: u64,
    tasks: BTreeMap<String, u64>,
    sessions: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    snoozes: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pulls: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    warnings: BTreeMap<String, u64>,
    /// Nothing about warnings before it is new. A version without warnings drops it with `warnings`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warnings_since_ms: Option<u64>,
}

impl Seen {
    fn since(baseline_ms: u64) -> Self {
        Self {
            version: VERSION,
            baseline_ms,
            tasks: BTreeMap::new(),
            sessions: BTreeMap::new(),
            snoozes: BTreeMap::new(),
            pulls: BTreeMap::new(),
            warnings: BTreeMap::new(),
            warnings_since_ms: Some(baseline_ms),
        }
    }

    /// The logs hold 30 days of turns, so without this time every overlap in them would be new.
    fn start_warnings(&mut self, now_ms: u64) -> bool {
        let missing = self.warnings_since_ms.is_none();
        if missing {
            self.warnings.clear();
            self.warnings_since_ms = Some(now_ms);
        }
        missing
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

    pub(crate) fn pulls_through(&self, task_id: &str) -> u64 {
        self.through(self.pulls.get(task_id))
    }

    pub(crate) fn warnings_through(&self, task_id: &str) -> u64 {
        let since_ms = self.warnings_since_ms.unwrap_or(u64::MAX);
        self.through(self.warnings.get(task_id)).max(since_ms)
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
            SeenSource::Pulls(id) => {
                let through = self.pulls_through(id);
                (&mut self.pulls, id, through)
            }
            SeenSource::Warnings(id) => {
                let through = self.warnings_through(id);
                (&mut self.warnings, id, through)
            }
        };
        let advances = mark.through_ms > through;
        if advances {
            entries.insert(key.clone(), mark.through_ms);
        }
        advances
    }
}

/// Threads take turns, so no write loses what another one added.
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

    /// Nothing is new while the data directory is missing, and it is left missing.
    pub fn read_or_create(&self, now_ms: u64) -> Result<Seen, BoardError> {
        let _turn = self.turn.lock().unwrap();
        if let Some(mut seen) = self.read()? {
            if seen.start_warnings(now_ms) {
                // If the write fails, the next read starts warnings again from its own time.
                let _ = self.write(&seen);
            }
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

    pub fn mark(
        &self,
        marks: &[SeenMark],
        logs: &BoardLogs,
        now_ms: u64,
    ) -> Result<(), BoardError> {
        let _turn = self.turn.lock().unwrap();
        let mut seen = self.read()?.unwrap_or_else(|| Seen::since(now_ms));
        let mut advanced = seen.start_warnings(now_ms);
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
