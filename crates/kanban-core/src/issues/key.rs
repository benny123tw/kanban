use std::fmt;
use std::hash::{Hash, Hasher};
use std::net::{Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::BoardError;
use crate::task::TASK_ID_PREFIX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSystem {
    Jira,
    Gitea,
}

impl IssueSystem {
    pub const ALL: [Self; 2] = [Self::Jira, Self::Gitea];

    pub fn name(self) -> &'static str {
        match self {
            Self::Jira => "Jira",
            Self::Gitea => "Gitea",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Jira => "jira:",
            Self::Gitea => "gitea:",
        }
    }
}

/// An issue of one system. Gitea takes `Acme/Web` and `acme/web` for one repository, so two keys that differ only in
/// the case of the name are equal. Jira keys are always uppercase.
#[derive(Clone)]
pub struct IssueKey {
    system: IssueSystem,
    /// `AUTH` for Jira, `acme/web` for Gitea
    name: String,
    number: u64,
}

impl IssueKey {
    /// `AUTH-123` in any case
    pub fn jira(text: &str) -> Option<Self> {
        let (project, number) = text.rsplit_once('-')?;
        let mut chars = project.chars();
        let valid = chars.next()?.is_ascii_alphabetic()
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        Some(Self {
            system: IssueSystem::Jira,
            name: valid.then(|| project.to_ascii_uppercase())?,
            number: issue_number(number)?,
        })
    }

    /// `acme/web#45`
    pub fn gitea(text: &str) -> Option<Self> {
        let (name, number) = text.split_once('#')?;
        Self::gitea_issue(name, issue_number(number)?)
    }

    pub fn gitea_issue(repository: &str, number: u64) -> Option<Self> {
        let (owner, repo) = repository.split_once('/')?;
        (is_gitea_name(owner) && is_gitea_name(repo)).then(|| Self {
            system: IssueSystem::Gitea,
            name: repository.to_owned(),
            number,
        })
    }

    pub fn system(&self) -> IssueSystem {
        self.system
    }

    /// The project key of a Jira issue, or `owner/repo` of a Gitea issue
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    /// The key as the server writes it, such as `AUTH-123` or `acme/web#45`
    pub fn bare(&self) -> String {
        let separator = match self.system {
            IssueSystem::Jira => '-',
            IssueSystem::Gitea => '#',
        };
        format!("{}{separator}{}", self.name, self.number)
    }

    /// `jira:AUTH-123`, the form in files and in JSON
    pub fn stored(&self) -> String {
        format!("{}{}", self.system.prefix(), self.bare())
    }

    /// The form for people. A Jira project named KAN keeps the prefix, because `KAN-12` alone is a task.
    pub fn shown(&self) -> String {
        let bare = self.bare();
        if is_task_id(&bare) {
            self.stored()
        } else {
            bare
        }
    }

    fn parse_with_system(text: &str) -> Option<Self> {
        IssueSystem::ALL.into_iter().find_map(|system| {
            let bare = strip_prefix_ignoring_case(text, system.prefix())?;
            match system {
                IssueSystem::Jira => Self::jira(bare),
                IssueSystem::Gitea => Self::gitea(bare),
            }
        })
    }
}

impl PartialEq for IssueKey {
    fn eq(&self, other: &Self) -> bool {
        self.system == other.system
            && self.number == other.number
            && self.name.eq_ignore_ascii_case(&other.name)
    }
}

impl Eq for IssueKey {}

impl Hash for IssueKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.system.hash(state);
        self.name.to_ascii_lowercase().hash(state);
        self.number.hash(state);
    }
}

impl fmt::Debug for IssueKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stored())
    }
}

impl Serialize for IssueKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.stored())
    }
}

impl<'de> Deserialize<'de> for IssueKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_with_system(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("{text} is not an issue key")))
    }
}

/// What someone typed to name a task or an issue. The form alone decides, so a key means the same thing offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedKey {
    /// As typed. The board may not have it.
    Task(String),
    Issue(IssueKey),
    /// Only the connected servers can say which issue it is ([`super::IssueServers::key_at`]).
    Address(IssueAddress),
}

