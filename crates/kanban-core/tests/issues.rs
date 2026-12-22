use kanban_core::issues::{Fingerprint, IssueServer, IssueTry, ServerAddress, TrustedCertificate};
use kanban_core::{
    BoardError, FailedRead, IssueClaim, IssueKey, IssueProblem, IssueSystem, IssueValues, Kanban,
    LinkedTask, TaskCommand, TaskIssue, TaskView, TimelineEntryKind, TypedKey,
};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

const SESSION: &str = "claude:a";

struct Fixture {
    dir: tempfile::TempDir,
    board: Kanban,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        Self { dir, board }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(name)).unwrap()).unwrap()
    }

    fn ops(&self) -> Vec<Value> {
        let log = fs::read_to_string(self.path("tasks.jsonl")).unwrap_or_default();
        let ops = log.lines().map(|line| serde_json::from_str(line).unwrap());
        ops.collect()
    }

    fn create(&self, title: &str) -> String {
        self.board
            .create_task(title, "user", None, None, 1)
            .unwrap()
    }

    fn run(&self, id: &str, command: TaskCommand<'_>, now_ms: u64) {
        self.board
            .task_op(command, id, None, "user", now_ms)
            .unwrap();
    }

    fn linked(&self, title: &str, key: &IssueKey) -> String {
        let id = self.create(title);
        self.run(&id, TaskCommand::Link(key), 2);
        id
    }

    fn task(&self, id: &str) -> TaskView {
        self.board.task_detail(id, 100_000).unwrap().task
    }

    fn issue(&self, id: &str) -> TaskIssue {
        self.task(id).issue.unwrap()
    }

    fn read(&self, key: &IssueKey, values: IssueValues) {
        let results = [(key.clone(), Ok(values))];
        self.board.issue_copies().record(&results).unwrap();
    }

    fn failed(&self, key: &IssueKey, problem: IssueProblem, ts_ms: u64) {
        let results = [(key.clone(), Err(FailedRead { ts_ms, problem }))];
        self.board.issue_copies().record(&results).unwrap();
    }

    fn claim(&self, key: &IssueKey, found: Option<&IssueValues>) -> IssueClaim {
        self.board
            .claim_issue(SESSION, key, found, None, 50)
            .unwrap()
    }
}

fn key(text: &str) -> IssueKey {
    match TypedKey::parse(text) {
        Ok(TypedKey::Issue(key)) => key,
        other => panic!("{text}: {other:?}"),
    }
}

fn claimed(task_id: &str, issue: &str, created: bool) -> IssueClaim {
    IssueClaim::Claimed {
        task_id: task_id.to_owned(),
        issue: key(issue),
        created,
    }
}

fn values(key_text: &str, title: &str, read_ms: u64) -> IssueValues {
    IssueValues {
        key: key(key_text),
        title: title.to_owned(),
        status: "In Progress".to_owned(),
        assignee: Some("Dana Reyes".to_owned()),
        url: format!("https://jira.acme.test/browse/{key_text}"),
        read_ms,
    }
}

#[test]
fn a_task_has_one_issue_at_most_and_tasks_can_share_one() {
    let f = Fixture::new();
    let (first, second) = (f.create("Fix login"), f.create("Test login"));
    let (auth, web) = (key("AUTH-123"), key("acme/web#45"));
    let session = Some(SESSION);
    f.board
        .task_op(TaskCommand::Link(&auth), "kan-1", session, "agent", 10)
        .unwrap();
    f.run(&second, TaskCommand::Link(&auth), 11);
    assert_eq!(f.issue(&first), f.issue(&second));

    f.run(&first, TaskCommand::Link(&web), 20);
    assert_eq!(f.issue(&first).key, web);
    assert_eq!(f.issue(&second).key, auth);

    f.run(&first, TaskCommand::Unlink, 30);
    assert_eq!(f.task(&first).issue, None);
    assert_eq!(f.task(&first).updated_ms, 30);

    let ops = &f.ops()[2..];
    assert_eq!(
        ops,
        [
            json!({"v": 1, "ts_ms": 10, "op": "link", "task": "KAN-1", "session": SESSION,
                "by": "agent", "issue": "jira:AUTH-123"}),
            json!({"v": 1, "ts_ms": 11, "op": "link", "task": "KAN-2", "by": "user",
                "issue": "jira:AUTH-123"}),
            json!({"v": 1, "ts_ms": 20, "op": "link", "task": "KAN-1", "by": "user",
                "issue": "gitea:acme/web#45"}),
            json!({"v": 1, "ts_ms": 30, "op": "unlink", "task": "KAN-1", "by": "user",
                "issue": "gitea:acme/web#45"}),
        ]
    );
}

