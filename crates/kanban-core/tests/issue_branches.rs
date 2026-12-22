use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use kanban_core::issues::{
    read_branches, remotes_to_read, CandidateServers, GitRemote, GitRemotes, IssueCopies,
    IssueServer, ServerAddress,
};
use kanban_core::{
    BoardError, ClaimTarget, FailedRead, GitInfo, IssueKey, IssueProblem, IssueServers,
    IssueValues, Kanban, StaticGitResolver, TaskCommand, TaskView,
};

#[cfg(unix)]
#[path = "fixtures/stalled_git.rs"]
mod stalled_git;

const REPO: &str = "/work/web/.git";
const JIRA: &str = "https://jira.acme.test";
const GITEA: &str = "https://git.acme.test";

fn server(address: &str) -> IssueServer {
    IssueServer::new(ServerAddress::parse(address).unwrap())
}

fn jira_only() -> IssueServers {
    IssueServers {
        jira: Some(server(JIRA)),
        gitea: None,
    }
}

fn gitea_only(address: &str) -> IssueServers {
    IssueServers {
        jira: None,
        gitea: Some(server(address)),
    }
}

fn web() -> Option<GitRemote> {
    GitRemote::parse("https://git.acme.test/acme/web.git")
}

fn shown(keys: Vec<IssueKey>) -> Vec<String> {
    keys.iter().map(IssueKey::shown).collect()
}

#[test]
fn a_branch_names_jira_issues() {
    let none: [&str; 0] = [];
    let named = |branch: &str| {
        let remote = || panic!("only Gitea needs the remote: {branch}");
        shown(jira_only().named_by(branch, remote))
    };
    for branch in [
        "AUTH-123",
        "fix/AUTH-123-redirect",
        "fix/AUTH-123_redirect",
        "bugfix-AUTH-123",
        "dana_AUTH-123",
        "feature/auth-123",
        "auth-123-redirect",
        "Auth-123",
        "KAN-7/AUTH-123",
        "AUTH-123-and-AUTH-123",
        "schön-AUTH-123",
    ] {
        assert_eq!(named(branch), ["AUTH-123"], "{branch}");
    }
    for branch in [
        "main",
        "",
        "/",
        "-",
        "52-new-tokens",
        "2026-12-plan",
        // Kanban's own tasks
        "KAN-33",
        "kan-33-new-tokens",
        "fix/KAN-33",
        // A lowercase word in the middle
        "update-api-2",
        "fix/login-redirect-2",
        "AUTH-0",
        "AUTH-012",
        "AUTH-12a",
        "AUTH-99999999999999999999",
        "release-1.2",
        "x-1",
    ] {
        assert_eq!(named(branch), none, "{branch}");
    }
    // Words with a number that have the form of a key. Only the server knows better.
    assert_eq!(named("utf-8-names"), ["UTF-8"]);
    assert_eq!(named("release-2"), ["RELEASE-2"]);
    assert_eq!(named("v2-3"), ["V2-3"]);

    assert_eq!(
        named("PAY-7-AUTH-123-WEB-3-OPS-4"),
        ["PAY-7", "AUTH-123", "WEB-3"],
        "in their order, and only a few"
    );

    // In capitals, `_` joins the words of one key. Otherwise it ends a word, as `-` does.
    for (branch, key) in [
        ("MY_PROJ-12", "MY_PROJ-12"),
        ("fix/MY_PROJ-12-login", "MY_PROJ-12"),
        ("FIX_AUTH-12", "FIX_AUTH-12"),
        ("A_B-12", "A_B-12"),
        ("feature_AUTH-12", "AUTH-12"),
        ("Fix_AUTH-12", "AUTH-12"),
        ("feature_MY_PROJ-12", "MY_PROJ-12"),
        ("9_AUTH-12", "AUTH-12"),
        ("_AUTH-12", "AUTH-12"),
        ("my_proj-12", ""),
        ("AUTH_-12", ""),
    ] {
        assert_eq!(named(branch).join(" "), key, "{branch}");
    }
}