impl TypedKey {
    pub fn parse(text: &str) -> Result<Self, BoardError> {
        let text = text.trim();
        if is_task_id(text) {
            return Ok(Self::Task(text.to_owned()));
        }
        if let Some(address) = IssueAddress::parse(text) {
            return Ok(Self::Address(address));
        }
        IssueKey::parse_with_system(text)
            .or_else(|| IssueKey::jira(text))
            .or_else(|| IssueKey::gitea(text))
            .map(Self::Issue)
            .ok_or_else(|| {
                BoardError::Invalid(format!(
                    "{} names neither a task nor an issue. Use KAN-35 for a task, AUTH-123 for a Jira issue, acme/web#45 for a Gitea issue, or the address of an issue.",
                    quoted(text)
                ))
            })
    }
}

/// `https://host/browse/AUTH-123` without its query and fragment
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueAddress {
    origin: String,
    path: String,
}

impl IssueAddress {
    fn parse(text: &str) -> Option<Self> {
        let (origin, rest) = split_origin(text)?;
        let path = rest.split(['?', '#']).next().unwrap_or_default();
        // A password can have a `/`, `?`, or `#`, and the host of `https://dana:12/x@host` then reads as `dana`.
        (!text.contains('@')).then(|| Self {
            origin,
            path: path.to_owned(),
        })
    }
}

impl fmt::Display for IssueAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.origin, self.path)
    }
}

/// The keychain takes one line of up to 4,096 characters with this address and the token.
const MAX_ADDRESS_CHARS: usize = 500;

/// The base address of a server, such as `https://host/jira`, without a slash at the end
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress {
    origin: String,
    path: String,
}

impl ServerAddress {
    /// Takes `https://` for an address without a scheme.
    pub fn parse(text: &str) -> Result<Self, BoardError> {
        let text = text.trim();
        let with_scheme = if text.contains("://") {
            text.to_owned()
        } else {
            format!("https://{text}")
        };
        let valid = |c: char| c.is_ascii_alphanumeric() || "/-._~%!$&'()*+,;=:".contains(c);
        split_origin(&with_scheme)
            .filter(|(_, path)| path.chars().all(valid) && text.len() <= MAX_ADDRESS_CHARS)
            .map(|(origin, path)| Self {
                origin,
                path: path.trim_end_matches('/').to_owned(),
            })
            .ok_or_else(|| {
                BoardError::Invalid(format!("{} isn’t the address of a server", quoted(text)))
            })
    }

    /// The scheme, the host, and a port that is not the default one of the scheme. A token goes nowhere else.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// The host, with the port when it is not the default one
    pub fn host(&self) -> &str {
        self.origin.split_once("://").map_or("", |(_, host)| host)
    }

    /// Such as `/jira`, or empty
    pub(super) fn base_path(&self) -> &str {
        &self.path
    }

    pub fn is_encrypted(&self) -> bool {
        self.origin.starts_with("https://")
    }

    /// Whether the address names this computer. An address on a private network does not.
    pub fn is_loopback(&self) -> bool {
        let host = self.host();
        if let Some(ipv6) = host.strip_prefix('[') {
            let ipv6 = ipv6.split(']').next().unwrap_or_default();
            return ipv6.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
        }
        let host = host.split(':').next().unwrap_or_default();
        let name = host.strip_suffix('.').unwrap_or(host);
        name == "localhost"
            || name.ends_with(".localhost")
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
    }

    /// Whether others on the network could read a token on its way to the server
    pub fn is_exposed(&self) -> bool {
        !self.is_encrypted() && !self.is_loopback()
    }

    pub fn issue_url(&self, key: &IssueKey) -> String {
        match key.system {
            IssueSystem::Jira => format!("{self}/browse/{}", key.bare()),
            IssueSystem::Gitea => format!("{self}/{}/issues/{}", key.name, key.number),
        }
    }

