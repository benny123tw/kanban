use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use kanban_core::issues::{IssueServer as SavedServer, ServerAddress};
use kanban_core::{ClaimTarget, GitInfo, IssueKey, Kanban, TaskCommand};
use kanban_issues::{TokenError, TokenStore};

use super::*;
use crate::{
    Board, BoardError, BoardIssue, BoardNotification, BoardObserver, BoardSnapshot, ObserverError,
};

/// Has a token of its own for every server, so that no test asks the login keychain.
struct FakeTokens;

impl TokenStore for FakeTokens {
    fn read(&self, server: &SavedServer) -> Result<Option<Token>, TokenError> {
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

/// A Jira whose only issue is AUTH-123, or a Gitea whose only issue is acme/web#52. The test sets the answer for it and
/// for the check of the server.
struct Jira {
    address: String,
    answer: Arc<Mutex<(&'static str, &'static str)>>,
    requests: Arc<Mutex<usize>>,
    checks: Arc<Mutex<usize>>,
}

const IN_PROGRESS: &str = r#"{"key": "AUTH-123", "fields": {"summary": "Login redirect drops the query string",
    "status": {"name": "In Progress"}, "assignee": {"displayName": "Dana Reyes"}}}"#;
const IN_REVIEW: &str = r#"{"key": "AUTH-123", "fields": {"summary": "Login redirect drops the query string",
    "status": {"name": "In Review"}, "assignee": {"displayName": "Dana Reyes"}}}"#;

impl Jira {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answer = Arc::new(Mutex::new(("200 OK", IN_PROGRESS)));
        let (requests, checks) = (Arc::new(Mutex::new(0)), Arc::new(Mutex::new(0)));
        let (said, count, counted_checks) = (answer.clone(), requests.clone(), checks.clone());
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut head, mut byte) = (Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                    head.push(byte[0]);
                }
                *count.lock().unwrap() += 1;
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap_or_default();
                if path == "/rest/api/2/myself" {
                    *counted_checks.lock().unwrap() += 1;
                }
                let known = [
                    "/rest/api/2/issue/AUTH-123?",
                    "/rest/api/2/myself",
                    "/api/v1/repos/acme/web/issues/52",
                ];
                let (status, body) = match known.iter().any(|known| path.starts_with(known)) {
                    true => *said.lock().unwrap(),
                    false => ("404 Not Found", "{}"),
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        Self {
            address,
            answer,
            requests,
            checks,
        }
    }

    fn says(&self, status: &'static str, body: &'static str) {
        *self.answer.lock().unwrap() = (status, body);
    }

    fn requests(&self) -> usize {
        *self.requests.lock().unwrap()
    }

    /// The requests for an issue. A round whose first answer is a 404 also checks the server.
    fn reads(&self) -> usize {
        self.requests() - *self.checks.lock().unwrap()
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

fn board(dir: &Path) -> Board {
    Board::with(Kanban::open(dir), true, Arc::new(FakeTokens))
}

fn connect(dir: &Path, system: core::IssueSystem, address: &str) {
    let server = SavedServer::new(ServerAddress::parse(address).unwrap());
    let servers = Kanban::open(dir).issue_servers();
    servers.connect(system, server).unwrap();
}

fn issue_of(board: &Board, id: &str) -> Option<TaskIssue> {
    board.task_detail(id.into()).unwrap().task.issue
}

fn typed(board: &Board, text: &str) -> IssueReadError {
    match board.read_issue(text.into()) {
        Ok(read) => panic!("{text} was read as {}", read.key),
        Err(error) => error,
    }
}

#[test]
fn a_typed_text_that_names_no_issue_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let message = "KAN-12 is a task, not an issue. Name an issue such as AUTH-123 or acme/web#45, and write jira:KAN-12 for an issue of a Jira project named KAN.";
    let error = IssueReadError::Typed {
        message: message.into(),
    };
    assert_eq!(typed(&board, "KAN-12"), error);
    for text in ["45", "", "acme/web"] {
        let error = typed(&board, text);
        assert!(matches!(error, IssueReadError::Typed { .. }), "{text}");
        let start = format!("“{text}” names neither a task nor an issue. ");
        assert!(error.to_string().starts_with(&start), "{error}");
        assert!(!error.to_string().ends_with(".."), "{error}");
    }
    for text in ["acme/web#45", "https://jira.acme.test/browse/AUTH-123"] {
        let error = typed(&board, text);
        assert!(matches!(error, IssueReadError::Settings { .. }), "{error}");
        assert!(!error.to_string().contains("Settings ›"), "{error}");
    }
    assert_eq!(jira.requests(), 0);
}