#[test]
fn a_branch_names_gitea_issues_of_its_repository() {
    let named = |branch: &str| shown(gitea_only(GITEA).named_by(branch, web));
    for branch in [
        "52-new-tokens",
        "52_new_tokens",
        "52",
        "fix/52",
        "feat/52-new-tokens",
        "issue-52",
        "Issue_52",
        "issues/52",
        "issue52",
        "#52-new-tokens",
        "52-2fa-login",
        "AUTH-1/52",
    ] {
        assert_eq!(named(branch), ["acme/web#52"], "{branch}");
    }
    for branch in [
        "main",
        "release-2",
        "release/2",
        "Releases/2",
        "v2-3",
        "2026-12-plan",
        "2026-01-15",
        "1.2",
        "1.x",
        "utf-8-names",
        "fix-52",
        "052-new-tokens",
        "52nd-street",
        "KAN-33",
        "AUTH-123",
    ] {
        let remote = || panic!("{branch} has no number of an issue");
        let named = gitea_only(GITEA).named_by(branch, remote);
        assert!(named.is_empty(), "{branch}");
    }
    assert!(gitea_only(GITEA).named_by("52", || None).is_empty());

    let both = IssueServers {
        jira: Some(server(JIRA)),
        ..gitea_only(GITEA)
    };
    let named = both.named_by("issue-52", web);
    assert_eq!(shown(named), ["ISSUE-52", "acme/web#52"]);
    assert!(IssueServers::default()
        .named_by("AUTH-123/52", web)
        .is_empty());
}

#[test]
fn a_remote_has_to_be_on_the_connected_server() {
    let repository = |remote: &str, server: &str| {
        let named = gitea_only(server).named_by("52", || GitRemote::parse(remote));
        shown(named).pop()
    };
    let (root, port) = (GITEA, "http://git.acme.test:3000");
    let below = "https://acme.test/git";
    for (remote, server) in [
        ("https://git.acme.test/acme/web.git", root),
        ("https://git.acme.test/acme/web", root),
        ("https://git.acme.test/acme/web/\n", root),
        ("https://GIT.acme.test:443/acme/web.git", root),
        ("http://git.acme.test/acme/web.git", root),
        ("https://dana@git.acme.test/acme/web.git", root),
        ("https://dana:not-a-secret@git.acme.test/acme/web.git", root),
        ("http://git.acme.test:3000/acme/web.git", port),
        ("https://acme.test/git/acme/web.git", below),
        // The port of SSH is not the one of the web server, and its path has no base path.
        ("git@git.acme.test:acme/web.git", root),
        ("git@git.acme.test:/acme/web.git", root),
        ("git.acme.test:acme/web", port),
        ("ssh://git@git.acme.test/acme/web.git", port),
        ("ssh://git@git.acme.test:2222/acme/web.git", root),
        ("ssh://git@acme.test:2222/acme/web.git", below),
        ("ssh://git@[::1]:2222/acme/web.git", "http://[::1]:3000"),
        ("git+ssh://git@git.acme.test:2222/acme/web.git", root),
        ("ssh+git://git@git.acme.test/acme/web.git", root),
        ("SSH://git@git.acme.test/acme/web.git", root),
    ] {
        let found = repository(remote, server);
        assert_eq!(
            found.as_deref(),
            Some("acme/web#52"),
            "{remote} on {server}"
        );
    }
    for (remote, server) in [
        ("https://github.com/acme/web.git", root),
        ("git@github.com:acme/web.git", root),
        ("https://git.acme.test:3000/acme/web.git", root),
        ("https://git.acme.test/acme/web.git", port),
        ("https://acme.test/acme/web.git", below),
        ("https://acme.test/github/acme/web.git", below),
        ("https://git.acme.test/git/acme/web.git", root),
        ("https://git.acme.test/web.git", root),
        ("https://git.acme.test", root),
        ("git@gitea:acme/web.git", root),
        ("/Volumes/git.acme.test:acme/web.git", root),
        ("../web.git", root),
        ("file:///git.acme.test/acme/web.git", root),
        ("git://git.acme.test/acme/web.git", root),
        ("", root),
    ] {
        assert_eq!(repository(remote, server), None, "{remote} on {server}");
    }
}

#[test]
fn a_remote_keeps_no_user_name_or_password() {
    for remote in [
        "https://dana:not-a-secret@git.acme.test/acme/web.git",
        "https://dana:not/a-secret@git.acme.test/acme/web.git",
        "https://dana:2/not-a-secret@git.acme.test/acme/web.git",
        "https://dana:not#a?secret@git.acme.test/acme/web.git",
        "ssh://dana:not-a-secret@git.acme.test/acme/web.git",
    ] {
        let kept = format!("{:?}", GitRemote::parse(remote));
        assert!(!kept.contains("dana") && !kept.contains("secret"), "{kept}");
    }
}