    /// The address that a redirect from this server leads to, or None when it is not on the same origin.
    pub fn same_origin(&self, location: &str) -> Option<String> {
        let scheme = self.origin.split_once("//")?.0;
        let absolute = match (location.starts_with("//"), location.starts_with('/')) {
            (true, _) => format!("{scheme}{location}"),
            (_, true) => format!("{}{location}", self.origin),
            _ => location.to_owned(),
        };
        let (origin, rest) = split_origin(&absolute)?;
        (origin == self.origin).then(|| format!("{origin}{rest}"))
    }

    /// The inverse of `issue_url`. A slash at the end is fine.
    pub(super) fn key_at(&self, system: IssueSystem, address: &IssueAddress) -> Option<IssueKey> {
        if address.origin != self.origin {
            return None;
        }
        let path = address.path.strip_prefix(&self.path)?.strip_prefix('/')?;
        let path = path.strip_suffix('/').unwrap_or(path);
        match system {
            IssueSystem::Jira => IssueKey::jira(path.strip_prefix("browse/")?),
            IssueSystem::Gitea => {
                let (repository, number) = path.rsplit_once("/issues/")?;
                IssueKey::gitea_issue(repository, issue_number(number)?)
            }
        }
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.origin, self.path)
    }
}

impl Serialize for ServerAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ServerAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

pub(super) fn is_web_address(text: &str) -> bool {
    split_origin(text).is_some()
}

/// `“text”` for an error, unless it can hold a password: an address can have one before an `@` or in its query.
fn quoted(text: &str) -> String {
    if text.contains(['@', '?']) {
        "this".to_owned()
    } else {
        format!("“{text}”")
    }
}

/// `KAN-` in any case makes it a task, unless the rest is a Gitea issue of an owner such as `kan-do`.
pub(super) fn is_task_id(text: &str) -> bool {
    strip_prefix_ignoring_case(text, TASK_ID_PREFIX).is_some_and(|rest| !rest.contains('#'))
}

pub(super) fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|start| start.eq_ignore_ascii_case(prefix))?;
    Some(&text[prefix.len()..])
}

pub(super) fn issue_number(text: &str) -> Option<u64> {
    let digits = text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0');
    digits.then(|| text.parse().ok())?
}

/// The characters Gitea allows in the name of an owner or a repository. The name becomes part of a request's path.
fn is_gitea_name(text: &str) -> bool {
    let valid = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    !matches!(text, "" | "." | "..") && text.chars().all(valid)
}