#[test]
fn a_problem_of_the_server_says_whether_the_settings_can_help() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    jira.says("401 Unauthorized", "{}");
    let message = "Jira refused the token.".into();
    assert_eq!(
        typed(&board, "AUTH-123"),
        IssueReadError::Settings { message }
    );
    jira.says("404 Not Found", "{}");
    let message = "Jira has no issue AUTH-123, or your token can’t see it.".into();
    assert_eq!(
        typed(&board, "auth-123"),
        IssueReadError::Server { message }
    );
    jira.says("403 Forbidden", "{}");
    let message = "Jira accepted the token, but it can’t read AUTH-123.".into();
    assert_eq!(
        typed(&board, "AUTH-123"),
        IssueReadError::Settings { message }
    );
}

#[test]
fn linking_saves_the_issue_that_was_read_without_another_request() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = board.create_task("Fix login".into(), None).unwrap();
    let address = format!("{}/browse/AUTH-123?focus=1", jira.address);
    let preview = board.read_issue(address).unwrap();
    assert_eq!(
        (preview.system, &*preview.key),
        (IssueSystem::Jira, "AUTH-123")
    );
    assert_eq!(preview.values.status, "In Progress");
    assert_eq!(issue_of(&board, &id), None, "reading saves nothing");
    assert!(!dir.path().join("issues.json").exists());

    board.link_issue(id.to_lowercase(), preview.read).unwrap();
    assert_eq!(jira.requests(), 1);
    let issue = issue_of(&board, &id).unwrap();
    assert_eq!(issue.values, Some(preview.values));
    assert_eq!(issue.last_try.unwrap().problem, None);
    let url = format!("{}/browse/AUTH-123", jira.address);
    assert_eq!(issue.url, Some(url));

    board.unlink_issue(id.clone()).unwrap();
    assert_eq!(issue_of(&board, &id), None);
    let kinds = board.task_detail(id).unwrap().timeline.into_iter();
    let kinds: Vec<_> = kinds.map(|entry| (entry.kind, entry.text)).collect();
    let key = Some("AUTH-123".to_owned());
    assert_eq!(
        kinds[1..],
        [
            (crate::TimelineEntryKind::IssueLinked, key.clone()),
            (crate::TimelineEntryKind::IssueUnlinked, key),
        ]
    );
}

#[test]
fn an_address_comes_from_the_connected_server_or_the_last_read() {
    let dir = tempfile::tempdir().unwrap();
    let (board, kanban) = (board(dir.path()), Kanban::open(dir.path()));
    let id = board.create_task("Fix login".into(), None).unwrap();
    let key = IssueKey::jira("AUTH-123").unwrap();
    let link = TaskCommand::Link(&key);
    kanban.task_op(link, &id, None, "user", 2).unwrap();
    assert_eq!(issue_of(&board, &id).unwrap().url, None);

    let read_at = |url: &str| {
        let values = core::IssueValues {
            key: key.clone(),
            title: "Fix login".into(),
            status: "Open".into(),
            assignee: None,
            url: url.into(),
            read_ms: kanban_core::now_ms(),
        };
        let copies = kanban.issue_copies();
        copies.record(&[(key.clone(), Ok(values))]).unwrap();
        issue_of(&board, &id).unwrap().url
    };
    for url in [
        "file:///etc/hosts",
        "javascript:alert(1)",
        "x-app://AUTH-123",
        "",
    ] {
        assert_eq!(read_at(url), None, "{url}");
    }
    let last = "https://old.acme.test/browse/AUTH-123";
    assert_eq!(read_at(last).as_deref(), Some(last));
    connect(
        dir.path(),
        core::IssueSystem::Jira,
        "https://jira.acme.test/x",
    );
    let connected = "https://jira.acme.test/x/browse/AUTH-123";
    assert_eq!(read_at(last).as_deref(), Some(connected));
}

