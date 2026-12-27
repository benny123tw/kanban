use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::key::{split_origin, ServerAddress};
use crate::git::{in_thread, run_git};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRemote {
    is_ssh: bool,
    host: String,
    path: String,
}

impl GitRemote {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, authority, path) = match text.split_once("://") {
            Some((scheme, rest)) => {
                let (authority, path) = rest.split_once('/')?;
                (scheme, authority, path)
            }
            // A `/` before the `:` makes it a path on this Mac.
            None => {
                let (authority, path) = text.split_once(':')?;
                (!authority.contains('/')).then_some(("ssh", authority, path))?
            }
        };
        let is_ssh = ["ssh", "git+ssh", "ssh+git"]
            .iter()
            .any(|ssh| scheme.eq_ignore_ascii_case(ssh));
        let host = authority.rsplit('@').next()?;
        let address = format!("{}://{host}", if is_ssh { "http" } else { scheme });
        let (origin, rest) = split_origin(&address)?;
        // A password can have a `/`, and the part after it then reads as the path.
        if !rest.is_empty() || path.contains('@') {
            return None;
        }
        let host = origin.split_once("://")?.1;
        let path = path.trim_matches('/');
        Some(Self {
            is_ssh,
            host: if is_ssh { without_port(host) } else { host }.to_owned(),
            path: format!("/{}", path.strip_suffix(".git").unwrap_or(path)),
        })
    }

    /// The port of an SSH address says nothing about the web server, and Gitea leaves its base path out there, so only
    /// the host counts then.
    pub(crate) fn repository_on(&self, server: &ServerAddress) -> Option<&str> {
        let (host, base) = if self.is_ssh {
            (without_port(server.host()), "")
        } else {
            (server.host(), server.base_path())
        };
        let path = self.path.strip_prefix(base)?.strip_prefix('/')?;
        (host == self.host).then_some(path)
    }

    /// GitHub also takes SSH at `ssh.github.com`, on port 443, for networks that block port 22.
    pub(crate) fn repository_on_github(&self) -> Option<&str> {
        let on_github = self.host == "github.com" || (self.is_ssh && self.host == "ssh.github.com");
        on_github.then(|| self.path.strip_prefix('/'))?
    }
}

fn without_port(host: &str) -> &str {
    let name_from = host.rfind(']').unwrap_or(0);
    let port = host[name_from..].find(':');
    port.map_or(host, |at| &host[..name_from + at])
}

const REMOTE_TTL: Duration = Duration::from_secs(5 * 60);
/// Git answers in milliseconds, unless the volume is slow or gone.
const PATIENCE: Duration = Duration::from_millis(300);
const GIT_AT_ONCE: usize = 8;

#[derive(Default)]
pub struct GitRemotes(HashMap<String, Origin>);

struct Origin {
    asked: Instant,
    remote: Option<GitRemote>,
    /// Git still runs. It cannot be ended on a volume that does not answer, so no other one starts there meanwhile.
    running: Option<mpsc::Receiver<Option<GitRemote>>>,
}

impl Origin {
    /// A run that still goes after its wait is on a volume that does not answer. It gives up its place, or a few such
    /// volumes would keep Git from every other repository.
    fn is_waited_for(&self) -> bool {
        self.running.is_some() && self.asked.elapsed() < PATIENCE
    }

    fn is_due(&self, ttl: Duration) -> bool {
        self.running.is_none() && self.asked.elapsed() >= ttl
    }
}

impl GitRemotes {
    /// Waits for the run that `start` began until its 300 ms are over.
    pub fn origin(&mut self, repo_id: &str) -> Option<GitRemote> {
        let origin = self.0.get_mut(repo_id)?;
        if let Some(running) = &origin.running {
            let patience = PATIENCE.saturating_sub(origin.asked.elapsed());
            match running.recv_timeout(patience) {
                Ok(remote) => (origin.remote, origin.running) = (remote, None),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => origin.running = None,
            }
        }
        origin.remote.clone()
    }

    /// Does not wait, so that the waits of the next calls overlap.
    pub fn start(&mut self, repo_ids: &[&str]) {
        self.start_within(REMOTE_TTL, repo_ids);
    }

