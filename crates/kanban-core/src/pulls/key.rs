use std::fmt;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::issues::key::{is_gitea_name, issue_number, strip_prefix_ignoring_case};
use crate::issues::{IssueAddress, IssueServer, IssueServers, ServerAddress};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullHost {
    Gitea,
    #[serde(rename = "github")]
    GitHub,
}

impl PullHost {
    pub const ALL: [Self; 2] = [Self::Gitea, Self::GitHub];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gitea => "Gitea",
            Self::GitHub => "GitHub",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Gitea => "gitea:",
            Self::GitHub => "github:",
        }
    }
}

impl IssueServers {
    pub fn pull_server(&self, host: PullHost) -> Option<&IssueServer> {
        self.get(host)
    }
}

/// Gitea and GitHub take `Acme/Web` and `acme/web` for one repository, so two keys that differ only in the case of the
/// name are equal.
#[derive(Clone)]
pub struct PullKey {
    host: PullHost,
    repository: String,
    number: u64,
}

impl PullKey {
    /// `repository` is `owner/name`, with the characters that both hosts allow there, so it is safe in a path.
    pub fn new(host: PullHost, repository: &str, number: u64) -> Option<Self> {
        let (owner, name) = repository.split_once('/')?;
        let valid = is_gitea_name(owner) && is_gitea_name(name) && number > 0;
        valid.then(|| Self {
            host,
            repository: repository.to_owned(),
            number,
        })
    }

    pub fn gitea(repository: &str, number: u64) -> Option<Self> {
        Self::new(PullHost::Gitea, repository, number)
    }

    pub fn github(repository: &str, number: u64) -> Option<Self> {
        Self::new(PullHost::GitHub, repository, number)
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
        PullHost::ALL.into_iter().find_map(|host| {
            let shown = strip_prefix_ignoring_case(text, host.prefix())?;
            let (repository, number) = shown.split_once('#')?;
            Self::new(host, repository, issue_number(number)?)
        })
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
    /// `key` is of this server's host.
    pub fn pull_url(&self, key: &PullKey) -> String {
        let pulls = match key.host {
            PullHost::Gitea => "pulls",
            PullHost::GitHub => "pull",
        };
        format!("{self}/{}/{pulls}/{}", key.repository, key.number)
    }

    fn pull_at(&self, host: PullHost, address: &IssueAddress) -> Option<PullKey> {
        let path = address.path_on(self)?;
        let (repository, number) = match host {
            PullHost::Gitea => path.rsplit_once("/pulls/")?,
            PullHost::GitHub => {
                let (repository, number) = path.rsplit_once("/pull/")?;
                let tab = ["/files", "/commits", "/checks"]
                    .into_iter()
                    .find_map(|tab| number.strip_suffix(tab));
                (repository, tab.unwrap_or(number))
            }
        };
        PullKey::new(host, repository, issue_number(number)?)
    }
}

impl IssueServers {
    /// The pull request at an address on a connected server, with or without a query, a fragment, or a slash at the
    /// end. A GitHub address can also end in the tab of the files, the commits, or the checks.
    pub fn pull_at(&self, address: &str) -> Option<PullKey> {
        let address = IssueAddress::parse(address.trim())?;
        PullHost::ALL.into_iter().find_map(|host| {
            let server = self.pull_server(host)?;
            server.pull_address(host).pull_at(host, &address)
        })
    }
}

impl IssueServer {
    /// The settings file can be edited, so GitHub's address is never read from there.
    pub fn pull_address(&self, host: PullHost) -> ServerAddress {
        match host {
            PullHost::Gitea => self.address.clone(),
            PullHost::GitHub => ServerAddress::github(),
        }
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
    fn a_github_pull_request_is_found_at_its_address_on_github_com_only() {
        let mut servers = gitea("https://git.acme.test/git");
        let edited = ServerAddress::parse("https://github.example.test").unwrap();
        servers.github = Some(IssueServer::new(edited));
        for address in [
            "https://github.com/acme/web/pull/482",
            "https://GitHub.com/acme/web/pull/482/",
            "https://github.com/acme/web/pull/482?w=1#discussion_r1",
            "https://github.com/acme/web/pull/482/files",
            "https://github.com/acme/web/pull/482/commits/",
            "https://github.com/acme/web/pull/482/checks?check_run_id=7",
        ] {
            let key = servers.pull_at(address).unwrap();
            assert_eq!(key.stored(), "github:acme/web#482", "{address}");
            let server = servers.github.as_ref().unwrap();
            let url = server.pull_address(PullHost::GitHub).pull_url(&key);
            assert_eq!(url, "https://github.com/acme/web/pull/482");
        }
        let key = servers
            .pull_at("https://github.com/acme/pull/pull/7")
            .unwrap();
        assert_eq!(key.shown(), "acme/pull#7");
        for address in [
            "https://github.example.test/acme/web/pull/482",
            "http://github.com/acme/web/pull/482",
            "https://github.com/acme/web/pulls/482",
            "https://github.com/acme/web/issues/482",
            "https://github.com/acme/web/pull/482/blame",
            "https://github.com/acme/pull/482",
            "https://github.com/acme/web/tree/main/pull/482",
            "https://dana@github.com/acme/web/pull/482",
        ] {
            assert_eq!(servers.pull_at(address), None, "{address}");
        }
        servers.github = None;
        assert_eq!(
            servers.pull_at("https://github.com/acme/web/pull/482"),
            None
        );
        assert_eq!(
            servers
                .pull_at("https://git.acme.test/git/acme/web/pulls/482")
                .map(|key| key.host()),
            Some(PullHost::Gitea)
        );
    }

    #[test]
    fn a_key_is_stored_with_its_host_and_compares_without_the_case_of_the_repository() {
        let key: PullKey = serde_json::from_value("gitea:Acme/Web#482".into()).unwrap();
        assert_eq!(key.shown(), "Acme/Web#482");
        assert_eq!(serde_json::to_value(&key).unwrap(), "gitea:Acme/Web#482");
        assert_eq!(key, PullKey::gitea("acme/web", 482).unwrap());
        assert_ne!(key, PullKey::gitea("acme/web", 483).unwrap());
        let github: PullKey = serde_json::from_value("GitHub:Acme/Web#482".into()).unwrap();
        assert_eq!(github.host(), PullHost::GitHub);
        assert_eq!(github.stored(), "github:Acme/Web#482");
        assert_eq!(github, PullKey::github("acme/web", 482).unwrap());
        assert_ne!(
            github, key,
            "the same number on another host is another pull request"
        );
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
