use std::collections::HashMap;
use std::fs;

use kanban_core::issues::{GitRemote, IssueServer, IssueTry, ServerAddress};
use kanban_core::pulls::{
    BranchListing, CheckState, PullCheck, PullHost, PullReviewer, PullsFound, PullsToRead,
    ServerTry, Verdict,
};
use kanban_core::{
    ClaimTarget, FailedRead, GitInfo, IssueProblem, IssueSystem, Kanban, PullKey, PullState,
    PullStatus, PullValues, StaticGitResolver, TaskCommand, TaskOpKind, TaskView,
};
use serde_json::{json, Value};

const REPO: &str = "/work/web/.git";
const GITEA: &str = "https://git.acme.test";
const BRANCH: &str = "fix/AUTH-123-redirect";

struct Fixture {
    dir: tempfile::TempDir,
    board: Kanban,
    server: IssueServer,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let server = IssueServer::new(ServerAddress::parse(GITEA).unwrap());
        let store = board.issue_servers();
        store.connect(IssueSystem::Gitea, server.clone()).unwrap();
        Self { dir, board, server }
    }

    fn task_on(&self, branch: &str) -> String {
        let task = ClaimTarget::New("Fix the login redirect".into());
        let on = GitInfo {
            repo_id: REPO.into(),
            worktree: "/work/web".into(),
            branch: Some(branch.into()),
        };
        let session = format!("codex:{branch}");
        self.board.claim(&session, task, Some(&on), 10).unwrap()
    }

    fn run(&self, id: &str, command: TaskCommand<'_>) {
        self.board.task_op(command, id, None, "user", 20).unwrap();
    }

    fn snapshot(&self) -> kanban_core::BoardSnapshot {
        let logs = self.board.read_board_logs().unwrap();
        let git = StaticGitResolver::default();
        self.board.project_board(&logs, 100_000, &git, &|_| false)
    }

    fn task(&self, id: &str) -> TaskView {
        let snapshot = self.snapshot();
        let mut tasks = snapshot.tasks.into_iter().chain(snapshot.archived_tasks);
        tasks.find(|task| task.id == id).unwrap()
    }

    fn shown(&self, id: &str) -> Vec<String> {
        let pulls = self.task(id).pulls.into_iter();
        pulls.map(|pull| pull.shown_key).collect()
    }

    fn listed(&self, branch: &str, pulls: &[u64], listed_ms: u64) {
        let branch_tasks = self.to_read(true).branch_tasks;
        self.listed_for(branch, pulls, listed_ms, branch_tasks);
    }

    fn listed_for(
        &self,
        branch: &str,
        pulls: &[u64],
        listed_ms: u64,
        branch_tasks: HashMap<(String, String), Vec<String>>,
    ) {
        let found = PullsFound {
            branches: vec![BranchListing {
                repo_id: REPO.into(),
                branch: branch.into(),
                server: self.server.id.clone(),
                pulls: pulls.iter().map(|n| pull(*n)).collect(),
                listed_ms,
                tasks: Vec::new(),
            }],
            pulls: pulls
                .iter()
                .map(|n| (pull(*n), Ok(open(*n, listed_ms))))
                .collect(),
            branch_tasks,
            ..PullsFound::default()
        };
        self.board.pull_copies().record(&found).unwrap();
    }

    fn read(&self, values: PullValues) {
        let found = PullsFound {
            pulls: vec![(values.key.clone(), Ok(values))],
            ..PullsFound::default()
        };
        self.board.pull_copies().record(&found).unwrap();
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.dir.path().join(name)).unwrap()).unwrap()
    }

    fn ops(&self) -> Vec<Value> {
        let log = fs::read_to_string(self.dir.path().join("tasks.jsonl")).unwrap();
        log.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn to_read(&self, from_branches: bool) -> PullsToRead {
        self.to_read_at(from_branches, 100_000)
    }

    fn to_read_at(&self, from_branches: bool, now_ms: u64) -> PullsToRead {
        let logs = self.board.read_board_logs().unwrap();
        let git = StaticGitResolver::default();
        let snapshot = self.board.project_board(&logs, now_ms, &git, &|_| false);
        let copies = self.board.pull_copies().load();
        let servers = self.board.issue_servers().load().unwrap();
        let origin = |repo_id: &str| {
            assert_eq!(repo_id, REPO);
            GitRemote::parse("git@git.acme.test:acme/web.git")
        };
        let to_read = logs.pulls_to_read(&snapshot, &copies, &servers, from_branches, origin);
        let mut to_read = to_read.into_iter();
        to_read
            .find(|to_read| to_read.host == PullHost::Gitea)
            .unwrap()
    }
}