/// Splits an http or https address after its host and port. The scheme and the host come back in lowercase, without
/// the scheme's default port, so that equal origins are equal text. An address with a user name is refused.
pub(super) fn split_origin(text: &str) -> Option<(String, &str)> {
    let (scheme, rest) = text.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at(end);
    let port_at = authority.rfind(']').map_or(0, |bracket| bracket + 1);
    let (host, port) = match authority[port_at..].split_once(':') {
        Some((tail, port)) => (&authority[..port_at + tail.len()], Some(port)),
        None => (authority, None),
    };
    let is_name = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
    let is_ipv6 = |c: char| c.is_ascii_hexdigit() || ":.".contains(c);
    let valid = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(ipv6) => !ipv6.is_empty() && ipv6.chars().all(is_ipv6),
        None => !host.is_empty() && host.chars().all(is_name),
    };
    let port = match port {
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => Some(port.parse::<u16>().ok()?),
        Some(_) => return None,
        None => None,
    };
    let host = valid.then(|| host.to_ascii_lowercase())?;
    let origin = match port.filter(|port| *port != default_port) {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    };
    Some((origin, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(text: &str) -> Option<String> {
        match TypedKey::parse(text) {
            Ok(TypedKey::Issue(key)) => Some(key.stored()),
            _ => None,
        }
    }

    #[test]
    fn a_token_is_exposed_without_encryption_unless_the_server_is_this_computer() {
        for host in [
            "localhost:3000",
            "LOCALHOST",
            "localhost.",
            "gitea.localhost",
            "127.0.0.1:8080",
            "127.9.8.7",
            "[::1]:3000",
            "[0:0:0:0:0:0:0:1]",
        ] {
            let server = ServerAddress::parse(&format!("http://{host}/base")).unwrap();
            assert!(server.is_loopback() && !server.is_exposed(), "{host}");
            assert!(!server.is_encrypted());
        }
        for host in [
            "jira.acme.test",
            "gitea.local:3000",
            "192.168.1.5",
            "10.0.0.2",
            "172.16.0.1",
            "169.254.1.1",
            "0.0.0.0",
            "128.0.0.1",
            "127.1",
            "127.0.0.1.",
            "127.0.0.1.acme.test",
            "localhost.acme.test",
            "notlocalhost",
            "[::2]",
            "[fe80::1]",
            "[::ffff:127.0.0.1]",
        ] {
            let server = ServerAddress::parse(&format!("http://{host}")).unwrap();
            assert!(!server.is_loopback() && server.is_exposed(), "{host}");
            let server = ServerAddress::parse(&format!("https://{host}")).unwrap();
            assert!(!server.is_exposed(), "{host}");
        }
    }

    #[test]
    fn the_form_of_a_typed_key_decides_what_it_names() {
        for id in ["KAN-35", "kan-35", "Kan-35", "KAN-", "KAN-035", " KAN-35\n"] {
            let expected = TypedKey::Task(id.trim().to_owned());
            assert_eq!(TypedKey::parse(id).unwrap(), expected, "{id}");
        }
        for (typed, stored) in [
            ("AUTH-123", "jira:AUTH-123"),
            ("auth-123", "jira:AUTH-123"),
            (" AUTH-123 ", "jira:AUTH-123"),
            ("A2_b-7", "jira:A2_B-7"),
            ("KANBAN-7", "jira:KANBAN-7"),
            ("KAN_2-7", "jira:KAN_2-7"),
            ("jira:KAN-12", "jira:KAN-12"),
            ("JIRA:auth-1", "jira:AUTH-1"),
            ("acme/web#45", "gitea:acme/web#45"),
            ("gitea:acme/web#45", "gitea:acme/web#45"),
            ("Acme/Web.site_2-x#1", "gitea:Acme/Web.site_2-x#1"),
        ] {
            assert_eq!(issue(typed).as_deref(), Some(stored), "{typed}");
        }
    }

    #[test]
    fn a_text_that_names_nothing_gets_the_accepted_forms() {
        for typed in [
            "",
            "45",
            "#45",
            "AUTH",
            "AUTH-",
            "AUTH-0",
            "AUTH-007",
            "AUTH-1x",
            "AUTH--1",
            "2AUTH-1",
            "_A-1",
            "AU TH-1",
            "ÄUTH-1",
            "AUTH-99999999999999999999",
            "web#45",
            "acme/web",
            "acme/web#",
            "acme/web#0",
            "acme/web#4#5",
            "a/b/c#1",
            "../web#1",
            "acme/..#1",
            "acme/we b#1",
            "acme/web%2f#1",
            "jira:acme/web#45",
            "gitea:AUTH-123",
            "jira:45",
            "github:acme/web#45",
            "KAN-1#2",
            "jira:https://jira.acme.test/browse/AUTH-1",
            "ftp://jira.acme.test/browse/AUTH-1",
            "https:///browse/AUTH-1",
            "https://dana@jira.acme.test/browse/AUTH-1",
        ] {
            let Err(BoardError::Invalid(message)) = TypedKey::parse(typed) else {
                panic!("{typed} was accepted");
            };
            for form in ["KAN-35", "AUTH-123", "acme/web#45", "address"] {
                assert!(message.contains(form), "{typed}: {message}");
            }
        }
    }

    #[test]
    fn an_error_never_repeats_a_password() {
        for typed in [
            "https://dana:secret@jira.acme.test/browse/AUTH-1",
            "https://dana:se/secret@jira.acme.test/browse/AUTH-1",
            "https://dana:12/secret@jira.acme.test/browse/AUTH-1",
            "https://dana:12?secret@jira.acme.test/browse/AUTH-1",
            "https://dana:12#secret@jira.acme.test/browse/AUTH-1",
            "ftp://dana:secret@jira.acme.test",
            "dana:secret@jira.acme.test",
            "dana:p://secret@jira.acme.test",
            "ftp://jira.acme.test/?os_password=secret",
        ] {
            let issue = TypedKey::parse(typed).unwrap_err().to_string();
            let server = ServerAddress::parse(typed).unwrap_err().to_string();
            for error in [issue, server] {
                assert!(
                    !error.contains("secret") && !error.contains("dana"),
                    "{error}"
                );
            }
        }
        // It is refused later, when no connected server has it.
        let typed = "https://jira.acme.test/browse/AUTH-1?os_password=secret#secret";
        let Ok(TypedKey::Address(address)) = TypedKey::parse(typed) else {
            panic!("{typed} was refused");
        };
        assert_eq!(address.to_string(), "https://jira.acme.test/browse/AUTH-1");
    }

    #[test]
    fn a_key_is_shown_without_its_system_unless_it_would_read_as_a_task() {
        for (stored, shown) in [
            ("jira:AUTH-123", "AUTH-123"),
            ("gitea:acme/web#45", "acme/web#45"),
            ("gitea:kan-do/kan#1", "kan-do/kan#1"),
            ("jira:KAN-12", "jira:KAN-12"),
            ("jira:KANBAN-12", "KANBAN-12"),
        ] {
            let key: IssueKey = serde_json::from_value(stored.into()).unwrap();
            assert_eq!(key.shown(), shown);
            assert_eq!(serde_json::to_value(&key).unwrap(), stored);
            assert_eq!(TypedKey::parse(shown).unwrap(), TypedKey::Issue(key));
        }
    }

    #[test]
    fn gitea_names_compare_without_case_and_keep_the_case_they_have() {
        let key = |text| IssueKey::gitea(text).unwrap();
        assert_eq!(key("Acme/Web#45"), key("acme/web#45"));
        assert_ne!(key("acme/web#45"), key("acme/web#46"));
        assert_ne!(key("acme/web#45"), key("acme/api#45"));
        assert_eq!(key("Acme/Web#45").shown(), "Acme/Web#45");
        let keys = std::collections::HashSet::from([key("Acme/Web#45")]);
        assert!(keys.contains(&key("acme/web#45")));
    }

    #[test]
    fn an_address_names_an_issue_only_on_its_own_server() {
        let key = |server: &str, system, address: &str| {
            let TypedKey::Address(address) = TypedKey::parse(address).unwrap() else {
                panic!("{address} is no address");
            };
            let server = ServerAddress::parse(server).unwrap();
            server.key_at(system, &address).map(|key| key.stored())
        };
        let (jira, gitea) = (IssueSystem::Jira, IssueSystem::Gitea);
        for (server, system, address, stored) in [
            (
                "https://j.test",
                jira,
                "https://j.test/browse/AUTH-1",
                "jira:AUTH-1",
            ),
            (
                "https://j.test/",
                jira,
                "https://j.test/browse/auth-1/",
                "jira:AUTH-1",
            ),
            (
                "https://j.test",
                jira,
                "HTTPS://J.Test:443/browse/AUTH-1?x=/y#c-3",
                "jira:AUTH-1",
            ),
            (
                "https://j.test/jira",
                jira,
                "https://j.test/jira/browse/KAN-1",
                "jira:KAN-1",
            ),
            (
                "http://[::1]:3000",
                gitea,
                "http://[::1]:3000/acme/web/issues/45",
                "gitea:acme/web#45",
            ),
            (
                "http://g.test:3000/git/",
                gitea,
                "http://g.test:3000/git/acme/web/issues/45#x",
                "gitea:acme/web#45",
            ),
            (
                "https://g.test",
                gitea,
                "https://g.test/acme/issues/issues/45",
                "gitea:acme/issues#45",
            ),
        ] {
            assert_eq!(
                key(server, system, address).as_deref(),
                Some(stored),
                "{address}"
            );
        }
        for (server, system, address) in [
            ("https://j.test", jira, "http://j.test/browse/AUTH-1"),
            ("https://j.test", jira, "https://j.test:8443/browse/AUTH-1"),
            (
                "https://j.test",
                jira,
                "https://j.test.evil.test/browse/AUTH-1",
            ),
            ("https://j.test/jira", jira, "https://j.test/browse/AUTH-1"),
            (
                "https://j.test/jira",
                jira,
                "https://j.test/jira2/browse/AUTH-1",
            ),
            (
                "https://j.test",
                jira,
                "https://j.test/browse/AUTH-1/attachments",
            ),
            ("https://j.test", jira, "https://j.test/projects/AUTH-1"),
            ("https://g.test", gitea, "https://g.test/acme/web/pulls/45"),
            ("https://g.test", gitea, "https://g.test/acme/web/issues"),
            (
                "https://g.test",
                gitea,
                "https://g.test/x/acme/web/issues/45",
            ),
        ] {
            assert_eq!(key(server, system, address), None, "{address}");
        }
    }

    #[test]
    fn a_redirect_stays_on_the_origin_or_leads_nowhere() {
        let server = ServerAddress::parse("https://j.test:8443/jira").unwrap();
        for (location, expected) in [
            ("/jira/x?a=b", "https://j.test:8443/jira/x?a=b"),
            ("/elsewhere", "https://j.test:8443/elsewhere"),
            ("//J.test:8443/x", "https://j.test:8443/x"),
            ("https://j.test:8443/x", "https://j.test:8443/x"),
        ] {
            assert_eq!(server.same_origin(location).as_deref(), Some(expected));
        }
        for location in [
            "http://j.test:8443/x",
            "https://j.test/x",
            "https://j.test:8444/x",
            "https://j.test:8443.evil.test/x",
            "https://j.test:8443@evil.test/x",
            "https://dana@j.test:8443/x",
            "https://evil.test/https://j.test:8443/x",
            "//evil.test/x",
            "///evil.test/x",
            "evil.test/x",
            "x",
            "",
        ] {
            assert_eq!(server.same_origin(location), None, "{location}");
        }
    }

    #[test]
    fn a_server_address_is_normalized_and_leads_back_to_its_issues() {
        for (typed, address, host) in [
            ("jira.acme.test", "https://jira.acme.test", "jira.acme.test"),
            (
                " HTTPS://Jira.Acme.Test:443/ ",
                "https://jira.acme.test",
                "jira.acme.test",
            ),
            (
                "http://gitea.local:3000//",
                "http://gitea.local:3000",
                "gitea.local:3000",
            ),
            (
                "https://acme.test/jira/",
                "https://acme.test/jira",
                "acme.test",
            ),
        ] {
            let server = ServerAddress::parse(typed).unwrap();
            assert_eq!(server.to_string(), address);
            assert_eq!(server.host(), host);
            assert_eq!(server.is_encrypted(), address.starts_with("https:"));
            for key in [IssueKey::jira("KAN-1"), IssueKey::gitea("acme/web#45")] {
                let key = key.unwrap();
                let url = IssueAddress::parse(&server.issue_url(&key)).unwrap();
                assert_eq!(server.key_at(key.system(), &url), Some(key));
            }
        }
        for typed in [
            "",
            "https://",
            "ftp://jira.acme.test",
            "https://dana:pw@jira.acme.test",
            "https://jira acme.test",
            "https://jira.acme.test:x",
            "https://jira.acme.test:99999",
            "https://jira.acme.test/?a=b",
            "https://jira.acme.test/#top",
            "https://jira.acme.test/\u{1b}[2J",
            "https://jira.acme.test/\"x",
            &format!("https://jira.acme.test/{}", "x".repeat(500)),
        ] {
            assert!(ServerAddress::parse(typed).is_err(), "{typed}");
        }
    }
}