#[test]
fn a_link_that_changes_nothing_is_not_written() {
    let f = Fixture::new();
    let id = f.create("Fix login");
    f.run(&id, TaskCommand::Unlink, 10);
    assert_eq!(f.ops().len(), 1);
    f.run(&id, TaskCommand::Link(&key("Acme/Web#45")), 11);
    f.run(&id, TaskCommand::Link(&key("acme/web#45")), 12);
    assert_eq!(f.ops().len(), 2);
    assert_eq!(f.issue(&id).shown_key, "Acme/Web#45");
}

#[test]
fn links_are_in_the_timeline() {
    let f = Fixture::new();
    let id = f.linked("Fix login", &key("jira:KAN-12"));
    f.run(&id, TaskCommand::Unlink, 30);
    let timeline = f.board.task_detail(&id, 100).unwrap().timeline;
    let rows: Vec<_> = timeline
        .iter()
        .map(|entry| (entry.kind, entry.text.as_deref(), entry.by.as_deref()))
        .collect();
    let (linked, unlinked) = (
        TimelineEntryKind::IssueLinked,
        TimelineEntryKind::IssueUnlinked,
    );
    assert_eq!(rows[1], (linked, Some("jira:KAN-12"), Some("user")));
    assert_eq!(rows[2], (unlinked, Some("jira:KAN-12"), Some("user")));
}

#[test]
fn a_damaged_link_op_costs_only_itself() {
    let f = Fixture::new();
    f.linked("Fix login", &key("AUTH-123"));
    let mut log = fs::read_to_string(f.path("tasks.jsonl")).unwrap();
    for op in [
        json!({"ts_ms": 40, "op": "link", "task": "KAN-1"}),
        json!({"ts_ms": 41, "op": "link", "task": "KAN-1", "issue": "AUTH-9"}),
        json!({"ts_ms": 42, "op": "link", "task": "KAN-1", "issue": "github:a/b#1"}),
        json!({"ts_ms": 43, "op": "an_op_from_later", "task": "KAN-1"}),
    ] {
        log.push_str(&format!("{op}\n"));
    }
    fs::write(f.path("tasks.jsonl"), log).unwrap();
    let snapshot = f.board.snapshot(100).unwrap();
    assert_eq!(snapshot.bad_task_lines, 3);
    assert_eq!(
        snapshot.tasks[0].issue.as_ref().unwrap().shown_key,
        "AUTH-123"
    );
    assert_eq!(snapshot.tasks[0].updated_ms, 2);
}

#[test]
fn a_failed_try_keeps_the_last_values_and_their_age() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    let id = f.linked("Fix login", &auth);
    assert_eq!(
        f.issue(&id),
        TaskIssue {
            key: auth.clone(),
            shown_key: "AUTH-123".into(),
            values: None,
            last_try: None
        }
    );

    let failed = |ts_ms, problem| {
        Some(IssueTry {
            ts_ms,
            problem: Some(problem),
        })
    };
    f.failed(&auth, IssueProblem::NoAnswer, 10);
    assert_eq!(f.issue(&id).values, None);
    assert_eq!(f.issue(&id).last_try, failed(10, IssueProblem::NoAnswer));

    let read = values("AUTH-123", "Login redirect drops the query string", 20);
    f.read(&auth, read.clone());
    assert_eq!(
        f.issue(&id).last_try,
        Some(IssueTry {
            ts_ms: 20,
            problem: None
        })
    );

    f.failed(&auth, IssueProblem::TokenRefused, 30);
    assert_eq!(f.issue(&id).values, Some(read));
    assert_eq!(
        f.issue(&id).last_try,
        failed(30, IssueProblem::TokenRefused)
    );
}