    fn start_within(&mut self, ttl: Duration, repo_ids: &[&str]) {
        let waited_for = self.0.values().filter(|origin| origin.is_waited_for());
        let mut places = GIT_AT_ONCE.saturating_sub(waited_for.count());
        for repo_id in repo_ids {
            if places == 0 {
                return;
            }
            let origin = match self.0.remove(*repo_id) {
                Some(known) if !known.is_due(ttl) => known,
                known => {
                    places -= 1;
                    let id = (*repo_id).to_owned();
                    Origin {
                        asked: Instant::now(),
                        remote: known.and_then(|known| known.remote),
                        running: in_thread(move || read_origin(&id)),
                    }
                }
            };
            self.0.insert((*repo_id).to_owned(), origin);
        }
    }
}

/// Git applies `url.<base>.insteadOf` to the address that `remote get-url` prints.
fn read_origin(repo_id: &str) -> Option<GitRemote> {
    let address = run_git(repo_id, &["remote", "get-url", "origin"]).ok()?;
    GitRemote::parse(&address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn set_remote(repository: &Path, address: &str) {
        let config = ["config", "remote.origin.url", address];
        let mut git = Command::new("git");
        let git = git.arg("-C").arg(repository).args(config);
        assert!(git.status().unwrap().success());
    }

    #[test]
    fn a_github_remote_names_its_repository_over_https_and_ssh() {
        for (address, repository) in [
            ("git@github.com:acme/web.git", Some("acme/web")),
            ("ssh://git@GitHub.com/Acme/Web", Some("Acme/Web")),
            ("https://github.com/acme/web.git", Some("acme/web")),
            ("https://github.com:443/acme/web/", Some("acme/web")),
            (
                "ssh://git@ssh.github.com:443/acme/web.git",
                Some("acme/web"),
            ),
            ("https://ssh.github.com/acme/web", None),
            ("https://gist.github.com/acme/web", None),
            ("git@git.acme.test:acme/web.git", None),
        ] {
            let remote = GitRemote::parse(address).unwrap();
            assert_eq!(remote.repository_on_github(), repository, "{address}");
        }
    }

    #[test]
    fn a_reading_waits_for_eight_runs_of_git_and_the_rest_wait_for_a_later_one() {
        let ids: Vec<_> = (0..10).map(|n| format!("/nowhere/{n}/.git")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut remotes = GitRemotes::default();
        remotes.start(&ids);
        let started =
            |remotes: &GitRemotes| ids.iter().filter(|id| remotes.0.contains_key(**id)).count();
        assert_eq!(started(&remotes), 8);
        for id in &ids {
            assert_eq!(remotes.origin(id), None);
        }
        remotes.start(&ids);
        assert_eq!(started(&remotes), 10);
    }

    #[test]
    fn a_run_that_outlasts_its_wait_gives_up_its_place() {
        let mut answers = Vec::new();
        let mut stall = |remotes: &mut GitRemotes, asked: Instant| {
            for n in 0..GIT_AT_ONCE {
                let (answer, running) = mpsc::channel();
                answers.push(answer);
                let (remote, running) = (None, Some(running));
                let origin = Origin {
                    asked,
                    remote,
                    running,
                };
                remotes.0.insert(format!("/stalled/{n}/.git"), origin);
            }
        };
        let mut remotes = GitRemotes::default();
        stall(&mut remotes, Instant::now());
        remotes.start(&["/nowhere/.git"]);
        assert!(
            !remotes.0.contains_key("/nowhere/.git"),
            "every place is taken"
        );
        stall(&mut remotes, Instant::now().checked_sub(PATIENCE).unwrap());
        remotes.start(&["/nowhere/.git"]);
        assert!(remotes.0.contains_key("/nowhere/.git"));
    }

    #[test]
    fn an_old_answer_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let init = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(dir.path())
            .status();
        assert!(init.unwrap().success());
        let id = dir.path().to_str().unwrap();
        let mut remotes = GitRemotes::default();
        for repository in ["web", "api"] {
            let address = format!("https://git.acme.test/acme/{repository}");
            set_remote(dir.path(), &address);
            remotes.start_within(Duration::ZERO, &[id]);
            let read = remotes.origin(id);
            assert_eq!(read, GitRemote::parse(&address));
        }
    }
}
