use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use kanban_core::issues::{GitRemote, IssueServer, ServerAddress};
use kanban_core::pulls::{CheckState, PullsToRead};
use kanban_core::{
    ClaimTarget, GitInfo, IssueProblem, IssueSystem, Kanban, NoGit, PullHost, PullKey, PullState,
    PullStatus, TaskCommand, TaskPull,
};
use serde_json::{json, Value};

use crate::connection::tests::server::{respond, Server};
use crate::connection::Issues;
use crate::refresh::RefreshGate;
use crate::token::{Token, TokenError, TokenStore};

const REPO: &str = "/work/web/.git";
const BRANCH: &str = "fix/AUTH-123-redirect";
const SHA: &str = "a1b2c3d4e5f6";

#[derive(Clone, Default)]
struct Tokens;

impl TokenStore for Tokens {
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError> {
        Ok(Some(
            Token::parse(&format!("fake-token-of-{}", server.id)).unwrap(),
        ))
    }

    fn write(&self, _: &IssueServer, _: &Token) -> Result<(), TokenError> {
        unreachable!("a refresh saves no token")
    }

    fn delete(&self, _: &IssueServer) -> Result<(), TokenError> {
        unreachable!("a refresh deletes no token")
    }
}

/// A body and the number of items in all pages, for each path
type Answers = HashMap<String, (String, Option<u64>)>;

/// A Gitea server whose answers a test can change between rounds
#[derive(Clone, Default)]
struct Gitea(Arc<Mutex<Answers>>);

impl Gitea {
    fn answer(&self, path: &str, body: Value) {
        self.answer_counted(path, body, None);
    }

    fn answer_counted(&self, path: &str, body: Value, count: Option<u64>) {
        let mut answers = self.0.lock().unwrap();
        answers.insert(path.to_owned(), (body.to_string(), count));
    }

    fn refuse(&self, path: &str, status: &str) {
        let mut answers = self.0.lock().unwrap();
        answers.insert(path.to_owned(), (format!("status {status}"), None));
    }

    fn serve(&self) -> Server {
        let answers = self.0.clone();
        Server::new(move |path, stream| {
            let answer = answers.lock().unwrap().get(path).cloned();
            match answer {
                Some((status, _)) if status.starts_with("status ") => {
                    respond(stream, &status["status ".len()..], "{}");
                }
                Some((body, Some(count))) => counted(stream, &body, count),
                Some((body, None)) => respond(stream, "200 OK", &body),
                None => respond(stream, "404 Not Found", r#"{"message": "not found"}"#),
            }
        })
    }
}

fn counted(stream: &mut TcpStream, body: &str, count: u64) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nX-Total-Count: {count}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
}

const CHECK: &str = "/api/v1/repos/search?limit=1";

fn listing(state: &str, page: u64) -> String {
    format!("/api/v1/repos/acme/web/pulls?state={state}&sort=recentupdate&limit=50&page={page}")
}

fn status_path(sha: &str) -> String {
    format!("/api/v1/repos/acme/web/commits/{sha}/status?limit=50")
}

fn reviews_path(number: u64, page: u64) -> String {
    format!("/api/v1/repos/acme/web/pulls/{number}/reviews?limit=50&page={page}")
}

fn pull_json(number: u64, branch: &str) -> Value {
    json!({
        "number": number,
        "title": "Keep the query string on the login redirect",
        "state": "open",
        "draft": false,
        "mergeable": true,
        "merged": false,
        "base": {"label": "main", "ref": "main", "sha": "f0f0f0f0", "repo_id": 1,
            "repo": {"full_name": "acme/web"}},
        "head": {"label": branch, "ref": branch, "sha": SHA, "repo_id": 1,
            "repo": {"full_name": "acme/web"}},
        "requested_reviewers": [{"login": "kim", "full_name": ""}],
        "requested_reviewers_teams": [{"name": "web-owners"}],
        "updated_at": "2026-12-01T10:00:00+08:00",
    })
}

