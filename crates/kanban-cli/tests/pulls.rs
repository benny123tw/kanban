use kanban_core::issues::{IssueServer, IssueTry, ServerAddress, ServerSystem};
use kanban_core::pulls::{
    BranchListing, CheckState, PullCheck, PullReviewer, PullsFound, ServerTry, Verdict,
};
use kanban_core::{
    now_ms, ClaimTarget, FailedRead, GitInfo, IssueProblem, IssueSystem, Kanban, PullKey,
    PullState, PullValues, TaskCommand,
};
use serde_json::{json, Value};
use std::process::{Command, Stdio};

const REPO: &str = "/work/web/.git";
const BRANCH: &str = "fix/AUTH-123-redirect";

struct Fixture {
    root: tempfile::TempDir,
    board: Kanban,
    server: IssueServer,
    task: String,
}

impl Fixture {
    /// The task is bound to the branch, and the Gitea server is connected but out of reach: `kan` never asks it.
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let board = Kanban::open(root.path().join("data"));
        let server = IssueServer::new(ServerAddress::parse("https://git.acme.test").unwrap());
        let store = board.issue_servers();
        store.connect(IssueSystem::Gitea, server.clone()).unwrap();
        let git = GitInfo {
            repo_id: REPO.into(),
            worktree: "/work/web".into(),
            branch: Some(BRANCH.into()),
        };
        let task = ClaimTarget::New("Fix the login redirect".into());
        let task = board.claim("codex:a1", task, Some(&git), 1).unwrap();
        Self {
            root,
            board,
            server,
            task,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kan"));
        command.args(args).current_dir(self.root.path());
        command
            .env("HOME", self.root.path())
            .env("KANBAN_HOME", self.board.dir());
        for name in [
            "KANBAN_SESSION",
            "CLAUDE_CODE_SESSION_ID",
            "CODEX_SESSION_ID",
            "ALL_PROXY",
            "all_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn kan(&self, args: &[&str]) -> String {
        let output = self.command(args).stdin(Stdio::null()).output().unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{err}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.kan(&[args, &["--json"]].concat())).unwrap()
    }

    fn record(&self, found: PullsFound) {
        self.board.pull_copies().record(&found).unwrap();
    }

    fn listed(&self, numbers: &[u64]) {
        self.record(PullsFound {
            branches: vec![BranchListing {
                repo_id: REPO.into(),
                branch: BRANCH.into(),
                server: self.server.id.clone(),
                pulls: numbers.iter().map(|n| pull(*n)).collect(),
                listed_ms: now_ms(),
                tasks: Vec::new(),
            }],
            branch_tasks: [((REPO.into(), BRANCH.into()), vec![self.task.clone()])].into(),
            ..PullsFound::default()
        });
    }

    fn read(&self, values: PullValues) {
        self.record(PullsFound {
            pulls: vec![(values.key.clone(), Ok(values))],
            ..PullsFound::default()
        });
    }
}

fn pull(number: u64) -> PullKey {
    PullKey::gitea("acme/web", number).unwrap()
}

fn check(name: &str, state: CheckState, id: u64) -> PullCheck {
    PullCheck {
        name: name.into(),
        state,
        url: Some(format!("https://git.acme.test/acme/web/actions/runs/{id}")),
        id,
        seen_ms: 0,
    }
}

fn values(number: u64, read_ms: u64) -> PullValues {
    PullValues {
        key: pull(number),
        title: "Keep the query string on the login redirect".into(),
        url: format!("https://git.acme.test/acme/web/pulls/{number}"),
        state: PullState::Open,
        draft: false,
        source_branch: BRANCH.into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: true,
        head_sha: "a1b2c3d".into(),
        checks: vec![
            check("build / unit-tests", CheckState::Failed, 11),
            check("e2e / login", CheckState::Failed, 12),
            check("lint", CheckState::Passed, 13),
        ],
        checks_unreadable: false,
        reviewers: vec![
            PullReviewer {
                name: "Lee Park".into(),
                verdict: Verdict::ChangesRequested,
                review: Some(3),
                seen_ms: 0,
            },
            PullReviewer {
                name: "Sam Ortiz".into(),
                verdict: Verdict::Waiting,
                review: None,
                seen_ms: 0,
            },
        ],
        closed_ms: None,
        read_ms,
    }
}

