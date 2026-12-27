use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use kanban_core::issues::{GitRemote, IssueServer, ServerAddress, ServerSystem};
use kanban_core::pulls::{CheckState, PullsToRead, ServerTry, Verdict};
use kanban_core::{
    ClaimTarget, GitInfo, IssueProblem, IssueSystem, Kanban, NoGit, PullHost, PullKey, PullState,
    PullStatus, TaskCommand, TaskPull,
};
use serde_json::{json, Value};

use super::{pull_json, review, statuses, Gitea, Tokens, CHECK as GITEA_CHECK, REPO, SHA};
use crate::connection::tests::server::Server;
use crate::connection::Issues;
use crate::refresh::RefreshGate;

const BRANCH: &str = "fix/AUTH-123-redirect";
const USER: &str = "/user";
const PULL: &str = "/repos/acme/web/pulls/482";
const RUNS: &str = "/repos/acme/web/commits/a1b2c3d4e5f6/check-runs?per_page=100&page=1";
const STATUS: &str = "/repos/acme/web/commits/a1b2c3d4e5f6/status?per_page=100";
const REVIEWS: &str = "/repos/acme/web/pulls/482/reviews?per_page=100&page=1";

fn listing(branch: &str) -> String {
    let branch = branch.replace('/', "%2F");
    format!("/repos/acme/web/pulls?head=acme%3A{branch}&state=all&per_page=100")
}

#[derive(Clone)]
struct Answer {
    status: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// GitHub's API, whose answers a test can change between rounds
#[derive(Clone, Default)]
struct GitHub(Arc<Mutex<HashMap<String, Answer>>>);

impl GitHub {
    fn answer(&self, path: &str, body: Value) {
        self.answer_with(path, "200 OK", &[], &body.to_string());
    }

    fn answer_with(&self, path: &str, status: &str, headers: &[(&str, String)], body: &str) {
        let headers = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()));
        let answer = Answer {
            status: status.to_owned(),
            headers: headers.collect(),
            body: body.to_owned(),
        };
        self.0.lock().unwrap().insert(path.to_owned(), answer);
    }

    fn serve(&self) -> Server {
        let answers = self.0.clone();
        Server::new(move |path, stream| {
            let not_found = Answer {
                status: "404 Not Found".into(),
                headers: Vec::new(),
                body: r#"{"message": "Not Found"}"#.into(),
            };
            let answer = answers.lock().unwrap().get(path).cloned();
            let answer = answer.unwrap_or(not_found);
            let mut head = format!("HTTP/1.1 {}\r\n", answer.status);
            for (name, value) in &answer.headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            let length = answer.body.len();
            let _ = write!(
                stream,
                "{head}Content-Length: {length}\r\nConnection: close\r\n\r\n{}",
                answer.body
            );
        })
    }
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/src/pulls/tests/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Trimmed from what GitHub answered about a pull request of a public repository
fn github_pull(number: u64, branch: &str) -> Value {
    let mut pull = fixture("github_pull.json");
    pull["number"] = number.into();
    pull["html_url"] = format!("https://github.com/acme/web/pull/{number}").into();
    pull["title"] = "Keep the query string on the login redirect".into();
    pull["state"] = "open".into();
    pull["merged"] = false.into();
    pull["merged_at"] = Value::Null;
    pull["closed_at"] = Value::Null;
    pull["head"]["ref"] = branch.into();
    pull["head"]["label"] = format!("acme:{branch}").into();
    pull["head"]["sha"] = SHA.into();
    pull
}

/// A listing leaves out what only a read of one pull request says.
fn listed(pull: &Value) -> Value {
    let mut listed = pull.clone();
    for field in ["mergeable", "mergeable_state", "rebaseable", "merged"] {
        listed.as_object_mut().unwrap().remove(field);
    }
    listed
}

fn run(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({"id": id, "name": name, "status": status, "conclusion": conclusion, "head_sha": SHA,
        "html_url": format!("https://github.com/acme/web/actions/runs/1/job/{id}"),
        "details_url": format!("https://ci.acme.test/{id}")})
}

fn runs(runs: Vec<Value>) -> Value {
    json!({"total_count": runs.len(), "check_runs": runs})
}