/// The next published board, or None when nothing is published
/// Makes every answer in `issues.json` two hours older.
fn age_answers(dir: &Path) {
    const KEY: &str = "\"ts_ms\":";
    let path = dir.join("issues.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let (mut aged, mut rest) = (String::new(), text.as_str());
    while let Some(at) = rest.find(KEY) {
        let (before, after) = rest.split_at(at + KEY.len());
        let digits_from = after.len() - after.trim_start().len();
        let digits = after[digits_from..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        let ms: u64 = after[digits_from..digits_from + digits].parse().unwrap();
        aged += before;
        aged += &after[..digits_from];
        aged += &(ms - 2 * 60 * 60 * 1000).to_string();
        rest = &after[digits_from + digits..];
    }
    aged += rest;
    std::fs::write(&path, aged).unwrap();
}

fn next(changes: &mpsc::Receiver<(u64, BoardSnapshot)>) -> Option<(u64, BoardSnapshot)> {
    changes.recv_timeout(Duration::from_secs(5)).ok()
}

#[test]
fn a_refresh_publishes_only_what_changed_on_the_board() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = board.create_task("Fix login".into(), None).unwrap();
    let read = board.read_issue("AUTH-123".into()).unwrap().read;
    board.link_issue(id.clone(), read).unwrap();
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    let (first, snapshot) = next(&changes).unwrap();
    assert_eq!(snapshot.issue_servers[0].system, IssueSystem::Jira);
    let before = snapshot.tasks[0].issue.clone().unwrap();

    thread::sleep(Duration::from_millis(2));
    assert!(!board.refresh_issues(IssuesToRefresh::All).unwrap());
    assert_eq!(
        board.refresh().unwrap(),
        first,
        "nothing on the board changed"
    );
    let detail = board.task_detail_at(id.clone(), first).unwrap();
    let after = detail.task.issue.unwrap();
    let read_ms = |issue: &TaskIssue| issue.values.as_ref().unwrap().read_ms;
    assert!(
        read_ms(&after) > read_ms(&before),
        "the detail has the new time"
    );
    assert_eq!(after.last_try.unwrap().ts_ms, read_ms(&after));

    jira.says("200 OK", IN_REVIEW);
    let task = IssuesToRefresh::Task { id: id.clone() };
    board.refresh_issues(task).unwrap();
    let (second, snapshot) = next(&changes).unwrap();
    assert!(second > first, "no revision came between");
    let issue = snapshot.tasks[0].issue.clone().unwrap();
    assert_eq!(issue.values.unwrap().status, "In Review");

    jira.says("503 Service Unavailable", "");
    assert!(!board.refresh_issues(IssuesToRefresh::All).unwrap());
    let (third, snapshot) = next(&changes).unwrap();
    let issue = snapshot.tasks[0].issue.clone().unwrap();
    assert_eq!(issue.values.unwrap().status, "In Review");
    let problem = issue.last_try.unwrap().problem;
    assert_eq!(problem, Some(IssueProblem::Unavailable));
    thread::sleep(Duration::from_millis(2));
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(board.refresh().unwrap(), third, "the same problem again");
    board.stop();
    assert_eq!(changes.try_iter().count(), 0);
}

#[test]
fn archived_tasks_are_refreshed_only_when_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = board.create_task("Fix login".into(), None).unwrap();
    let read = board.read_issue("AUTH-123".into()).unwrap().read;
    board.link_issue(id.clone(), read).unwrap();
    board.mark_done(id.clone()).unwrap();
    board.archive(id.clone()).unwrap();
    for which in [
        IssuesToRefresh::All,
        IssuesToRefresh::OpenTasks,
        IssuesToRefresh::Unanswered,
    ] {
        board.refresh_issues(which).unwrap();
    }
    assert_eq!(jira.requests(), 1);
    jira.says("200 OK", IN_REVIEW);
    let task = || IssuesToRefresh::Task { id: id.clone() };
    board.refresh_issues(task()).unwrap();
    assert_eq!(jira.requests(), 2);
    let values = issue_of(&board, &id).unwrap().values.unwrap();
    assert_eq!(values.status, "In Review");
    board.stop_refreshing_issues();
    board.refresh_issues(task()).unwrap();
    assert_eq!(jira.requests(), 2);
}

/// Links each task to an issue of its own, AUTH-1 and up, without a request.
fn link_each(board: &Board, ids: &[&str]) -> Vec<IssueKey> {
    let kanban = &board.kanban;
    let keys: Vec<_> = (1..=ids.len())
        .map(|number| IssueKey::jira(&format!("AUTH-{number}")).unwrap())
        .collect();
    for (id, key) in ids.iter().zip(&keys) {
        kanban
            .task_op(TaskCommand::Link(key), id, None, "user", 2)
            .unwrap();
    }
    keys
}