fn key(text: &str) -> IssueKey {
    IssueKey::jira(text)
        .or_else(|| IssueKey::gitea(text))
        .unwrap()
}

fn on(branch: &str) -> GitInfo {
    GitInfo {
        repo_id: REPO.into(),
        worktree: "/work/web".into(),
        branch: Some(branch.into()),
    }
}

fn values(at: &str) -> IssueValues {
    IssueValues {
        key: key(at),
        title: "Login redirect drops the query string".into(),
        status: "In Progress".into(),
        assignee: None,
        url: format!("{JIRA}/browse/{at}"),
        read_ms: 0,
    }
}

fn problem(problem: IssueProblem) -> Result<IssueValues, FailedRead> {
    Err(FailedRead { ts_ms: 0, problem })
}

struct Fixture {
    _dir: tempfile::TempDir,
    board: Kanban,
    servers: IssueServers,
    folders: StaticGitResolver,
    /// Counts up, so that each answer is newer than the last
    clock: Cell<u64>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            board: Kanban::open(dir.path()),
            _dir: dir,
            servers: IssueServers {
                jira: Some(server(JIRA)),
                gitea: Some(server(GITEA)),
            },
            folders: StaticGitResolver::default(),
            clock: Cell::new(1_000),
        }
    }

    /// A task that is bound to `branch`
    fn task_on(&self, branch: &str) -> String {
        let task = ClaimTarget::New("Fix login".into());
        let session = format!("codex:{branch}");
        self.board
            .claim(&session, task, Some(&on(branch)), 10)
            .unwrap()
    }

    fn run(&self, id: &str, command: TaskCommand<'_>) {
        self.board.task_op(command, id, None, "user", 20).unwrap();
    }

    fn tasks(&self) -> Vec<TaskView> {
        self.tasks_with(&self.board.issue_copies().load_with_candidates())
    }

    fn tasks_with(&self, copies: &IssueCopies) -> Vec<TaskView> {
        let logs = self.board.read_board_logs().unwrap();
        let mut snapshot = self
            .board
            .project_board(&logs, 100, &self.folders, &|_| false);
        read_branches(&mut snapshot, &logs, &self.servers, copies, |repo_id| {
            assert_eq!(repo_id, REPO);
            web()
        });
        snapshot.tasks
    }

    fn task(&self, id: &str) -> TaskView {
        let mut tasks = self.tasks().into_iter();
        tasks.find(|task| task.id == id).unwrap()
    }

    fn suggested(&self, id: &str) -> Option<String> {
        let issues = self.task(id).branch_issues?;
        issues.suggested().map(|values| values.key.shown())
    }

    /// The keys to ask the server for
    fn open(&self, id: &str) -> Vec<String> {
        let issues = self.task(id).branch_issues;
        let open = issues.iter().flat_map(|issues| issues.open());
        open.map(|issue| issue.key.shown()).collect()
    }

    fn named(&self) -> CandidateServers {
        let tasks = self.tasks().into_iter();
        let issues = tasks.filter_map(|task| task.branch_issues);
        let keys = issues.flat_map(|issues| issues.candidates.into_iter().map(|c| c.issue.key));
        keys.map(|key| {
            let server = self.servers.get(key.system()).unwrap();
            (key, server.id.clone())
        })
        .collect()
    }

    fn answered(&self, key: &IssueKey, mut result: Result<IssueValues, FailedRead>) {
        self.clock.set(self.clock.get() + 1);
        match &mut result {
            Ok(values) => values.read_ms = self.clock.get(),
            Err(failed) => failed.ts_ms = self.clock.get(),
        }
        let copies = self.board.issue_copies();
        let results = [(key.clone(), result)];
        copies
            .record_with_candidates(&results, &self.named())
            .unwrap();
    }
}

