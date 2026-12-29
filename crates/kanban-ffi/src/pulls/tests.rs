use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use kanban_core::issues::{IssueServer as SavedServer, IssueSystem, ServerAddress, ServerSystem};
use kanban_core::pulls::{BranchListing, PullCheck as SavedCheck, PullReviewer as SavedReviewer};
use kanban_core::pulls::{CheckState as SavedCheckState, PullsFound, Verdict as SavedVerdict};
use kanban_core::{now_ms, ClaimTarget, GitInfo, Kanban, PullKey, PullState as SavedState};
use kanban_issues::{Token, TokenError, TokenStore};

use super::*;
use crate::{
    Board, BoardError, BoardIssue, BoardNotification, BoardObserver, BoardSnapshot, KeptByPull,
    ObserverError,
};

struct Keychain(Mutex<usize>);

impl Keychain {
    fn reads(&self) -> usize {
        *self.0.lock().unwrap()
    }
}

impl TokenStore for Keychain {
    fn read(&self, server: &SavedServer) -> Result<Option<Token>, TokenError> {
        *self.0.lock().unwrap() += 1;
        let text = format!("fake-token-of-{}", server.id);
        Ok(Some(Token::parse(&text).unwrap()))
    }

    fn write(&self, _: &SavedServer, _: &Token) -> Result<(), TokenError> {
        unreachable!()
    }

    fn delete(&self, _: &SavedServer) -> Result<(), TokenError> {
        unreachable!()
    }
}

struct Gitea {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Gitea {
    fn answering(status: &'static str) -> Self {
        let body = r#"{"message": "token does not have at least one of required scope(s)"}"#;
        Self::new(move |_| Some((status, body.to_owned())))
    }

