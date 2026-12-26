use std::fmt;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::issues::key::{is_gitea_name, issue_number, strip_prefix_ignoring_case};
use crate::issues::{IssueAddress, IssueServers, ServerAddress};

/// Only Gitea for now. GitHub is the last step of M6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullHost {
    Gitea,
}

impl PullHost {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gitea => "Gitea",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Gitea => "gitea:",
        }
    }
}

/// Gitea takes `Acme/Web` and `acme/web` for one repository, so two keys that differ only in the case of the name are
/// equal.
#[derive(Clone)]
pub struct PullKey {
    host: PullHost,
    repository: String,
    number: u64,
}

impl PullKey {
    pub fn gitea(repository: &str, number: u64) -> Option<Self> {
        let (owner, name) = repository.split_once('/')?;
        let valid = is_gitea_name(owner) && is_gitea_name(name) && number > 0;
        valid.then(|| Self {
            host: PullHost::Gitea,
            repository: repository.to_owned(),
            number,
        })
    }

    /// `owner/name`, which is safe in the path of a request
    pub fn is_repository(text: &str) -> bool {
        Self::gitea(text, 1).is_some()
    }

    pub fn host(&self) -> PullHost {
        self.host
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn in_repository(&self, repository: &str) -> bool {
        self.repository.eq_ignore_ascii_case(repository)
    }

    pub fn shown(&self) -> String {
        format!("{}#{}", self.repository, self.number)
    }

    pub fn stored(&self) -> String {
        format!("{}{}", self.host.prefix(), self.shown())
    }

    fn parse_stored(text: &str) -> Option<Self> {
        let shown = strip_prefix_ignoring_case(text, PullHost::Gitea.prefix())?;
        let (repository, number) = shown.split_once('#')?;
        Self::gitea(repository, issue_number(number)?)
    }
}

impl PartialEq for PullKey {
    fn eq(&self, other: &Self) -> bool {
        self.host == other.host
            && self.number == other.number
            && self.in_repository(&other.repository)
    }
}

impl Eq for PullKey {}

impl Hash for PullKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.host.hash(state);
        self.repository.to_ascii_lowercase().hash(state);
        self.number.hash(state);
    }
}

impl fmt::Debug for PullKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stored())
    }
}

impl Serialize for PullKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.stored())
    }
}

impl<'de> Deserialize<'de> for PullKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_stored(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("{text} is not a pull request key")))
    }
}

impl ServerAddress {
    pub fn pull_url(&self, key: &PullKey) -> String {
        format!("{self}/{}/pulls/{}", key.repository, key.number)
    }

    fn pull_at(&self, address: &IssueAddress) -> Option<PullKey> {
        let path = address.path_on(self)?;
        let (repository, number) = path.rsplit_once("/pulls/")?;
        PullKey::gitea(repository, issue_number(number)?)
    }
}

impl IssueServers {
    /// The pull request at an address on the connected Gitea server, with or without a query, a fragment, or a slash at
    /// the end
    pub fn pull_at(&self, address: &str) -> Option<PullKey> {
        let address = IssueAddress::parse(address.trim())?;
        self.gitea.as_ref()?.address.pull_at(&address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::issues::IssueServer;

    fn gitea(address: &str) -> IssueServers {
        let server = IssueServer::new(ServerAddress::parse(address).unwrap());
        IssueServers {
            gitea: Some(server),
            ..IssueServers::default()
        }
    }

    #[test]
    fn a_pull_request_is_found_at_its_address_on_the_connected_server_only() {
        let servers = gitea("https://git.acme.test/git");
        for address in [
            "https://git.acme.test/git/acme/web/pulls/482",
            "https://GIT.acme.test:443/git/acme/web/pulls/482/",
            " https://git.acme.test/git/acme/web/pulls/482?tab=files#top ",
        ] {
            let key = servers.pull_at(address).unwrap();
            assert_eq!(key.stored(), "gitea:acme/web#482", "{address}");
            let url = servers.gitea.as_ref().unwrap().address.pull_url(&key);
            assert_eq!(url, "https://git.acme.test/git/acme/web/pulls/482");
        }
        for address in [
            "https://git.acme.test/acme/web/pulls/482",
            "http://git.acme.test/git/acme/web/pulls/482",
            "https://git.acme.test/git/acme/web/issues/482",
            "https://git.acme.test/git/acme/web/pulls/482/files",
            "https://git.acme.test/git/acme/web/pulls/0",
            "https://git.acme.test/git/acme/web/pulls",
            "https://dana@git.acme.test/git/acme/web/pulls/482",
            "acme/web#482",
        ] {
            assert_eq!(servers.pull_at(address), None, "{address}");
        }
        assert_eq!(
            IssueServers::default().pull_at("https://git.acme.test/git/acme/web/pulls/482"),
            None
        );
    }

    #[test]
    fn a_key_is_stored_with_its_host_and_compares_without_the_case_of_the_repository() {
        let key: PullKey = serde_json::from_value("gitea:Acme/Web#482".into()).unwrap();
        assert_eq!(key.shown(), "Acme/Web#482");
        assert_eq!(serde_json::to_value(&key).unwrap(), "gitea:Acme/Web#482");
        assert_eq!(key, PullKey::gitea("acme/web", 482).unwrap());
        assert_ne!(key, PullKey::gitea("acme/web", 483).unwrap());
        for text in [
            "acme/web#482",
            "jira:AUTH-1",
            "gitea:acme#1",
            "gitea:acme/web#0",
        ] {
            assert!(
                serde_json::from_value::<PullKey>(text.into()).is_err(),
                "{text}"
            );
        }
    }
}
