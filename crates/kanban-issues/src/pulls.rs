//! Pull requests on Gitea and GitHub, with the checks of their head commit and their reviews. Kanban only reads them.

use kanban_core::issues::{is_web_address, ServerSystem};
use kanban_core::pulls::{CheckState, PullCheck, PullReviewer, Verdict};
use kanban_core::recap::parse_utc_ms;
use kanban_core::{now_ms, IssueProblem, PullKey, PullState, PullValues};
use serde::de::IgnoredAny;

use crate::connection::{one_line, Connection};
use crate::error::ServerError;
use crate::http::Failure;

mod gitea;
mod github;
mod round;

/// What a listing or a read of one pull request says about it, before its checks and its reviews, in the same words
/// for both hosts
#[derive(Debug, Clone)]
pub(crate) struct ServerPull {
    /// Named by the repository that it merges into, which has moved when the server's name differs from the one asked
    /// for
    pub key: PullKey,
    title: String,
    pub state: PullState,
    draft: bool,
    /// None when the answer doesn't say, as GitHub's listings don't
    conflicts: Option<bool>,
    pub source_branch: String,
    target_branch: String,
    pub from_fork: bool,
    /// A SHA, so that it is safe in the path of a request
    head_sha: Option<String>,
    /// When the server last changed it, which a new commit, a review, or a comment does, and a check does not
    pub updated_ms: Option<u64>,
    closed_ms: Option<u64>,
    /// Asked to review and not reviewed since, as `(who, name)`
    requested: Vec<(String, String)>,
}

impl ServerPull {
    pub fn is_open(&self) -> bool {
        self.state == PullState::Open
    }
}

/// What a listing of one repository found before it ended
pub(crate) struct Listing<'a> {
    pub pulls: Vec<ServerPull>,
    /// The branches whose pull requests `pulls` holds all of
    pub branches: Vec<&'a str>,
    pub error: Option<ServerError>,
}

