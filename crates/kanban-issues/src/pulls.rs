//! Gitea's pull requests, with the checks of their head commit and their reviews. Kanban only reads them.

use kanban_core::issues::is_web_address;
use kanban_core::pulls::{CheckState, PullCheck, PullReviewer, Verdict};
use kanban_core::{now_ms, IssueProblem, IssueSystem, PullKey, PullState, PullValues};
use serde::de::IgnoredAny;
use serde::Deserialize;

use crate::connection::{one_line, Connection};
use crate::error::ServerError;
use crate::http::Failure;

mod round;

/// Gitea's own maximum unless an admin sets another
pub(crate) const PAGE: u64 = 50;
/// A pull request with more reviews has its first ones left out, which are the oldest.
const REVIEW_PAGES: u64 = 2;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GiteaPull {
    pub number: u64,
    #[serde(default)]
    title: String,
    state: State,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    mergeable: bool,
    #[serde(default)]
    merged: bool,
    pub base: Branch,
    pub head: Branch,
    #[serde(default)]
    requested_reviewers: Option<Vec<User>>,
    #[serde(default)]
    requested_reviewers_teams: Option<Vec<Team>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Open,
    Closed,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Branch {
    #[serde(rename = "ref")]
    pub name: String,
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

impl GiteaPull {
    pub fn is_open(&self) -> bool {
        self.state == State::Open && !self.merged
    }

    pub fn state(&self) -> PullState {
        match (self.merged, self.state) {
            (true, _) => PullState::Merged,
            (false, State::Open) => PullState::Open,
            (false, State::Closed) => PullState::Closed,
        }
    }

    pub fn is_from_fork(&self) -> bool {
        self.head.repo_id != self.base.repo_id
    }

    /// Named by the repository that it merges into, which has moved when Gitea's name differs from the one asked for
    pub fn key(&self, asked: &str) -> Option<PullKey> {
        let repository = self.base.repo.as_ref().map(|repo| repo.full_name.as_str());
        let repository = repository.filter(|name| PullKey::is_repository(name));
        PullKey::gitea(repository.unwrap_or(asked), self.number)
    }

    /// A SHA, so that it is safe in the path of a request
    fn head_sha(&self) -> Option<&str> {
        let sha = self.head.sha.as_str();
        let is_sha = (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit());
        is_sha.then_some(sha)
    }
}

impl Connection {
    /// It needs the repository permission, which pull requests need and issues do not.
    pub fn check_pulls(&self) -> Result<(), ServerError> {
        let answer = self.client().get("/api/v1/repos/search?limit=1");
        answer
            .map(|_: IgnoredAny| ())
            .map_err(|failure| self.pull_error(failure))
    }

    /// One page of a repository's pull requests in `state`, the ones updated last first
    /// With the number of them in all pages, when Gitea gives it
    pub(crate) fn list_pulls(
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

    pub(crate) fn pull(&self, key: &PullKey) -> Result<GiteaPull, ServerError> {
        let path = format!("/api/v1/repos/{}/pulls/{}", key.repository(), key.number());
        self.client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))
    }

    /// The values of `pull` with its checks and its reviews, which take two requests or three
    pub(crate) fn pull_values(
        &self,
        key: &PullKey,
        pull: &GiteaPull,
    ) -> Result<PullValues, ServerError> {
        let checks = match pull.head_sha() {
            Some(sha) => self.checks(key, sha)?,
            None => Vec::new(),
        };
        let reviewers = self.reviewers(key, pull)?;
        let title = match one_line(&pull.title) {
            title if title.is_empty() => key.shown(),
            title => title,
        };
        let is_open = pull.is_open();
        Ok(PullValues {
            title,
            // Built from the configured address, because the answer could name any other one.
            url: self.client().address().pull_url(key),
            state: pull.state(),
            draft: pull.draft,
            source_branch: one_line(&pull.head.name),
            target_branch: one_line(&pull.base.name),
            from_fork: pull.is_from_fork(),
            conflicts: is_open && !pull.draft && !pull.mergeable,
            head_sha: pull.head_sha().unwrap_or_default().to_owned(),
            checks,
            reviewers,
            read_ms: now_ms(),
            key: key.clone(),
        })
    }

    fn checks(&self, key: &PullKey, sha: &str) -> Result<Vec<PullCheck>, ServerError> {
        let path = format!(
            "/api/v1/repos/{}/commits/{sha}/status?limit={PAGE}",
            key.repository()
        );
        let combined: CombinedStatus = self
            .client()
            .get(&path)
            .map_err(|failure| self.pull_error(failure))?;
        let statuses = combined.statuses.unwrap_or_default().into_iter();
        Ok(statuses.filter_map(check).collect())
    }

    /// The last pages, because Gitea lists the oldest reviews first.
    fn reviewers(&self, key: &PullKey, pull: &GiteaPull) -> Result<Vec<PullReviewer>, ServerError> {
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
        let pages = count.map_or(1, |count| count.div_ceil(PAGE));
        let from = pages.saturating_sub(REVIEW_PAGES - 1).max(1);
        let mut reviews = if from == 1 { first } else { Vec::new() };
        for at in from.max(2)..=pages {
            reviews.extend(page(at)?.0);
        }
        Ok(reviewers(reviews, pull))
    }

    fn pull_error(&self, failure: Failure) -> ServerError {
        ServerError {
            system: IssueSystem::Gitea,
            address: self.client().address().clone(),
            key: None,
            problem: failure.problem,
            ts_ms: now_ms(),
            refusal: failure.refusal,
        }
    }
}

/// A warning is a check that passed with a remark, and a state that this version does not know is left out.
fn check(status: Status) -> Option<PullCheck> {
    let state = match status.status.as_str() {
        "pending" => CheckState::Running,
        "success" | "warning" => CheckState::Passed,
        "error" | "failure" => CheckState::Failed,
        "skipped" => CheckState::Skipped,
        _ => return None,
    };
    let url = Some(one_line(&status.target_url)).filter(|url| is_web_address(url));
    Some(PullCheck {
        name: Some(one_line(&status.context)).filter(|name| !name.is_empty())?,
        state,
        url,
        id: status.id,
    })
}

/// Each reviewer's latest review that says something decides, unless it was dismissed. A request to review that came
/// after it makes the reviewer one that the pull request waits for again.
fn reviewers(reviews: Vec<Review>, pull: &GiteaPull) -> Vec<PullReviewer> {
    let mut reviewers = Reviewers::default();
    let mut reviews: Vec<_> = reviews
        .into_iter()
        .filter(|review| !review.dismissed)
        .collect();
    reviews.sort_by_key(|review| review.id);
    for review in reviews {
        let verdict = match review.state.as_str() {
            "APPROVED" => Verdict::Approved,
            "REQUEST_CHANGES" => Verdict::ChangesRequested,
            "REQUEST_REVIEW" => Verdict::Waiting,
            _ => continue,
        };
        let who = match (&review.user, &review.team) {
            (_, Some(team)) => Reviewers::team(team),
            (Some(user), None) => Reviewers::user(user),
            (None, None) => continue,
        };
        reviewers.decide(who, verdict, Some(review.id));
    }
    let users = pull
        .requested_reviewers
        .iter()
        .flatten()
        .map(Reviewers::user);
    let teams = pull.requested_reviewers_teams.iter().flatten();
    for who in users.chain(teams.map(Reviewers::team)) {
        if !reviewers.0.iter().any(|(saved, _)| *saved == who.0) {
            reviewers.decide(who, Verdict::Waiting, None);
        }
    }
    let named = reviewers
        .0
        .into_iter()
        .filter(|(_, reviewer)| !reviewer.name.is_empty());
    named.map(|(_, reviewer)| reviewer).collect()
}

/// Each with what tells a user from a team of the same name
#[derive(Default)]
struct Reviewers(Vec<(String, PullReviewer)>);

impl Reviewers {
    fn user(user: &User) -> (String, String) {
        (format!("user:{}", user.login), user.name())
    }

    fn team(team: &Team) -> (String, String) {
        (format!("team:{}", team.name), one_line(&team.name))
    }

    fn decide(&mut self, (who, name): (String, String), verdict: Verdict, review: Option<u64>) {
        self.0.retain(|(saved, _)| *saved != who);
        let reviewer = PullReviewer {
            name,
            verdict,
            review,
        };
        self.0.push((who, reviewer));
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
