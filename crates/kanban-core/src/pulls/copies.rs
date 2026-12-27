use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::key::{PullHost, PullKey};
use super::values::{PullSince, PullStatus, PullValues};
use crate::config_file::{read_versioned, replace_json};
use crate::error::BoardError;
use crate::issues::key::is_web_address;
use crate::issues::{FailedRead, IssueServerStore, IssueServers, IssueTry};
use crate::lock::FileLock;
use crate::now_ms;
use crate::paths::{PULLS_FILE, PULLS_LOCK_FILE};
use crate::reader::FileFingerprint;
use crate::task::TaskStore;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PullCopy {
    values: Option<PullValues>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    since: PullSince,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_read_ms: Option<u64>,
    last_try: IssueTry,
}

impl PullCopy {
    /// A copy that a version without the field saved counts from its last read.
    fn first_read_ms(&self) -> Option<u64> {
        let last_read_ms = self.values.as_ref().map(|values| values.read_ms);
        self.first_read_ms.or(last_read_ms)
    }

    /// Keeps what is newer, as `IssueCopy::updated` does.
    fn updated(saved: Option<Self>, result: &Result<PullValues, FailedRead>, now_ms: u64) -> Self {
        // A saved time that is still to come is from a clock that was wrong, and would win until then.
        let is_newer = |saved_ms: u64, ts_ms: u64| saved_ms > ts_ms && saved_ms <= now_ms;
        let tried = match result {
            Ok(values) => IssueTry {
                ts_ms: values.read_ms,
                problem: None,
            },
            Err(failed) => IssueTry {
                ts_ms: failed.ts_ms,
                problem: Some(failed.problem),
            },
        };
        let last_try = saved.as_ref().map(|copy| copy.last_try);
        let last_try = last_try.filter(|saved| is_newer(saved.ts_ms, tried.ts_ms));
        let first_read_ms = saved.as_ref().and_then(PullCopy::first_read_ms);
        let (saved_values, saved_since) = match saved {
            Some(copy) => (copy.values, copy.since),
            None => (None, PullSince::new()),
        };
        let (values, since) = match result {
            Ok(read) => match saved_values {
                Some(saved) if is_newer(saved.read_ms, read.read_ms) => (Some(saved), saved_since),
                saved => {
                    let mut read = read.clone();
                    let since = read.remember(saved.as_ref().map(|saved| (saved, &saved_since)));
                    (Some(read), since)
                }
            },
            Err(_) => (saved_values, saved_since),
        };
        Self {
            first_read_ms: first_read_ms.or(values.as_ref().map(|values| values.read_ms)),
            values,
            since,
            last_try: last_try.unwrap_or(tried),
        }
    }
}

/// What one listing of a repository found for one branch
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchListing {
    pub repo_id: String,
    pub branch: String,
    /// The ID of the connection that listed it. Another server, or another token, can give another answer.
    pub server: String,
    /// Its pull requests from every listing so far, because a listing has only the open and the latest closed ones.
    pub pulls: Vec<PullKey>,
    pub listed_ms: u64,
    /// Every task that had the branch at a listing. A task keeps what was found for it when its sessions leave the
    /// logs. The copy fills it in.
    #[serde(default)]
    pub tasks: Vec<String>,
}

impl BranchListing {
    fn is_of(&self, repo_id: &str, branch: &str) -> bool {
        self.repo_id == repo_id && self.branch == branch
    }

    fn merged(saved: Option<Self>, listed: &Self, tasks: &[String]) -> Self {
        let mut merged = listed.clone();
        merged.tasks = tasks.to_vec();
        let Some(saved) = saved.filter(|saved| saved.server == listed.server) else {
            return merged;
        };
        let older = saved.pulls.into_iter();
        merged
            .pulls
            .extend(older.filter(|key| !listed.pulls.contains(key)));
        let earlier = saved.tasks.into_iter();
        merged
            .tasks
            .extend(earlier.filter(|task| !tasks.contains(task)));
        merged.listed_ms = saved.listed_ms.max(listed.listed_ms);
        merged
    }
}

/// The last try of a round with one connection
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerTry {
    /// The ID of the connection
    pub server: String,
    #[serde(flatten)]
    pub last_try: IssueTry,
    /// The server asked Kanban to wait until then, because it limits how often a token may ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before_ms: Option<u64>,
}

/// One pull request of a task, the one that most needs you first
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPull {
    pub key: PullKey,
    pub shown_key: String,
    /// Added by hand, and not only found from a branch
    pub added: bool,
    pub values: Option<PullValues>,
    /// Empty until it is read
    pub statuses: Vec<PullStatus>,
    pub since: PullSince,
    /// None until it is read
    pub first_read_ms: Option<u64>,
    pub last_try: Option<IssueTry>,
}