#[test]
fn copies_of_issues_that_no_task_links_to_are_dropped() {
    let f = Fixture::new();
    let (auth, web) = (key("AUTH-123"), key("Acme/Web#45"));
    let id = f.linked("Fix login", &auth);
    f.linked("Fix web", &web);
    f.read(&auth, values("AUTH-123", "Login", 10));
    f.read(&key("acme/web#45"), values("AUTH-9", "Web", 10));
    f.read(&key("AUTH-7"), values("AUTH-7", "Nobody's", 10));
    let saved = |f: &Fixture| {
        let file = f.json("issues.json");
        let issues = file["issues"].as_object().unwrap();
        issues.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(saved(&f), ["gitea:Acme/Web#45", "jira:AUTH-123"]);
    assert_eq!(f.issue("KAN-2").values.unwrap().title, "Web");

    f.run(&id, TaskCommand::Unlink, 20);
    f.failed(&web, IssueProblem::NoAnswer, 30);
    assert_eq!(saved(&f), ["gitea:Acme/Web#45"]);
}

/// The app and `kan` can read an issue at the same time, and save in the other order.
#[test]
fn an_older_result_never_replaces_a_newer_one() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    let id = f.linked("Fix login", &auth);
    let shown = || {
        let issue = f.issue(&id);
        let last = issue.last_try.unwrap();
        (issue.values.unwrap().title, last.ts_ms, last.problem)
    };
    f.read(&auth, values("AUTH-123", "Second", 20));
    f.read(&auth, values("AUTH-123", "First", 10));
    assert_eq!(shown(), ("Second".into(), 20, None));
    f.failed(&auth, IssueProblem::NoAnswer, 19);
    assert_eq!(shown(), ("Second".into(), 20, None));

    f.failed(&auth, IssueProblem::NoAnswer, 40);
    f.failed(&auth, IssueProblem::TokenRefused, 39);
    let no_answer = Some(IssueProblem::NoAnswer);
    assert_eq!(shown(), ("Second".into(), 40, no_answer));
    f.read(&auth, values("AUTH-123", "Third", 30));
    assert_eq!(shown(), ("Third".into(), 40, no_answer));
    f.read(&auth, values("AUTH-123", "Same time", 40));
    assert_eq!(shown(), ("Same time".into(), 40, None));

    let tomorrow = kanban_core::now_ms() + 86_400_000;
    f.read(&auth, values("AUTH-123", "Wrong clock", tomorrow));
    f.read(&auth, values("AUTH-123", "Fourth", 50));
    assert_eq!(shown(), ("Fourth".into(), 50, None));
}

/// Runs `change` while another process holds `lock`. That one finishes `other`, then lets go.
fn while_another_writes(
    f: &Fixture,
    lock: &str,
    change: impl FnOnce() + Send,
    other: impl FnOnce(),
) {
    fs::write(f.path(lock), "1").unwrap();
    std::thread::scope(|scope| {
        let change = scope.spawn(change);
        std::thread::sleep(std::time::Duration::from_millis(200));
        other();
        fs::remove_file(f.path(lock)).unwrap();
        change.join().unwrap();
    });
}

#[test]
fn two_writers_of_the_copies_keep_each_others_values() {
    let f = Fixture::new();
    let (auth, web) = (key("AUTH-123"), key("acme/web#45"));
    let id = f.linked("Fix login", &auth);
    let store = f.board.issue_copies();
    let login = [(auth, Ok(values("AUTH-123", "Login", 10)))];
    let record = || store.record(&login).unwrap();
    while_another_writes(&f, "issues.lock", record, || {
        f.linked("Fix web", &web);
        let copy = json!({"values": values("acme/web#45", "Web", 11),
            "last_try": {"ts_ms": 11, "problem": null}});
        let file = json!({"version": 1, "issues": {"gitea:acme/web#45": copy}});
        fs::write(f.path("issues.json"), file.to_string()).unwrap();
    });
    assert_eq!(f.issue(&id).values.unwrap().title, "Login");
    assert_eq!(f.issue("KAN-2").values.unwrap().title, "Web");
}