#[test]
fn list_show_and_handoff_have_the_pull_requests_and_ask_no_server() {
    let f = Fixture::new();
    f.listed(&[482]);
    let list = f.kan(&["list"]);
    assert!(
        list.contains("\n        pull request: acme/web#482 (not read yet)\n"),
        "{list}"
    );
    let show = f.kan(&["show", "KAN-1"]);
    assert!(
        show.contains("\n  pull request: acme/web#482  (not read yet)\n"),
        "{show}"
    );

    let read_ms = now_ms() - 125_000;
    let mut read = values(482, read_ms);
    read.title.push_str("\u{1b}[2J");
    f.read(read);
    f.listed(&[470]);
    f.read(PullValues {
        state: PullState::Merged,
        conflicts: false,
        checks: Vec::new(),
        reviewers: Vec::new(),
        ..values(470, read_ms)
    });
    let list = f.kan(&["list"]);
    assert!(
        list.contains("\n        pull request: acme/web#482 (2 checks failed) +1\n"),
        "{list}"
    );
    let show = f.kan(&["show", "KAN-1"]);
    let expected = [
        "  pull request: acme/web#482  Keep the query string on the login redirect\\u{1b}[2J  (2 checks failed, changes requested, conflicts, read 2m ago)",
        "                https://git.acme.test/acme/web/pulls/482",
        "                open, fix/AUTH-123-redirect into main",
        "                checks: 2 of 3 failed",
        "                  failed: build / unit-tests  https://git.acme.test/acme/web/actions/runs/11",
        "                  failed: e2e / login  https://git.acme.test/acme/web/actions/runs/12",
        "                review: Lee Park asked for changes; Sam Ortiz hasn’t reviewed",
        "                merge: conflicts with main",
        "  pull request: acme/web#470  Keep the query string on the login redirect  (merged, read 2m ago)",
        "                https://git.acme.test/acme/web/pulls/470",
        "                merged, fix/AUTH-123-redirect into main",
    ];
    assert!(show.contains(&expected.join("\n")), "{show}");

    let handoff = f.kan(&["handoff", "KAN-1"]);
    let expected = [
        "Pull request: acme/web#482 Keep the query string on the login redirect[2J (checks failed, changes requested, conflicts, read 2m ago)",
        "              https://git.acme.test/acme/web/pulls/482",
        "              Failed check: build / unit-tests https://git.acme.test/acme/web/actions/runs/11",
        "              Failed check: e2e / login https://git.acme.test/acme/web/actions/runs/12",
        "",
        "Pull request: acme/web#470 Keep the query string on the login redirect (merged, read 2m ago)",
    ];
    assert!(handoff.contains(&expected.join("\n")), "{handoff}");

    let shown = f.json(&["show", "KAN-1"]);
    let pulls = &shown["task"]["pulls"];
    assert_eq!(pulls[0]["key"], "gitea:acme/web#482");
    assert_eq!(pulls[0]["shown_key"], "acme/web#482");
    assert_eq!(pulls[0]["added"], false);
    assert_eq!(
        pulls[0]["statuses"],
        json!(["checks_failed", "changes_requested", "conflicts"])
    );
    assert_eq!(pulls[0]["values"]["state"], "open");
    assert_eq!(pulls[0]["values"]["checks"][0]["state"], "failed");
    assert_eq!(pulls[0]["since"]["checks_failed"], read_ms);
    assert_eq!(pulls[1]["statuses"], json!(["merged"]));
    assert_eq!(f.json(&["list"])["tasks"][0]["pulls"], *pulls);
}

