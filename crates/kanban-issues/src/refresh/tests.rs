use super::*;
use crate::connection::tests::server::{respond, Server};
use crate::token::{Token, TokenError};
use kanban_core::issues::{IssueServer, ServerAddress};
use kanban_core::{Kanban, TaskCommand};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Condvar};

/// Has a token of its own for every server, unless it is broken.
#[derive(Clone, Default)]
struct Tokens {
    reads: Arc<AtomicUsize>,
    broken: Option<TokenError>,
}

impl TokenStore for Tokens {
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.broken.map_or(Ok(()), Err)?;
        Ok(Some(Token::parse(&fake_token(server)).unwrap()))
    }

    fn write(&self, _: &IssueServer, _: &Token) -> Result<(), TokenError> {
        unreachable!("a refresh saves no token")
    }

    fn delete(&self, _: &IssueServer) -> Result<(), TokenError> {
        unreachable!("a refresh deletes no token")
    }
}

/// Opens once, for every thread that waits or will wait
#[derive(Clone, Default)]
struct Latch(Arc<(Mutex<bool>, Condvar)>);

impl Latch {
    fn open(&self) {
        *self.0 .0.lock().unwrap() = true;
        self.0 .1.notify_all();
    }

    fn wait(&self) {
        let closed = self.0 .0.lock().unwrap();
        let limit = Duration::from_secs(20);
        let (_open, waited) = self
            .0
             .1
            .wait_timeout_while(closed, limit, |open| !*open)
            .unwrap();
        assert!(!waited.timed_out());
    }
}

fn fake_token(server: &IssueServer) -> String {
    format!("fake-token-of-{}", server.id)
}

struct Fixture {
    _dir: tempfile::TempDir,
    board: Kanban,
    tokens: Tokens,
    gate: RefreshGate,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            board: Kanban::open(dir.path()),
            _dir: dir,
            tokens: Tokens::default(),
            gate: RefreshGate::default(),
        }
    }

    fn connect(&self, system: IssueSystem, address: &str) {
        let server = IssueServer::new(ServerAddress::parse(address).unwrap());
        self.board.issue_servers().connect(system, server).unwrap();
    }

    fn link(&self, issue: &IssueKey) {
        let id = self.board.create_task("A task", "user", None, None, 1);
        let link = TaskCommand::Link(issue);
        self.board
            .task_op(link, &id.unwrap(), None, "user", 2)
            .unwrap();
    }

    fn linked(&self) -> Vec<TaskIssue> {
        let tasks = self.board.snapshot(now_ms()).unwrap().tasks;
        tasks.into_iter().filter_map(|task| task.issue).collect()
    }

    fn refresh(&self) -> Result<(), IssueError> {
        let issues = Issues::new(self.board.issue_servers(), self.tokens.clone());
        issues.refresh(&self.linked(), &self.board.issue_copies(), &self.gate)
    }

    fn issue(&self, key: &IssueKey) -> TaskIssue {
        let mut issues = self.linked().into_iter();
        issues.find(|issue| issue.key == *key).unwrap()
    }

    fn status(&self, key: &IssueKey) -> Option<String> {
        self.issue(key).values.map(|values| values.status)
    }

    fn problem(&self, key: &IssueKey) -> Option<IssueProblem> {
        self.issue(key).last_try.unwrap().problem
    }

    fn problems(&self) -> Vec<Option<IssueProblem>> {
        let tries = self.linked().into_iter().map(|issue| issue.last_try);
        tries
            .map(|last| last.and_then(|last| last.problem))
            .collect()
    }
}

fn auth(number: u64) -> IssueKey {
    IssueKey::jira(&format!("AUTH-{number}")).unwrap()
}

fn web(number: u64) -> IssueKey {
    IssueKey::gitea(&format!("acme/web#{number}")).unwrap()
}

const CHECK: &str = "/rest/api/2/myself";

/// The number of the issue that a request asks for, or None for the check of the server
fn asked(path: &str) -> Option<u64> {
    let path = path.strip_prefix("/rest/api/2/issue/AUTH-")?;
    path.split('?').next()?.parse().ok()
}

fn answer(stream: &mut TcpStream, path: &str, status: &str) {
    let body = match asked(path) {
        Some(number) => format!(
            r#"{{"key": "AUTH-{number}", "fields": {{"summary": "Fix login", "status": {{"name": "{status}"}}, "assignee": null}}}}"#
        ),
        None => {
            assert_eq!(path, CHECK);
            r#"{"displayName": "Dana Reyes"}"#.into()
        }
    };
    respond(stream, "200 OK", &body);
}

fn jira(status: &'static str) -> Server {
    Server::new(move |path, stream| answer(stream, path, status))
}

/// The path of each request in order
fn paths(server: &Server) -> Vec<String> {
    let requests = server.requests().into_iter();
    requests
        .map(|head| head.split(' ').nth(1).unwrap().to_owned())
        .collect()
}

fn issues_asked(server: &Server) -> Vec<u64> {
    paths(server)
        .iter()
        .filter_map(|path| asked(path))
        .collect()
}