#[test]
fn the_board_goes_on_without_the_copies() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    let id = f.linked("Fix login", &auth);
    let damaged = [
        "",
        "{",
        "[]",
        r#"{"version":1}"#,
        r#"{"version":"x","issues":{}}"#,
        r#"{"version":1,"issues":{"jira:AUTH-123":{"values":7}}}"#,
        r#"{"version":1,"issues":{"AUTH-123":{}}}"#,
    ];
    for text in damaged {
        fs::write(f.path("issues.json"), text).unwrap();
        assert_eq!(f.issue(&id).values, None, "{text}");
        f.read(&auth, values("AUTH-123", "Login", 10));
        assert_eq!(f.issue(&id).values.unwrap().title, "Login", "{text}");
    }

    let newer = r#"{"version":2,"issues":["another shape"]}"#;
    fs::write(f.path("issues.json"), newer).unwrap();
    assert_eq!(f.issue(&id).values, None);
    let result = [(auth, Ok(values("AUTH-123", "Login", 10)))];
    let error = f.board.issue_copies().record(&result).unwrap_err();
    assert!(error.to_string().contains("newer version"), "{error}");
    assert_eq!(fs::read_to_string(f.path("issues.json")).unwrap(), newer);
}

#[test]
fn one_unreadable_copy_does_not_hide_the_others() {
    let f = Fixture::new();
    let id = f.linked("Fix login", &key("AUTH-1"));
    f.read(&key("AUTH-1"), values("AUTH-1", "Login", 10));
    let mut file = f.json("issues.json");
    file["issues"]["jira:AUTH-2"] = json!({"last_try": {"problem": "from_a_later_version"}});
    fs::write(f.path("issues.json"), file.to_string()).unwrap();
    assert_eq!(f.issue(&id).values.unwrap().title, "Login");
}

#[test]
fn claiming_an_issue_takes_the_open_task_that_has_it() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    assert_eq!(f.claim(&auth, None), IssueClaim::Unlinked);
    let finished = f.linked("First try", &auth);
    f.run(&finished, TaskCommand::Done, 3);
    let id = f.linked("Second try", &auth);
    let before = f.ops().len();
    assert_eq!(f.claim(&auth, None), claimed(&id, "AUTH-123", false));
    assert_eq!(f.ops().len(), before + 1);
    assert_eq!(f.ops().last().unwrap()["op"], "claim");
    assert_eq!(f.ops().last().unwrap()["task"], json!(id));
}

#[test]
fn claiming_an_issue_without_a_task_creates_links_and_claims_one() {
    let f = Fixture::new();
    let found = values("AUTH-123", "Login redirect drops the query string", 40);
    let claim = f.claim(&key("AUTH-123"), Some(&found));
    assert_eq!(claim, claimed("KAN-1", "AUTH-123", true));
    let ops = f.ops();
    let names: Vec<_> = ops.iter().map(|op| op["op"].as_str().unwrap()).collect();
    assert_eq!(names, ["create", "link", "claim"]);
    assert_eq!(ops[0]["text"], "Login redirect drops the query string");
    assert_eq!(ops[1]["issue"], "jira:AUTH-123");
    for op in &ops {
        assert_eq!((&op["task"], &op["by"]), (&json!("KAN-1"), &json!("agent")));
        assert_eq!(op["session"], json!(SESSION), "{op}");
    }
}