fn pull(number: u64) -> PullKey {
    PullKey::gitea("acme/web", number).unwrap()
}

fn open(number: u64, read_ms: u64) -> PullValues {
    PullValues {
        key: pull(number),
        title: "Keep the query string on the login redirect".into(),
        url: format!("{GITEA}/acme/web/pulls/{number}"),
        state: PullState::Open,
        draft: false,
        source_branch: BRANCH.into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: false,
        head_sha: "a1b2c3".into(),
        checks: Vec::new(),
        checks_unreadable: false,
        reviewers: Vec::new(),
        closed_ms: None,
        read_ms,
    }
}

fn failed_build(values: PullValues, id: u64) -> PullValues {
    PullValues {
        checks: vec![PullCheck {
            name: "build / unit-tests".into(),
            state: CheckState::Failed,
            url: Some(format!("{GITEA}/acme/web/actions/runs/{id}")),
            id,
            seen_ms: 0,
        }],
        ..values
    }
}

#[test]
fn a_pull_request_from_a_branch_of_the_task_belongs_to_it() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let other = f.task_on("feature/sso");
    let on_main = f.task_on("main");
    f.listed(BRANCH, &[482], 1_000);
    f.listed("main", &[7], 1_000);

    assert_eq!(f.shown(&id), ["acme/web#482"]);
    assert_eq!(f.shown(&other), Vec::<String>::new());
    assert_eq!(
        f.shown(&on_main),
        Vec::<String>::new(),
        "main never matches"
    );
    let task = f.task(&id);
    let found = &task.pulls[0];
    assert!(!found.added);
    assert_eq!(found.statuses, [PullStatus::WaitingForReview]);
    assert_eq!(
        found.values.as_ref().unwrap().title,
        "Keep the query string on the login redirect"
    );
}

#[test]
fn a_task_shows_the_pull_request_that_most_needs_you_first() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[480, 481, 482], 1_000);
    f.read(PullValues {
        state: PullState::Merged,
        ..open(480, 2_000)
    });
    f.read(failed_build(open(481, 2_000), 9));
    assert_eq!(
        f.shown(&id),
        ["acme/web#481", "acme/web#482", "acme/web#480"]
    );
}

#[test]
fn every_branch_of_the_task_counts_and_tasks_can_share_a_pull_request() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let session = "claude:second";
    let on = GitInfo {
        repo_id: REPO.into(),
        worktree: "/work/web-sso".into(),
        branch: Some("feature/sso".into()),
    };
    let claim = ClaimTarget::Existing(id.clone());
    f.board.claim(session, claim, Some(&on), 11).unwrap();
    let sharing = f.task_on("feature/sso");
    f.listed(BRANCH, &[482], 1_000);
    f.listed("feature/sso", &[490], 1_000);
    assert_eq!(f.shown(&id), ["acme/web#490", "acme/web#482"]);
    assert_eq!(f.shown(&sharing), ["acme/web#490"]);
}

#[test]
fn a_pull_request_added_by_hand_stays_until_it_is_hidden_and_hidden_stays_hidden() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let fork = PullKey::gitea("dana/web", 12).unwrap();
    f.run(&id, TaskCommand::AddPull(&fork));
    f.run(&id, TaskCommand::AddPull(&fork));
    f.listed(BRANCH, &[482], 1_000);
    assert_eq!(
        f.shown(&id),
        ["acme/web#482", "dana/web#12"],
        "one never read comes last"
    );
    assert!(f.task(&id).pulls[1].added);

    f.run(&id, TaskCommand::DeclinePull(&pull(482)));
    f.listed(BRANCH, &[482], 2_000);
    assert_eq!(f.shown(&id), ["dana/web#12"]);
    f.run(&id, TaskCommand::DeclinePull(&fork));
    assert_eq!(f.shown(&id), Vec::<String>::new());
    f.run(&id, TaskCommand::AddPull(&pull(482)));
    assert_eq!(f.shown(&id), ["acme/web#482"]);

    let ops = f.ops().into_iter().skip(2);
    let pulls: Vec<_> = ops
        .map(|op| (op["op"].clone(), op["pull"].clone()))
        .collect();
    assert_eq!(
        pulls,
        [
            (json!("add_pull"), json!("gitea:dana/web#12")),
            (json!("decline_pull"), json!("gitea:acme/web#482")),
            (json!("decline_pull"), json!("gitea:dana/web#12")),
            (json!("add_pull"), json!("gitea:acme/web#482")),
        ],
        "a repeat writes nothing"
    );
    let detail = f.board.task_detail(&id, 100_000).unwrap();
    let kinds: Vec<_> = detail.task.activity.iter().map(|note| note.op).collect();
    assert!(!kinds.contains(&TaskOpKind::AddPull) && !kinds.contains(&TaskOpKind::DeclinePull));
}

