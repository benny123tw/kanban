use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::key::IssueKey;
use crate::config_file::{read_versioned, replace_json};
use crate::error::BoardError;
use crate::lock::FileLock;
use crate::paths::{ISSUES_FILE, ISSUES_LOCK_FILE};
use crate::task::TaskStore;

const VERSION: u64 = 1;

/// Why a server gave no issue
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueProblem {
    NoAnswer,
    /// The Mac does not trust the server's certificate.
    UntrustedCertificate,
    /// 401
    TokenRefused,
    /// 403: the token is good, but it may not read this
    NoPermission,
    /// 404. The issue is gone, or the token cannot see it.
    NotFound,
    /// Gitea numbers its issues and pull requests together.
    PullRequest,
    /// Not the answer of a Jira or Gitea server, such as a sign-in page
    UnexpectedAnswer,
}

/// What a server said about an issue, as single lines without control characters
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueValues {
    /// It differs from the key that was asked for when the issue has moved.
    pub key: IssueKey,
    pub title: String,
    /// In the server's own words
    pub status: String,
    pub assignee: Option<String>,
    pub url: String,
    pub read_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueTry {
    pub ts_ms: u64,
    /// None when the values could be read
    pub problem: Option<IssueProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IssueCopy {
    values: Option<IssueValues>,
    last_try: IssueTry,
}

/// The issue of a task, with the values that Kanban last read
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskIssue {
    pub key: IssueKey,
    pub shown_key: String,
    /// None before the first read, and after the copy was lost
    pub values: Option<IssueValues>,
    pub last_try: Option<IssueTry>,
}

impl TaskIssue {
    pub(crate) fn unread(key: IssueKey) -> Self {
        Self {
            shown_key: key.shown(),
            key,
            values: None,
            last_try: None,
        }
    }

    pub(crate) fn fill(&mut self, copies: &IssueCopies) {
        if let Some(copy) = copies.0.get(&self.key) {
            self.values.clone_from(&copy.values);
            self.last_try = Some(copy.last_try);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueCopies(HashMap<IssueKey, IssueCopy>);

impl IssueCopies {
    /// Whether `linked` is the issue that `key` names, also when the issue has moved to `key` since it was linked.
    pub(crate) fn same_issue(&self, linked: &IssueKey, key: &IssueKey) -> bool {
        let moved_to = || self.0.get(linked)?.values.as_ref().map(|v| &v.key);
        linked == key || moved_to() == Some(key)
    }

    fn record(&mut self, key: &IssueKey, result: &Result<IssueValues, IssueProblem>, now_ms: u64) {
        let copy = match result {
            Ok(values) => IssueCopy {
                last_try: IssueTry {
                    ts_ms: values.read_ms,
                    problem: None,
                },
                values: Some(values.clone()),
            },
            Err(problem) => IssueCopy {
                last_try: IssueTry {
                    ts_ms: now_ms,
                    problem: Some(*problem),
                },
                values: self.0.remove(key).and_then(|copy| copy.values),
            },
        };
        self.0.insert(key.clone(), copy);
    }
}

#[derive(Default, Serialize, Deserialize)]
struct CopiesFile {
    version: u64,
    /// By link key. An entry that this version cannot read is dropped alone.
    issues: BTreeMap<String, Value>,
}

/// Reads and replaces `issues.json`. The servers can fill it again, so the board goes on without it.
#[derive(Debug, Clone)]
pub struct IssueCopyStore {
    dir: PathBuf,
}

impl IssueCopyStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(ISSUES_FILE)
    }

    /// No copies when the file is missing or cannot be read.
    pub fn load(&self) -> IssueCopies {
        let file: Option<CopiesFile> = read_versioned(&self.path(), VERSION).unwrap_or_default();
        let entry = |(key, copy): (String, Value)| {
            let key = serde_json::from_value(Value::String(key)).ok()?;
            Some((key, serde_json::from_value(copy).ok()?))
        };
        let issues = file.unwrap_or_default().issues;
        IssueCopies(issues.into_iter().filter_map(entry).collect())
    }

    /// Saves what came of asking for each link key. A failed try keeps the values of the last good one. Issues that no
    /// task links to are dropped. A damaged file is replaced, and one from a newer version stays as it is.
    pub fn record(
        &self,
        results: &[(IssueKey, Result<IssueValues, IssueProblem>)],
        now_ms: u64,
    ) -> Result<(), BoardError> {
        fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(ISSUES_LOCK_FILE))?;
        if let Err(error @ BoardError::Unavailable(_)) =
            read_versioned::<CopiesFile>(&self.path(), VERSION)
        {
            return Err(error);
        }
        let mut copies = self.load();
        for (key, result) in results {
            copies.record(key, result, now_ms);
        }
        // Read under the lock: a writer links first and records after, so its link is in the ledger by now.
        let ledger = TaskStore::new(&self.dir).load()?;
        let linked: HashSet<&IssueKey> = ledger
            .tasks
            .iter()
            .filter_map(|t| t.issue.as_ref())
            .collect();
        let issues = linked.iter().filter_map(|key| {
            let copy = serde_json::to_value(copies.0.get(key)?);
            Some(copy.map(|copy| (key.stored(), copy)))
        });
        let file = CopiesFile {
            version: VERSION,
            issues: issues
                .collect::<Result<_, _>>()
                .map_err(|e| BoardError::Invalid(e.to_string()))?,
        };
        replace_json(&self.path(), &file)
    }
}