impl TaskPull {
    fn new(key: PullKey, added: bool, copy: Option<&PullCopy>) -> Self {
        let values = copy.and_then(|copy| copy.values.clone());
        Self {
            shown_key: key.shown(),
            key,
            added,
            statuses: values
                .as_ref()
                .map(PullValues::statuses)
                .unwrap_or_default(),
            values,
            since: copy.map(|copy| copy.since.clone()).unwrap_or_default(),
            first_read_ms: copy.and_then(PullCopy::first_read_ms),
            last_try: copy.map(|copy| copy.last_try),
        }
    }

    pub fn status(&self) -> Option<PullStatus> {
        self.statuses.first().copied()
    }

    /// One of `pulls` has the same number on the other host, so a number alone doesn't say which of them this is.
    pub fn shares_number(&self, pulls: &[TaskPull]) -> bool {
        let (number, host) = (self.key.number(), self.key.host());
        pulls
            .iter()
            .any(|other| other.key.number() == number && other.key.host() != host)
    }

    pub fn says_the_same(&self, other: &Self) -> bool {
        let without_times = |pull: &Self| {
            let mut pull = pull.clone();
            if let Some(values) = &mut pull.values {
                values.read_ms = 0;
            }
            if let Some(last_try) = &mut pull.last_try {
                last_try.ts_ms = 0;
            }
            pull
        };
        without_times(self) == without_times(other)
    }