fn statuses(states: &[(&str, &str, u64)]) -> Value {
    let statuses = states.iter().map(|(context, state, id)| {
        json!({"id": id, "status": state, "context": context,
            "target_url": format!("https://git.acme.test/acme/web/actions/runs/{id}")})
    });
    json!({"state": "failure", "sha": SHA, "statuses": statuses.collect::<Vec<_>>()})
}

fn review(id: u64, login: &str, name: &str, state: &str) -> Value {
    json!({"id": id, "user": {"login": login, "full_name": name}, "state": state, "dismissed": false})
}

fn merged(pull: &mut Value) {
    pull["state"] = "closed".into();
    pull["merged"] = true.into();
    pull["mergeable"] = false.into();
    pull["merged_at"] = "2026-12-02T10:00:00+08:00".into();
    pull["closed_at"] = "2026-12-02T10:00:00+08:00".into();
}

struct Fixture {
    _dir: tempfile::TempDir,
    board: Kanban,
    gitea: Gitea,
    server: Server,
    gate: RefreshGate,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let gitea = Gitea::default();
        let server = gitea.serve();
        let board = Kanban::open(dir.path());
        let connected = IssueServer::new(ServerAddress::parse(&server.address).unwrap());
        board
            .issue_servers()
            .connect(IssueSystem::Gitea, connected)
            .unwrap();
        gitea.answer(CHECK, json!({"ok": true, "data": []}));
        Self {
            _dir: dir,
            board,
            gitea,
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

    fn to_read(&self) -> PullsToRead {
        let logs = self.board.read_board_logs().unwrap();
        let snapshot = self
            .board
            .project_board(&logs, kanban_core::now_ms(), &NoGit, &|_| false);
        let servers = self.board.issue_servers().load().unwrap();
        let copies = self.board.pull_copies().load();
        let address = self.server.address.clone();
        let origin = |_: &str| GitRemote::parse(&format!("{address}/acme/web.git"));
        let to_read = logs.pulls_to_read(&snapshot, &copies, &servers, true, origin);
        let gitea = to_read
            .into_iter()
            .find(|to_read| to_read.host == PullHost::Gitea);
        gitea.unwrap()
    }

    fn refresh(&self) -> bool {
        self.refresh_from(&self.to_read())
    }

    fn refresh_from(&self, to_read: &PullsToRead) -> bool {
        let issues = Issues::new(self.board.issue_servers(), Tokens);
        let copies = self.board.pull_copies();
        let to_read = std::slice::from_ref(to_read);
        issues.refresh_pulls(to_read, &copies, &self.gate).unwrap()
    }

    fn pulls(&self, id: &str) -> Vec<TaskPull> {
        let detail = self.board.task_detail(id, kanban_core::now_ms()).unwrap();
        detail.task.pulls
    }

    fn paths(&self) -> Vec<String> {
        let requests = self.server.requests().into_iter();
        let paths = requests.map(|head| head.split(' ').nth(1).unwrap().to_owned());
        paths.collect()
    }

    fn asked(&self, path: &str) -> usize {
        self.paths().iter().filter(|asked| *asked == path).count()
    }

    fn open_pulls(&self, pulls: Vec<Value>) {
        self.gitea
            .answer_counted(&listing("open", 1), json!(pulls), Some(pulls.len() as u64));
        self.gitea.answer(&listing("closed", 1), json!([]));
    }
}

fn web(number: u64) -> PullKey {
    PullKey::gitea("acme/web", number).unwrap()
}

#[test]
fn a_round_finds_the_pull_request_of_a_task_branch_with_its_checks_and_reviews() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let mut fork = pull_json(490, BRANCH);
    fork["head"]["repo_id"] = 7.into();
    f.open_pulls(vec![
        pull_json(482, BRANCH),
        pull_json(483, "feature/other"),
        fork,
    ]);
    f.gitea.answer(
        &status_path(SHA),
        statuses(&[
            ("build / unit-tests (pull_request)", "failure", 11),
            ("e2e / login", "pending", 12),
            ("lint", "success", 13),
            ("docs", "warning", 14),
            ("future", "unknown-state", 15),
        ]),
    );
    f.gitea.answer_counted(
        &reviews_path(482, 1),
        json!([
            review(1, "lee", "Lee Park", "REQUEST_CHANGES"),
            review(2, "kim", "", "COMMENT"),
            review(3, "sam", "Sam Ortiz", "REQUEST_REVIEW")
        ]),
        Some(3),
    );

