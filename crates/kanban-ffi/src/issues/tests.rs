use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use kanban_core::issues::{IssueServer as SavedServer, ServerAddress};
use kanban_core::{IssueKey, Kanban, TaskCommand};
use kanban_issues::{TokenError, TokenStore};

use super::*;
use crate::{Board, BoardIssue, BoardNotification, BoardObserver, BoardSnapshot, ObserverError};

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

/// A Jira whose only issue is AUTH-123. The test sets the answer for it and for the check of the server.
struct Jira {
    address: String,
    answer: Arc<Mutex<(&'static str, &'static str)>>,
    requests: Arc<Mutex<usize>>,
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
        let requests = Arc::new(Mutex::new(0));
        let (said, count) = (answer.clone(), requests.clone());
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut head, mut byte) = (Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                    head.push(byte[0]);
                }
                *count.lock().unwrap() += 1;
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap_or_default();
                let known = ["/rest/api/2/issue/AUTH-123?", "/rest/api/2/myself"];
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
        }
    }

    fn says(&self, status: &'static str, body: &'static str) {
        *self.answer.lock().unwrap() = (status, body);
    }

    fn requests(&self) -> usize {
        *self.requests.lock().unwrap()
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