#[test]
fn only_an_open_task_without_an_issue_has_a_candidate() {
    let f = Fixture::new();
    let (open, linked, done, archived) = (
        f.task_on("AUTH-1"),
        f.task_on("AUTH-2"),
        f.task_on("AUTH-3"),
        f.task_on("AUTH-4"),
    );
    let without = f.board.create_task("Idea", "user", None, None, 10).unwrap();
    f.run(&linked, TaskCommand::Link(&key("WEB-9")));
    f.run(&done, TaskCommand::Done);
    f.run(&archived, TaskCommand::Done);
    f.run(&archived, TaskCommand::Archive);
    assert_eq!(f.open(&open), ["AUTH-1"]);
    for id in [&linked, &done, &without] {
        assert_eq!(f.task(id).branch_issues, None, "{id}");
    }
    f.run(&done, TaskCommand::Reopen);
    f.run(&archived, TaskCommand::Reopen);
    assert_eq!(f.open(&done), ["AUTH-3"]);
    assert_eq!(f.open(&archived), ["AUTH-4"]);
}

#[test]
fn an_issue_is_suggested_once_the_server_confirmed_it() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1-and-AUTH-2");
    assert_eq!(f.suggested(&id), None);
    f.answered(&key("AUTH-1"), problem(IssueProblem::NotFound));
    assert_eq!(f.suggested(&id), None);
    f.answered(&key("AUTH-2"), Ok(values("AUTH-2")));
    assert_eq!(f.suggested(&id).as_deref(), Some("AUTH-2"));
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    assert_eq!(f.suggested(&id).as_deref(), Some("AUTH-1"), "it is first");
    let branch = f.task(&id).branch_issues.unwrap().branch;
    assert_eq!(branch, "AUTH-1-and-AUTH-2");

    // The server not answering is no reason to take the question back. The issue being gone is one.
    for (trouble, suggested) in [
        (IssueProblem::NoAnswer, Some("AUTH-1")),
        (IssueProblem::UnexpectedAnswer, Some("AUTH-1")),
        (IssueProblem::TokenRefused, Some("AUTH-1")),
        (IssueProblem::NotFound, Some("AUTH-2")),
        (IssueProblem::NoPermission, Some("AUTH-2")),
        (IssueProblem::PullRequest, Some("AUTH-2")),
    ] {
        f.answered(&key("AUTH-1"), problem(trouble));
        assert_eq!(f.suggested(&id).as_deref(), suggested, "{trouble:?}");
    }
}

#[test]
fn copies_without_the_answers_about_branches_name_no_issue() {
    let f = Fixture::new();
    f.task_on("AUTH-1");
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    let copies = f.board.issue_copies().load();
    assert!(!copies.have_candidates());
    let named = f
        .tasks_with(&copies)
        .into_iter()
        .filter_map(|task| task.branch_issues);
    assert_eq!(named.count(), 0, "a round would ask for each again");
}

#[test]
fn an_answer_of_another_connection_confirms_nothing() {
    let mut f = Fixture::new();
    let id = f.task_on("AUTH-1");
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    assert_eq!(f.suggested(&id).as_deref(), Some("AUTH-1"));
    let connected = f.servers.jira.replace(server(JIRA));
    assert_eq!(f.suggested(&id), None, "the same address again");
    let candidates = f.task(&id).branch_issues.unwrap().candidates;
    assert_eq!(candidates[0].issue.last_try, None);
    f.servers.jira = None;
    assert_eq!(f.task(&id).branch_issues, None, "disconnected");
    f.servers.jira = connected;
    assert_eq!(f.suggested(&id).as_deref(), Some("AUTH-1"));
}

#[test]
fn a_declined_or_unlinked_issue_is_never_suggested_for_that_task_again() {
    let f = Fixture::new();
    let (declined, unlinked, by_agent, other) = (
        f.task_on("AUTH-1-redirect"),
        f.task_on("fix/AUTH-1"),
        f.task_on("feature/AUTH-1"),
        f.task_on("AUTH-1-tests"),
    );
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    f.run(&declined, TaskCommand::Decline(&key("AUTH-1")));
    f.run(&unlinked, TaskCommand::Link(&key("AUTH-1")));
    f.run(&unlinked, TaskCommand::Unlink);
    let agent = Some("codex:feature/AUTH-1");
    for command in [TaskCommand::Link(&key("AUTH-1")), TaskCommand::Unlink] {
        f.board
            .task_op(command, &by_agent, agent, "codex", 20)
            .unwrap();
    }
    for id in [&declined, &unlinked, &by_agent] {
        assert_eq!(f.suggested(id), None, "{id}");
        assert!(f.open(id).is_empty(), "nothing is asked for {id}");
    }
    assert_eq!(f.suggested(&other).as_deref(), Some("AUTH-1"));

    f.run(&declined, TaskCommand::Done);
    f.run(&declined, TaskCommand::Reopen);
    assert_eq!(f.suggested(&declined), None);
    f.run(&declined, TaskCommand::Link(&key("AUTH-1")));
    let linked = f.task(&declined).issue.map(|issue| issue.key);
    assert_eq!(linked, Some(key("AUTH-1")), "by hand");
}