    assert!(!f.refresh());
    let pulls = f.pulls(&id);
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    let pull = &pulls[0];
    assert_eq!(pull.shown_key, "acme/web#482");
    assert_eq!(
        pull.statuses,
        [
            PullStatus::ChecksFailed,
            PullStatus::ChangesRequested,
            PullStatus::ChecksRunning
        ]
    );
    let values = pull.values.as_ref().unwrap();
    assert_eq!(
        values.url,
        format!("{}/acme/web/pulls/482", f.server.address)
    );
    assert_eq!(
        (values.source_branch.as_str(), values.target_branch.as_str()),
        (BRANCH, "main")
    );
    let checks: Vec<_> = values
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    assert_eq!(
        checks,
        [
            ("build / unit-tests (pull_request)", CheckState::Failed),
            ("e2e / login", CheckState::Running),
            ("lint", CheckState::Passed),
            ("docs", CheckState::Passed),
        ]
    );
    let reviewers: Vec<_> = values
        .reviewers
        .iter()
        .map(|r| (r.name.as_str(), r.verdict))
        .collect();
    use kanban_core::pulls::Verdict;
    assert_eq!(
        reviewers,
        [
            ("Lee Park", Verdict::ChangesRequested),
            ("Sam Ortiz", Verdict::Waiting),
            ("web-owners", Verdict::Waiting)
        ],
        "Gitea names kim among the requested reviewers because kim commented"
    );
    assert_eq!(f.asked(CHECK), 1);
    assert_eq!(
        f.asked("/api/v1/repos/acme/web/pulls/490"),
        0,
        "a fork is not read"
    );
    assert_eq!(
        f.asked(&reviews_path(483, 1)),
        0,
        "another branch is not read"
    );
}

#[test]
fn a_token_without_the_repository_permission_costs_one_request_and_keeps_the_values() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!([]), Some(0));
    f.refresh();
    let before = f.pulls(&id)[0].values.clone().unwrap();
    let asked = f.paths().len();

    f.gitea.refuse(CHECK, "403 Forbidden");
    assert!(!f.refresh());
    assert_eq!(f.paths().len(), asked + 1);
    let servers = f.board.issue_servers().load().unwrap();
    let copies = f.board.pull_copies().load();
    let last = copies.server_try(&servers, PullHost::Gitea).unwrap();
    assert_eq!(last.last_try.problem, Some(IssueProblem::NoPermission));
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.values.unwrap(), before);
    assert_eq!(
        pull.last_try.unwrap().problem,
        Some(IssueProblem::NoPermission)
    );

    f.gitea
        .answer("/api/v1/repos/issues/search?limit=1", json!([]));
    let issues = Issues::new(f.board.issue_servers(), Tokens);
    let gitea = issues.open(IssueSystem::Gitea).unwrap();
    gitea.check().expect("the token still reads issues");
}

#[test]
fn a_server_that_does_not_answer_leaves_the_pull_requests_as_they_were() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!([]), Some(0));
    f.refresh();
    let before = f.pulls(&id).remove(0);

    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let gone = IssueServer {
        address: ServerAddress::parse(&address).unwrap(),
        ..f.board.issue_servers().load().unwrap().gitea.unwrap()
    };
    f.board
        .issue_servers()
        .connect(IssueSystem::Gitea, gone)
        .unwrap();
    assert!(f.refresh(), "no answer");
    let servers = f.board.issue_servers().load().unwrap();
    let copies = f.board.pull_copies().load();
    let last = copies.server_try(&servers, PullHost::Gitea).unwrap();
    assert_eq!(last.last_try.problem, Some(IssueProblem::NoAnswer));
    assert_eq!(f.pulls(&id).remove(0), before);
}