fn github_review(id: u64, login: &str, state: &str) -> Value {
    json!({"id": id, "user": {"login": login, "id": id, "type": "User"}, "state": state,
        "submitted_at": "2026-12-01T10:00:00Z", "commit_id": SHA})
}

struct Fixture {
    _dir: tempfile::TempDir,
    board: Kanban,
    github: GitHub,
    server: Server,
    gate: RefreshGate,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let github = GitHub::default();
        let server = github.serve();
        let board = Kanban::open(dir.path());
        let connected = IssueServer::new(ServerAddress::github());
        let store = board.issue_servers();
        store.connect(ServerSystem::GitHub, connected).unwrap();
        github.answer(USER, json!({"login": "kim", "id": 1}));
        Self {
            _dir: dir,
            board,
            github,
            server,
            gate: RefreshGate::default(),
        }
    }

    fn task_on(&self, branch: &str) -> String {
        let git = GitInfo {
            repo_id: REPO.into(),
            worktree: "/work/web".into(),
            branch: Some(branch.into()),
        };
        let task = ClaimTarget::New("Fix the login redirect".into());
        self.board
            .claim(&format!("codex:{branch}"), task, Some(&git), 1)
            .unwrap()
    }

    fn to_read_all(&self, origin: impl Fn(&str) -> Option<GitRemote>) -> Vec<PullsToRead> {
        let logs = self.board.read_board_logs().unwrap();
        let now = kanban_core::now_ms();
        let snapshot = self.board.project_board(&logs, now, &NoGit, &|_| false);
        let servers = self.board.issue_servers().load().unwrap();
        let copies = self.board.pull_copies().load();
        logs.pulls_to_read(&snapshot, &copies, &servers, true, origin)
    }

    fn to_read(&self) -> PullsToRead {
        let origin = |_: &str| GitRemote::parse("git@github.com:acme/web.git");
        let mut to_read = self.to_read_all(origin).into_iter();
        to_read
            .find(|to_read| to_read.host == PullHost::GitHub)
            .unwrap()
    }

    fn issues(&self) -> Issues<Tokens> {
        let api = ServerAddress::parse(&self.server.address).unwrap();
        Issues::new(self.board.issue_servers(), Tokens).with_github_api(api)
    }

    fn refresh(&self) -> bool {
        self.refresh_from(&[self.to_read()])
    }

    fn refresh_from(&self, to_read: &[PullsToRead]) -> bool {
        let copies = self.board.pull_copies();
        let issues = self.issues();
        issues.refresh_pulls(to_read, &copies, &self.gate).unwrap()
    }

    fn pulls(&self, id: &str) -> Vec<TaskPull> {
        let detail = self.board.task_detail(id, kanban_core::now_ms()).unwrap();
        detail.task.pulls
    }

    fn heads(&self) -> Vec<String> {
        self.server.requests()
    }

    fn asked(&self, path: &str) -> usize {
        let heads = self.heads().into_iter();
        let paths = heads.map(|head| head.split(' ').nth(1).unwrap().to_owned());
        paths.filter(|asked| asked == path).count()
    }

    fn server_try(&self) -> Option<ServerTry> {
        let servers = self.board.issue_servers().load().unwrap();
        let copies = self.board.pull_copies().load();
        copies.server_try(&servers, PullHost::GitHub).cloned()
    }

    fn open_pull(&self, pull: &Value) {
        let branch = pull["head"]["ref"].as_str().unwrap();
        self.github.answer(&listing(branch), json!([listed(pull)]));
        let number = pull["number"].as_u64().unwrap();
        self.github
            .answer(&format!("/repos/acme/web/pulls/{number}"), pull.clone());
        self.github.answer(RUNS, runs(Vec::new()));
        self.github
            .answer(STATUS, json!({"state": "pending", "statuses": []}));
        self.github.answer(
            &format!("/repos/acme/web/pulls/{number}/reviews?per_page=100&page=1"),
            json!([]),
        );
    }

    fn add(&self, id: &str, key: &PullKey) {
        let command = TaskCommand::AddPull(key);
        let now = kanban_core::now_ms();
        self.board.task_op(command, id, None, "user", now).unwrap();
    }
}

fn web(number: u64) -> PullKey {
    PullKey::github("acme/web", number).unwrap()
}