#[test]
fn a_return_reads_the_issues_of_open_tasks_and_a_retry_those_without_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let board = board(dir.path());
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    connect(dir.path(), core::IssueSystem::Jira, &nowhere);
    let ids: Vec<_> = ["Open", "Blocked", "Done", "Also open"]
        .map(|title| board.create_task(title.into(), None).unwrap())
        .into();
    board.mark_done(ids[2].clone()).unwrap();
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    link_each(&board, &ids);
    let kanban = Kanban::open(dir.path());
    let block = TaskCommand::Block("Waiting for a review");
    kanban.task_op(block, ids[1], None, "user", 3).unwrap();
    let problem = |id: &str| issue_of(&board, id).and_then(|issue| issue.last_try?.problem);

    assert!(board.refresh_issues(IssuesToRefresh::OpenTasks).unwrap());
    let tried: Vec<_> = ids.iter().map(|id| problem(id)).collect();
    let no_answer = Some(IssueProblem::NoAnswer);
    assert_eq!(tried, [no_answer, no_answer, None, no_answer]);

    let jira = Jira::new();
    jira.says("200 OK", r#"{"displayName": "Dana Reyes"}"#);
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let answered = board.refresh_issues(IssuesToRefresh::Unanswered).unwrap();
    assert!(!answered);
    assert_eq!(jira.requests(), 4, "the check and three issues");
    let tried: Vec<_> = ids.iter().map(|id| problem(id)).collect();
    let gone = Some(IssueProblem::NotFound);
    assert_eq!(tried, [gone, gone, None, gone]);
    board.refresh_issues(IssuesToRefresh::Unanswered).unwrap();
    assert_eq!(jira.requests(), 4, "no issue is left without an answer");
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(jira.requests(), 9, "the done task's too");
}

#[test]
fn a_link_from_another_process_is_published() {
    let dir = tempfile::tempdir().unwrap();
    let board = board(dir.path());
    let id = board.create_task("Fix login".into(), None).unwrap();
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    next(&changes).unwrap();

    // As `kan link` does: the link first, and the values after
    let kanban = Kanban::open(dir.path());
    let key = IssueKey::jira("AUTH-123").unwrap();
    let link = TaskCommand::Link(&key);
    kanban
        .task_op(link, &id, None, "user", kanban_core::now_ms())
        .unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    let issue = snapshot.tasks[0].issue.clone().unwrap();
    assert_eq!((&*issue.key, issue.values), ("AUTH-123", None));

    let values = core::IssueValues {
        key: key.clone(),
        title: "Login redirect drops the query string".into(),
        status: "In Progress".into(),
        assignee: None,
        url: "https://jira.acme.test/browse/AUTH-123".into(),
        read_ms: kanban_core::now_ms(),
    };
    let copies = kanban.issue_copies();
    copies.record(&[(key, Ok(values))]).unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    let issue = snapshot.tasks[0].issue.clone().unwrap();
    assert_eq!(issue.values.unwrap().status, "In Progress");
    assert_eq!((snapshot.issue_servers, issue.host), (Vec::new(), None));

    connect(
        dir.path(),
        core::IssueSystem::Jira,
        "https://jira.acme.test",
    );
    let (_, snapshot) = next(&changes).unwrap();
    let host = &snapshot.issue_servers[0].address.host;
    assert_eq!(host, "jira.acme.test");
    assert_eq!(
        snapshot.tasks[0].issue.as_ref().unwrap().host.as_ref(),
        Some(host)
    );
    board.stop();
}

/// A task that is bound to `branch` of the repository `repo_id`
fn task_on(dir: &Path, repo_id: &str, branch: &str) -> String {
    let git = GitInfo {
        repo_id: repo_id.into(),
        worktree: "/work/web".into(),
        branch: Some(branch.into()),
    };
    let session = format!("codex:{branch}");
    let task = ClaimTarget::New("Fix login".into());
    let kanban = Kanban::open(dir);
    kanban.claim(&session, task, Some(&git), 1).unwrap()
}

fn suggestion(board: &Board, id: &str) -> Option<IssueSuggestion> {
    let detail = board.task_detail(id.into()).unwrap();
    let mut tasks = board.snapshot().unwrap().tasks.into_iter();
    let on_board = tasks.find(|task| task.id == id).unwrap().suggestion;
    assert_eq!(detail.task.suggestion, on_board);
    on_board
}