#[test]
fn a_merged_pull_request_is_read_once_more_and_then_no_more() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea
        .answer(&status_path(SHA), statuses(&[("build", "success", 1)]));
    f.gitea.answer_counted(
        &reviews_path(482, 1),
        json!([review(3, "lee", "Lee Park", "APPROVED")]),
        Some(1),
    );
    f.refresh();
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::Approved]);

    let mut closed = pull_json(482, BRANCH);
    merged(&mut closed);
    f.gitea
        .answer_counted(&listing("open", 1), json!([]), Some(0));
    f.gitea.answer("/api/v1/repos/acme/web/pulls/482", closed);
    f.refresh();
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::Merged]);
    assert_eq!(
        f.asked("/api/v1/repos/acme/web/pulls/482"),
        1,
        "not in a listing"
    );
    let reviews = f.asked(&reviews_path(482, 1));

    f.refresh();
    assert_eq!(
        f.asked(&reviews_path(482, 1)),
        reviews,
        "a merged one is final"
    );
    assert_eq!(f.asked("/api/v1/repos/acme/web/pulls/482"), 1);
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::Merged]);
}

#[test]
fn a_pull_request_that_was_opened_and_merged_between_rounds_is_found_among_the_closed() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let mut closed = pull_json(482, BRANCH);
    merged(&mut closed);
    closed["head"]["ref"] = "refs/pull/482/head".into();
    f.gitea
        .answer_counted(&listing("open", 1), json!([]), Some(0));
    f.gitea.answer(&listing("closed", 1), json!([closed]));
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!([]), Some(0));
    f.refresh();
    let pull = f.pulls(&id).remove(0);
    assert_eq!(pull.statuses, [PullStatus::Merged]);
    let values = pull.values.unwrap();
    assert_eq!(
        values.source_branch, BRANCH,
        "Gitea names the deleted branch in label only"
    );
    assert_eq!(
        values.closed_ms,
        Some(1_796_176_800_000),
        "2026-12-02T10:00:00+08:00"
    );
}

#[test]
fn the_open_listing_goes_on_while_the_count_says_there_are_more() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let others: Vec<_> = (1..=50).map(|n| pull_json(n, "feature/other")).collect();
    f.gitea
        .answer_counted(&listing("open", 1), json!(others), Some(51));
    f.gitea.answer_counted(
        &listing("open", 2),
        json!([pull_json(482, BRANCH)]),
        Some(51),
    );
    f.gitea.answer(&listing("closed", 1), json!([]));
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!([]), Some(0));
    f.refresh();
    assert_eq!(f.pulls(&id)[0].shown_key, "acme/web#482");
    assert_eq!(f.asked(&listing("open", 3)), 0);
}

#[test]
fn the_latest_review_of_each_reviewer_decides_and_the_last_pages_are_read() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    let early: Vec<_> = (1..=50)
        .map(|n| review(n, "old", "Old Reviewer", "APPROVED"))
        .collect();
    let middle: Vec<_> = (51..=100)
        .map(|n| review(n, "kim", "Kim Wu", "COMMENT"))
        .collect();
    let mut last = vec![
        review(101, "lee", "Lee Park", "REQUEST_CHANGES"),
        review(102, "lee", "Lee Park", "APPROVED"),
        review(103, "kim", "Kim Wu", "REQUEST_CHANGES"),
        review(104, "kim", "Kim Wu", "REQUEST_REVIEW"),
        review(105, "ana", "Ana Ruiz", "REQUEST_CHANGES"),
    ];
    last[4]["dismissed"] = true.into();
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!(early), Some(155));
    f.gitea
        .answer_counted(&reviews_path(482, 2), json!(middle), Some(155));
    f.gitea
        .answer_counted(&reviews_path(482, 3), json!([]), Some(155));
    f.gitea
        .answer_counted(&reviews_path(482, 4), json!(last), Some(155));
    f.refresh();
    let values = f.pulls(&id).remove(0).values.unwrap();
    use kanban_core::pulls::Verdict;
    let reviewers: Vec<_> = values
        .reviewers
        .iter()
        .map(|r| (r.name.as_str(), r.verdict))
        .collect();
    assert_eq!(
        reviewers,
        [
            ("Lee Park", Verdict::Approved),
            ("Kim Wu", Verdict::Waiting),
            ("web-owners", Verdict::Waiting)
        ]
    );
    assert_eq!(f.asked(&reviews_path(482, 2)), 0, "only the last two pages");
}

