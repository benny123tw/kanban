use std::fmt::Write;

use kanban_core::pulls::{CheckState, PullCheck, PullReviewer, Verdict};
use kanban_core::recap::parse_utc_ms;
use kanban_core::{IssueProblem, PullKey, PullState};
use serde::Deserialize;

use super::{check, closed_ms, sha, Listing, Reviewers, ServerPull};
use crate::connection::{one_line, Connection};
use crate::error::ServerError;

/// GitHub's own maximum
const PAGE: u64 = 100;
/// A commit with more check runs has the others left out.
const CHECK_RUN_PAGES: u64 = 3;
/// A pull request with more reviews has its first ones left out, which are the oldest.
const REVIEW_PAGES: u64 = 2;

#[derive(Debug, Clone, Deserialize)]
struct GitHubPull {
    number: u64,
    #[serde(default)]
    title: String,
    state: State,
    #[serde(default)]
    draft: bool,
    /// Only in the read of one pull request, and null while GitHub works it out
    #[serde(default)]
    mergeable: Option<bool>,
    #[serde(default)]
    mergeable_state: Option<String>,
    base: Branch,
    head: Branch,
    /// Asked and not reviewed since: a review takes a reviewer off the list.
    #[serde(default)]
    requested_reviewers: Option<Vec<User>>,
    #[serde(default)]
    requested_teams: Option<Vec<Team>>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    closed_at: Option<String>,
    #[serde(default)]
    merged_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Open,
    Closed,
}

#[derive(Debug, Clone, Deserialize)]
struct Branch {
    /// The branch, also once it is deleted
    #[serde(rename = "ref", default)]
    git_ref: String,
    #[serde(default)]
    sha: String,
    /// Null once the fork that it comes from is deleted
    #[serde(default)]
    repo: Option<Repository>,
}

#[derive(Debug, Clone, Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct User {
    login: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Team {
    #[serde(default)]
    name: String,
    #[serde(default)]
    slug: String,
}

#[derive(Deserialize)]
struct Review {
    id: u64,
    #[serde(default)]
    user: Option<User>,
    state: String,
}

#[derive(Deserialize)]
struct CheckRuns {
    #[serde(default)]
    total_count: u64,
    #[serde(default)]
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckRun {
    id: u64,
    #[serde(default)]
    name: String,
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    details_url: Option<String>,
}

#[derive(Deserialize)]
struct CombinedStatus {
    #[serde(default)]
    statuses: Vec<Status>,
}

#[derive(Deserialize)]
struct Status {
    id: u64,
    state: String,
    #[serde(default)]
    target_url: Option<String>,
    #[serde(default)]
    context: String,
}

impl GitHubPull {
    fn state(&self) -> PullState {
        match (self.state, &self.merged_at) {
            (State::Open, _) => PullState::Open,
            (State::Closed, Some(_)) => PullState::Merged,
            (State::Closed, None) => PullState::Closed,
        }
    }

    fn key(&self, asked: &str) -> Option<PullKey> {
        let repository = self.base.repo.as_ref().map(|repo| repo.full_name.as_str());
        let repository = repository.filter(|name| PullKey::is_repository(name));
        PullKey::github(repository.unwrap_or(asked), self.number)
    }

    /// `read` says that it is the answer to a read of this pull request, which alone says whether it has conflicts.
    fn into_server(self, key: PullKey, read: bool) -> ServerPull {
        let state = self.state();
        let from_fork = match (&self.head.repo, &self.base.repo) {
            (Some(head), Some(base)) => head.id != base.id,
            _ => true,
        };
        let dirty = self.mergeable_state.as_deref() == Some("dirty");
        let users = self.requested_reviewers.iter().flatten();
        let users = users.map(|user| Reviewers::user(&user.login, one_line(&user.login)));
        let teams = self.requested_teams.iter().flatten();
        let teams = teams.map(|team| match team.name.as_str() {
            "" => Reviewers::team(&team.slug),
            name => Reviewers::team(name),
        });
        ServerPull {
            key,
            state,
            draft: self.draft,
            conflicts: read.then_some(self.mergeable == Some(false) || dirty),
            source_branch: self.head.git_ref,
            target_branch: self.base.git_ref,
            from_fork,
            head_sha: sha(&self.head.sha),
            updated_ms: self.updated_at.as_deref().and_then(parse_utc_ms),
            closed_ms: closed_ms(state, self.merged_at.as_deref(), self.closed_at.as_deref()),
            requested: users.chain(teams).collect(),
            title: self.title,
        }
    }
}

impl Connection {
    /// The pull requests whose head is each of `branches` in the repository itself, one request for each branch
    pub(super) fn list_github_pulls<'a>(
        &self,
        repository: &str,
        branches: &[&'a str],
    ) -> Listing<'a> {
        let owner = repository
            .split_once('/')
            .map_or(repository, |(owner, _)| owner);
        let mut listing = Listing::of(Ok(Vec::new()), &[]);
        for &branch in branches {
            let head = query_value(&format!("{owner}:{branch}"));
            let path = format!("/repos/{repository}/pulls?head={head}&state=all&per_page={PAGE}");
            let listed: Vec<GitHubPull> = match self.client().get(&path) {
                Ok(listed) => listed,
                Err(failure) => {
                    listing.error = Some(self.pull_error(failure));
                    break;
                }
            };
            let keyed = listed.into_iter().filter_map(|pull| {
                let key = pull.key(repository)?;
                Some(pull.into_server(key, false))
            });
            listing.pulls.extend(keyed);
            listing.branches.push(branch);
        }
        listing
    }