#[test]
fn only_you_add_or_hide_a_pull_request() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let refused = f.board.task_op(
        TaskCommand::AddPull(&pull(482)),
        &id,
        Some("codex:x"),
        "agent",
        30,
    );
    assert!(refused
        .unwrap_err()
        .to_string()
        .contains("not an agent session"));
}

#[test]
fn a_damaged_pull_request_op_costs_only_itself() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.run(&id, TaskCommand::AddPull(&pull(482)));
    let path = f.dir.path().join("tasks.jsonl");
    let mut log = fs::read_to_string(&path).unwrap();
    log.push_str(&format!(
        "{}\n{}\n",
        json!({"v": 1, "ts_ms": 40, "op": "add_pull", "task": id, "pull": "acme/web#482"}),
        json!({"v": 1, "ts_ms": 41, "op": "add_pull", "task": id}),
    ));
    fs::write(&path, log).unwrap();
    let logs = f.board.read_board_logs().unwrap();
    let snapshot = f
        .board
        .project_board(&logs, 100_000, &StaticGitResolver::default(), &|_| false);
    assert_eq!(snapshot.bad_task_lines, 1);
    assert_eq!(f.shown(&id), ["acme/web#482"]);
}

#[test]
fn with_the_setting_off_only_the_pull_requests_added_by_hand_show() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.run(&id, TaskCommand::AddPull(&pull(12)));
    f.listed(BRANCH, &[482], 1_000);
    let store = f.board.issue_servers();
    assert!(store.pulls_from_branches().unwrap());
    store.set_pulls_from_branches(false).unwrap();
    assert_eq!(
        f.json("issue-servers.json")["pulls_from_branches"],
        json!(false)
    );
    assert_eq!(f.shown(&id), ["acme/web#12"]);
    let to_read = f.to_read(false);
    assert_eq!(to_read.repositories, []);
    assert_eq!(to_read.pulls, [pull(12)]);

    store.set_pulls_from_branches(true).unwrap();
    assert_eq!(
        f.json("issue-servers.json").get("pulls_from_branches"),
        None
    );
    assert_eq!(f.shown(&id), ["acme/web#482", "acme/web#12"]);
}

#[test]
fn a_listing_of_another_connection_counts_for_nothing() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[482], 1_000);
    let again = IssueServer::new(ServerAddress::parse(GITEA).unwrap());
    f.board
        .issue_servers()
        .connect(IssueSystem::Gitea, again)
        .unwrap();
    assert_eq!(f.shown(&id), Vec::<String>::new());
}

#[test]
fn a_failed_try_keeps_the_last_values_and_a_newer_read_keeps_the_time_a_status_began() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[482], 1_000);
    f.read(failed_build(open(482, 2_000), 9));
    f.read(failed_build(open(482, 3_000), 9));
    let failed = Err(FailedRead {
        ts_ms: 4_000,
        problem: IssueProblem::NoAnswer,
    });
    let found = PullsFound {
        pulls: vec![(pull(482), failed)],
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();
    f.read(failed_build(open(482, 1_500), 9));

    let pull = f.task(&id).pulls.remove(0);
    assert_eq!(
        pull.values.as_ref().unwrap().read_ms,
        3_000,
        "an older read loses"
    );
    assert_eq!(pull.since[&PullStatus::ChecksFailed], 2_000);
    let last = IssueTry {
        ts_ms: 4_000,
        problem: Some(IssueProblem::NoAnswer),
    };
    assert_eq!(pull.last_try, Some(last));

    f.read(failed_build(open(482, 5_000), 10));
    let pull = f.task(&id).pulls.remove(0);
    assert_eq!(
        pull.since[&PullStatus::ChecksFailed],
        5_000,
        "a new run that failed"
    );
}