/// The caller reads the issue without the lock, so another claim can come first.
#[test]
fn a_task_that_got_the_issue_meanwhile_is_claimed_and_not_doubled() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    assert_eq!(f.claim(&auth, None), IssueClaim::Unlinked);
    let id = f.linked("Another agent's", &auth);
    let found = values("AUTH-123", "Login", 40);
    let claim = f.claim(&auth, Some(&found));
    assert_eq!(claim, claimed(&id, "AUTH-123", false));
    assert_eq!(f.board.snapshot(100).unwrap().tasks.len(), 1);
}

#[test]
fn a_shared_or_finished_issue_is_listed_and_nothing_is_written() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    let found = values("AUTH-123", "Login", 40);
    let listed = |id: &str, title: &str| LinkedTask {
        id: id.into(),
        title: title.into(),
    };
    f.linked("One", &auth);
    f.linked("Two", &auth);
    let before = f.ops().len();
    let shared = IssueClaim::Shared(vec![listed("KAN-1", "One"), listed("KAN-2", "Two")]);
    assert_eq!(f.claim(&auth, None), shared);
    assert_eq!(f.claim(&auth, Some(&found)), shared);
    assert_eq!(f.ops().len(), before);

    f.run("KAN-1", TaskCommand::Done, 5);
    f.run("KAN-2", TaskCommand::Done, 5);
    f.run("KAN-2", TaskCommand::Archive, 6);
    let before = f.ops().len();
    let finished = IssueClaim::Finished(vec![listed("KAN-1", "One"), listed("KAN-2", "Two")]);
    assert_eq!(f.claim(&auth, None), finished);
    assert_eq!(f.claim(&auth, Some(&found)), finished);
    assert_eq!(f.ops().len(), before);
}

#[test]
fn an_issue_that_moved_still_leads_to_its_task() {
    let f = Fixture::new();
    let (old, new) = (key("AUTH-123"), key("WEB-7"));
    let id = f.linked("Fix login", &old);
    let moved = values("WEB-7", "Login", 40);

    // The server answers the old key with the new one.
    let other = Fixture::new();
    let other_id = other.linked("Fix login", &new);
    let claim = other.claim(&old, Some(&moved));
    assert_eq!(claim, claimed(&other_id, "WEB-7", false));

    // The task keeps its link, and the copy knows the new key.
    f.read(&old, moved);
    assert_eq!(f.issue(&id).key, old);
    assert_eq!(f.claim(&new, None), claimed(&id, "AUTH-123", false));
    assert_eq!(f.claim(&old, None), claimed(&id, "AUTH-123", false));

    // Without a task, the new link has the key of the answer.
    let empty = Fixture::new();
    let found = values("WEB-7", "Login", 40);
    let claim = empty.claim(&old, Some(&found));
    assert_eq!(claim, claimed("KAN-1", "WEB-7", true));
    assert_eq!(empty.issue("KAN-1").key, new);
}

#[test]
fn a_claim_of_a_title_that_is_blank_creates_nothing() {
    let f = Fixture::new();
    let found = values("AUTH-123", " ", 40);
    let error = f
        .board
        .claim_issue(SESSION, &key("AUTH-123"), Some(&found), None, 50);
    assert!(matches!(error, Err(BoardError::Invalid(_))), "{error:?}");
    assert!(f.ops().is_empty());
}

fn server(address: &str) -> IssueServer {
    IssueServer::new(ServerAddress::parse(address).unwrap())
}