#[test]
fn a_round_reads_each_issue_once_and_the_keychain_once() {
    let f = Fixture::new();
    let server = jira("In Review");
    f.connect(IssueSystem::Jira, &server.address);
    for issue in [auth(1), auth(2), auth(1), web(45), auth(3), auth(1)] {
        f.link(&issue);
    }
    f.refresh().unwrap();
    let mut asked = issues_asked(&server);
    asked.sort_unstable();
    assert_eq!(asked, [1, 2, 3]);
    assert_eq!(
        server.requests().len(),
        3,
        "a server that answers gets no check"
    );
    assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 1);
    for number in 1..=3 {
        assert_eq!(f.status(&auth(number)).as_deref(), Some("In Review"));
        assert_eq!(f.problem(&auth(number)), None);
    }
    assert_eq!(f.issue(&web(45)).last_try, None, "Gitea is not connected");
}

#[test]
fn without_a_connected_server_or_a_linked_issue_nothing_happens() {
    let f = Fixture::new();
    f.refresh().unwrap();
    f.link(&web(45));
    f.refresh().unwrap();
    let server = jira("Open");
    f.connect(IssueSystem::Jira, &server.address);
    f.refresh().unwrap();
    assert!(server.requests().is_empty());
    assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 0);
    assert!(!f.board.dir().join("issues.json").exists());
}

#[test]
fn a_refused_token_costs_one_request_and_marks_every_issue() {
    let f = Fixture::new();
    let good = jira("In Progress");
    f.connect(IssueSystem::Jira, &good.address);
    (1..=20).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    let server = Server::new(|_, stream| respond(stream, "401 Unauthorized", "{}"));
    f.connect(IssueSystem::Jira, &server.address);
    f.refresh().unwrap();
    assert_eq!(server.requests().len(), 1);
    assert_eq!(f.problems(), [Some(IssueProblem::TokenRefused); 20]);
    assert_eq!(f.status(&auth(20)).as_deref(), Some("In Progress"));
}

#[test]
fn a_server_that_is_down_costs_two_requests() {
    for (status, body, problem) in [
        ("503 Service Unavailable", "", IssueProblem::Unavailable),
        (
            "200 OK",
            "<html>Sign in</html>",
            IssueProblem::UnexpectedAnswer,
        ),
        ("403 Forbidden", "{}", IssueProblem::NoPermission),
    ] {
        let f = Fixture::new();
        let server = Server::new(move |_, stream| respond(stream, status, body));
        f.connect(IssueSystem::Jira, &server.address);
        (1..=20).for_each(|number| f.link(&auth(number)));
        f.refresh().unwrap();
        assert_eq!(server.requests().len(), 2, "{status}");
        assert_eq!(f.problems(), [Some(problem); 20]);
    }
    let f = Fixture::new();
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    f.connect(IssueSystem::Jira, &address);
    (1..=20).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(f.problems(), [Some(IssueProblem::NoAnswer); 20]);
}