    pub(super) fn github_pull(&self, asked: &PullKey) -> Result<ServerPull, ServerError> {
        let path = format!("/repos/{}/pulls/{}", asked.repository(), asked.number());
        let pull: GitHubPull = self
            .client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))?;
        let key = pull.key(asked.repository());
        Ok(pull.into_server(key.unwrap_or_else(|| asked.clone()), true))
    }

    /// The latest check run of each name, then the statuses that tools outside GitHub Actions set. True when GitHub
    /// refused the token the check runs, as it does a fine-grained one, and the checks are only the statuses.
    pub(super) fn github_checks(
        &self,
        key: &PullKey,
        sha: &str,
    ) -> Result<(Vec<PullCheck>, bool), ServerError> {
        let repository = key.repository();
        let mut checks = Vec::new();
        let mut unreadable = false;
        for page in 1..=CHECK_RUN_PAGES {
            let path =
                format!("/repos/{repository}/commits/{sha}/check-runs?per_page={PAGE}&page={page}");
            let runs: CheckRuns = match self.client().get(&path) {
                Ok(runs) => runs,
                Err(failure) => match self.pull_error(failure) {
                    refused if refused.problem == IssueProblem::NoPermission => {
                        checks.clear();
                        unreadable = true;
                        break;
                    }
                    error => return Err(error),
                },
            };
            let read = runs.check_runs.len() as u64;
            checks.extend(runs.check_runs.into_iter().filter_map(run_check));
            if read < PAGE || page * PAGE >= runs.total_count {
                break;
            }
        }
        let path = format!("/repos/{repository}/commits/{sha}/status?per_page={PAGE}");
        let combined: CombinedStatus = self
            .client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))?;
        checks.extend(combined.statuses.into_iter().filter_map(status_check));
        Ok((checks, unreadable))
    }

    /// The last pages, because GitHub lists the oldest reviews first. Its `Link` header names the last page.
    pub(super) fn github_reviewers(
        &self,
        pull: &ServerPull,
    ) -> Result<Vec<PullReviewer>, ServerError> {
        let key = &pull.key;
        let page = |page: u64| {
            let path = format!(
                "/repos/{}/pulls/{}/reviews?per_page={PAGE}&page={page}",
                key.repository(),
                key.number()
            );
            self.client()
                .get_paged::<Vec<Review>>(&path)
                .map_err(|failure| self.pull_error(failure))
        };
        let (first, pages) = page(1)?;
        let last = pages.last.unwrap_or(1).max(1);
        let from = last.saturating_sub(REVIEW_PAGES - 1).max(1);
        let mut reviews = if from == 1 { first } else { Vec::new() };
        for at in from.max(2)..=last {
            reviews.extend(page(at)?.0);
        }
        Ok(reviewers(reviews, pull))
    }
}

/// A stale run is one that GitHub gave up on after 14 days without a result, so it says nothing about the commit.
fn run_check(run: CheckRun) -> Option<PullCheck> {
    let state = match (run.status.as_str(), run.conclusion.as_deref()) {
        ("queued" | "in_progress" | "waiting" | "requested" | "pending", _) => {
            Some(CheckState::Running)
        }
        ("completed", Some("success" | "neutral")) => Some(CheckState::Passed),
        ("completed", Some("skipped" | "stale")) => Some(CheckState::Skipped),
        (
            "completed",
            Some("failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure"),
        ) => Some(CheckState::Failed),
        _ => None,
    };
    let url = run.html_url.or(run.details_url).unwrap_or_default();
    check(&run.name, state, &url, run.id)
}

fn status_check(status: Status) -> Option<PullCheck> {
    let state = match status.state.as_str() {
        "pending" => Some(CheckState::Running),
        "success" => Some(CheckState::Passed),
        "error" | "failure" => Some(CheckState::Failed),
        _ => None,
    };
    let url = status.target_url.unwrap_or_default();
    check(&status.context, state, &url, status.id)
}

/// Each reviewer's latest review that approves or asks for changes decides, and a dismissed one takes back what the
/// reviewer said before it. A reviewer that GitHub lists as requested was asked again after reviewing.
fn reviewers(reviews: Vec<Review>, pull: &ServerPull) -> Vec<PullReviewer> {
    let mut reviewers = Reviewers::default();
    for review in reviews {
        let Some(user) = &review.user else {
            continue;
        };
        let who = Reviewers::user(&user.login, one_line(&user.login));
        match review.state.as_str() {
            "APPROVED" => reviewers.decide(who, Verdict::Approved, Some(review.id)),
            "CHANGES_REQUESTED" => {
                reviewers.decide(who, Verdict::ChangesRequested, Some(review.id))
            }
            "DISMISSED" => reviewers.clear(&who.0),
            _ => {}
        }
    }
    for who in pull.requested.iter().cloned() {
        reviewers.decide(who, Verdict::Waiting, None);
    }
    reviewers.named()
}

/// Everything but the characters that RFC 3986 leaves unreserved is percent-encoded.
fn query_value(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}
