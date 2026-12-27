use kanban_core::pulls::{CheckState, PullCheck, PullReviewer, Verdict};
use kanban_core::recap::parse_utc_ms;
use kanban_core::{PullKey, PullState};
use serde::de::IgnoredAny;
use serde::Deserialize;

use super::{check, closed_ms, sha, Reviewers, ServerPull};
use crate::connection::{one_line, Connection};
use crate::error::ServerError;

/// Gitea's own maximum. An admin can set a smaller one, so a page can hold fewer.
pub(crate) const PAGE: u64 = 50;
/// A pull request with more reviews has its first ones left out, which are the oldest.
const REVIEW_PAGES: u64 = 2;
/// A repository with more open pull requests than these pages hold has the others of its tasks read one by one.
const OPEN_PAGES: u64 = 3;
/// The latest closed ones, so that a pull request that was opened and merged between two rounds is still found
const CLOSED_PAGES: u64 = 1;

#[derive(Debug, Clone, Deserialize)]
struct GiteaPull {
    number: u64,
    #[serde(default)]
    title: String,
    state: State,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    mergeable: bool,
    #[serde(default)]
    merged: bool,
    base: Branch,
    head: Branch,
    /// Gitea also counts a reviewer who only commented, so the reviews say who was asked.
    #[serde(default)]
    requested_reviewers_teams: Option<Vec<Team>>,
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
    /// The branch, also once it is deleted. Empty for a pull request pushed with AGit, which has no branch.
    #[serde(default)]
    label: String,
    /// `refs/pull/N/head` once the branch is deleted
    #[serde(rename = "ref", default)]
    git_ref: String,
    #[serde(default)]
    sha: String,
    #[serde(default)]
    repo_id: i64,
    #[serde(default)]
    repo: Option<Repository>,
}

#[derive(Debug, Clone, Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct User {
    login: String,
    #[serde(default)]
    full_name: String,
}