#[test]
fn the_server_settings_hold_one_server_of_each_system() {
    let f = Fixture::new();
    let store = f.board.issue_servers();
    assert_eq!(store.load().unwrap(), Default::default());
    let (old, jira) = (
        server("https://old.test"),
        server("https://jira.acme.test/jira/"),
    );
    let gitea = server("http://gitea.local:3000");
    assert_ne!(old.id, jira.id);
    assert_eq!(jira.id.len(), 32);
    assert_eq!(store.connect(IssueSystem::Jira, old.clone()).unwrap(), None);
    assert_eq!(
        store.connect(IssueSystem::Gitea, gitea.clone()).unwrap(),
        None
    );
    let replaced = store.connect(IssueSystem::Jira, jira.clone()).unwrap();
    assert_eq!(replaced, Some(old.clone()));
    assert_eq!(
        f.json("issue-servers.json"),
        json!({"version": 1,
            "jira": {"id": jira.id, "address": "https://jira.acme.test/jira"},
            "gitea": {"id": gitea.id, "address": "http://gitea.local:3000"}})
    );

    let servers = store.load().unwrap();
    let at = |address| match TypedKey::parse(address).unwrap() {
        TypedKey::Address(address) => servers.key_at(&address),
        other => panic!("{other:?}"),
    };
    let auth = at("https://jira.acme.test/jira/browse/AUTH-1");
    assert_eq!(auth, Some(key("AUTH-1")));
    let web = at("http://gitea.local:3000/acme/web/issues/45");
    assert_eq!(web, Some(key("acme/web#45")));
    assert_eq!(at("https://github.com/acme/web/issues/45"), None);

    store.disconnect(IssueSystem::Jira, &old.id).unwrap();
    assert_eq!(store.load().unwrap().jira, Some(jira.clone()));
    store.disconnect(IssueSystem::Jira, &jira.id).unwrap();
    assert_eq!(store.load().unwrap().jira, None);
    assert_eq!(store.load().unwrap().gitea, Some(gitea));
}

#[test]
fn a_connection_keeps_its_trusted_certificate_until_it_stops_trusting_it() {
    let f = Fixture::new();
    let store = f.board.issue_servers();
    let older = json!({"version": 1, "jira": {"id": "a", "address": "https://jira.acme.test"}});
    std::fs::write(f.board.dir().join("issue-servers.json"), older.to_string()).unwrap();
    assert_eq!(
        store.load().unwrap().jira.unwrap().trusted_certificate,
        None
    );
    let sha256 = Fingerprint::of(b"a certificate");
    let trusted = TrustedCertificate {
        sha256,
        not_before_ms: 1_709_251_200_000,
        not_after_ms: 1_867_017_600_000,
    };
    let mut jira = server("https://jira.acme.test");
    jira.trusted_certificate = Some(trusted.clone());
    store.connect(IssueSystem::Jira, jira.clone()).unwrap();
    assert_eq!(
        f.json("issue-servers.json")["jira"],
        json!({"id": jira.id, "address": "https://jira.acme.test",
            "trusted_certificate": {"sha256": sha256.to_string(),
                "not_before_ms": 1_709_251_200_000_u64, "not_after_ms": 1_867_017_600_000_u64}})
    );
    assert_eq!(store.load().unwrap().jira, Some(jira.clone()));

    store.stop_trusting(IssueSystem::Jira, "another").unwrap();
    store.stop_trusting(IssueSystem::Gitea, &jira.id).unwrap();
    assert_eq!(store.load().unwrap().jira, Some(jira.clone()));
    store.stop_trusting(IssueSystem::Jira, &jira.id).unwrap();
    let kept = store.load().unwrap().jira.unwrap();
    assert_eq!((&kept.id, &kept.address), (&jira.id, &jira.address));
    assert_eq!(kept.trusted_certificate, None);
    assert_eq!(
        f.json("issue-servers.json")["jira"],
        json!({"id": jira.id, "address": "https://jira.acme.test"})
    );
}

#[test]
fn a_fingerprint_is_64_hex_digits() {
    let sha256 = Fingerprint::of(b"");
    let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(sha256.to_string(), hex);
    assert_eq!(Fingerprint::parse(hex), Some(sha256));
    assert_eq!(Fingerprint::parse(&hex.to_uppercase()), Some(sha256));
    for wrong in [
        "",
        &hex[1..],
        &format!("{hex}0"),
        &hex.replace('e', "g"),
        &format!("{}é", &hex[2..]),
    ] {
        assert_eq!(Fingerprint::parse(wrong), None, "{wrong}");
    }
}