#[test]
fn the_next_issue_of_the_branch_is_suggested_after_the_first_was_declined() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1-and-AUTH-2");
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    f.answered(&key("AUTH-2"), Ok(values("AUTH-2")));
    f.run(&id, TaskCommand::Decline(&key("AUTH-1")));
    assert_eq!(f.suggested(&id).as_deref(), Some("AUTH-2"));
}

#[test]
fn an_issue_that_moved_is_declined_by_its_new_key() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1");
    f.answered(&key("AUTH-1"), Ok(values("PAY-9")));
    assert_eq!(f.suggested(&id).as_deref(), Some("PAY-9"));
    f.run(&id, TaskCommand::Decline(&key("PAY-9")));
    assert_eq!(f.suggested(&id), None);
    assert!(f.open(&id).is_empty());
    // A later round keeps the copy, which is all that says where AUTH-1 is now.
    f.answered(&key("WEB-1"), problem(IssueProblem::NotFound));
    assert!(f.open(&id).is_empty());
}

#[test]
fn an_answer_to_a_suggestion_leaves_the_task_as_it_was() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1");
    let before = f.board.task_detail(&id, 100).unwrap();
    let named = key("AUTH-1");
    let decline = TaskCommand::Decline(&named);
    f.run(&id, decline);
    f.run(&id, decline);
    assert_eq!(f.board.task_detail(&id, 100).unwrap(), before);
    let log = fs::read_to_string(f.board.store().path()).unwrap();
    let written: Vec<_> = log.lines().skip(2).collect();
    let op =
        r#"{"v":1,"ts_ms":20,"op":"decline","task":"KAN-1","by":"user","issue":"jira:AUTH-1"}"#;
    assert_eq!(written, [op], "once");

    for command in [decline, TaskCommand::LinkSuggested(&named)] {
        for (session, by) in [(Some("codex:a"), "user"), (None, "agent")] {
            let error = f.board.task_op(command, &id, session, by, 30).unwrap_err();
            assert!(matches!(error, BoardError::Invalid(_)), "{error}");
        }
    }
}

#[test]
fn a_suggestion_does_not_replace_a_link_that_came_first() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1");
    let (named, other) = (key("AUTH-1"), key("acme/web#52"));
    let suggested = TaskCommand::LinkSuggested(&named);
    f.run(&id, TaskCommand::Link(&other));
    let error = f.board.task_op(suggested, &id, None, "user", 30);
    let message = "KAN-1 is already linked to an issue";
    assert!(matches!(error, Err(BoardError::Invalid(text)) if text == message));
    assert_eq!(f.task(&id).issue.unwrap().key, other);

    f.run(&id, TaskCommand::Unlink);
    f.run(&id, suggested);
    assert_eq!(f.task(&id).issue.unwrap().key, named);
    f.run(&id, suggested);
}

#[test]
fn the_branch_is_the_one_of_the_newest_session() {
    let mut f = Fixture::new();
    let id = f.task_on("AUTH-1");
    let mut events = String::new();
    for (session, branch, ts_ms) in [
        ("older", "AUTH-2", 13),
        ("newest", "AUTH-3", 15),
        ("newer", "AUTH-4", 14),
    ] {
        let cwd = format!("/work/{session}");
        let task = ClaimTarget::Existing(id.clone());
        let key = format!("codex:{session}");
        f.board.claim(&key, task, None, 11).unwrap();
        events += &format!(
            r#"{{"ts_ms":{ts_ms},"agent":"codex","session_id":"{session}","event":"UserPromptSubmit","cwd":"{cwd}"}}"#
        );
        events += "\n";
        f.folders = f.folders.with(&cwd, REPO, &cwd, Some(branch));
    }
    assert_eq!(f.open(&id), ["AUTH-1"], "no session is known yet");
    fs::write(f.board.dir().join("events.jsonl"), events).unwrap();
    assert_eq!(f.open(&id), ["AUTH-3"]);
}