impl<'a> Listing<'a> {
    fn of(result: Result<Vec<ServerPull>, ServerError>, branches: &[&'a str]) -> Self {
        match result {
            Ok(pulls) => Self {
                pulls,
                branches: branches.to_vec(),
                error: None,
            },
            Err(error) => Self {
                pulls: Vec::new(),
                branches: Vec::new(),
                error: Some(error),
            },
        }
    }
}

fn sha(text: &str) -> Option<String> {
    let is_sha = (7..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
    is_sha.then(|| text.to_owned())
}

fn closed_ms(state: PullState, merged_at: Option<&str>, closed_at: Option<&str>) -> Option<u64> {
    let closed = merged_at.or(closed_at);
    parse_utc_ms(closed?).filter(|_| state != PullState::Open)
}

impl Connection {
    /// The first request of a round, alone, so that a token that can't read pull requests costs one request
    pub(crate) fn check_pulls(&self) -> Result<(), ServerError> {
        match self.system() {
            // Any token that GitHub takes may ask it, so a listing says what the token can't read.
            ServerSystem::GitHub => {
                let answer = self.client().get("/user");
                answer
                    .map(|_: IgnoredAny| ())
                    .map_err(|failure| self.pull_error(failure))
            }
            ServerSystem::Jira | ServerSystem::Gitea => self.check_gitea_pulls(),
        }
    }

    /// The pull requests of a repository that may come from `branches`: those that fit in a few pages for Gitea,
    /// which can't filter them by branch, and those of each branch for GitHub, in order until one fails
    pub(crate) fn list_pulls<'a>(&self, repository: &str, branches: &[&'a str]) -> Listing<'a> {
        match self.system() {
            ServerSystem::GitHub => self.list_github_pulls(repository, branches),
            ServerSystem::Jira | ServerSystem::Gitea => {
                Listing::of(self.list_gitea_pulls(repository), branches)
            }
        }
    }

    pub(crate) fn pull(&self, key: &PullKey) -> Result<ServerPull, ServerError> {
        match self.system() {
            ServerSystem::GitHub => self.github_pull(key),
            ServerSystem::Jira | ServerSystem::Gitea => self.gitea_pull(key),
        }
    }

    /// The values of `pull` with its checks and its reviews: two to four requests for Gitea, and three to eight for
    /// GitHub, which needs another read of an open pull request to know whether it has conflicts
    pub(crate) fn pull_values(&self, pull: &ServerPull) -> Result<PullValues, ServerError> {
        let read;
        let pull = match pull.conflicts {
            None if pull.is_open() => {
                read = self.pull(&pull.key)?;
                &read
            }
            _ => pull,
        };
        let key = &pull.key;
        let (checks, checks_unreadable, reviews) = match self.system() {
            ServerSystem::GitHub => {
                let (checks, unreadable) = match &pull.head_sha {
                    Some(sha) => self.github_checks(key, sha)?,
                    None => (Vec::new(), false),
                };
                (checks, unreadable, self.github_reviewers(pull)?)
            }
            ServerSystem::Jira | ServerSystem::Gitea => {
                let checks = match &pull.head_sha {
                    Some(sha) => self.gitea_checks(key, sha)?,
                    None => Vec::new(),
                };
                (checks, false, self.gitea_reviewers(pull)?)
            }
        };
        let title = match one_line(&pull.title) {
            title if title.is_empty() => key.shown(),
            title => title,
        };
        Ok(PullValues {
            title,
            // Built from the configured address, because the answer could name any other one.
            url: self.address().pull_url(key),
            state: pull.state,
            draft: pull.draft,
            source_branch: one_line(&pull.source_branch),
            target_branch: one_line(&pull.target_branch),
            from_fork: pull.from_fork,
            conflicts: pull.is_open() && !pull.draft && pull.conflicts == Some(true),
            head_sha: pull.head_sha.clone().unwrap_or_default(),
            checks,
            checks_unreadable,
            reviewers: reviews,
            closed_ms: pull.closed_ms,
            read_ms: now_ms(),
            key: key.clone(),
        })
    }

    pub(crate) fn pull_error(&self, failure: Failure) -> ServerError {
        self.error(None, failure)
    }
}

/// A state that this version does not know is left out. Only an http or https address is kept.
fn check(name: &str, state: Option<CheckState>, url: &str, id: u64) -> Option<PullCheck> {
    let url = Some(one_line(url)).filter(|url| is_web_address(url));
    Some(PullCheck {
        name: Some(one_line(name)).filter(|name| !name.is_empty())?,
        state: state?,
        url,
        id,
        seen_ms: 0,
    })
}

/// Each with what tells a user from a team of the same name
#[derive(Default)]
struct Reviewers(Vec<(String, PullReviewer)>);

impl Reviewers {
    fn user(login: &str, name: String) -> (String, String) {
        (format!("user:{login}"), name)
    }

    fn team(name: &str) -> (String, String) {
        (format!("team:{name}"), one_line(name))
    }

    fn decide(&mut self, (who, name): (String, String), verdict: Verdict, review: Option<u64>) {
        self.clear(&who);
        let reviewer = PullReviewer {
            name,
            verdict,
            review,
            seen_ms: 0,
        };
        self.0.push((who, reviewer));
    }

    fn clear(&mut self, who: &str) {
        self.0.retain(|(saved, _)| saved != who);
    }

    fn has(&self, who: &str) -> bool {
        self.0.iter().any(|(saved, _)| saved == who)
    }

    fn named(self) -> Vec<PullReviewer> {
        let named = self.0.into_iter().filter(|(_, r)| !r.name.is_empty());
        named.map(|(_, reviewer)| reviewer).collect()
    }
}

pub(crate) fn of_the_server(problem: IssueProblem) -> IssueProblem {
    match problem {
        IssueProblem::NotFound | IssueProblem::PullRequest => IssueProblem::UnexpectedAnswer,
        problem => problem,
    }
}

#[cfg(test)]
mod tests;
