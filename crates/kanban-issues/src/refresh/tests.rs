use super::*;
use crate::certificate::tests::{TestAuthority, Validity};
use crate::connection::tests::server::{respond, Server};
use crate::token::{Token, TokenError};
use kanban_core::issues::{read_branches, GitRemote, IssueServer, ServerAddress};
use kanban_core::{ClaimTarget, GitInfo, Kanban, NoGit, TaskCommand, TaskView};
use serde_json::Value;
use std::fs;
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

    fn refresh(&self) -> Result<bool, IssueError> {
        let issues = Issues::new(self.board.issue_servers(), self.tokens.clone());
        issues.refresh(&self.linked(), None, &self.board.issue_copies(), &self.gate)
    }

    /// A task that is bound to `branch` of the repository acme/web
    fn task_on(&self, branch: &str) -> String {
        let git = GitInfo {
            repo_id: "/work/web/.git".into(),
            worktree: "/work/web".into(),
            branch: Some(branch.into()),
        };
        let sessions = self.board.store().load().unwrap().claims.len();
        let task = ClaimTarget::New("A task".into());
        let session = format!("codex:{sessions}");
        self.board.claim(&session, task, Some(&git), 1).unwrap()
    }

    fn board(&self) -> Vec<TaskView> {
        let logs = self.board.read_board_logs().unwrap();
        let mut board = self
            .board
            .project_board(&logs, now_ms(), &NoGit, &|_| false);
        let servers = self.board.issue_servers().load().unwrap();
        let copies = self.board.issue_copies().load_with_candidates();
        read_branches(&mut board, &logs, &servers, &copies, |_| {
            let address = servers.gitea.as_ref()?.address.to_string();
            GitRemote::parse(&format!("{address}/acme/web.git"))
        });
        board.tasks
    }

    fn named(&self) -> Vec<Candidate> {
        let issues = self.board().into_iter().filter_map(|t| t.branch_issues);
        issues.flat_map(|issues| issues.candidates).collect()
    }

    /// The refresh of a board that suggests issues, until `wanted` says otherwise
    fn refresh_while(&self, wanted: &(dyn Fn() -> bool + Sync)) {
        let issues = Issues::new(self.board.issue_servers(), self.tokens.clone());
        let candidates = Candidates {
            named: self.named(),
            wanted,
        };
        let copies = self.board.issue_copies();
        issues
            .refresh(&self.linked(), Some(&candidates), &copies, &self.gate)
            .unwrap();
    }

    fn refresh_all(&self) {
        self.refresh_while(&|| true);
    }

    fn suggested(&self) -> Vec<String> {
        let issues = self.board().into_iter().filter_map(|t| t.branch_issues);
        let suggested = issues.filter_map(|issues| Some(issues.suggested()?.key.shown()));
        suggested.collect()
    }

    /// As if every saved answer were this much older
    fn age_answers(&self, ms: u64) {
        let file = self.board.dir().join("issues.json");
        let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for section in ["issues", "candidates"] {
            let entries = saved[section].as_object_mut().into_iter().flatten();
            for (_, entry) in entries {
                for pointer in ["/last_try/ts_ms", "/values/read_ms"] {
                    if let Some(time) = entry.pointer_mut(pointer) {
                        *time = (time.as_u64().unwrap() - ms).into();
                    }
                }
            }
        }
        fs::write(&file, saved.to_string()).unwrap();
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
    assert!(!f.refresh().unwrap());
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
fn a_changed_certificate_costs_one_connection_and_marks_every_issue() {
    let f = Fixture::new();
    let good = jira("In Progress");
    f.connect(IssueSystem::Jira, &good.address);
    (1..=20).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    let authority = TestAuthority::new();
    let (trusted, shown) = (
        authority.issue(&["localhost"], Validity::long()),
        authority.issue(&["localhost"], Validity::long()),
    );
    let server = shown.serve("{}");
    let pinned = IssueServer {
        trusted_certificate: Some(trusted.trusted()),
        ..IssueServer::new(ServerAddress::parse(&server.address).unwrap())
    };
    f.board
        .issue_servers()
        .connect(IssueSystem::Jira, pinned)
        .unwrap();
    f.refresh().unwrap();
    assert_eq!((server.connections(), server.requests().len()), (1, 0));
    assert_eq!(f.problems(), [Some(IssueProblem::CertificateChanged); 20]);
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
        assert!(!f.refresh().unwrap(), "it answered");
        assert_eq!(server.requests().len(), 2, "{status}");
        assert_eq!(f.problems(), [Some(problem); 20]);
    }
    let f = Fixture::new();
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    f.connect(IssueSystem::Jira, &address);
    (1..=20).for_each(|number| f.link(&auth(number)));
    assert!(f.refresh().unwrap(), "it didn’t answer");
    assert_eq!(f.problems(), [Some(IssueProblem::NoAnswer); 20]);
}