#[test]
fn an_address_without_jira_says_nothing_about_an_issue() {
    let f = Fixture::new();
    let server = Server::new(|path, stream| match asked(path) {
        Some(_) => respond(stream, "502 Bad Gateway", ""),
        None => respond(stream, "404 Not Found", ""),
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=5).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(server.requests().len(), 2);
    let not_jira = f.problems().into_iter().flatten();
    let not_jira = not_jira.filter(|problem| *problem == IssueProblem::UnexpectedAnswer);
    assert_eq!(not_jira.count(), 4, "{:?}", f.problems());
}

#[test]
fn an_issue_with_a_problem_of_its_own_stops_no_other() {
    for (status, body, checks, problem) in [
        ("404 Not Found", "{}", 0, IssueProblem::NotFound),
        ("403 Forbidden", "{}", 1, IssueProblem::NoPermission),
        ("500 Oops", "", 1, IssueProblem::Unavailable),
        ("200 OK", "[]", 1, IssueProblem::UnexpectedAnswer),
    ] {
        let f = Fixture::new();
        let server = Server::new(move |path, stream| match asked(path) {
            Some(3) => respond(stream, status, body),
            _ => answer(stream, path, "Open"),
        });
        f.connect(IssueSystem::Jira, &server.address);
        (1..=20).for_each(|number| f.link(&auth(number)));
        f.refresh().unwrap();
        let checked = paths(&server).into_iter().filter(|path| path == CHECK);
        assert_eq!(checked.count(), checks, "{status}");
        assert_eq!(f.problem(&auth(3)), Some(problem));
        let read = f.problems().into_iter().filter(Option::is_none);
        assert_eq!(read.count(), 19, "{status}");
    }
}

#[test]
fn a_second_failure_ends_the_round_and_the_next_one_starts_with_the_other_issues() {
    let f = Fixture::new();
    let server = Server::new(|path, stream| match asked(path) {
        Some(1..=3) => respond(stream, "500 Oops", ""),
        _ => answer(stream, path, "Open"),
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=30).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    let asked = server.requests().len();
    assert!(asked < 20, "{asked} requests");
    assert_eq!(f.issue(&auth(30)).last_try, None);
    f.refresh().unwrap();
    for number in 4..=30 {
        assert_eq!(f.status(&auth(number)).as_deref(), Some("Open"), "{number}");
    }
}

#[test]
fn a_healthy_server_is_saved_while_the_other_one_still_waits() {
    let f = Fixture::new();
    let latch = Latch::default();
    let waiting = latch.clone();
    let slow = Server::new(move |_, _| waiting.wait());
    let healthy = jira("Done");
    f.connect(IssueSystem::Gitea, &slow.address);
    f.connect(IssueSystem::Jira, &healthy.address);
    for number in 1..=5 {
        f.link(&auth(number));
        f.link(&web(number));
    }
    thread::scope(|scope| {
        let round = scope.spawn(|| f.refresh());
        let deadline = Instant::now() + Duration::from_secs(8);
        while (1..=5).any(|number| f.status(&auth(number)).is_none()) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!round.is_finished());
        latch.open();
        round.join().unwrap().unwrap();
    });
    let problems = (1..=5).map(|number| f.problem(&web(number)));
    assert!(problems.into_iter().all(|problem| problem.is_some()));
    for (system, server) in [(IssueSystem::Jira, healthy), (IssueSystem::Gitea, slow)] {
        let servers = f.board.issue_servers().load().unwrap();
        let token = fake_token(servers.get(system).unwrap());
        let sent = |head: &String| head.contains(&token);
        assert!(server.requests().iter().all(sent), "{system:?}");
    }
}

#[test]
fn a_few_requests_run_at_once() {
    let f = Fixture::new();
    let (running, most) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
    let (full, seen) = (Latch::default(), most.clone());
    let server = Server::new(move |path, stream| {
        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
        seen.fetch_max(now, Ordering::SeqCst);
        if now == REQUESTS_AT_ONCE {
            full.open();
        }
        if asked(path) != Some(1) {
            full.wait();
        }
        running.fetch_sub(1, Ordering::SeqCst);
        answer(stream, path, "Open");
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=30).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(issues_asked(&server)[0], 1, "the first request is alone");
    assert_eq!(most.load(Ordering::SeqCst), REQUESTS_AT_ONCE);
    assert_eq!(f.problems(), [None; 30]);
}

#[test]
fn nothing_is_sent_or_saved_after_the_gate_closed() {
    let f = Fixture::new();
    let (arrived, latch) = (Latch::default(), Latch::default());
    let server = {
        let (arrived, latch) = (arrived.clone(), latch.clone());
        Server::new(move |path, stream| {
            arrived.open();
            latch.wait();
            answer(stream, path, "Open");
        })
    };
    f.connect(IssueSystem::Jira, &server.address);
    (1..=10).for_each(|number| f.link(&auth(number)));
    thread::scope(|scope| {
        let round = scope.spawn(|| f.refresh());
        arrived.wait();
        f.gate.close();
        latch.open();
        round.join().unwrap().unwrap();
    });
    assert_eq!(server.requests().len(), 1);
    assert!(!f.board.dir().join("issues.json").exists());
    f.refresh().unwrap();
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn closing_the_gate_waits_for_a_save_in_progress() {
    let gate = RefreshGate::default();
    let saved = AtomicBool::new(false);
    let (saving, started) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            gate.save(|| {
                saving.send(()).unwrap();
                while !gate.is_closed() {
                    thread::yield_now();
                }
                // Long enough for a `close` that does not wait to return first
                thread::sleep(Duration::from_millis(50));
                saved.store(true, Ordering::SeqCst);
                Ok(())
            })
        });
        started.recv().unwrap();
        gate.close();
        assert!(saved.load(Ordering::SeqCst));
    });
}

#[test]
fn outcomes_that_cannot_be_saved_end_the_round() {
    let f = Fixture::new();
    let server = Server::new(move |path, stream| {
        // Longer for one request than the failed save after the first takes
        if asked(path) != Some(1) {
            thread::sleep(Duration::from_millis(100));
        }
        answer(stream, path, "Open");
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=40).for_each(|number| f.link(&auth(number)));
    let newer = f.board.dir().join("issues.json");
    std::fs::write(&newer, r#"{"version": 99}"#).unwrap();
    let error = f.refresh().unwrap_err();
    assert!(matches!(
        error,
        IssueError::Settings(BoardError::Unavailable(_))
    ));
    assert!(server.requests().len() < 40);
    assert_eq!(
        std::fs::read_to_string(newer).unwrap(),
        r#"{"version": 99}"#
    );
}

#[test]
fn a_keychain_without_the_token_marks_every_issue_and_sends_nothing() {
    let mut f = Fixture::new();
    f.tokens.broken = Some(TokenError::Locked);
    let server = jira("Open");
    f.connect(IssueSystem::Jira, &server.address);
    (1..=3).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(f.problems(), [Some(IssueProblem::NoToken); 3]);
    assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 1);
    assert!(server.requests().is_empty());
}