#[test]
fn copies_of_candidates_live_as_long_as_a_branch_names_them() {
    let f = Fixture::new();
    let file = || -> serde_json::Value {
        let text = fs::read(f.board.dir().join("issues.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    };
    let (first, second) = (f.task_on("AUTH-1"), f.task_on("AUTH-2"));
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    f.answered(&key("AUTH-2"), problem(IssueProblem::NotFound));
    let id = &f.servers.jira.as_ref().unwrap().id;
    assert_eq!(file()["candidates"]["jira:AUTH-1"]["server"], *id);
    let kept = |section: &str| {
        let file = file();
        let entries = file[section].as_object().into_iter().flatten();
        entries.map(|(key, _)| key.clone()).collect::<Vec<_>>()
    };
    assert_eq!(kept("candidates"), ["jira:AUTH-1", "jira:AUTH-2"]);
    assert!(kept("issues").is_empty(), "no task links to them");

    // `kan link` and the link sheet save only the issue that they read.
    f.run(&first, TaskCommand::Link(&key("AUTH-1")));
    let linked = [(key("AUTH-1"), Ok(values("AUTH-1")))];
    f.board.issue_copies().record(&linked).unwrap();
    assert_eq!(kept("issues"), ["jira:AUTH-1"]);
    assert_eq!(kept("candidates"), ["jira:AUTH-1", "jira:AUTH-2"]);

    f.run(&second, TaskCommand::Done);
    f.answered(&key("AUTH-1"), Ok(values("AUTH-1")));
    assert!(kept("candidates").is_empty());
    assert_eq!(kept("issues"), ["jira:AUTH-1"]);
}

#[test]
fn two_answers_differ_only_in_what_the_board_shows() {
    let f = Fixture::new();
    let id = f.task_on("AUTH-1-and-AUTH-2");
    let now = || f.task(&id).branch_issues.unwrap();
    let unread = now();
    f.answered(&key("AUTH-1"), problem(IssueProblem::NotFound));
    assert!(now().says_the_same(&unread));
    f.answered(&key("AUTH-2"), Ok(values("AUTH-2")));
    let confirmed = now();
    assert!(!confirmed.says_the_same(&unread));
    f.answered(&key("AUTH-2"), Ok(values("AUTH-2")));
    assert_ne!(now(), confirmed);
    assert!(now().says_the_same(&confirmed));
    let closed = IssueValues {
        status: "Done".into(),
        ..values("AUTH-2")
    };
    f.answered(&key("AUTH-2"), Ok(closed));
    assert!(!now().says_the_same(&confirmed));
    f.run(&id, TaskCommand::Decline(&key("AUTH-1")));
    assert!(!now().says_the_same(&confirmed), "it is not asked for");
}

fn git(dir: &Path, args: &[&str]) {
    let run = Command::new("git").arg("-C").arg(dir).args(args).output();
    let out = run.unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn repo_id(folder: &Path) -> String {
    fs::canonicalize(folder)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// What one reading of the board finds
fn read(remotes: &mut GitRemotes, repo_id: &str) -> Option<GitRemote> {
    remotes.start(&[repo_id]);
    remotes.origin(repo_id)
}

#[test]
fn the_remote_of_a_repository_is_read_once() {
    let dir = tempfile::tempdir().unwrap();
    let repository = dir.path().join("web");
    fs::create_dir(&repository).unwrap();
    git(&repository, &["init", "-q"]);
    let id = repo_id(&repository.join(".git"));
    let mut remotes = GitRemotes::default();
    let mut early = GitRemotes::default();
    assert_eq!(read(&mut early, &id), None);
    assert_eq!(read(&mut remotes, "/nowhere/.git"), None);

    let with_password = "https://dana:not-a-secret@git.acme.test/acme/web.git";
    git(&repository, &["remote", "add", "origin", with_password]);
    git(
        &repository,
        &["remote", "add", "upstream", "https://github.com/acme/web"],
    );
    assert_eq!(read(&mut remotes, &id), web());
    assert_eq!(read(&mut early, &id), None, "read a moment ago");
    git(
        &repository,
        &[
            "remote",
            "set-url",
            "origin",
            "https://git.acme.test/acme/api",
        ],
    );
    assert_eq!(read(&mut remotes, &id), web(), "read a moment ago");
}

#[test]
fn git_applies_the_users_short_forms_to_a_remote() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "--bare"]);
    git(dir.path(), &["remote", "add", "origin", "work:acme/web"]);
    git(
        dir.path(),
        &["config", "url.https://git.acme.test/.insteadOf", "work:"],
    );
    let id = repo_id(dir.path());
    assert_eq!(read(&mut GitRemotes::default(), &id), web());
}

#[cfg(unix)]
#[test]
fn a_repository_that_does_not_answer_costs_one_short_wait() {
    let dir = tempfile::tempdir().unwrap();
    let stalled = stalled_git::StalledGit::new(dir.path());
    let id = repo_id(&dir.path().join(".git"));
    let config = dir.path().join(".git/config");
    let mut text = fs::read_to_string(&config).unwrap();
    text += "[remote \"origin\"]\n\turl = git@git.acme.test:acme/web.git\n";
    fs::write(&config, text).unwrap();

    let mut remotes = GitRemotes::default();
    let started = Instant::now();
    for _ in 0..50 {
        assert_eq!(read(&mut remotes, &id), None);
    }
    assert!(started.elapsed() < Duration::from_secs(3));

    stalled.answer();
    let deadline = Instant::now() + Duration::from_secs(10);
    while read(&mut remotes, &id).is_none() {
        assert!(Instant::now() < deadline, "the late answer never counted");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn repositories_that_do_not_answer_share_their_wait() {
    let dirs: Vec<_> = (0..12).map(|_| tempfile::tempdir().unwrap()).collect();
    let stalled: Vec<_> = dirs
        .iter()
        .map(|dir| stalled_git::StalledGit::new(dir.path()))
        .collect();
    let ids: Vec<_> = dirs
        .iter()
        .map(|dir| repo_id(&dir.path().join(".git")))
        .collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut remotes = GitRemotes::default();
    let started = Instant::now();
    remotes.start(&ids);
    for id in &ids {
        assert_eq!(remotes.origin(id), None);
    }
    // One after the other, they would wait 300 ms each. Those after the first 8 wait for a later reading.
    assert!(
        started.elapsed() < Duration::from_millis(1_500),
        "{:?}",
        started.elapsed()
    );
    drop(stalled);
}

#[test]
fn git_reads_only_the_remotes_of_branches_with_a_number() {
    let mut f = Fixture::new();
    f.task_on("52-new-tokens");
    f.task_on("AUTH-1");
    let done = f.task_on("53-old");
    f.run(&done, TaskCommand::Done);
    let linked = f.task_on("54-linked");
    f.run(&linked, TaskCommand::Link(&key("AUTH-2")));
    let logs = f.board.read_board_logs().unwrap();
    let snapshot = f.board.project_board(&logs, 100, &f.folders, &|_| false);
    assert_eq!(remotes_to_read(&snapshot, &f.servers), [REPO]);
    f.servers.gitea = None;
    assert!(remotes_to_read(&snapshot, &f.servers).is_empty());
}

#[test]
fn every_worktree_of_a_repository_has_its_remote() {
    let dir = tempfile::tempdir().unwrap();
    let (repository, worktree) = (dir.path().join("web"), dir.path().join("tokens"));
    fs::create_dir(&repository).unwrap();
    git(&repository, &["init", "-q", "-b", "main"]);
    git(
        &repository,
        &["remote", "add", "origin", "git@git.acme.test:acme/web.git"],
    );
    let commit = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@acme.test",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "one",
    ];
    git(&repository, &commit);
    let path = worktree.to_str().unwrap();
    git(
        &repository,
        &["worktree", "add", "-q", "-b", "52-tokens", path],
    );
    let info = kanban_core::git::resolve_within(path, Duration::from_secs(10)).unwrap();
    assert_eq!(info.branch.as_deref(), Some("52-tokens"));
    let origin = read(&mut GitRemotes::default(), &info.repo_id);
    let named = gitea_only(GITEA).named_by("52-tokens", || origin);
    assert_eq!(shown(named), ["acme/web#52"]);
}
