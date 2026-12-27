use std::collections::hash_map::RandomState;
use std::fmt;
use std::fs;
use std::hash::BuildHasher;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::key::{IssueAddress, IssueKey, IssueSystem, ServerAddress};
use crate::config_file::{read_versioned, replace_json};
use crate::error::BoardError;
use crate::lock::FileLock;
use crate::paths::{ISSUE_SERVERS_FILE, ISSUE_SERVERS_LOCK_FILE};
use crate::pulls::PullHost;
use crate::reader::FileFingerprint;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueServer {
    /// Random, and new for every connection. With the address, it names the token in the keychain. Two data
    /// directories, such as those of Kanban and Kanban Dev, then never share or delete each other's.
    pub id: String,
    pub address: ServerAddress,
    /// One that Kanban can't read is none, so that the rest of the file stays.
    #[serde(
        default,
        deserialize_with = "readable",
        skip_serializing_if = "Option::is_none"
    )]
    pub trusted_certificate: Option<TrustedCertificate>,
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
            trusted_certificate: None,
            extra: Map::new(),
        }
    }
}

fn readable<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<TrustedCertificate>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(TrustedCertificate::deserialize(value).ok())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedCertificate {
    pub sha256: Fingerprint,
    pub not_before_ms: u64,
    pub not_after_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }

    pub fn parse(hex: &str) -> Option<Self> {
        let digits = hex.as_bytes();
        if digits.len() != 64 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(bytes))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let hex = String::deserialize(deserializer)?;
        Self::parse(&hex).ok_or_else(|| serde::de::Error::custom("a SHA-256 is 64 hex digits"))
    }
}

/// What a connected server is. Jira and Gitea have issues, and Gitea and GitHub have pull requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerSystem {
    Jira,
    Gitea,
    GitHub,
}

impl ServerSystem {
    pub const ALL: [Self; 3] = [Self::Jira, Self::Gitea, Self::GitHub];

    pub fn name(self) -> &'static str {
        match self {
            Self::Jira => "Jira",
            Self::Gitea => "Gitea",
            Self::GitHub => "GitHub",
        }
    }
}

impl From<IssueSystem> for ServerSystem {
    fn from(system: IssueSystem) -> Self {
        match system {
            IssueSystem::Jira => Self::Jira,
            IssueSystem::Gitea => Self::Gitea,
        }
    }
}

impl From<PullHost> for ServerSystem {
    fn from(host: PullHost) -> Self {
        match host {
            PullHost::Gitea => Self::Gitea,
            PullHost::GitHub => Self::GitHub,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueServers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jira: Option<IssueServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea: Option<IssueServer>,
    /// Always at `https://github.com`. A version without it keeps it among the fields that it does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<IssueServer>,
}

impl IssueServers {
    pub fn get(&self, system: impl Into<ServerSystem>) -> Option<&IssueServer> {
        match system.into() {
            ServerSystem::Jira => self.jira.as_ref(),
            ServerSystem::Gitea => self.gitea.as_ref(),
            ServerSystem::GitHub => self.github.as_ref(),
        }
    }

    fn slot(&mut self, system: ServerSystem) -> &mut Option<IssueServer> {
        match system {
            ServerSystem::Jira => &mut self.jira,
            ServerSystem::Gitea => &mut self.gitea,
            ServerSystem::GitHub => &mut self.github,
        }
    }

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
    /// None is on. Only a version that knows the setting writes it, and older ones keep it among `extra`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pulls_from_branches: Option<bool>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// The file never holds a token.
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

    pub fn fingerprint(&self) -> Result<Option<FileFingerprint>, BoardError> {
        FileFingerprint::read(&self.path(), &[])
    }

    fn read(&self) -> Result<ServersFile, BoardError> {
        Ok(read_versioned(&self.path(), VERSION)?.unwrap_or_default())
    }

    pub fn load(&self) -> Result<IssueServers, BoardError> {
        Ok(self.read()?.servers)
    }

    /// Settings › Issues & Pull Requests: "Show pull requests from the task's branches"
    pub fn pulls_from_branches(&self) -> Result<bool, BoardError> {
        Ok(self.read()?.pulls_from_branches.unwrap_or(true))
    }

    pub fn set_pulls_from_branches(&self, on: bool) -> Result<(), BoardError> {
        self.write(|file| file.pulls_from_branches = (!on).then_some(false))
    }

    pub fn connect(
        &self,
        system: impl Into<ServerSystem>,
        server: IssueServer,
    ) -> Result<Option<IssueServer>, BoardError> {
        self.change(|servers| servers.slot(system.into()).replace(server))
    }

    pub fn disconnect(&self, system: impl Into<ServerSystem>, id: &str) -> Result<(), BoardError> {
        self.change(|servers| {
            servers
                .slot(system.into())
                .take_if(|server| server.id == id);
        })
    }

    pub fn stop_trusting(
        &self,
        system: impl Into<ServerSystem>,
        id: &str,
    ) -> Result<(), BoardError> {
        self.change(|servers| {
            if let Some(server) = servers
                .slot(system.into())
                .as_mut()
                .filter(|server| server.id == id)
            {
                server.trusted_certificate = None;
            }
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut IssueServers) -> T) -> Result<T, BoardError> {
        self.write(|file| change(&mut file.servers))
    }

    fn write<T>(&self, change: impl FnOnce(&mut ServersFile) -> T) -> Result<T, BoardError> {
        fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(ISSUE_SERVERS_LOCK_FILE))?;
        let mut file = self.read()?;
        let before = (file.servers.clone(), file.pulls_from_branches);
        let out = change(&mut file);
        if (file.servers.clone(), file.pulls_from_branches) != before {
            file.version = VERSION;
            replace_json(&self.path(), &file)?;
        }
        Ok(out)
    }
}