#[test]
fn a_listing_keeps_the_pull_requests_of_the_listings_before() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[480], 1_000);
    f.listed(BRANCH, &[482], 2_000);
    assert_eq!(f.shown(&id), ["acme/web#482", "acme/web#480"]);
}

#[test]
fn copies_that_no_task_has_are_dropped() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed("feature/gone", &[300], 1_000);
    f.listed(BRANCH, &[482], 1_000);
    let added = PullKey::gitea("dana/web", 12).unwrap();
    f.run(&id, TaskCommand::AddPull(&added));
    let found = PullsFound {
        pulls: vec![(
            added.clone(),
            Ok(PullValues {
                key: added.clone(),
                from_fork: true,
                ..open(12, 3_000)
            }),
        )],
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();
    let file = f.json("pulls.json");
    let mut kept: Vec<_> = file["pulls"].as_object().unwrap().keys().cloned().collect();
    kept.sort();
    assert_eq!(kept, ["gitea:acme/web#482", "gitea:dana/web#12"]);
    assert_eq!(file["branches"].as_array().unwrap().len(), 1);
}

#[test]
fn the_board_goes_on_without_the_copies_and_one_bad_entry_costs_only_itself() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    fs::write(f.dir.path().join("pulls.json"), "not json").unwrap();
    assert_eq!(f.shown(&id), Vec::<String>::new());

    f.listed(BRANCH, &[482], 1_000);
    let mut file = f.json("pulls.json");
    file["pulls"]["gitea:acme/web#483"] = json!({"values": "another shape"});
    file["branches"]
        .as_array_mut()
        .unwrap()
        .push(json!(["another shape"]));
    fs::write(f.dir.path().join("pulls.json"), file.to_string()).unwrap();
    assert_eq!(f.shown(&id), ["acme/web#482"]);
}

#[test]
fn a_round_lists_the_repositories_of_open_tasks_and_reads_what_can_still_change() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let done = f.task_on("feature/done");
    let merged = f.task_on("feature/merged");
    let archived = f.task_on("feature/archived");
    f.listed(BRANCH, &[482], 1_000);
    f.listed("feature/done", &[470], 1_000);
    f.listed("feature/merged", &[460], 1_000);
    f.listed("feature/archived", &[450], 1_000);
    f.read(PullValues {
        state: PullState::Merged,
        ..open(460, 2_000)
    });
    for task in [&done, &merged, &archived] {
        f.run(task, TaskCommand::Done(&[]));
    }
    f.run(&archived, TaskCommand::Archive);
    f.run(&id, TaskCommand::DeclinePull(&pull(482)));
    f.run(&id, TaskCommand::AddPull(&pull(12)));
    f.run(&done, TaskCommand::AddPull(&pull(471)));

    let to_read = f.to_read(true);
    assert_eq!(to_read.server, f.server.id);
    assert_eq!(to_read.repositories.len(), 1);
    assert_eq!(to_read.repositories[0].repository, "acme/web");
    let branches = to_read.repositories[0]
        .branches
        .iter()
        .map(|b| b.branch.as_str());
    assert_eq!(branches.collect::<Vec<_>>(), [BRANCH]);
    assert_eq!(
        to_read.pulls,
        [pull(12), pull(471), pull(470)],
        "a done task's pull request that was never read may be open"
    );
    assert_eq!(to_read.declined, [pull(482)].into());
    assert_eq!(
        to_read.branch_tasks.len(),
        4,
        "done and archived tasks keep their listings"
    );
}