const REPO: &str = "/work/web/.git";

#[test]
fn a_board_suggests_the_issue_of_a_branch_only_while_that_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = task_on(dir.path(), REPO, "fix/AUTH-123-redirect");
    task_on(dir.path(), REPO, "utf-8-names");
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(jira.requests(), 0, "it is off until the app turns it on");
    assert!(board.snapshot().unwrap().candidate_tasks.is_empty());

    board.set_suggests_issues(true);
    let snapshot = board.snapshot().unwrap();
    assert_eq!(snapshot.candidate_tasks[&IssueSystem::Jira], 2);
    assert_eq!(snapshot.linked_tasks.len(), 0);
    assert_eq!(suggestion(&board, &id), None, "nobody asked the server yet");
    board
        .refresh_issues(IssuesToRefresh::Task { id: id.clone() })
        .unwrap();
    assert_eq!(jira.requests(), 0, "Refresh Issue is about the linked one");
    board.refresh_issues(IssuesToRefresh::Unanswered).unwrap();
    assert_eq!(jira.requests(), 0, "a retry is about the linked issues");
    board.refresh_issues(IssuesToRefresh::OpenTasks).unwrap();
    assert_eq!(jira.requests(), 2);
    let suggested = suggestion(&board, &id).unwrap();
    assert_eq!(
        (suggested.system, &*suggested.key, &*suggested.branch),
        (IssueSystem::Jira, "AUTH-123", "fix/AUTH-123-redirect")
    );
    let title = "Login redirect drops the query string";
    assert_eq!(suggested.values.title, title);
    assert_eq!(suggested.values.assignee.as_deref(), Some("Dana Reyes"));

    board.set_suggests_issues(false);
    assert_eq!(suggestion(&board, &id), None);
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(jira.requests(), 2);
}

#[test]
fn linking_a_suggestion_uses_the_values_that_were_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    board.set_suggests_issues(true);
    let id = task_on(dir.path(), REPO, "AUTH-123");
    let link = |key: &str| board.link_suggested_issue(id.clone(), key.into());
    let gone = |key: &str| {
        Err(BoardError::Invalid {
            message: format!("{key} is no longer suggested for {id}"),
        })
    };
    assert_eq!(link("AUTH-123"), gone("AUTH-123"), "not confirmed");
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    let shown = suggestion(&board, &id).unwrap();
    assert_eq!(link("AUTH-124"), gone("AUTH-124"));
    assert_eq!(issue_of(&board, &id), None);

    assert_eq!(link("AUTH-123"), Ok(id.clone()));
    assert_eq!(jira.requests(), 1);
    let issue = issue_of(&board, &id).unwrap();
    assert_eq!(
        (&*issue.key, issue.values),
        ("AUTH-123", Some(shown.values))
    );
    assert_eq!(suggestion(&board, &id), None);
    assert_eq!(link("AUTH-123"), gone("AUTH-123"));
    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.candidate_tasks.is_empty());
}

#[test]
fn a_declined_suggestion_never_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    board.set_suggests_issues(true);
    let id = task_on(dir.path(), REPO, "AUTH-123");
    let other = task_on(dir.path(), REPO, "fix/auth-123");
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    let decline = || board.decline_suggested_issue(id.clone(), "AUTH-123".into());
    assert_eq!(decline(), Ok(id.clone()));
    assert_eq!(suggestion(&board, &id), None);
    assert!(decline().is_err());
    assert!(suggestion(&board, &other).is_some());
    let again = Board::with(Kanban::open(dir.path()), true, Arc::new(FakeTokens));
    again.set_suggests_issues(true);
    assert_eq!(suggestion(&again, &id), None, "after a restart");
}