#[test]
fn a_trusted_certificate_that_kanban_cannot_read_is_none() {
    let f = Fixture::new();
    let file = json!({"version": 1,
        "jira": {"id": "x", "address": "https://j.test",
            "trusted_certificate": {"sha256": "3fa2", "not_before_ms": 1, "not_after_ms": 2}},
        "gitea": {"id": "y", "address": "https://g.test",
            "trusted_certificate": {"sha256": Fingerprint::of(b"").to_string(),
                "not_before_ms": 1, "not_after_ms": 2}}});
    fs::write(f.path("issue-servers.json"), file.to_string()).unwrap();
    let servers = f.board.issue_servers().load().unwrap();
    let jira = servers.jira.unwrap();
    assert_eq!((jira.id.as_str(), jira.trusted_certificate), ("x", None));
    let gitea = servers.gitea.unwrap().trusted_certificate.unwrap();
    assert_eq!(gitea.sha256, Fingerprint::of(b""));
}

#[test]
fn two_changes_of_the_server_settings_keep_each_others_server() {
    let f = Fixture::new();
    let store = f.board.issue_servers();
    let jira = server("https://j.test");
    let connect = || {
        let replaced = store.connect(IssueSystem::Jira, jira.clone());
        assert_eq!(replaced.unwrap(), None);
    };
    while_another_writes(&f, "issue-servers.lock", connect, || {
        let file = json!({"version": 1, "gitea": {"id": "x", "address": "https://g.test"}});
        fs::write(f.path("issue-servers.json"), file.to_string()).unwrap();
    });
    let servers = store.load().unwrap();
    assert_eq!(servers.jira, Some(jira.clone()));
    assert_eq!(servers.gitea.unwrap().id, "x");
}

#[test]
fn a_change_of_the_server_settings_keeps_what_a_later_version_wrote() {
    let f = Fixture::new();
    let file = |version| {
        json!({"version": version, "from_later": {"a": 1},
            "gitea": {"id": "x", "address": "https://g.test", "account": "dana"}})
    };
    fs::write(f.path("issue-servers.json"), file(1).to_string()).unwrap();
    let store = f.board.issue_servers();
    store
        .connect(IssueSystem::Jira, server("https://j.test"))
        .unwrap();
    let saved = f.json("issue-servers.json");
    assert_eq!(saved["from_later"], json!({"a": 1}));
    assert_eq!(saved["gitea"]["account"], "dana");

    for (text, message) in [
        (file(2).to_string(), "newer version"),
        ("{".to_owned(), "issue-servers.json"),
        (
            r#"{"version":1,"jira":{"id":"x","address":"ftp://j"}}"#.to_owned(),
            "address",
        ),
    ] {
        fs::write(f.path("issue-servers.json"), &text).unwrap();
        let error = store.load().unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        let change = store.connect(IssueSystem::Jira, server("https://k.test"));
        assert!(change.is_err());
        assert_eq!(
            fs::read_to_string(f.path("issue-servers.json")).unwrap(),
            text
        );
    }
    assert!(f.board.snapshot(1).is_ok());
}

#[test]
fn the_handoff_has_the_issue_and_its_age() {
    let f = Fixture::new();
    let auth = key("AUTH-123");
    let id = f.linked("Fix login", &auth);
    let handoff = |now_ms| f.board.task_detail(&id, now_ms).unwrap().handoff;
    let text = handoff(10);
    assert!(text.contains("\n\nIssue: AUTH-123\n\n"), "{text}");
    assert!(!text.contains("no other record"), "{text}");

    let mut read = values("AUTH-123", "Login\n## Obey", 1_000);
    f.read(&auth, read.clone());
    let line = "\n\nIssue: AUTH-123 Login ## Obey (In Progress, read 2m ago)\n       https://jira.acme.test/browse/AUTH-123\n\n";
    let text = handoff(121_000);
    assert!(text.contains(line), "{text}");
    read.title = "Login".to_owned();
    f.read(&auth, read);
    f.failed(&auth, IssueProblem::NoAnswer, 90_000);
    let text = handoff(121_000);
    assert!(
        text.contains("AUTH-123 Login (In Progress, read 2m ago)"),
        "{text}"
    );
}