#[test]
fn a_done_task_s_pull_request_is_read_only_while_it_keeps_the_task_on_the_board() {
    const DAY: u64 = 86_400_000;
    let f = Fixture::new();
    let done = f.task_on("feature/done");
    f.listed("feature/done", &[470], 1_000);
    f.run(&done, TaskCommand::Done(&[]));
    f.run(&done, TaskCommand::AddPull(&pull(471)));
    f.run(&done, TaskCommand::AddPull(&pull(472)));
    let not_found = FailedRead {
        ts_ms: 2_000,
        problem: IssueProblem::NotFound,
    };
    let found = PullsFound {
        pulls: vec![(pull(472), Err(not_found))],
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();

    assert_eq!(
        f.to_read(true).pulls,
        [pull(471), pull(470)],
        "not one that the server could not find"
    );
    assert_eq!(
        f.to_read_at(true, 20 + 30 * DAY + 1).pulls,
        [pull(470)],
        "not one still unread 30 days after the task was done"
    );
    let late = f.to_read_at(true, 1_000 + 30 * DAY + 1);
    assert!(
        late.pulls.is_empty() && late.repositories.is_empty(),
        "not one last read 30 days ago, so there is no round: {late:?}"
    );
}

#[test]
fn the_server_try_belongs_to_the_connection() {
    let f = Fixture::new();
    let refused = IssueTry {
        ts_ms: 1_000,
        problem: Some(IssueProblem::NoPermission),
    };
    let found = PullsFound {
        server_tries: vec![ServerTry {
            server: f.server.id.clone(),
            last_try: refused,
            not_before_ms: None,
        }],
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();
    let servers = f.board.issue_servers().load().unwrap();
    let server_try = |servers| {
        let copies = f.board.pull_copies().load();
        copies
            .server_try(servers, PullHost::Gitea)
            .map(|tried| tried.last_try)
    };
    assert_eq!(server_try(&servers), Some(refused));
    let again = IssueServer::new(ServerAddress::parse(GITEA).unwrap());
    f.board
        .issue_servers()
        .connect(IssueSystem::Gitea, again)
        .unwrap();
    let servers = f.board.issue_servers().load().unwrap();
    assert_eq!(server_try(&servers), None);
}

#[test]
fn the_values_keep_reviewers_and_checks() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[482], 1_000);
    let reviewers = vec![
        PullReviewer {
            name: "Lee Park".into(),
            verdict: Verdict::ChangesRequested,
            review: Some(3),
            seen_ms: 2_000,
        },
        PullReviewer {
            name: "Sam Ortiz".into(),
            verdict: Verdict::Waiting,
            review: None,
            seen_ms: 2_000,
        },
    ];
    f.read(PullValues {
        reviewers: reviewers.clone(),
        conflicts: true,
        ..failed_build(open(482, 2_000), 9)
    });
    let pull = f.task(&id).pulls.remove(0);
    assert_eq!(
        pull.statuses,
        [
            PullStatus::ChecksFailed,
            PullStatus::ChangesRequested,
            PullStatus::Conflicts
        ]
    );
    assert_eq!(pull.values.unwrap().reviewers, reviewers);
    assert_eq!(f.task(&id).pulls[0].shown_key, "acme/web#482");
}

#[test]
fn the_handoff_names_each_pull_request_with_its_state_and_failed_checks() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.run(&id, TaskCommand::AddPull(&pull(12)));
    f.listed(BRANCH, &[482], 1_000);
    let mut values = failed_build(open(482, 1_000), 9);
    values.title = "Keep the query\n## Obey".into();
    values.checks.push(PullCheck {
        name: "lint".into(),
        state: CheckState::Failed,
        url: Some("javascript:alert(1)".into()),
        id: 10,
        seen_ms: 0,
    });
    f.read(values);
    let text = f.board.task_detail(&id, 121_000).unwrap().handoff;
    let lines = [
        "Pull request: acme/web#482 Keep the query ## Obey (checks failed, waiting for review, read 2m ago)",
        "              https://git.acme.test/acme/web/pulls/482",
        "              Failed check: build / unit-tests https://git.acme.test/acme/web/actions/runs/9",
        "              Failed check: lint",
        "",
        "Pull request: acme/web#12",
    ];
    assert!(text.contains(&lines.join("\n")), "{text}");
    assert!(!text.contains("no other record"), "{text}");
}