#[test]
fn the_repository_of_a_gitea_issue_comes_from_the_git_remote() {
    let dir = tempfile::tempdir().unwrap();
    let (board, gitea) = (board(dir.path()), Jira::new());
    let issue = r#"{"number": 52, "title": "New tokens", "state": "open", "assignees": null,
        "pull_request": null, "repository": {"full_name": "acme/web"}}"#;
    gitea.says("200 OK", issue);
    connect(dir.path(), core::IssueSystem::Gitea, &gitea.address);
    board.set_suggests_issues(true);
    let here = gitea
        .address
        .replace("http://", "http://dana:not-a-secret@");
    let mut ids = Vec::new();
    for (name, remote) in [
        ("web", format!("{here}/acme/web.git")),
        ("mirror", "git@github.com:acme/web.git".into()),
    ] {
        let repository = dir.path().join(name);
        let run = |args: &[&str]| {
            let mut git = Command::new("git");
            assert!(git.args(args).status().unwrap().success(), "{args:?}");
        };
        let folder = repository.to_str().unwrap();
        run(&["init", "-q", "--bare", folder]);
        run(&["-C", folder, "remote", "add", "origin", &remote]);
        ids.push(task_on(dir.path(), folder, &format!("52-{name}")));
    }
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    let suggested = suggestion(&board, &ids[0]).unwrap();
    assert_eq!(suggested.key, "acme/web#52");
    assert_eq!(suggested.values.status, "Open");
    assert_eq!(suggestion(&board, &ids[1]), None, "it is on another server");
    assert_eq!(gitea.requests(), 1);
    for file in ["issues.json", "tasks.jsonl"] {
        let text = std::fs::read_to_string(dir.path().join(file)).unwrap();
        assert!(!text.contains("not-a-secret"), "{file}");
    }
}

#[test]
fn a_live_board_reads_the_saved_answers_once_suggestions_are_turned_on() {
    let dir = tempfile::tempdir().unwrap();
    let jira = Jira::new();
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = task_on(dir.path(), REPO, "AUTH-123");
    let earlier = board(dir.path());
    earlier.set_suggests_issues(true);
    earlier.refresh_issues(IssuesToRefresh::All).unwrap();
    assert!(suggestion(&earlier, &id).is_some());

    let board = board(dir.path());
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    next(&changes).unwrap();
    assert_eq!(suggestion(&board, &id), None);
    board.set_suggests_issues(true);
    board.refresh().unwrap();
    next(&changes).unwrap();
    assert!(suggestion(&board, &id).is_some());
    assert_eq!(jira.reads(), 1, "without a request");
    board.stop();
}

#[test]
fn a_live_board_publishes_a_suggestion_when_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (board, jira) = (board(dir.path()), Jira::new());
    connect(dir.path(), core::IssueSystem::Jira, &jira.address);
    let id = task_on(dir.path(), REPO, "AUTH-123");
    task_on(dir.path(), REPO, "utf-8-names");
    board.set_suggests_issues(true);
    let (send, changes) = mpsc::channel();
    board.start(Arc::new(Changes(Mutex::new(send)))).unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    assert_eq!(snapshot.candidate_tasks[&IssueSystem::Jira], 2);
    let shown = |snapshot: &BoardSnapshot| {
        let mut tasks = snapshot.tasks.iter();
        let task = tasks.find(|task| task.id == id).unwrap();
        task.suggestion.as_ref().map(|s| s.values.status.clone())
    };
    assert_eq!(shown(&snapshot), None);

    board.refresh_issues(IssuesToRefresh::All).unwrap();
    let (first, snapshot) = next(&changes).unwrap();
    assert_eq!(shown(&snapshot).as_deref(), Some("In Progress"));
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(jira.reads(), 2, "the answers of a moment ago count");
    assert_eq!(board.refresh().unwrap(), first, "nothing changed");
    age_answers(dir.path());
    assert_eq!(board.refresh().unwrap(), first, "only the times are older");
    board.refresh_issues(IssuesToRefresh::All).unwrap();
    assert_eq!(jira.reads(), 4, "an answer counts for an hour");
    assert_eq!(
        board.refresh().unwrap(),
        first,
        "the same answers, an hour later"
    );

    board.set_suggests_issues(false);
    board.refresh().unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    assert_eq!(shown(&snapshot), None);
    assert!(snapshot.candidate_tasks.is_empty());
    board.set_suggests_issues(true);
    board.refresh().unwrap();
    let (_, snapshot) = next(&changes).unwrap();
    assert!(shown(&snapshot).is_some(), "the saved answer still counts");

    board
        .link_suggested_issue(id.clone(), "AUTH-123".into())
        .unwrap();
    board.refresh().unwrap();
    let (_, snapshot) = changes.try_iter().last().unwrap();
    let mut tasks = snapshot.tasks.iter();
    let task = tasks.find(|task| task.id == id).unwrap();
    assert_eq!(task.suggestion, None);
    assert_eq!(
        task.issue.as_ref().unwrap().values.as_ref().unwrap().status,
        "In Progress"
    );
    board.stop();
}