    /// None closes the connection without an answer.
    fn new(answer: impl Fn(&str) -> Option<(&'static str, String)> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let paths = requests.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut head, mut byte) = (Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                paths.lock().unwrap().push(path.clone());
                let Some((status, body)) = answer(&path) else {
                    continue;
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        Self { address, requests }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

struct Changes(Mutex<mpsc::Sender<(u64, BoardSnapshot)>>);

impl BoardObserver for Changes {
    fn on_change(&self, revision: u64, snapshot: BoardSnapshot) -> Result<(), ObserverError> {
        let _ = self.0.lock().unwrap().send((revision, snapshot));
        Ok(())
    }

    fn on_notification(&self, _: BoardNotification) -> Result<(), ObserverError> {
        Ok(())
    }

    fn on_error(&self, issue: BoardIssue) -> Result<(), ObserverError> {
        panic!("{issue:?}")
    }
}

const ADDRESS: &str = "https://git.acme.test";

fn board(dir: &Path) -> (Board, Arc<Keychain>) {
    let keychain = Arc::new(Keychain(Mutex::new(0)));
    let board = Board::with(Kanban::open(dir), true, keychain.clone());
    (board, keychain)
}

fn connect(dir: &Path, address: &str) -> String {
    let server = SavedServer::new(ServerAddress::parse(address).unwrap());
    let id = server.id.clone();
    let servers = Kanban::open(dir).issue_servers();
    servers.connect(IssueSystem::Gitea, server).unwrap();
    id
}

fn key() -> PullKey {
    PullKey::gitea("acme/web", 482).unwrap()
}

fn values(read_ms: u64) -> kanban_core::PullValues {
    let check = |name: &str, state, url: &str| SavedCheck {
        name: name.into(),
        state,
        url: Some(url.into()),
        id: 3,
        seen_ms: 0,
    };
    kanban_core::PullValues {
        key: key(),
        title: "Keep the query string on the login redirect".into(),
        url: format!("{ADDRESS}/acme/web/pulls/482"),
        state: SavedState::Open,
        draft: false,
        source_branch: "fix/AUTH-123-redirect".into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: true,
        head_sha: "a1".into(),
        checks: vec![
            check(
                "build / unit-tests",
                SavedCheckState::Failed,
                "https://ci.acme.test/1",
            ),
            check("lint", SavedCheckState::Passed, "javascript:alert(1)"),
        ],
        checks_unreadable: false,
        reviewers: vec![
            SavedReviewer {
                name: "Lee Park".into(),
                verdict: SavedVerdict::ChangesRequested,
                review: Some(7),
                seen_ms: 0,
            },
            SavedReviewer {
                name: "Sam Ortiz".into(),
                verdict: SavedVerdict::Waiting,
                review: None,
                seen_ms: 0,
            },
        ],
        closed_ms: None,
        read_ms,
    }
}

fn record(dir: &Path, found: PullsFound) {
    Kanban::open(dir).pull_copies().record(&found).unwrap();
}

fn read(dir: &Path, read_ms: u64) {
    let pulls = vec![(key(), Ok(values(read_ms)))];
    record(
        dir,
        PullsFound {
            pulls,
            ..PullsFound::default()
        },
    );
}

fn pulls_of(board: &Board, id: &str) -> Vec<TaskPull> {
    let detail = board.task_detail(id.into()).unwrap();
    let mut tasks = board.snapshot().unwrap().tasks.into_iter();
    let on_board = tasks.find(|task| task.id == id).unwrap().pulls;
    assert_eq!(detail.task.pulls, on_board);
    on_board
}

#[test]
fn a_pull_request_added_by_its_address_shows_with_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (board, keychain) = board(dir.path());
    let id = board
        .create_task("Fix the login redirect".into(), None)
        .unwrap();
    let address = format!("{ADDRESS}/acme/web/pulls/482");
    let error = board.add_pull(id.clone(), address.clone()).unwrap_err();
    let not_connected = "Kanban isn’t connected to Gitea or GitHub.";
    assert_eq!(
        error,
        BoardError::Invalid {
            message: not_connected.into()
        }
    );

    connect(dir.path(), ADDRESS);
    let not_a_pull = format!("{ADDRESS}/acme/web/issues/482");
    let message = "That isn’t the address of a pull request on git.acme.test.";
    let invalid = BoardError::Invalid {
        message: message.into(),
    };
    let added = board.add_pull(id.clone(), not_a_pull);
    assert_eq!(added.unwrap_err(), invalid);
    let added = board.add_pull(id.clone(), format!(" {address}#top "));
    assert_eq!(added.unwrap(), "gitea:acme/web#482");
    let [pull] = &pulls_of(&board, &id)[..] else {
        panic!("one pull request")
    };
    assert_eq!(
        (&*pull.key, pull.number, pull.added_by_hand),
        ("acme/web#482", 482, true)
    );
    assert_eq!((pull.values.as_ref(), pull.last_try), (None, None));
    assert!(pull.statuses.is_empty(), "not read yet");
    assert_eq!(
        pull.url.as_deref(),
        Some("https://git.acme.test/acme/web/pulls/482")
    );
    assert_eq!(pull.host.as_deref(), Some("git.acme.test"));

    read(dir.path(), 1_000);
    let pull = pulls_of(&board, &id).remove(0);
    let statuses = [
        PullStatus::ChecksFailed,
        PullStatus::ChangesRequested,
        PullStatus::Conflicts,
    ];
    assert_eq!(pull.statuses, statuses);
    assert_eq!(pull.since_ms, Some(1_000));
    let values = pull.values.unwrap();
    assert_eq!(values.state, PullState::Open);
    let checks: Vec<_> = values
        .checks
        .iter()
        .map(|check| (&*check.name, check.state, check.url.as_deref()))
        .collect();
    assert_eq!(
        checks,
        [
            (
                "build / unit-tests",
                CheckState::Failed,
                Some("https://ci.acme.test/1")
            ),
            ("lint", CheckState::Passed, None),
        ],
        "only a web address opens"
    );
    let reviewers: Vec<_> = values
        .reviewers
        .iter()
        .map(|r| (&*r.name, r.verdict))
        .collect();
    assert_eq!(
        reviewers,
        [
            ("Lee Park", Verdict::ChangesRequested),
            ("Sam Ortiz", Verdict::Waiting)
        ]
    );
    assert_eq!(keychain.reads(), 0, "the board asks no server");

    board
        .decline_pull(id.clone(), "gitea:acme/web#482".into())
        .unwrap();
    assert!(pulls_of(&board, &id).is_empty());
    let unknown = board.decline_pull(id.clone(), "gitea:acme/web#1".into());
    assert!(matches!(unknown, Err(BoardError::NotFound { .. })));
}

const REPO: &str = "/work/web/.git";

fn task_on(dir: &Path, branch: &str) -> String {
    let git = GitInfo {
        repo_id: REPO.into(),
        worktree: "/work/web".into(),
        branch: Some(branch.into()),
    };
    let task = ClaimTarget::New("Fix login".into());
    Kanban::open(dir)
        .claim(&format!("codex:{branch}"), task, Some(&git), 1)
        .unwrap()
}

#[test]
fn the_setting_hides_what_a_branch_found_and_keeps_what_was_added() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    let server = connect(dir.path(), ADDRESS);
    let id = task_on(dir.path(), "fix/AUTH-123-redirect");
    let listing = BranchListing {
        repo_id: REPO.into(),
        branch: "fix/AUTH-123-redirect".into(),
        server: server.clone(),
        pulls: vec![key()],
        listed_ms: 1_000,
        tasks: Vec::new(),
    };
    let mut branch_tasks = std::collections::HashMap::new();
    branch_tasks.insert((REPO.to_owned(), listing.branch.clone()), vec![id.clone()]);
    record(
        dir.path(),
        PullsFound {
            pulls: vec![(key(), Ok(values(now_ms())))],
            branches: vec![listing],
            branch_tasks,
            ..PullsFound::default()
        },
    );
    let found = pulls_of(&board, &id);
    assert_eq!(found.len(), 1);
    assert!(!found[0].added_by_hand);
    assert!(board.snapshot().unwrap().reads_pulls);

    let connections = board.issue_connections();
    assert!(connections.pulls_from_branches().unwrap());
    connections.set_pulls_from_branches(false).unwrap();
    assert!(!connections.pulls_from_branches().unwrap());
    assert!(pulls_of(&board, &id).is_empty());
    assert!(
        !board.snapshot().unwrap().reads_pulls,
        "nothing to list or read"
    );

    let address = format!("{ADDRESS}/acme/web/pulls/482");
    board.add_pull(id.clone(), address).unwrap();
    assert!(
        pulls_of(&board, &id)[0].added_by_hand,
        "added by hand still shows"
    );
    connections.set_pulls_from_branches(true).unwrap();
    let text = std::fs::read_to_string(dir.path().join("issue-servers.json")).unwrap();
    assert!(!text.contains("pulls_from_branches"), "on is the default");
}

#[test]
fn a_round_with_nothing_to_read_asks_neither_the_keychain_nor_a_server() {
    let dir = tempfile::tempdir().unwrap();
    let (board, keychain) = board(dir.path());
    let gitea = Gitea::answering("200 OK");
    board.create_task("Fix login".into(), None).unwrap();
    for which in [PullsToRefresh::All, PullsToRefresh::Unanswered] {
        assert!(!board.refresh_pulls(which.clone()).unwrap());
    }
    connect(dir.path(), &gitea.address);
    assert!(!board.snapshot().unwrap().reads_pulls);
    assert!(!board.refresh_pulls(PullsToRefresh::All).unwrap());
    assert_eq!((keychain.reads(), gitea.requests().len()), (0, 0));
}

#[test]
fn a_done_task_says_which_pull_request_keeps_it_and_when_that_was_last_read() {
    use kanban_core::{FailedRead, IssueProblem as SavedProblem};

    let dir = tempfile::tempdir().unwrap();
    let (board, keychain) = board(dir.path());
    connect(dir.path(), ADDRESS);
    let id = board.create_task("Fix login".into(), None).unwrap();
    board
        .add_pull(id.clone(), format!("{ADDRESS}/acme/web/pulls/482"))
        .unwrap();
    board.mark_done(id.clone(), Vec::new()).unwrap();
    let kept = || {
        let snapshot = board.snapshot().unwrap();
        let task = snapshot.tasks.into_iter().find(|task| task.id == id);
        (task.unwrap().kept_by_pull, snapshot.reads_pulls)
    };
    let kept_by = |stale_read_ms| {
        let kept = KeptByPull {
            number: 482,
            stale_read_ms,
        };
        (Some(kept), true)
    };
    assert_eq!(kept(), kept_by(None), "never read");

    let read_ms = now_ms() - 3 * kanban_core::DAY_MS;
    read(dir.path(), read_ms);
    assert_eq!(kept(), kept_by(None));
    let failed = |problem| {
        let failed = FailedRead {
            ts_ms: now_ms(),
            problem,
        };
        let found = PullsFound {
            pulls: vec![(key(), Err(failed))],
            ..PullsFound::default()
        };
        record(dir.path(), found);
    };
    failed(SavedProblem::NoAnswer);
    assert_eq!(kept(), kept_by(Some(read_ms)));
    failed(SavedProblem::NotFound);
    assert_eq!(kept(), (None, false), "nothing more to read for it");
    assert_eq!(keychain.reads(), 0);
}

fn connect_github(dir: &Path) -> String {
    let server = SavedServer::new(ServerAddress::github());
    let id = server.id.clone();
    let servers = Kanban::open(dir).issue_servers();
    servers.connect(ServerSystem::GitHub, server).unwrap();
    id
}

#[test]
fn a_github_pull_request_is_added_by_its_address_and_told_from_a_gitea_one() {
    let dir = tempfile::tempdir().unwrap();
    let (board, keychain) = board(dir.path());
    let id = board.create_task("Rate limits".into(), None).unwrap();
    let on_github = "https://github.com/acme/web/pull/482/files?w=1";
    connect(dir.path(), ADDRESS);
    let invalid = |message: &str| BoardError::Invalid {
        message: message.into(),
    };
    let added = board.add_pull(id.clone(), on_github.into());
    let only_gitea = "That isn’t the address of a pull request on git.acme.test.";
    assert_eq!(added.unwrap_err(), invalid(only_gitea));

    connect_github(dir.path());
    let added = board.add_pull(id.clone(), "https://github.com/acme/web/issues/482".into());
    let both = "That isn’t the address of a pull request on git.acme.test or github.com.";
    assert_eq!(added.unwrap_err(), invalid(both));
    assert_eq!(
        board.add_pull(id.clone(), on_github.into()).unwrap(),
        "github:acme/web#482"
    );
    let on_gitea = format!("{ADDRESS}/acme/web/pulls/482");
    assert_eq!(
        board.add_pull(id.clone(), on_gitea).unwrap(),
        "gitea:acme/web#482"
    );
    let pulls = pulls_of(&board, &id);
    let shown = pulls.iter();
    let shown: Vec<_> = shown
        .map(|pull| {
            let url = pull.url.as_deref().unwrap();
            (
                pull.system,
                &*pull.id,
                &*pull.key,
                url,
                pull.host.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                PullHost::Github,
                "github:acme/web#482",
                "acme/web#482",
                "https://github.com/acme/web/pull/482",
                "github.com"
            ),
            (
                PullHost::Gitea,
                "gitea:acme/web#482",
                "acme/web#482",
                "https://git.acme.test/acme/web/pulls/482",
                "git.acme.test"
            ),
        ]
    );
    assert!(board.snapshot().unwrap().reads_pulls);
    assert!(pulls.iter().all(|pull| pull.shares_number));

    board
        .decline_pull(id.clone(), "github:acme/web#482".into())
        .unwrap();
    let left = pulls_of(&board, &id);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].system, PullHost::Gitea);
    assert!(!left[0].shares_number, "#482 says which one again");
    assert_eq!(keychain.reads(), 0, "the board asks no server");
}

#[test]
fn a_token_without_repository_read_costs_one_request_and_keeps_the_values() {
    let dir = tempfile::tempdir().unwrap();
    let (board, keychain) = board(dir.path());
    let gitea = Gitea::answering("403 Forbidden");
    connect(dir.path(), &gitea.address);
    let id = board.create_task("Fix login".into(), None).unwrap();
    let address = format!("{}/acme/web/pulls/482", gitea.address);
    board.add_pull(id.clone(), address).unwrap();
    read(dir.path(), 1_000);
    assert!(board.snapshot().unwrap().reads_pulls);
    assert_eq!(board.snapshot().unwrap().pull_problems, HashMap::new());

    assert!(!board.refresh_pulls(PullsToRefresh::All).unwrap());
    assert_eq!(gitea.requests(), ["/api/v1/repos/search?limit=1"]);
    assert_eq!(keychain.reads(), 1);
    let snapshot = board.snapshot().unwrap();
    let gitea_problem =
        |snapshot: &BoardSnapshot| snapshot.pull_problems.get(&PullHost::Gitea).copied();
    assert_eq!(gitea_problem(&snapshot), Some(IssueProblem::NoPermission));
    let pull = pulls_of(&board, &id).remove(0);
    assert_eq!(pull.values.unwrap().read_ms, 1_000, "the last values stay");
    let problem = pull.last_try.unwrap().problem;
    assert_eq!(problem, Some(IssueProblem::NoPermission));

    assert!(!board.refresh_pulls(PullsToRefresh::Unanswered).unwrap());
    assert_eq!(gitea.requests().len(), 1, "the server answered");
    let one = PullsToRefresh::Pull {
        task_id: id.clone(),
        id: "gitea:acme/web#482".into(),
    };
    board.refresh_pulls(one).unwrap();
    assert_eq!(gitea.requests().len(), 2, "Refresh Pull Request asks again");
}

#[test]
fn a_server_that_does_not_answer_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", silent.local_addr().unwrap());
    drop(silent);
    connect(dir.path(), &address);
    let id = board.create_task("Fix login".into(), None).unwrap();
    board
        .add_pull(id.clone(), format!("{address}/acme/web/pulls/482"))
        .unwrap();
    assert!(board.refresh_pulls(PullsToRefresh::All).unwrap());
    let snapshot = board.snapshot().unwrap();
    let problem = snapshot.pull_problems.get(&PullHost::Gitea).copied();
    assert_eq!(problem, Some(IssueProblem::NoAnswer));
    assert_eq!(
        pulls_of(&board, &id)[0].last_try,
        None,
        "kept for the retry"
    );
    assert!(board.refresh_pulls(PullsToRefresh::Unanswered).unwrap());
}