#[test]
fn an_address_without_jira_says_nothing_about_an_issue() {
    for status in ["502 Bad Gateway", "404 Not Found"] {
        let f = Fixture::new();
        let server = Server::new(move |path, stream| match asked(path) {
            Some(_) => respond(stream, status, ""),
            None => respond(stream, "404 Not Found", ""),
        });
        f.connect(IssueSystem::Jira, &server.address);
        (1..=5).for_each(|number| f.link(&auth(number)));
        f.refresh().unwrap();
        assert_eq!(server.requests().len(), 2, "{status}");
        let problem = Some(IssueProblem::UnexpectedAnswer);
        assert_eq!(f.problems(), [problem; 5], "{status}");
    }
}

#[test]
fn a_first_issue_that_is_gone_costs_one_check_and_the_others_none() {
    let f = Fixture::new();
    let server = Server::new(|path, stream| match asked(path) {
        Some(1..=5) => respond(stream, "404 Not Found", "{}"),
        _ => answer(stream, path, "Open"),
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=10).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(paths(&server)[1], CHECK);
    assert_eq!(server.requests().len(), 11);
    for number in 1..=10 {
        let gone = (number <= 5).then_some(IssueProblem::NotFound);
        assert_eq!(f.problem(&auth(number)), gone, "{number}");
    }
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

/// A Jira that answers as many requests as the test allows, and then says that it is busy
fn limited_jira() -> (Server, Arc<AtomicUsize>) {
    let budget = Arc::new(AtomicUsize::new(0));
    let left = budget.clone();
    let server = Server::new(move |path, stream| {
        let taken = left.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        match taken {
            Ok(_) => answer(stream, path, "Open"),
            Err(_) => respond(stream, "429 Too Many Requests", ""),
        }
    });
    (server, budget)
}

#[test]
fn a_server_that_limits_requests_gets_to_every_issue() {
    // In the second case, some rounds get no answer at all and mark every issue.
    for budgets in [vec![10; 6], [10, 0].repeat(6)] {
        let f = Fixture::new();
        let (server, budget) = limited_jira();
        f.connect(IssueSystem::Jira, &server.address);
        (1..=30).for_each(|number| f.link(&auth(number)));
        for allowed in &budgets {
            budget.store(*allowed, Ordering::SeqCst);
            f.refresh().unwrap();
            thread::sleep(Duration::from_millis(2));
        }
        let unread = (1..=30).filter(|number| f.status(&auth(*number)).is_none());
        assert_eq!(unread.collect::<Vec<_>>(), [0; 0], "{budgets:?}");
    }
}

#[test]
fn a_server_that_fails_after_it_gave_an_issue_leaves_the_rest_as_they_were() {
    let f = Fixture::new();
    let (server, budget) = limited_jira();
    f.connect(IssueSystem::Jira, &server.address);
    (1..=30).for_each(|number| f.link(&auth(number)));
    budget.store(10, Ordering::SeqCst);
    f.refresh().unwrap();
    let busy = Some(IssueProblem::Unavailable);
    let tried = f.problems().into_iter().filter(|problem| *problem == busy);
    assert_eq!(tried.count(), 0, "{:?}", f.problems());
    let asked = server.requests().len();
    assert!(asked <= 10 + REQUESTS_AT_ONCE + 1, "{asked} requests");
}

#[test]
fn issues_that_a_busy_server_turned_away_are_asked_for_first_next_time() {
    let f = Fixture::new();
    let (server, budget) = limited_jira();
    f.connect(IssueSystem::Jira, &server.address);
    (1..=3).for_each(|number| f.link(&auth(number)));
    budget.store(1, Ordering::SeqCst);
    f.refresh().unwrap();
    let read: Vec<_> = (1..=3).filter(|n| f.status(&auth(*n)).is_some()).collect();
    assert_eq!(read.len(), 1, "{read:?}");
    let unread = (1..=3).filter(|n| !read.contains(n));
    for number in unread {
        assert_eq!(f.issue(&auth(number)).last_try, None, "{number}");
    }
}

#[test]
fn the_issue_with_the_oldest_try_is_first() {
    let issues = [
        tried(1, Some(30), Some(30)),
        tried(2, Some(20), Some(9)),
        tried(3, None, None),
        tried(4, Some(20), None),
        tried(5, Some(20), Some(4)),
        tried(6, Some(10), Some(10)),
        tried(7, Some(5), None),
    ];
    let asks = asks_of(IssueSystem::Jira, &issues, None);
    let order: Vec<_> = asks.into_iter().map(|ask| ask.key).collect();
    assert_eq!(order, [3, 7, 6, 4, 5, 2, 1].map(auth));
}

#[test]
fn what_branches_name_comes_after_every_linked_issue() {
    let linked = [tried(1, Some(30), Some(30)), tried(2, None, None)];
    let named = [
        tried(3, Some(1), Some(1)),
        tried(4, None, None),
        tried(2, None, None),
    ];
    let candidates = Candidates {
        named: named
            .map(|issue| Candidate {
                issue,
                declined: false,
            })
            .into(),
        wanted: &|| true,
    };
    let asks = asks_of(IssueSystem::Jira, &linked, Some(&candidates));
    let order = asks.into_iter().map(|ask| (ask.key, ask.is_candidate));
    let expected = [(2, false), (1, false), (4, true), (3, true)];
    assert_eq!(
        order.collect::<Vec<_>>(),
        expected.map(|(n, c)| (auth(n), c))
    );
}

/// An issue of AUTH that was last tried at `last_try`, and read at `read_ms`
fn tried(number: u64, last_try: Option<u64>, read_ms: Option<u64>) -> TaskIssue {
    TaskIssue {
        key: auth(number),
        shown_key: auth(number).shown(),
        values: read_ms.map(|read_ms| IssueValues {
            key: auth(number),
            title: "Fix login".into(),
            status: "Open".into(),
            assignee: None,
            url: "https://jira.acme.test".into(),
            read_ms,
        }),
        last_try: last_try.map(|ts_ms| kanban_core::issues::IssueTry {
            ts_ms,
            problem: (Some(ts_ms) != read_ms).then_some(IssueProblem::Unavailable),
        }),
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
fn a_failure_after_the_gate_closed_costs_no_check() {
    let f = Fixture::new();
    let (arrived, latch) = (Latch::default(), Latch::default());
    let server = {
        let (arrived, latch) = (arrived.clone(), latch.clone());
        Server::new(move |_, stream| {
            arrived.open();
            latch.wait();
            respond(stream, "500 Oops", "");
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
    assert_eq!(issues_asked(&server), [1]);
    assert_eq!(server.requests().len(), 1);
}

/// Runs a round that waits for its first answer while `meanwhile` runs. That answer is a failure when `fails`.
fn round_during(f: &Fixture, fails: bool, meanwhile: impl FnOnce()) -> Server {
    let (arrived, latch) = (Latch::default(), Latch::default());
    let server = {
        let (arrived, latch) = (arrived.clone(), latch.clone());
        Server::new(move |path, stream| {
            arrived.open();
            latch.wait();
            match fails {
                true => respond(stream, "500 Oops", ""),
                false => answer(stream, path, "From the old server"),
            }
        })
    };
    f.connect(IssueSystem::Jira, &server.address);
    thread::scope(|scope| {
        let round = scope.spawn(|| f.refresh());
        arrived.wait();
        meanwhile();
        latch.open();
        round.join().unwrap().unwrap();
    });
    server
}

#[test]
fn a_server_that_was_disconnected_gets_no_more_requests_and_changes_nothing() {
    for fails in [false, true] {
        let f = Fixture::new();
        (1..=20).for_each(|number| f.link(&auth(number)));
        let server = round_during(&f, fails, || {
            let servers = f.board.issue_servers();
            let id = servers.load().unwrap().jira.unwrap().id;
            servers.disconnect(IssueSystem::Jira, &id).unwrap();
        });
        assert_eq!(server.requests().len(), 1);
        assert!(!f.board.dir().join("issues.json").exists());
    }
}

#[test]
fn a_replaced_server_saves_nothing_over_the_values_of_the_new_one() {
    for fails in [false, true] {
        let f = Fixture::new();
        (1..=20).for_each(|number| f.link(&auth(number)));
        let new = jira("From the new server");
        let old = round_during(&f, fails, || {
            f.connect(IssueSystem::Jira, &new.address);
            f.refresh().unwrap();
        });
        assert_eq!(old.requests().len(), 1);
        assert_eq!(new.requests().len(), 20);
        assert_eq!(f.problems(), [None; 20]);
        for number in 1..=20 {
            let status = f.status(&auth(number));
            assert_eq!(status.as_deref(), Some("From the new server"), "{number}");
        }
    }
}

#[test]
fn the_other_server_goes_on_after_one_was_disconnected() {
    let f = Fixture::new();
    let gitea = Server::new(|_, stream| respond(stream, "404 Not Found", ""));
    f.connect(IssueSystem::Gitea, &gitea.address);
    (1..=5).for_each(|number| f.link(&auth(number)));
    f.link(&web(45));
    let jira = round_during(&f, false, || {
        let servers = f.board.issue_servers();
        let id = servers.load().unwrap().jira.unwrap().id;
        servers.disconnect(IssueSystem::Jira, &id).unwrap();
    });
    assert_eq!(jira.requests().len(), 1);
    assert_eq!(f.problem(&web(45)), Some(IssueProblem::UnexpectedAnswer));
    assert_eq!(f.issue(&auth(1)).last_try, None);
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

#[test]
fn a_token_refused_during_a_round_marks_every_issue_left() {
    let f = Fixture::new();
    let checked = Latch::default();
    let check = checked.clone();
    let server = Server::new(move |path, stream| match asked(path) {
        Some(1) => answer(stream, path, "Open"),
        Some(2) => respond(stream, "500 Oops", ""),
        Some(_) => {
            checked.wait();
            respond(stream, "401 Unauthorized", "{}");
        }
        None => {
            check.open();
            respond(stream, "401 Unauthorized", "{}");
        }
    });
    f.connect(IssueSystem::Jira, &server.address);
    (1..=20).for_each(|number| f.link(&auth(number)));
    f.refresh().unwrap();
    assert_eq!(f.problem(&auth(1)), None);
    for number in 2..=20 {
        let problem = f.problem(&auth(number));
        assert_eq!(problem, Some(IssueProblem::TokenRefused), "{number}");
    }
    assert!(
        server.requests().len() <= 2 + REQUESTS_AT_ONCE,
        "{:?}",
        paths(&server)
    );
}

/// Has the first ten issues of the project AUTH, and none of any other.
fn jira_with_ten_issues() -> Server {
    Server::new(|path, stream| match asked(path) {
        Some(1..=10) => answer(stream, path, "Open"),
        None if path == CHECK => answer(stream, path, "Open"),
        _ => respond(stream, "404 Not Found", "{}"),
    })
}

const HOUR: u64 = 60 * 60 * 1000;

#[test]
fn what_branches_name_is_asked_for_once_with_the_linked_issues() {
    let f = Fixture::new();
    let server = jira_with_ten_issues();
    f.connect(IssueSystem::Jira, &server.address);
    f.link(&auth(1));
    for branch in [
        "fix/AUTH-1",
        "auth-2-redirect",
        "AUTH-2-tests",
        "AUTH-50",
        "utf-8-names",
        "KAN-3",
        "52-new-tokens",
        "main-page",
    ] {
        f.task_on(branch);
    }
    f.refresh_all();
    let mut asked = paths(&server);
    asked.sort_unstable();
    let issue = |key: &str| format!("/rest/api/2/issue/{key}?fields=summary,status,assignee");
    let expected = ["AUTH-1", "AUTH-2", "AUTH-50", "UTF-8"].map(issue);
    assert_eq!(asked, expected);
    assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 1);
    assert_eq!(f.suggested(), ["AUTH-1", "AUTH-2", "AUTH-2"]);
    assert_eq!(f.status(&auth(1)).as_deref(), Some("Open"));
}

#[test]
fn an_answer_about_a_candidate_counts_for_an_hour() {
    let f = Fixture::new();
    let server = jira_with_ten_issues();
    f.connect(IssueSystem::Jira, &server.address);
    f.task_on("AUTH-1");
    f.task_on("utf-8-names");
    // A round whose first answer is a 404 also checks the server.
    let reads = || paths(&server).iter().filter(|path| *path != CHECK).count();
    f.refresh_all();
    assert_eq!(reads(), 2);
    f.refresh_all();
    f.age_answers(HOUR - 60_000);
    f.refresh_all();
    assert_eq!(reads(), 2, "less than an hour");
    assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 1);
    f.age_answers(60_000);
    f.refresh_all();
    assert_eq!(reads(), 4);
    assert_eq!(f.suggested(), ["AUTH-1"]);

    f.link(&auth(2));
    f.refresh_all();
    f.refresh_all();
    assert_eq!(
        issues_asked(&server)[2..]
            .iter()
            .filter(|n| **n == 2)
            .count(),
        2
    );
    assert_eq!(reads(), 6, "a linked issue is read each time");
}

#[test]
fn an_issue_that_is_created_later_is_found() {
    let f = Fixture::new();
    let created = Arc::new(AtomicBool::new(false));
    let exists = created.clone();
    let server = Server::new(move |path, stream| match exists.load(Ordering::SeqCst) {
        true => answer(stream, path, "Open"),
        false => respond(stream, "404 Not Found", "{}"),
    });
    f.connect(IssueSystem::Jira, &server.address);
    f.task_on("AUTH-7");
    f.refresh_all();
    created.store(true, Ordering::SeqCst);
    f.age_answers(HOUR);
    f.refresh_all();
    assert_eq!(f.suggested(), ["AUTH-7"]);
}

#[test]
fn a_candidate_that_a_busy_server_turned_away_keeps_its_place() {
    let f = Fixture::new();
    let (server, budget) = limited_jira();
    f.connect(IssueSystem::Jira, &server.address);
    f.link(&auth(1));
    f.task_on("AUTH-2");
    budget.store(1, Ordering::SeqCst);
    f.refresh_all();
    let tries = || f.named().into_iter().map(|named| named.issue.last_try);
    assert_eq!(tries().collect::<Vec<_>>(), [None]);
    budget.store(2, Ordering::SeqCst);
    f.refresh_all();
    assert_eq!(f.suggested(), ["AUTH-2"]);
}

#[test]
fn a_server_that_is_down_costs_candidates_no_more_requests_than_linked_issues() {
    for (status, requests) in [("401 Unauthorized", 1), ("503 Service Unavailable", 2)] {
        let f = Fixture::new();
        let server = Server::new(move |_, stream| respond(stream, status, "{}"));
        f.connect(IssueSystem::Jira, &server.address);
        for number in 1..=20 {
            f.task_on(&format!("AUTH-{number}"));
        }
        f.refresh_all();
        assert_eq!(server.requests().len(), requests, "{status}");
        assert_eq!(f.suggested(), [""; 0]);
        f.refresh_all();
        let again = server.requests().len();
        assert_eq!(again, 2 * requests, "it says nothing about an issue");
    }
}

#[test]
fn without_a_candidate_or_a_connected_server_nothing_is_asked() {
    let f = Fixture::new();
    f.task_on("AUTH-1");
    f.refresh_all();
    let server = jira_with_ten_issues();
    f.connect(IssueSystem::Gitea, &server.address);
    f.refresh_all();

    let without = Fixture::new();
    without.connect(IssueSystem::Jira, &server.address);
    without.task_on("52-new-tokens");
    without.task_on("KAN-3-tokens");
    let declined = without.task_on("AUTH-1");
    let named = auth(1);
    let decline = TaskCommand::Decline(&named);
    let answer = without.board.task_op(decline, &declined, None, "user", 2);
    answer.unwrap();
    without.refresh_all();
    for f in [&f, &without] {
        assert_eq!(f.tokens.reads.load(Ordering::SeqCst), 0);
        assert!(!f.board.dir().join("issues.json").exists());
    }
    assert!(server.requests().is_empty());
}

#[test]
fn linked_issues_come_before_what_branches_name() {
    let f = Fixture::new();
    let server = jira_with_ten_issues();
    f.connect(IssueSystem::Jira, &server.address);
    f.task_on("AUTH-1");
    f.link(&auth(2));
    f.refresh_all();
    assert_eq!(issues_asked(&server)[0], 2);
}

#[test]
fn no_candidate_is_asked_for_after_suggestions_were_turned_off() {
    let f = Fixture::new();
    let on = Arc::new(AtomicBool::new(true));
    let turned = on.clone();
    let server = Server::new(move |path, stream| {
        turned.store(false, Ordering::SeqCst);
        answer(stream, path, "Open");
    });
    f.connect(IssueSystem::Jira, &server.address);
    for number in 1..=20 {
        f.task_on(&format!("AUTH-{number}"));
    }
    f.refresh_while(&|| on.load(Ordering::SeqCst));
    assert_eq!(server.requests().len(), 1);
    f.link(&auth(30));
    f.refresh_while(&|| on.load(Ordering::SeqCst));
    assert_eq!(issues_asked(&server)[1..], [30], "linked issues are read");
}

#[test]
fn a_gitea_pull_request_is_no_suggestion() {
    let f = Fixture::new();
    let server = Server::new(|path, stream| {
        let number = path.strip_prefix("/api/v1/repos/acme/web/issues/").unwrap();
        let pull_request = if number == "53" { "{}" } else { "null" };
        let body = format!(
            r#"{{"number": {number}, "title": "New tokens", "state": "open", "assignees": null,
                "pull_request": {pull_request}, "repository": {{"full_name": "acme/web"}}}}"#
        );
        respond(stream, "200 OK", &body);
    });
    f.connect(IssueSystem::Gitea, &server.address);
    f.task_on("52-new-tokens");
    f.task_on("53-more-tokens");
    f.refresh_all();
    f.refresh_all();
    assert_eq!(f.suggested(), ["acme/web#52"]);
    assert_eq!(server.requests().len(), 2);
}