#[test]
fn show_says_why_a_pull_request_was_not_read() {
    let f = Fixture::new();
    f.listed(&[482]);
    f.read(values(482, now_ms() - 60_000));
    let failed = FailedRead {
        ts_ms: now_ms(),
        problem: IssueProblem::NoAnswer,
    };
    f.record(PullsFound {
        pulls: vec![(pull(482), Err(failed))],
        ..PullsFound::default()
    });
    let show = f.kan(&["show", "KAN-1"]);
    assert!(
        show.contains("\n                last try just now: the server didn’t answer\n"),
        "{show}"
    );

    let refused = IssueTry {
        ts_ms: now_ms(),
        problem: Some(IssueProblem::NoPermission),
    };
    let tried = |server: &IssueServer| ServerTry {
        server: server.id.clone(),
        last_try: refused,
        not_before_ms: None,
    };
    f.record(PullsFound {
        server_tries: vec![tried(&f.server)],
        ..PullsFound::default()
    });
    let show = f.kan(&["show", "KAN-1"]);
    assert!(
        show.contains("\n  This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.\n"),
        "{show}"
    );
}

#[test]
fn a_hidden_pull_request_is_not_shown_and_one_added_by_hand_is() {
    let f = Fixture::new();
    f.listed(&[482]);
    let hidden = pull(482);
    let added = PullKey::gitea("dana/web", 12).unwrap();
    let run = |command| f.board.task_op(command, "KAN-1", None, "user", 5).unwrap();
    run(TaskCommand::DeclinePull(&hidden));
    run(TaskCommand::AddPull(&added));
    let list = f.kan(&["list"]);
    assert!(
        list.contains("\n        pull request: dana/web#12 (not read yet)\n"),
        "{list}"
    );
    assert!(!list.contains("acme/web#482"), "{list}");
    assert_eq!(
        f.json(&["show", "KAN-1"])["task"]["pulls"][0]["added"],
        true
    );
}

#[test]
fn a_github_pull_request_is_shown_like_a_gitea_one_with_its_own_advice() {
    let f = Fixture::new();
    let github = IssueServer::new(ServerAddress::github());
    let store = f.board.issue_servers();
    store.connect(ServerSystem::GitHub, github.clone()).unwrap();
    f.listed(&[482]);
    f.read(values(482, now_ms() - 60_000));
    let on_github = PullKey::github("acme/api", 7).unwrap();
    let run = |command| f.board.task_op(command, "KAN-1", None, "user", 5).unwrap();
    run(TaskCommand::AddPull(&on_github));
    let mut read = values(7, now_ms() - 60_000);
    read.key = on_github.clone();
    read.url = "https://github.com/acme/api/pull/7".into();
    read.conflicts = false;
    f.read(read);

    let show = f.kan(&["show", "KAN-1"]);
    assert!(show.contains("\n  pull request: acme/api#7  Keep the query string on the login redirect  (2 checks failed, changes requested, read 1m ago)\n"), "{show}");
    assert!(
        show.contains("\n                https://github.com/acme/api/pull/7\n"),
        "{show}"
    );
    let shown = f.json(&["show", "KAN-1"]);
    let pulls = shown["task"]["pulls"].as_array().unwrap();
    let keys: Vec<_> = pulls
        .iter()
        .map(|pull| pull["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["gitea:acme/web#482", "github:acme/api#7"]);

    let refused = IssueTry {
        ts_ms: now_ms(),
        problem: Some(IssueProblem::NoPermission),
    };
    let tried = ServerTry {
        server: github.id.clone(),
        last_try: refused,
        not_before_ms: None,
    };
    f.record(PullsFound {
        server_tries: vec![tried],
        ..PullsFound::default()
    });
    let show = f.kan(&["show", "KAN-1"]);
    assert!(show.contains("\n  The GitHub token can’t read some pull requests or their checks. Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it.\n"), "{show}");
    assert!(!show.contains("Give a new token repository"), "{show}");
}