/// A bare repository whose `origin` is `acme/web` on `address`, and a task on one of its branches
fn task_in_repository(dir: &Path, address: &str) -> String {
    let folder = dir.join("web.git");
    let folder = folder.to_str().unwrap();
    let remote = format!("{address}/acme/web.git");
    for args in [
        &["init", "-q", "--bare", folder][..],
        &["-C", folder, "remote", "add", "origin", &remote],
    ] {
        let status = std::process::Command::new("git").args(args).status();
        assert!(status.unwrap().success(), "{args:?}");
    }
    let git = GitInfo {
        repo_id: folder.into(),
        worktree: "/work/web".into(),
        branch: Some("fix/AUTH-123-redirect".into()),
    };
    let task = ClaimTarget::New("Fix login".into());
    Kanban::open(dir)
        .claim("codex:web", task, Some(&git), 1)
        .unwrap()
}

const LISTING: &str = "/api/v1/repos/acme/web/pulls?state=open";

#[test]
fn a_listing_that_gets_no_answer_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    let gitea = Gitea::new(|path| {
        let checks = path == "/api/v1/repos/search?limit=1";
        checks.then(|| ("200 OK", r#"{"ok": true, "data": []}"#.to_owned()))
    });
    connect(dir.path(), &gitea.address);
    task_in_repository(dir.path(), &gitea.address);
    let listings = || {
        let requests = gitea.requests().into_iter();
        requests.filter(|path| path.starts_with(LISTING)).count()
    };

    assert!(board.refresh_pulls(PullsToRefresh::All).unwrap());
    assert_eq!(listings(), 1);
    let snapshot = board.snapshot().unwrap();
    let problem = snapshot.pull_problems.get(&PullHost::Gitea).copied();
    assert_eq!(problem, Some(IssueProblem::NoAnswer));
    assert!(board.refresh_pulls(PullsToRefresh::Unanswered).unwrap());
    assert_eq!(listings(), 2, "the retry lists again");
}

#[test]
fn the_live_board_reads_what_the_setting_leaves_even_when_the_board_looks_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    let gitea = Gitea::new(|path| match path {
        "/api/v1/repos/search?limit=1" => Some(("200 OK", r#"{"ok": true, "data": []}"#.into())),
        _ if path.starts_with("/api/v1/repos/acme/web/pulls?") => Some(("200 OK", "[]".into())),
        _ => Some(("404 Not Found", r#"{"message": "not found"}"#.into())),
    });
    connect(dir.path(), &gitea.address);
    let id = task_in_repository(dir.path(), &gitea.address);
    let address = format!("{}/acme/web/pulls/482", gitea.address);
    board.add_pull(id, address).unwrap();
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    assert!(snapshot.reads_pulls);

    board
        .issue_connections()
        .set_pulls_from_branches(false)
        .unwrap();
    board.refresh().unwrap();
    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.reads_pulls, "the pull request added by hand");
    assert!(board.refresh_pulls(PullsToRefresh::All).is_ok());
    let requests = gitea.requests();
    assert!(
        !requests.iter().any(|path| path.starts_with(LISTING)),
        "{requests:?}"
    );
    assert!(requests.contains(&"/api/v1/repos/acme/web/pulls/482".to_owned()));
}

#[test]
fn the_archive_pass_does_not_wait_for_the_first_live_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    connect(dir.path(), ADDRESS);
    let kanban = Kanban::open(dir.path());
    let done_ms = now_ms() - 8 * kanban_core::DAY_MS;
    let id = kanban
        .create_task("Fix login", "user", None, None, done_ms)
        .unwrap();
    let done = kanban_core::TaskCommand::Done(&[]);
    kanban.task_op(done, &id, None, "user", done_ms).unwrap();
    board.set_auto_archive_days(Some(7));
    let (send, _changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    assert_eq!(board.auto_archive_done(), Ok(1), "as at launch");
}

fn next(changes: &mpsc::Receiver<(u64, BoardSnapshot)>) -> Option<(u64, BoardSnapshot)> {
    changes.recv_timeout(Duration::from_secs(5)).ok()
}

#[test]
fn a_read_that_changes_only_its_time_publishes_no_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (board, _) = board(dir.path());
    connect(dir.path(), ADDRESS);
    let id = board.create_task("Fix login".into(), None).unwrap();
    board
        .add_pull(id.clone(), format!("{ADDRESS}/acme/web/pulls/482"))
        .unwrap();
    let now = now_ms();
    read(dir.path(), now - 2_000);
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    let (first, snapshot) = next(&changes).unwrap();
    let statuses = &snapshot.tasks[0].pulls[0].statuses;
    assert_eq!(statuses[0], PullStatus::ChecksFailed);

    read(dir.path(), now - 1_000);
    assert_eq!(
        board.refresh().unwrap(),
        first,
        "nothing on the board changed"
    );
    let detail = board.task_detail_at(id.clone(), first).unwrap();
    let read_ms = detail.task.pulls[0].values.as_ref().unwrap().read_ms;
    assert_eq!(read_ms, now - 1_000, "the detail has the new time");

    let mut passed = values(now);
    passed
        .checks
        .retain(|check| check.state != SavedCheckState::Failed);
    record(
        dir.path(),
        PullsFound {
            pulls: vec![(key(), Ok(passed))],
            ..PullsFound::default()
        },
    );
    board.refresh().unwrap();
    let (second, snapshot) = next(&changes).unwrap();
    assert!(second > first);
    let statuses = &snapshot.tasks[0].pulls[0].statuses;
    assert_eq!(statuses[0], PullStatus::ChangesRequested);
    board.stop();
}