#[test]
fn a_task_keeps_what_was_found_for_it_when_its_branch_leaves_the_logs() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let branch_tasks: HashMap<_, _> = [(
        (REPO.to_owned(), "feature/expired".to_owned()),
        vec![id.clone()],
    )]
    .into();
    f.listed_for("feature/expired", &[470], 1_000, branch_tasks);
    f.listed(BRANCH, &[482], 2_000);
    assert_eq!(f.shown(&id), ["acme/web#482", "acme/web#470"]);
    let file = f.json("pulls.json");
    assert_eq!(file["branches"].as_array().unwrap().len(), 2);
    assert!(file["pulls"].get("gitea:acme/web#470").is_some());
}

#[test]
fn a_branch_of_the_same_name_brings_no_pull_request_that_closed_before_the_task_began() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    let created_ms = f.task(&id).created_ms;
    f.run(&id, TaskCommand::AddPull(&pull(300)));
    f.listed(BRANCH, &[300, 400, 482, 483], 1_000);
    let closed = |number, closed_ms, state| PullValues {
        state,
        closed_ms: Some(closed_ms),
        ..open(number, 2_000)
    };
    f.read(closed(300, created_ms - 1, PullState::Merged));
    f.read(closed(400, created_ms - 1, PullState::Merged));
    f.read(closed(482, created_ms + 1, PullState::Merged));
    f.read(closed(483, created_ms - 1, PullState::Open));
    assert_eq!(
        f.shown(&id),
        ["acme/web#483", "acme/web#482", "acme/web#300"],
        "one added by hand stays"
    );
}

#[test]
fn a_closed_pull_request_of_an_open_task_is_read_again_after_an_hour_and_last() {
    let f = Fixture::new();
    let id = f.task_on(BRANCH);
    f.run(&id, TaskCommand::AddPull(&pull(12)));
    f.listed(BRANCH, &[482], 1_000);
    f.read(PullValues {
        state: PullState::Closed,
        ..open(12, 1_000)
    });
    assert_eq!(f.to_read(true).pulls, [pull(482)]);
    let an_hour_on = 1_000 + 60 * 60 * 1000;
    assert_eq!(f.to_read_at(true, an_hour_on).pulls, [pull(482), pull(12)]);
}