    /// `pulls.json` is not protected, so an address from there counts only when it is http or https.
    pub fn address(&self, servers: &IssueServers) -> Option<String> {
        let host = self.key.host();
        match servers.pull_server(host) {
            Some(server) => Some(server.pull_address(host).pull_url(&self.key)),
            None => {
                let url = &self.values.as_ref()?.url;
                is_web_address(url).then(|| url.clone())
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullCopies {
    pulls: HashMap<PullKey, PullCopy>,
    branches: Vec<BranchListing>,
    servers: Vec<ServerTry>,
}

impl PullCopies {
    /// Each pull request once, in the order given
    pub(crate) fn task_pulls(
        &self,
        keys: impl IntoIterator<Item = (PullKey, bool)>,
        declined: &[PullKey],
    ) -> Vec<TaskPull> {
        let mut pulls: Vec<TaskPull> = Vec::new();
        for (key, added) in keys {
            if declined.contains(&key) || pulls.iter().any(|pull| pull.key == key) {
                continue;
            }
            pulls.push(TaskPull::new(key.clone(), added, self.pulls.get(&key)));
        }
        pulls
    }

    pub(crate) fn listing(
        &self,
        repo_id: &str,
        branch: &str,
        server: &str,
    ) -> Option<&BranchListing> {
        let mut listings = self.branches.iter();
        listings.find(|listing| listing.is_of(repo_id, branch) && listing.server == server)
    }

    /// The listings of `server` for a branch that the task has now or had at a listing
    pub(crate) fn listings_of<'a>(
        &'a self,
        task: &'a str,
        branches: &'a [(String, String)],
        server: &'a str,
    ) -> impl Iterator<Item = &'a BranchListing> {
        self.branches.iter().filter(move |listing| {
            let has_branch = branches
                .iter()
                .any(|(repo_id, branch)| listing.is_of(repo_id, branch));
            listing.server == server && (has_branch || listing.tasks.iter().any(|t| t == task))
        })
    }

    /// The last try of a round with the connected host, which says whether the token can read pull requests and whether
    /// the server answered the whole round
    pub fn server_try(&self, servers: &IssueServers, host: PullHost) -> Option<&ServerTry> {
        let connected = servers.pull_server(host)?;
        self.servers
            .iter()
            .find(|saved| saved.server == connected.id)
    }

    pub fn values(&self, key: &PullKey) -> Option<&PullValues> {
        self.pulls.get(key)?.values.as_ref()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct PullsFile {
    version: u64,
    /// An entry that this version cannot read is dropped alone.
    #[serde(default)]
    pulls: BTreeMap<String, Value>,
    #[serde(default)]
    branches: Vec<Value>,
    /// 0.14 kept one, for Gitea.
    #[serde(default, skip_serializing)]
    server: Option<Value>,
    #[serde(default)]
    servers: Vec<Value>,
}

impl PullsFile {
    fn copies(self) -> PullCopies {
        let pull = |(key, copy): (String, Value)| {
            let key = serde_json::from_value(Value::String(key)).ok()?;
            Some((key, serde_json::from_value(copy).ok()?))
        };
        let branches = self.branches.into_iter();
        PullCopies {
            pulls: self.pulls.into_iter().filter_map(pull).collect(),
            branches: branches
                .filter_map(|listing| serde_json::from_value(listing).ok())
                .collect(),
            servers: self
                .servers
                .into_iter()
                .chain(self.server)
                .filter_map(|server| serde_json::from_value(server).ok())
                .collect(),
        }
    }

    fn of(copies: &PullCopies) -> Result<Self, BoardError> {
        let invalid = |e: serde_json::Error| BoardError::Invalid(e.to_string());
        let pulls = copies.pulls.iter();
        let pulls = pulls.map(|(key, copy)| Ok((key.stored(), serde_json::to_value(copy)?)));
        let branches = copies.branches.iter().map(serde_json::to_value);
        let servers = copies.servers.iter().map(serde_json::to_value);
        Ok(Self {
            version: VERSION,
            pulls: pulls.collect::<Result<_, _>>().map_err(invalid)?,
            branches: branches.collect::<Result<_, _>>().map_err(invalid)?,
            server: None,
            servers: servers.collect::<Result<_, _>>().map_err(invalid)?,
        })
    }
}

/// What a round found, saved as it comes
#[derive(Debug, Clone, Default)]
pub struct PullsFound {
    pub pulls: Vec<(PullKey, Result<PullValues, FailedRead>)>,
    pub branches: Vec<BranchListing>,
    pub server_tries: Vec<ServerTry>,
    /// The tasks that have each branch now, done and archived ones too, by repository ID and branch
    pub branch_tasks: HashMap<(String, String), Vec<String>>,
}

/// The servers can fill `pulls.json` again, so the board goes on without it.
#[derive(Debug, Clone)]
pub struct PullCopyStore {
    dir: PathBuf,
}

impl PullCopyStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(PULLS_FILE)
    }

    pub fn fingerprint(&self) -> Result<Option<FileFingerprint>, BoardError> {
        FileFingerprint::read(&self.path(), &[])
    }

    pub fn load(&self) -> PullCopies {
        let file: Option<PullsFile> = read_versioned(&self.path(), VERSION).unwrap_or_default();
        file.unwrap_or_default().copies()
    }

    pub fn record(&self, found: &PullsFound) -> Result<(), BoardError> {
        fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(PULLS_LOCK_FILE))?;
        if let Err(error @ BoardError::Unavailable(_)) =
            read_versioned::<PullsFile>(&self.path(), VERSION)
        {
            return Err(error);
        }
        let mut copies = self.load();
        let now = now_ms();
        for (key, result) in &found.pulls {
            let saved = copies.pulls.remove(key);
            copies
                .pulls
                .insert(key.clone(), PullCopy::updated(saved, result, now));
        }
        for listed in &found.branches {
            let at = copies
                .branches
                .iter()
                .position(|saved| saved.is_of(&listed.repo_id, &listed.branch));
            let saved = at.map(|at| copies.branches.remove(at));
            let branch = (listed.repo_id.clone(), listed.branch.clone());
            let tasks = found
                .branch_tasks
                .get(&branch)
                .map_or(&[][..], Vec::as_slice);
            copies
                .branches
                .push(BranchListing::merged(saved, listed, tasks));
        }
        for tried in &found.server_tries {
            let at = copies
                .servers
                .iter()
                .position(|saved| saved.server == tried.server);
            let saved = at.map(|at| copies.servers.remove(at));
            let saved = saved.filter(|saved| {
                saved.last_try.ts_ms > tried.last_try.ts_ms && saved.last_try.ts_ms <= now
            });
            copies.servers.push(saved.unwrap_or_else(|| tried.clone()));
        }
        if let Ok(servers) = IssueServerStore::new(&self.dir).load() {
            let connected = |id: &str| {
                PullHost::ALL.iter().any(|host| {
                    servers
                        .pull_server(*host)
                        .is_some_and(|server| server.id == id)
                })
            };
            copies.servers.retain(|saved| connected(&saved.server));
        }
        // Read under the lock: a writer adds a pull request to its task first and records it after.
        let ledger = TaskStore::new(&self.dir).load()?;
        copies
            .branches
            .retain(|listing| listing.tasks.iter().any(|task| ledger.get(task).is_some()));
        let added = ledger.tasks.iter().flat_map(|task| &task.added_pulls);
        let listed = copies.branches.iter().flat_map(|listing| &listing.pulls);
        let wanted: HashSet<&PullKey> = added.chain(listed).collect();
        copies.pulls.retain(|key, _| wanted.contains(key));
        replace_json(&self.path(), &PullsFile::of(&copies)?)
    }
}