impl User {
    fn name(&self) -> String {
        match one_line(&self.full_name) {
            name if name.is_empty() => one_line(&self.login),
            name => name,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Team {
    name: String,
}

#[derive(Deserialize)]
struct Review {
    id: u64,
    #[serde(default)]
    user: Option<User>,
    #[serde(default)]
    team: Option<Team>,
    state: String,
    #[serde(default)]
    dismissed: bool,
}

#[derive(Deserialize)]
struct CombinedStatus {
    #[serde(default)]
    statuses: Option<Vec<Status>>,
}

#[derive(Deserialize)]
struct Status {
    id: u64,
    status: String,
    #[serde(default)]
    target_url: String,
    #[serde(default)]
    context: String,
}

impl Branch {
    fn name(&self) -> &str {
        match self.label.as_str() {
            "" => &self.git_ref,
            label => label,
        }
    }
}

impl GiteaPull {
    fn state(&self) -> PullState {
        match (self.merged, self.state) {
            (true, _) => PullState::Merged,
            (false, State::Open) => PullState::Open,
            (false, State::Closed) => PullState::Closed,
        }
    }

    fn key(&self, asked: &str) -> Option<PullKey> {
        let repository = self.base.repo.as_ref().map(|repo| repo.full_name.as_str());
        let repository = repository.filter(|name| PullKey::is_repository(name));
        PullKey::gitea(repository.unwrap_or(asked), self.number)
    }

    fn into_server(self, key: PullKey) -> ServerPull {
        let state = self.state();
        let teams = self.requested_reviewers_teams.iter().flatten();
        ServerPull {
            key,
            state,
            draft: self.draft,
            conflicts: Some(!self.mergeable),
            source_branch: self.head.name().to_owned(),
            target_branch: self.base.name().to_owned(),
            from_fork: self.head.repo_id != self.base.repo_id,
            head_sha: sha(&self.head.sha),
            updated_ms: self.updated_at.as_deref().and_then(parse_utc_ms),
            closed_ms: closed_ms(state, self.merged_at.as_deref(), self.closed_at.as_deref()),
            requested: teams.map(|team| Reviewers::team(&team.name)).collect(),
            title: self.title,
        }
    }
}

impl Connection {
    /// It needs the repository permission, which pull requests need and issues do not.
    pub(super) fn check_gitea_pulls(&self) -> Result<(), ServerError> {
        let answer = self.client().get("/api/v1/repos/search?limit=1");
        answer
            .map(|_: IgnoredAny| ())
            .map_err(|failure| self.pull_error(failure))
    }

    /// The open pull requests of a repository that fit in [`OPEN_PAGES`], and its latest closed ones
    pub(super) fn list_gitea_pulls(
        &self,
        repository: &str,
    ) -> Result<Vec<ServerPull>, ServerError> {
        let mut pulls = Vec::new();
        for page in 1..=OPEN_PAGES {
            let (open, count) = self.gitea_pulls(repository, "open", page)?;
            let read = open.len() as u64;
            pulls.extend(open);
            let more = count.map_or(read >= PAGE, |count| (pulls.len() as u64) < count);
            if read == 0 || !more {
                break;
            }
        }
        for page in 1..=CLOSED_PAGES {
            pulls.extend(self.gitea_pulls(repository, "closed", page)?.0);
        }
        let keyed = pulls.into_iter().filter_map(|pull| {
            let key = pull.key(repository)?;
            Some(pull.into_server(key))
        });
        Ok(keyed.collect())
    }

    /// One page of a repository's pull requests in `state`, the ones updated last first
    /// With the number of them in all pages, when Gitea gives it
    fn gitea_pulls(
        &self,
        repository: &str,
        state: &str,
        page: u64,
    ) -> Result<(Vec<GiteaPull>, Option<u64>), ServerError> {
        let path = format!(
            "/api/v1/repos/{repository}/pulls?state={state}&sort=recentupdate&limit={PAGE}&page={page}"
        );
        let answer = self.client().get_counted(&path);
        answer.map_err(|failure| self.pull_error(failure))
    }

    pub(super) fn gitea_pull(&self, asked: &PullKey) -> Result<ServerPull, ServerError> {
        let path = format!(
            "/api/v1/repos/{}/pulls/{}",
            asked.repository(),
            asked.number()
        );
        let pull: GiteaPull = self
            .client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))?;
        let key = pull.key(asked.repository());
        Ok(pull.into_server(key.unwrap_or_else(|| asked.clone())))
    }

    pub(super) fn gitea_checks(
        &self,
        key: &PullKey,
        sha: &str,
    ) -> Result<Vec<PullCheck>, ServerError> {
        let path = format!(
            "/api/v1/repos/{}/commits/{sha}/status?limit={PAGE}",
            key.repository()
        );
        let combined: CombinedStatus = self
            .client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))?;
        let statuses = combined.statuses.unwrap_or_default().into_iter();
        Ok(statuses.filter_map(status_check).collect())
    }

    /// The last pages, because Gitea lists the oldest reviews first. The first page says how many a page holds. It
    /// leaves out the pending reviews of others, which can make Kanban ask for a page past the last one.
    pub(super) fn gitea_reviewers(
        &self,
        pull: &ServerPull,
    ) -> Result<Vec<PullReviewer>, ServerError> {
        let key = &pull.key;
        let page = |page: u64| {
            let path = format!(
                "/api/v1/repos/{}/pulls/{}/reviews?limit={PAGE}&page={page}",
                key.repository(),
                key.number()
            );
            self.client()
                .get_counted::<Vec<Review>>(&path)
                .map_err(|failure| self.pull_error(failure))
        };
        let (first, count) = page(1)?;
        let on_a_page = first.len() as u64;
        let pages = match count {
            Some(count) if on_a_page > 0 && count > on_a_page => count.div_ceil(on_a_page),
            _ => 1,
        };
        let from = pages.saturating_sub(REVIEW_PAGES - 1).max(1);
        let mut reviews = if from == 1 { first } else { Vec::new() };
        for at in from.max(2)..=pages {
            reviews.extend(page(at)?.0);
        }
        Ok(reviewers(reviews, pull))
    }
}

/// A warning is a check that passed with a remark.
fn status_check(status: Status) -> Option<PullCheck> {
    let state = match status.status.as_str() {
        "pending" => Some(CheckState::Running),
        "success" | "warning" => Some(CheckState::Passed),
        "error" | "failure" => Some(CheckState::Failed),
        "skipped" => Some(CheckState::Skipped),
        _ => None,
    };
    check(&status.context, state, &status.target_url, status.id)
}

/// Each reviewer's latest review that says something decides, unless it was dismissed. A request to review that came
/// after it makes the reviewer one that the pull request waits for again. Gitea lists them in the order they were
/// submitted, which is also `submitted_at`, and a pending review that is submitted later keeps its place and its ID.
fn reviewers(reviews: Vec<Review>, pull: &ServerPull) -> Vec<PullReviewer> {
    let mut reviewers = Reviewers::default();
    let reviews = reviews.into_iter().filter(|review| !review.dismissed);
    for review in reviews {
        let verdict = match review.state.as_str() {
            "APPROVED" => Verdict::Approved,
            "REQUEST_CHANGES" => Verdict::ChangesRequested,
            "REQUEST_REVIEW" => Verdict::Waiting,
            _ => continue,
        };
        let who = match (&review.user, &review.team) {
            (_, Some(team)) => Reviewers::team(&team.name),
            (Some(user), None) => Reviewers::user(&user.login, user.name()),
            (None, None) => continue,
        };
        reviewers.decide(who, verdict, Some(review.id));
    }
    for who in pull.requested.iter().cloned() {
        if !reviewers.has(&who.0) {
            reviewers.decide(who, Verdict::Waiting, None);
        }
    }
    reviewers.named()
}