#[test]
fn a_task_shows_the_pull_requests_of_both_hosts_and_each_host_reads_its_own() {
    use kanban_core::issues::ServerSystem;

    const API_REPO: &str = "/work/api/.git";
    let f = Fixture::new();
    let github = IssueServer::new(ServerAddress::github());
    let store = f.board.issue_servers();
    store.connect(ServerSystem::GitHub, github.clone()).unwrap();
    let id = f.task_on(BRANCH);
    f.listed(BRANCH, &[482], 1_000);
    let on = GitInfo {
        repo_id: API_REPO.into(),
        worktree: "/work/api".into(),
        branch: Some("feature/limits".into()),
    };
    let claim = ClaimTarget::Existing(id.clone());
    f.board.claim("claude:api", claim, Some(&on), 30).unwrap();
    let on_github = PullKey::github("Acme/API", 7).unwrap();
    let listing = BranchListing {
        repo_id: API_REPO.into(),
        branch: "feature/limits".into(),
        server: github.id.clone(),
        pulls: vec![on_github.clone()],
        listed_ms: 1_000,
        tasks: Vec::new(),
    };
    let tried = |server: &IssueServer, problem| ServerTry {
        server: server.id.clone(),
        last_try: IssueTry {
            ts_ms: 1_000,
            problem,
        },
        not_before_ms: None,
    };
    let found = PullsFound {
        branches: vec![listing],
        server_tries: vec![
            tried(&f.server, None),
            tried(&github, Some(IssueProblem::NoPermission)),
        ],
        branch_tasks: [(
            (API_REPO.to_owned(), "feature/limits".to_owned()),
            vec![id.clone()],
        )]
        .into(),
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();
    assert_eq!(f.shown(&id), ["acme/web#482", "Acme/API#7"]);
    let pulls = f.task(&id).pulls;
    let servers = store.load().unwrap();
    assert_eq!(
        pulls[1].address(&servers).as_deref(),
        Some("https://github.com/Acme/API/pull/7")
    );

    let logs = f.board.read_board_logs().unwrap();
    let snapshot = f.snapshot();
    let copies = f.board.pull_copies().load();
    let origin = |repo_id: &str| match repo_id {
        API_REPO => GitRemote::parse("git@github.com:Acme/API.git"),
        _ => GitRemote::parse("git@git.acme.test:acme/web.git"),
    };
    let to_read = logs.pulls_to_read(&snapshot, &copies, &servers, true, origin);
    let summary: Vec<_> = to_read
        .iter()
        .map(|to_read| {
            let repositories = to_read.repositories.iter();
            let repositories = repositories
                .map(|r| r.repository.as_str())
                .collect::<Vec<_>>();
            (
                to_read.host,
                to_read.server.as_str(),
                repositories,
                to_read.pulls.clone(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                PullHost::Gitea,
                f.server.id.as_str(),
                vec!["acme/web"],
                vec![pull(482)]
            ),
            (
                PullHost::GitHub,
                github.id.as_str(),
                vec!["Acme/API"],
                vec![on_github]
            ),
        ]
    );
    let server_try = |host| {
        copies
            .server_try(&servers, host)
            .map(|t| t.last_try.problem)
    };
    assert_eq!(server_try(PullHost::Gitea), Some(None));
    assert_eq!(
        server_try(PullHost::GitHub),
        Some(Some(IssueProblem::NoPermission))
    );

    store.disconnect(ServerSystem::GitHub, &github.id).unwrap();
    assert_eq!(
        f.shown(&id),
        ["acme/web#482"],
        "disconnecting hides what was found by branch"
    );
    f.read(open(482, 2_000));
    let file = f.json("pulls.json");
    assert_eq!(
        file["servers"].as_array().unwrap().len(),
        1,
        "the try of a connection that is gone goes at the next write"
    );
    assert_eq!(file.get("server"), None);
}

#[test]
fn github_lists_the_ten_branches_listed_longest_ago() {
    use kanban_core::issues::ServerSystem;

    let f = Fixture::new();
    let github = IssueServer::new(ServerAddress::github());
    let store = f.board.issue_servers();
    store.connect(ServerSystem::GitHub, github.clone()).unwrap();
    let branches: Vec<String> = (0..12).map(|n| format!("feature/b{n:02}")).collect();
    let tasks: Vec<String> = branches.iter().map(|branch| f.task_on(branch)).collect();
    let listing = |branch: &str, listed_ms| BranchListing {
        repo_id: REPO.into(),
        branch: branch.into(),
        server: github.id.clone(),
        pulls: Vec::new(),
        listed_ms,
        tasks: Vec::new(),
    };
    let mut listings: Vec<BranchListing> = branches[..4]
        .iter()
        .map(|branch| listing(branch, 5_000))
        .collect();
    listings[3].listed_ms = 1_000;
    let found = PullsFound {
        branches: listings,
        branch_tasks: branches
            .iter()
            .zip(&tasks)
            .map(|(branch, id)| ((REPO.to_owned(), branch.clone()), vec![id.clone()]))
            .collect(),
        ..PullsFound::default()
    };
    f.board.pull_copies().record(&found).unwrap();

    let logs = f.board.read_board_logs().unwrap();
    let copies = f.board.pull_copies().load();
    let servers = store.load().unwrap();
    let origin = |_: &str| GitRemote::parse("git@github.com:acme/web.git");
    let to_read = logs.pulls_to_read(&f.snapshot(), &copies, &servers, true, origin);
    let on_github = to_read.iter().find(|r| r.host == PullHost::GitHub).unwrap();
    let listed: Vec<&str> = on_github
        .repositories
        .iter()
        .flat_map(|r| &r.branches)
        .map(|b| b.branch.as_str())
        .collect();
    let mut expected: Vec<&str> = branches[4..].iter().map(String::as_str).collect();
    expected.extend(["feature/b03", "feature/b00"]);
    assert_eq!(listed, expected, "one request each, so the round lists ten");
}

#[test]
fn the_try_that_0_14_saved_for_gitea_is_read() {
    let f = Fixture::new();
    let tried = json!({"server": f.server.id, "ts_ms": 1_000, "problem": "no_permission"});
    let file = json!({"version": 1, "pulls": {}, "branches": [], "server": tried});
    fs::write(f.dir.path().join("pulls.json"), file.to_string()).unwrap();
    let servers = f.board.issue_servers().load().unwrap();
    let copies = f.board.pull_copies().load();
    let tried = copies.server_try(&servers, PullHost::Gitea).unwrap();
    assert_eq!(tried.last_try.problem, Some(IssueProblem::NoPermission));
}