#[test]
fn a_round_finds_the_pull_request_of_a_task_branch_on_github_with_its_checks_and_reviews() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let mut pull = github_pull(482, BRANCH);
    pull["requested_reviewers"] = json!([{"login": "sam", "id": 5}]);
    pull["requested_teams"] = json!([{"name": "Web owners", "slug": "web-owners"}]);
    let mut from_a_deleted_fork = github_pull(490, BRANCH);
    from_a_deleted_fork["head"]["repo"] = Value::Null;
    f.github.answer(
        &listing(BRANCH),
        json!([listed(&pull), listed(&from_a_deleted_fork)]),
    );
    f.github.answer(PULL, pull);
    let mut only_details = run(17, "deploy", "completed", Some("success"));
    only_details["html_url"] = Value::Null;
    f.github.answer(
        RUNS,
        runs(vec![
            run(11, "build", "completed", Some("failure")),
            run(12, "e2e", "queued", None),
            run(13, "lint", "completed", Some("neutral")),
            run(14, "docs", "completed", Some("skipped")),
            run(15, "nightly", "completed", Some("stale")),
            run(16, "flaky", "completed", Some("timed_out")),
            only_details,
            run(18, "future", "completed", Some("unknown-conclusion")),
            run(19, "approval", "waiting", None),
        ]),
    );
    f.github.answer(
        STATUS,
        json!({"state": "failure", "statuses": [
            {"id": 21, "state": "error", "context": "ci/legacy", "target_url": "https://ci.acme.test/21"},
            {"id": 22, "state": "pending", "context": "preview", "target_url": null},
        ]}),
    );
    f.github.answer(
        REVIEWS,
        json!([
            github_review(1, "lee", "APPROVED"),
            github_review(2, "lee", "CHANGES_REQUESTED"),
            github_review(3, "kim", "DISMISSED"),
            github_review(4, "ana", "COMMENTED"),
            github_review(5, "sam", "APPROVED"),
            github_review(6, "ana", "PENDING"),
            {"id": 7, "user": null, "state": "APPROVED"},
        ]),
    );

    assert!(!f.refresh());
    let pulls = f.pulls(&id);
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    let pull = &pulls[0];
    assert_eq!(pull.shown_key, "acme/web#482");
    assert_eq!(pull.key.host(), PullHost::GitHub);
    assert_eq!(
        pull.statuses,
        [
            PullStatus::ChecksFailed,
            PullStatus::ChangesRequested,
            PullStatus::ChecksRunning
        ],
        "GitHub works out whether it has conflicts after it is asked, and null is none"
    );
    let values = pull.values.as_ref().unwrap();
    assert_eq!(values.url, "https://github.com/acme/web/pull/482");
    assert_eq!(values.state, PullState::Open);
    assert_eq!(values.head_sha, SHA);
    let checks = values.checks.iter();
    let checks: Vec<_> = checks
        .map(|c| (c.name.as_str(), c.state, c.url.as_deref()))
        .collect();
    let job = |id: u64| format!("https://github.com/acme/web/actions/runs/1/job/{id}");
    assert_eq!(
        checks,
        [
            ("build", CheckState::Failed, Some(job(11).as_str())),
            ("e2e", CheckState::Running, Some(job(12).as_str())),
            ("lint", CheckState::Passed, Some(job(13).as_str())),
            ("docs", CheckState::Skipped, Some(job(14).as_str())),
            ("nightly", CheckState::Skipped, Some(job(15).as_str())),
            ("flaky", CheckState::Failed, Some(job(16).as_str())),
            (
                "deploy",
                CheckState::Passed,
                Some("https://ci.acme.test/17")
            ),
            ("approval", CheckState::Running, Some(job(19).as_str())),
            (
                "ci/legacy",
                CheckState::Failed,
                Some("https://ci.acme.test/21")
            ),
            ("preview", CheckState::Running, None),
        ]
    );
    let reviewers = values.reviewers.iter();
    let reviewers: Vec<_> = reviewers.map(|r| (r.name.as_str(), r.verdict)).collect();
    assert_eq!(
        reviewers,
        [
            ("lee", Verdict::ChangesRequested),
            ("sam", Verdict::Waiting),
            ("Web owners", Verdict::Waiting)
        ],
        "kim's review was dismissed, and sam was asked again after approving"
    );
    assert_eq!(f.asked(USER), 1);
    assert_eq!(f.asked(&listing(BRANCH)), 1);
    assert_eq!(
        f.asked("/repos/acme/web/pulls/490"),
        0,
        "a fork is not read"
    );
    assert_eq!(f.heads().len(), 6, "{:?}", f.heads());
    for head in f.heads() {
        let head = head.to_ascii_lowercase();
        assert!(
            head.contains("\r\naccept: application/vnd.github+json\r\n"),
            "{head}"
        );
        assert!(
            head.contains("\r\nx-github-api-version: 2022-11-28\r\n"),
            "{head}"
        );
        assert!(
            head.contains("\r\nauthorization: bearer fake-token-of-"),
            "{head}"
        );
        let agent = head.split("\r\nuser-agent: ").nth(1).unwrap();
        assert!(agent.starts_with("kanban/"), "{agent}");
    }
}