#[test]
fn a_pull_request_added_by_hand_is_read_by_its_number_and_a_hidden_one_is_not_read() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let fork = PullKey::gitea("dana/web", 12).unwrap();
    let hidden = web(482);
    f.board
        .task_op(TaskCommand::AddPull(&fork), &id, None, "user", 2)
        .unwrap();
    f.board
        .task_op(TaskCommand::DeclinePull(&hidden), &id, None, "user", 3)
        .unwrap();
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    let mut from_fork = pull_json(12, "fix-redirect");
    from_fork["base"]["repo"]["full_name"] = "dana/web".into();
    from_fork["head"]["repo_id"] = 9.into();
    f.gitea.answer("/api/v1/repos/dana/web/pulls/12", from_fork);
    f.gitea.answer(
        &format!("/api/v1/repos/dana/web/commits/{SHA}/status?limit=50"),
        statuses(&[]),
    );
    f.gitea.answer_counted(
        "/api/v1/repos/dana/web/pulls/12/reviews?limit=50&page=1",
        json!([]),
        Some(0),
    );
    f.refresh();
    let pulls = f.pulls(&id);
    assert_eq!(
        pulls
            .iter()
            .map(|p| p.shown_key.as_str())
            .collect::<Vec<_>>(),
        ["dana/web#12"]
    );
    let values = pulls[0].values.as_ref().unwrap();
    assert!(values.from_fork && pulls[0].added);
    assert_eq!(values.state, PullState::Open);
    assert_eq!(f.asked(&reviews_path(482, 1)), 0);
}

#[test]
fn a_problem_of_one_pull_request_is_its_own() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let gone = PullKey::gitea("acme/web", 9).unwrap();
    f.board
        .task_op(TaskCommand::AddPull(&gone), &id, None, "user", 2)
        .unwrap();
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!([]), Some(0));
    f.refresh();
    let pulls = f.pulls(&id);
    let problems: Vec<_> = pulls
        .iter()
        .map(|p| (p.shown_key.as_str(), p.last_try.unwrap().problem))
        .collect();
    assert_eq!(
        problems,
        [
            ("acme/web#482", None),
            ("acme/web#9", Some(IssueProblem::NotFound))
        ]
    );
}

#[test]
fn a_round_with_nothing_to_read_asks_nothing() {
    let f = Fixture::new();
    f.task_on("main");
    let to_read = f.to_read();
    assert!(to_read.repositories.is_empty() && to_read.pulls.is_empty());
    assert!(!f.refresh_from(&to_read));
    assert_eq!(f.paths(), Vec::<String>::new());
}

#[test]
fn a_second_page_of_reviews_costs_one_request() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    let first: Vec<_> = (1..=50)
        .map(|n| review(n, "lee", "Lee Park", "REQUEST_CHANGES"))
        .collect();
    let second = vec![review(51, "lee", "Lee Park", "APPROVED")];
    f.gitea
        .answer_counted(&reviews_path(482, 1), json!(first), Some(51));
    f.gitea
        .answer_counted(&reviews_path(482, 2), json!(second), Some(51));
    f.refresh();
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::Approved]);
    assert_eq!(f.asked(&reviews_path(482, 1)), 1);
    assert_eq!(f.asked(&reviews_path(482, 2)), 1);
}

