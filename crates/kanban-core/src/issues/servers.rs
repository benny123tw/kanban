use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::key::{IssueAddress, IssueKey, IssueSystem, ServerAddress};
use crate::config_file::{read_versioned, replace_json};
use crate::error::BoardError;
use crate::lock::FileLock;
use crate::paths::{ISSUE_SERVERS_FILE, ISSUE_SERVERS_LOCK_FILE};
use crate::reader::FileFingerprint;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueServer {
    /// Random, and new for every connection. With the address, it names the token in the keychain. Two data
    /// directories, such as those of Kanban and Kanban Dev, then never share or delete each other's.
    pub id: String,
    pub address: ServerAddress,
    /// Fields from a later version, kept so that this version's writes do not drop them
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl IssueServer {
    pub fn new(address: ServerAddress) -> Self {
        let random = || RandomState::new().hash_one(std::process::id());
        Self {
            id: format!("{:016x}{:016x}", random(), random()),
            address,
            extra: Map::new(),
        }
    }
}

/// The connected servers, at most one of each system
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueServers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jira: Option<IssueServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea: Option<IssueServer>,
}

impl IssueServers {
    pub fn get(&self, system: IssueSystem) -> Option<&IssueServer> {
        match system {
            IssueSystem::Jira => self.jira.as_ref(),
            IssueSystem::Gitea => self.gitea.as_ref(),
        }
    }

    fn slot(&mut self, system: IssueSystem) -> &mut Option<IssueServer> {
        match system {
            IssueSystem::Jira => &mut self.jira,
            IssueSystem::Gitea => &mut self.gitea,
        }
    }

    /// The issue that `address` shows, or None when no connected server has that address.
    pub fn key_at(&self, address: &IssueAddress) -> Option<IssueKey> {
        IssueSystem::ALL
            .into_iter()
            .find_map(|system| self.get(system)?.address.key_at(system, address))
    }
}

#[derive(Default, Serialize, Deserialize)]
struct ServersFile {
    version: u64,
    #[serde(flatten)]
    servers: IssueServers,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Reads and replaces `issue-servers.json`. It never holds a token.
#[derive(Debug, Clone)]
pub struct IssueServerStore {
    dir: PathBuf,
}

impl IssueServerStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(ISSUE_SERVERS_FILE)
    }

    /// Changes whenever the file is replaced or written, so that a reader can tell when to load it again.
    pub fn fingerprint(&self) -> Result<Option<FileFingerprint>, BoardError> {
        FileFingerprint::read(&self.path(), &[])
    }

    fn read(&self) -> Result<ServersFile, BoardError> {
        Ok(read_versioned(&self.path(), VERSION)?.unwrap_or_default())
    }

    /// No servers when the file is missing. A file that cannot be read is an error, and so is one from a newer version.
    pub fn load(&self) -> Result<IssueServers, BoardError> {
        Ok(self.read()?.servers)
    }

    /// Returns the server that `server` replaces.
    pub fn connect(
        &self,
        system: IssueSystem,
        server: IssueServer,
    ) -> Result<Option<IssueServer>, BoardError> {
        self.change(|servers| servers.slot(system).replace(server))
    }

    /// Does nothing when another connection has replaced the one with `id`.
    pub fn disconnect(&self, system: IssueSystem, id: &str) -> Result<(), BoardError> {
        self.change(|servers| {
            servers.slot(system).take_if(|server| server.id == id);
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut IssueServers) -> T) -> Result<T, BoardError> {
        fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(ISSUE_SERVERS_LOCK_FILE))?;
        let mut file = self.read()?;
        let before = file.servers.clone();
        let out = change(&mut file.servers);
        if file.servers != before {
            file.version = VERSION;
            replace_json(&self.path(), &file)?;
        }
        Ok(out)
    }
}