#[test]
fn an_open_pull_request_has_conflicts_once_github_says_it_cannot_be_merged() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let mut pull = github_pull(482, BRANCH);
    f.open_pull(&pull);
    f.refresh();
    assert!(!f.pulls(&id)[0].statuses.contains(&PullStatus::Conflicts));

    pull["mergeable"] = false.into();
    pull["mergeable_state"] = "dirty".into();
    f.github.answer(PULL, pull.clone());
    f.refresh();
    assert!(f.pulls(&id)[0].statuses.contains(&PullStatus::Conflicts));

    pull["mergeable"] = Value::Null;
    f.github.answer(PULL, pull.clone());
    f.refresh();
    assert!(
        f.pulls(&id)[0].statuses.contains(&PullStatus::Conflicts),
        "dirty alone"
    );

    pull["draft"] = true.into();
    f.github.answer(PULL, pull);
    f.refresh();
    let statuses = &f.pulls(&id)[0].statuses;
    assert!(!statuses.contains(&PullStatus::Conflicts), "{statuses:?}");
}

#[test]
fn what_github_answered_about_a_merged_pull_request_is_read_once() {
    let f = Fixture::new();
    let branch = "cursor/sync-m6-pr-docs-f854";
    let id = f.task_on(branch);
    let sha = "276f6af5c074049714dabc1fab16c85883c521c9";
    let runs_path = format!("/repos/acme/web/commits/{sha}/check-runs?per_page=100&page=1");
    f.github.answer(
        &listing(branch),
        json!([fixture("github_listed_pull.json")]),
    );
    f.github
        .answer(&runs_path, fixture("github_check_runs.json"));
    f.github.answer(
        &format!("/repos/acme/web/commits/{sha}/status?per_page=100"),
        fixture("github_status.json"),
    );
    f.github.answer(
        "/repos/acme/web/pulls/284/reviews?per_page=100&page=1",
        fixture("github_reviews.json"),
    );

    f.refresh();
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.shown_key, "acme/web#284");
    assert_eq!(pull.statuses, [PullStatus::Merged]);
    let values = pull.values.unwrap();
    assert_eq!(
        values.closed_ms,
        kanban_core::recap::parse_utc_ms("2026-12-27T07:28:18Z")
    );
    let checks: Vec<_> = values
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    assert_eq!(
        checks,
        [
            ("CodeQL", CheckState::Passed),
            ("Mac build and test", CheckState::Skipped),
            ("Mac app and cask", CheckState::Skipped),
            ("Cask style", CheckState::Skipped),
        ]
    );
    assert_eq!(
        values.reviewers,
        [],
        "a bot that only commented says nothing"
    );
    assert_eq!(
        f.asked("/repos/acme/web/pulls/284"),
        0,
        "a merged one has no conflicts"
    );

    f.refresh();
    assert_eq!(f.asked(&runs_path), 1, "nothing changes it any more");
}