#[test]
fn a_page_of_reviews_holds_what_the_server_puts_on_it() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    let page = |ids: std::ops::RangeInclusive<u64>, state: &str| {
        let reviews = ids.map(|n| review(n, "lee", "Lee Park", state));
        json!(reviews.collect::<Vec<_>>())
    };
    f.gitea
        .answer_counted(&reviews_path(482, 1), page(1..=30, "APPROVED"), Some(61));
    f.gitea
        .answer_counted(&reviews_path(482, 2), page(31..=60, "APPROVED"), Some(61));
    f.gitea.answer_counted(
        &reviews_path(482, 3),
        page(61..=61, "REQUEST_CHANGES"),
        Some(61),
    );
    f.refresh();
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::ChangesRequested]);
    assert_eq!(f.asked(&reviews_path(482, 3)), 1);
}

#[test]
fn the_order_of_the_server_decides_which_review_is_the_latest() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.open_pulls(vec![pull_json(482, BRANCH)]);
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    f.gitea.answer_counted(
        &reviews_path(482, 1),
        json!([
            review(20, "lee", "Lee Park", "APPROVED"),
            review(15, "lee", "Lee Park", "REQUEST_CHANGES")
        ]),
        Some(2),
    );
    f.refresh();
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::ChangesRequested]);
}

#[test]
fn a_round_reads_a_bounded_number_of_pull_requests_and_the_new_ones_first() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let many = kanban_core::pulls::PULLS_PER_ROUND as u64 + 5;
    f.open_pulls((1..=many).map(|n| pull_json(n, BRANCH)).collect());
    f.gitea.answer(&status_path(SHA), statuses(&[]));
    for n in 1..=many {
        f.gitea
            .answer_counted(&reviews_path(n, 1), json!([]), Some(0));
    }
    let read = |f: &Fixture| {
        let pulls = f.pulls(&id).into_iter();
        pulls.filter(|pull| pull.values.is_some()).count()
    };
    f.refresh();
    assert_eq!(read(&f), kanban_core::pulls::PULLS_PER_ROUND);
    f.refresh();
    assert_eq!(read(&f), many as usize, "those left come first");
    assert_eq!(
        f.asked(&status_path(SHA)),
        2 * kanban_core::pulls::PULLS_PER_ROUND
    );
}

#[test]
fn a_closed_pull_request_added_by_hand_is_read_again_after_an_hour() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let fork = PullKey::gitea("dana/web", 12).unwrap();
    f.board
        .task_op(TaskCommand::AddPull(&fork), &id, None, "user", 2)
        .unwrap();
    let mut closed = pull_json(12, "fix-redirect");
    closed["base"]["repo"]["full_name"] = "dana/web".into();
    closed["head"]["repo_id"] = 9.into();
    closed["state"] = "closed".into();
    closed["closed_at"] = "2026-12-02T10:00:00+08:00".into();
    f.gitea
        .answer("/api/v1/repos/dana/web/pulls/12", closed.clone());
    f.gitea.answer(
        &format!("/api/v1/repos/dana/web/commits/{SHA}/status?limit=50"),
        statuses(&[]),
    );
    f.gitea.answer_counted(
        "/api/v1/repos/dana/web/pulls/12/reviews?limit=50&page=1",
        json!([]),
        Some(0),
    );
    let only_the_fork = |f: &Fixture| PullsToRead {
        repositories: Vec::new(),
        ..f.to_read()
    };
    f.refresh_from(&only_the_fork(&f));
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::Closed]);
    assert_eq!(only_the_fork(&f).pulls, [], "closed a moment ago");

    let an_hour_later = kanban_core::now_ms() + 60 * 60 * 1000;
    let logs = f.board.read_board_logs().unwrap();
    let snapshot = f
        .board
        .project_board(&logs, an_hour_later, &NoGit, &|_| false);
    let servers = f.board.issue_servers().load().unwrap();
    let copies = f.board.pull_copies().load();
    let later = logs
        .pulls_to_read(&snapshot, &copies, &servers, true, |_| None)
        .remove(0);
    assert_eq!(later.pulls, [fork]);

    closed["state"] = "open".into();
    f.gitea.answer("/api/v1/repos/dana/web/pulls/12", closed);
    f.refresh_from(&later);
    assert_eq!(f.pulls(&id)[0].statuses, [PullStatus::WaitingForReview]);
}
mod github;