#[test]
fn a_rate_limit_is_waited_out_without_a_request() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pull(&github_pull(482, BRANCH));
    f.refresh();
    let before = f.pulls(&id).remove(0);

    let reset_s = kanban_core::now_ms() / 1000 + 3600;
    let headers = [
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", reset_s.to_string()),
    ];
    let limited = r#"{"message": "API rate limit exceeded for user ID 1."}"#;
    f.github
        .answer_with(PULL, "403 Forbidden", &headers, limited);
    assert!(!f.refresh());
    let tried = f.server_try().unwrap();
    assert_eq!(tried.last_try.problem, Some(IssueProblem::Unavailable));
    assert_eq!(tried.not_before_ms, Some(reset_s * 1000));
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.values, before.values);
    assert_eq!(
        pull.last_try.unwrap().problem,
        Some(IssueProblem::Unavailable)
    );

    let asked = f.heads().len();
    f.open_pull(&github_pull(482, BRANCH));
    assert!(!f.refresh());
    assert_eq!(
        f.heads().len(),
        asked,
        "GitHub asked to wait until the hour is over"
    );
}

#[test]
fn a_secondary_rate_limit_waits_as_long_as_github_says_or_a_minute() {
    let f = Fixture::new();
    f.task_on(BRANCH);
    let after = |f: &Fixture| {
        f.refresh();
        let tried = f.server_try().unwrap();
        assert_eq!(tried.last_try.problem, Some(IssueProblem::Unavailable));
        tried.not_before_ms.unwrap() - kanban_core::now_ms()
    };
    let retry = [("retry-after", "30".to_owned())];
    f.github
        .answer_with(&listing(BRANCH), "429 Too Many Requests", &retry, "{}");
    assert!((25_000..=30_000).contains(&after(&f)));

    let f = Fixture::new();
    f.task_on(BRANCH);
    let secondary =
        r#"{"message": "You have exceeded a secondary rate limit. Please wait a few minutes."}"#;
    f.github
        .answer_with(&listing(BRANCH), "403 Forbidden", &[], secondary);
    assert!((55_000..=60_000).contains(&after(&f)));

    let f = Fixture::new();
    f.task_on(BRANCH);
    let left = [("x-ratelimit-remaining", "4000".to_owned())];
    f.github
        .answer_with(&listing(BRANCH), "429 Too Many Requests", &left, "{}");
    assert!(
        (55_000..=60_000).contains(&after(&f)),
        "a 429 waits a minute"
    );
}

#[test]
fn a_branch_that_github_did_not_list_keeps_the_listings_before_it() {
    let f = Fixture::new();
    let first = f.task_on(BRANCH);
    let second = f.task_on("feature/limits");
    f.open_pull(&github_pull(482, BRANCH));
    let retry = [("retry-after", "30".to_owned())];
    f.github.answer_with(
        &listing("feature/limits"),
        "429 Too Many Requests",
        &retry,
        "{}",
    );

    f.refresh();
    let found: Vec<PullKey> = f.pulls(&first).into_iter().map(|pull| pull.key).collect();
    assert_eq!(found, [web(482)]);
    assert!(f.pulls(&second).is_empty());
    let next = f.to_read();
    let branches = next.repositories[0].branches.iter();
    let branches: Vec<&str> = branches.map(|branch| branch.branch.as_str()).collect();
    assert_eq!(
        branches,
        ["feature/limits", BRANCH],
        "the branch that was not listed comes first"
    );
}

#[test]
fn no_wait_is_longer_than_an_hour() {
    const HOUR_MS: u64 = 60 * 60 * 1000;
    let day_s = 24 * 60 * 60;
    let waited = |headers: &[(&str, String)]| {
        let f = Fixture::new();
        f.task_on(BRANCH);
        f.github
            .answer_with(&listing(BRANCH), "429 Too Many Requests", headers, "{}");
        f.refresh();
        let not_before = f.server_try().unwrap().not_before_ms.unwrap();
        not_before.saturating_sub(kanban_core::now_ms())
    };
    assert!(waited(&[("retry-after", day_s.to_string())]) <= HOUR_MS);
    let reset_s = kanban_core::now_ms() / 1000 + day_s;
    let spent = [
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", reset_s.to_string()),
    ];
    assert!(waited(&spent) <= HOUR_MS);

    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pull(&github_pull(482, BRANCH));
    let server = f.board.issue_servers().load().unwrap().github.unwrap().id;
    let now = kanban_core::now_ms();
    let tried = ServerTry {
        server,
        last_try: kanban_core::issues::IssueTry {
            ts_ms: now,
            problem: Some(IssueProblem::Unavailable),
        },
        not_before_ms: Some(now + 2 * 24 * HOUR_MS),
    };
    let found = kanban_core::pulls::PullsFound {
        server_tries: vec![tried],
        ..Default::default()
    };
    f.board.pull_copies().record(&found).unwrap();
    f.refresh();
    assert!(f.asked(PULL) > 0, "a wait saved for days ahead is no wait");
    assert!(f.pulls(&id)[0].values.is_some());
}

#[test]
fn a_repository_that_the_token_cannot_see_warns_on_the_github_row() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.add(&id, &web(482));

    assert!(!f.refresh());
    let tried = f.server_try().unwrap();
    assert_eq!(tried.last_try.problem, Some(IssueProblem::NoPermission));
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.last_try.unwrap().problem, Some(IssueProblem::NotFound));
}

#[test]
fn a_token_that_cannot_read_check_runs_reads_the_rest_and_warns() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pull(&github_pull(482, BRANCH));
    f.github.answer(
        RUNS,
        runs(vec![run(11, "build", "completed", Some("failure"))]),
    );
    f.refresh();
    assert_eq!(f.server_try().unwrap().last_try.problem, None);
    let before = f.pulls(&id).remove(0).values.unwrap();
    assert!(!before.checks_unreadable);
    assert_eq!(before.checks.len(), 1);

    let refused = r#"{"message": "Resource not accessible by personal access token"}"#;
    f.github.answer_with(RUNS, "403 Forbidden", &[], refused);
    f.github.answer(
        STATUS,
        json!({"state": "success", "statuses": [
            {"id": 21, "state": "success", "context": "ci/legacy", "target_url": null}]}),
    );
    f.github
        .answer(REVIEWS, json!([github_review(1, "lee", "APPROVED")]));
    f.refresh();
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.last_try.unwrap().problem, None);
    let values = pull.values.unwrap();
    assert!(values.checks_unreadable);
    let checks: Vec<(&str, CheckState)> = values
        .checks
        .iter()
        .map(|check| (check.name.as_str(), check.state))
        .collect();
    assert_eq!(checks, [("ci/legacy", CheckState::Passed)]);
    assert_eq!(values.reviewers[0].verdict, Verdict::Approved);
    assert_eq!(pull.statuses, [PullStatus::Approved]);
    let tried = f.server_try().unwrap();
    assert_eq!(tried.last_try.problem, Some(IssueProblem::NoPermission));

    f.github.answer(RUNS, runs(Vec::new()));
    f.refresh();
    assert!(!f.pulls(&id)[0].values.as_ref().unwrap().checks_unreadable);
    assert_eq!(f.server_try().unwrap().last_try.problem, None);
}

#[test]
fn a_refused_token_costs_one_request() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.add(&id, &web(482));
    f.github.answer_with(
        USER,
        "401 Unauthorized",
        &[],
        r#"{"message": "Bad credentials"}"#,
    );

    assert!(!f.refresh());
    assert_eq!(f.heads().len(), 1);
    let tried = f.server_try().unwrap();
    assert_eq!(tried.last_try.problem, Some(IssueProblem::TokenRefused));
    let pull = f.pulls(&id).remove(0);
    assert_eq!(
        pull.last_try.unwrap().problem,
        Some(IssueProblem::TokenRefused)
    );
}

#[test]
fn one_round_reads_gitea_and_github_for_one_board() {
    const API: &str = "/work/api/.git";
    let f = Fixture::new();
    let gitea = Gitea::default();
    let gitea_server = gitea.serve();
    let on_gitea = IssueServer::new(ServerAddress::parse(&gitea_server.address).unwrap());
    let store = f.board.issue_servers();
    store.connect(IssueSystem::Gitea, on_gitea).unwrap();
    gitea.answer(GITEA_CHECK, json!({"ok": true, "data": []}));
    let gitea_listing = |state: &str| {
        format!("/api/v1/repos/acme/web/pulls?state={state}&sort=recentupdate&limit=50&page=1")
    };
    gitea.answer(&gitea_listing("open"), json!([pull_json(482, BRANCH)]));
    gitea.answer(&gitea_listing("closed"), json!([]));
    gitea.answer(
        &format!("/api/v1/repos/acme/web/commits/{SHA}/status?limit=50"),
        statuses(&[]),
    );
    gitea.answer(
        "/api/v1/repos/acme/web/pulls/482/reviews?limit=50&page=1",
        json!([review(1, "lee", "Lee Park", "APPROVED")]),
    );

    let id = f.task_on(BRANCH);
    let api = GitInfo {
        repo_id: API.into(),
        worktree: "/work/api".into(),
        branch: Some("feature/limits".into()),
    };
    let task = ClaimTarget::Existing(id.clone());
    f.board.claim("claude:api", task, Some(&api), 2).unwrap();
    f.open_pull(&github_pull(7, "feature/limits"));
    let gitea_address = gitea_server.address.clone();
    let origin = |repo_id: &str| match repo_id {
        API => GitRemote::parse("https://github.com/acme/web.git"),
        _ => GitRemote::parse(&format!("{gitea_address}/acme/web.git")),
    };
    let to_read = f.to_read_all(origin);
    assert_eq!(to_read.len(), 2);

    assert!(!f.refresh_from(&to_read));
    let shown = f.pulls(&id).into_iter();
    let mut shown: Vec<_> = shown.map(|pull| (pull.key.host(), pull.statuses)).collect();
    shown.sort_by_key(|(host, _)| host.name());
    assert_eq!(
        shown,
        [
            (PullHost::GitHub, vec![PullStatus::WaitingForReview]),
            (PullHost::Gitea, vec![PullStatus::Approved]),
        ]
    );
    let servers = store.load().unwrap();
    let copies = f.board.pull_copies().load();
    for host in PullHost::ALL {
        let tried = copies.server_try(&servers, host).unwrap();
        assert_eq!(tried.last_try.problem, None, "{host:?}");
    }
    assert_eq!(f.asked(&listing("feature/limits")), 1);
    assert_eq!(
        f.asked(&listing(BRANCH)),
        0,
        "that branch's origin is on Gitea"
    );
}

#[test]
fn many_check_runs_and_reviews_are_read_from_the_pages_that_github_names() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pull(&github_pull(482, BRANCH));
    let page_of_runs = |page: u64, count: u64| {
        let from = (page - 1) * 100;
        let runs = (from..from + count)
            .map(|n| run(n + 1, &format!("job {n}"), "completed", Some("success")));
        json!({"total_count": 350, "check_runs": runs.collect::<Vec<_>>()})
    };
    let runs_page = |page: u64| RUNS.replace("&page=1", &format!("&page={page}"));
    for page in 1..=4 {
        f.github.answer(&runs_page(page), page_of_runs(page, 100));
    }
    let reviews_page = |page: u64| REVIEWS.replace("&page=1", &format!("&page={page}"));
    let comments = (1..=100)
        .map(|n| github_review(n, "ana", "COMMENTED"))
        .collect::<Vec<_>>();
    let link = |last: u64| {
        let url = |page: u64| {
            format!("<https://api.github.com/repositories/1/pulls/482/reviews?per_page=100&page={page}>")
        };
        vec![(
            "link",
            format!("{}; rel=\"next\", {}; rel=\"last\"", url(2), url(last)),
        )]
    };
    let comments_body = json!(comments).to_string();
    f.github
        .answer_with(&reviews_page(1), "200 OK", &link(4), &comments_body);
    f.github.answer(
        &reviews_page(3),
        json!([github_review(301, "lee", "APPROVED")]),
    );
    f.github.answer(
        &reviews_page(4),
        json!([github_review(302, "kim", "CHANGES_REQUESTED")]),
    );

    f.refresh();
    let values = f.pulls(&id).remove(0).values.unwrap();
    assert_eq!(values.checks.len(), 300, "three pages of check runs");
    assert_eq!(f.asked(&runs_page(4)), 0);
    let reviewers = values.reviewers.iter();
    let reviewers: Vec<_> = reviewers.map(|r| (r.name.as_str(), r.verdict)).collect();
    assert_eq!(
        reviewers,
        [
            ("lee", Verdict::Approved),
            ("kim", Verdict::ChangesRequested)
        ]
    );
    assert_eq!(f.asked(&reviews_page(2)), 0, "only the last two pages");
}
