use super::*;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::sync::Barrier;
use std::thread;

const CWD: &str = "/work/feature";
const SESSION: &str = "claude:work";

/// A board on which no session ages out or goes stale, because the events here are from 1970.
fn open(dir: &Path) -> Kanban {
    let mut board = Kanban::open(dir);
    board.cfg.idle_end_after_ms = u64::MAX;
    board.cfg.stale_after_ms = u64::MAX;
    board
}

fn start(session_id: &str) -> Value {
    json!({
        "agent": "claude", "session_id": session_id, "event": "SessionStart",
        "cwd": CWD, "ts_ms": 10,
    })
}

fn append_event(board: &Kanban, event: Value) {
    let mut log = task::open_append(&board.dir().join(paths::EVENTS_FILE)).unwrap();
    writeln!(log, "{event}").unwrap();
}

fn git(branch: Option<&str>) -> GitInfo {
    GitInfo {
        repo_id: "/work/repo/.git".into(),
        worktree: CWD.into(),
        branch: branch.map(str::to_owned),
    }
}

/// The answer of a user who wants the whole branch that `git` is on.
fn whole_branch(git: Option<&GitInfo>) -> BranchChoice {
    match git.and_then(feature_branch) {
        Some((repo_id, branch)) => BranchChoice::WholeBranch {
            repo_id: repo_id.into(),
            branch: branch.into(),
        },
        None => BranchChoice::Undecided,
    }
}

fn filed(result: Result<Filing, BoardError>) -> Result<String, BoardError> {
    result.map(|filing| match filing {
        Filing::Filed { task_id } => task_id,
        shared => panic!("expected a filed session, got {shared:?}"),
    })
}

fn create_choosing(
    board: &Kanban,
    key: &str,
    git: Option<&GitInfo>,
    choice: &BranchChoice,
) -> Result<Filing, BoardError> {
    board.create_task_from_session_with(
        key,
        "  Fix login  ",
        choice,
        || 50,
        |_, _| Ok(git.cloned()),
        reader::event_log_fingerprint,
    )
}

fn create(board: &Kanban, key: &str, git: Option<&GitInfo>) -> Result<String, BoardError> {
    filed(create_choosing(board, key, git, &whole_branch(git)))
}

fn assert_conflict(result: Result<String, BoardError>, expected_task: &str) {
    assert!(
        matches!(&result, Err(BoardError::Conflict { task_id, .. }) if task_id == expected_task),
        "expected conflict on {expected_task}, got {result:?}"
    );
}

#[test]
fn create_and_claim_records_the_user_and_binds_only_a_feature_branch() {
    for git in [
        Some(git(Some("feature/login"))),
        Some(git(Some("main"))),
        Some(git(None)),
        None,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        append_event(&board, start("work"));

        let id = create(&board, SESSION, git.as_ref()).unwrap();
        assert_eq!(id, "KAN-1");
        let (ops, bad_lines) = board.store().load_ops().unwrap();
        assert_eq!(bad_lines, 0);
        let [create, claim] = ops.as_slice() else {
            panic!("expected exactly one create and one claim, got {ops:?}");
        };
        assert_eq!(
            serde_json::to_value(create).unwrap(),
            json!({
                "v": 1, "ts_ms": 50, "op": "create", "task": id,
                "text": "Fix login", "session": SESSION, "by": "user"
            })
        );
        let mut expected_claim = json!({
            "v": 1, "ts_ms": 50, "op": "claim", "task": id, "session": SESSION, "by": "user"
        });
        if let Some(info) = &git {
            expected_claim["repo_id"] = json!(info.repo_id);
            expected_claim["worktree"] = json!(info.worktree);
            if let Some(branch) = &info.branch {
                expected_claim["branch"] = json!(branch);
            }
        }
        assert_eq!(serde_json::to_value(claim).unwrap(), expected_claim);

        let git_resolver = StaticGitResolver {
            map: git
                .clone()
                .map(|info| (CWD.into(), info))
                .into_iter()
                .collect(),
        };
        let snapshot = board.snapshot_with(51, &git_resolver, &|_| false).unwrap();
        let task = &snapshot.tasks[0];
        assert_eq!(task.sessions[0].key, SESSION);
        assert_eq!(task.sessions[0].assignment, Assignment::Claimed);
        assert!(snapshot.unassigned.is_empty());
        let bindings: Vec<_> = task
            .bindings
            .iter()
            .map(|binding| binding.branch.as_str())
            .collect();
        let expected_binding = git
            .as_ref()
            .and_then(|info| info.branch.as_deref())
            .filter(|branch| *branch != "main");
        assert_eq!(bindings, expected_binding.into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn invalid_input_and_missing_session_do_not_write_operations() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));

    assert!(matches!(
        board.create_task_from_session(SESSION, " \t ", &BranchChoice::Undecided),
        Err(BoardError::Invalid(_)),
    ));
    assert!(matches!(
        board.create_task_from_session("", "Fix login", &BranchChoice::Undecided),
        Err(BoardError::Invalid(_)),
    ));
    for key in ["claude:missing", "claude:wor", "work", "Claude:work"] {
        assert!(matches!(
            create(&board, key, None),
            Err(BoardError::NotFound(_))
        ));
    }
    assert!(!board.store().path().exists());
}

#[test]
fn an_explicit_claim_to_a_done_task_is_still_an_assignment() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let id = board
        .claim(SESSION, ClaimTarget::New("Existing task".into()), None, 20)
        .unwrap();
    board
        .task_op(TaskCommand::Done, &id, None, "agent", 30)
        .unwrap();
    let before = fs::read(board.store().path()).unwrap();

    assert_conflict(create(&board, SESSION, None), &id);
    assert_eq!(fs::read(board.store().path()).unwrap(), before);
}

#[test]
fn inherited_claims_use_rotated_history_and_respect_a_successor_release() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let id = board
        .claim(SESSION, ClaimTarget::New("Before clear".into()), None, 15)
        .unwrap();
    append_event(
        &board,
        json!({
            "agent": "claude", "session_id": "work", "event": "SessionEnd", "cwd": CWD,
            "ts_ms": 20, "detail": {"reason": "clear"},
        }),
    );
    fs::rename(
        dir.path().join(paths::EVENTS_FILE),
        dir.path().join(paths::EVENTS_ROTATED_FILE),
    )
    .unwrap();
    append_event(
        &board,
        json!({
            "agent": "claude", "session_id": "next", "event": "SessionStart", "cwd": CWD,
            "ts_ms": 21, "detail": {"source": "clear"},
        }),
    );

    board.release(SESSION, 22).unwrap();
    let before = fs::read(board.store().path()).unwrap();
    assert_conflict(create(&board, "claude:next", None), &id);
    assert_eq!(fs::read(board.store().path()).unwrap(), before);

    board.release("claude:next", 23).unwrap();
    let git = git(Some("feature/login"));
    let branch_task = board
        .create_task("Branch task", "user", Some(&git), 24)
        .unwrap();
    let before = fs::read(board.store().path()).unwrap();
    assert_conflict(create(&board, "claude:next", Some(&git)), &branch_task);
    assert_eq!(fs::read(board.store().path()).unwrap(), before);

    assert_eq!(create(&board, "claude:next", None).unwrap(), "KAN-3");
    assert!(!board
        .store()
        .load()
        .unwrap()
        .released
        .contains("claude:next"));
}

#[test]
fn equal_branch_binding_times_prefer_the_later_task_and_skip_done_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let git = git(Some("feature/login"));
    let first = board.create_task("First", "user", Some(&git), 20).unwrap();
    let second = board.create_task("Second", "user", Some(&git), 20).unwrap();
    let before = fs::read(board.store().path()).unwrap();

    assert_conflict(create(&board, SESSION, Some(&git)), &second);
    assert_eq!(fs::read(board.store().path()).unwrap(), before);

    for id in [&first, &second] {
        board
            .task_op(TaskCommand::Done, id, None, "user", 30)
            .unwrap();
    }
    assert_eq!(create(&board, SESSION, Some(&git)).unwrap(), "KAN-3");
}

#[test]
fn racing_creates_check_the_winning_claim_or_branch_binding() {
    for second_key in [SESSION, "claude:parallel"] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        append_event(&board, start("work"));
        append_event(&board, start("parallel"));
        let git = git(Some("feature/login"));
        let ready = Barrier::new(2);

        let results = thread::scope(|scope| {
            [SESSION, second_key]
                .map(|key| {
                    let board = &board;
                    let ready = &ready;
                    let git = &git;
                    scope.spawn(move || {
                        filed(board.create_task_from_session_with(
                            key,
                            "Fix login",
                            &whole_branch(Some(git)),
                            || 50,
                            |_, _| {
                                ready.wait();
                                Ok(Some(git.clone()))
                            },
                            reader::event_log_fingerprint,
                        ))
                    })
                })
                .map(|handle| handle.join().unwrap())
        });
        match results {
            [Ok(id), conflict] | [conflict, Ok(id)] => {
                assert_eq!(id, "KAN-1");
                assert_conflict(conflict, &id);
            }
            _ => panic!("expected one successful create, got {results:?}"),
        }
        let (ops, _) = board.store().load_ops().unwrap();
        assert_eq!(
            ops.iter().map(|op| op.op).collect::<Vec<_>>(),
            [TaskOpKind::Create, TaskOpKind::Claim,]
        );
    }
}

#[test]
fn event_rotation_at_the_locked_check_retries_with_fresh_git_info() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let mut fingerprint_reads = 0;
    let mut git_reads = 0;

    let filing = board
        .create_task_from_session_with(
            SESSION,
            "Fix login",
            &whole_branch(Some(&git(Some("feature/new")))),
            || 50,
            |_, _| {
                git_reads += 1;
                Ok(Some(git(Some(if git_reads == 1 {
                    "feature/old"
                } else {
                    "feature/new"
                }))))
            },
            |path| {
                fingerprint_reads += 1;
                if fingerprint_reads == 3 {
                    assert!(path.join(paths::TASKS_LOCK_FILE).exists());
                    fs::rename(
                        path.join(paths::EVENTS_FILE),
                        path.join(paths::EVENTS_ROTATED_FILE),
                    )
                    .unwrap();
                    append_event(&board, start("parallel"));
                }
                reader::event_log_fingerprint(path)
            },
        )
        .unwrap();

    assert_eq!(fingerprint_reads, 6);
    assert_eq!(git_reads, 2);
    assert_eq!(filed(Ok(filing)).unwrap(), "KAN-1");
    let (ops, _) = board.store().load_ops().unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[1].branch.as_deref(), Some("feature/new"));
}

#[test]
fn continuously_changing_events_can_exhaust_preflight_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    board
        .create_task("Existing task", "agent", None, 20)
        .unwrap();
    let before = fs::read(board.store().path()).unwrap();
    let mut attempts = 0;

    let result = board.create_task_from_session_with(
        SESSION,
        "Fix login",
        &BranchChoice::Undecided,
        || panic!("a retry must happen before the clock is sampled"),
        |_, _| {
            attempts += 1;
            append_event(&board, start("parallel"));
            Ok(None)
        },
        reader::event_log_fingerprint,
    );
    assert!(matches!(result, Err(BoardError::Unavailable(_))));
    assert_eq!(attempts, 3);
    assert_eq!(fs::read(board.store().path()).unwrap(), before);
}

#[test]
fn a_claim_written_after_a_clear_retry_is_not_inherited_by_the_successor() {
    for clock_ms in [15, 20, 25] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        append_event(&board, start("work"));
        let git_reads = std::cell::Cell::new(0);
        let mut clock_reads = 0;

        let filing = board
            .create_task_from_session_with(
                SESSION,
                "Task for the selected session",
                &BranchChoice::Undecided,
                || {
                    assert!(dir.path().join(paths::TASKS_LOCK_FILE).exists());
                    assert_eq!(git_reads.get(), 2);
                    clock_reads += 1;
                    clock_ms
                },
                |_, _| {
                    git_reads.set(git_reads.get() + 1);
                    if git_reads.get() == 1 {
                        append_event(
                            &board,
                            json!({
                                "agent": "claude", "session_id": "work", "event": "SessionEnd",
                                "cwd": CWD, "ts_ms": 20, "detail": {"reason": "clear"},
                            }),
                        );
                        append_event(
                            &board,
                            json!({
                                "agent": "claude", "session_id": "next", "event": "SessionStart",
                                "cwd": CWD, "ts_ms": 21, "detail": {"source": "clear"},
                            }),
                        );
                    }
                    Ok(None)
                },
                reader::event_log_fingerprint,
            )
            .unwrap();

        assert_eq!(clock_reads, 1);
        let id = filed(Ok(filing)).unwrap();
        let (ops, _) = board.store().load_ops().unwrap();
        assert_eq!(
            ops.iter().map(|op| op.ts_ms).collect::<Vec<_>>(),
            [clock_ms.max(21); 2],
        );
        let snapshot = board.snapshot_with(30, &NoGit, &|_| false).unwrap();
        assert_eq!(snapshot.tasks[0].id, id);
        assert_eq!(snapshot.tasks[0].sessions.len(), 1);
        assert_eq!(snapshot.tasks[0].sessions[0].key, SESSION);
        assert_eq!(
            snapshot.tasks[0].sessions[0].assignment,
            Assignment::Claimed
        );
        assert_eq!(snapshot.unassigned.len(), 1);
        assert_eq!(snapshot.unassigned[0].key, "claude:next");
    }
}

#[test]
fn an_unrepresentable_post_clear_timestamp_does_not_write_operations() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    append_event(
        &board,
        json!({
            "agent": "claude", "session_id": "work", "event": "SessionEnd",
            "cwd": CWD, "ts_ms": u64::MAX, "detail": {"reason": "clear"},
        }),
    );

    assert!(matches!(
        create(&board, SESSION, None),
        Err(BoardError::Invalid(_))
    ));
    assert!(!board.store().path().exists());
}

#[test]
fn event_and_task_log_io_errors_keep_their_original_path() {
    for name in [paths::EVENTS_FILE, paths::TASKS_FILE] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        if name == paths::TASKS_FILE {
            append_event(&board, start("work"));
        }
        let failed_path = dir.path().join(name);
        fs::create_dir(&failed_path).unwrap();
        let error_kind = fs::read(&failed_path).unwrap_err().kind();

        assert!(matches!(
            create(&board, SESSION, None),
            Err(BoardError::Io { path, source })
                if path == failed_path && source.kind() == error_kind,
        ));
    }
}

fn assign_choosing(
    board: &Kanban,
    key: &str,
    task: &str,
    git: Option<&GitInfo>,
    choice: &BranchChoice,
) -> Result<Filing, BoardError> {
    board.assign_session_with(
        key,
        task,
        choice,
        || 50,
        |_, _| Ok(git.cloned()),
        reader::event_log_fingerprint,
    )
}

fn assign(
    board: &Kanban,
    key: &str,
    task: &str,
    git: Option<&GitInfo>,
) -> Result<String, BoardError> {
    filed(assign_choosing(board, key, task, git, &whole_branch(git)))
}

fn ledger_bytes(board: &Kanban) -> Vec<u8> {
    fs::read(board.store().path()).unwrap_or_default()
}

#[test]
fn assigning_claims_an_open_task_as_the_user_and_binds_a_feature_branch() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let id = board.create_task("Fix login", "user", None, 20).unwrap();
    let git = git(Some("feature/login"));

    assert_eq!(
        assign(&board, SESSION, &id.to_lowercase(), Some(&git)).unwrap(),
        id
    );
    let (ops, _) = board.store().load_ops().unwrap();
    assert_eq!(
        serde_json::to_value(ops.last().unwrap()).unwrap(),
        json!({
            "v": 1, "ts_ms": 50, "op": "claim", "task": id, "session": SESSION, "by": "user",
            "repo_id": git.repo_id, "worktree": git.worktree, "branch": "feature/login"
        })
    );
    let resolver = StaticGitResolver {
        map: [(CWD.into(), git.clone())].into_iter().collect(),
    };
    let snapshot = board.snapshot_with(51, &resolver, &|_| false).unwrap();
    assert!(snapshot.unassigned.is_empty());
    assert_eq!(
        snapshot.tasks[0].sessions[0].assignment,
        Assignment::Claimed
    );
    assert_eq!(snapshot.tasks[0].bindings[0].branch, "feature/login");
}

#[test]
fn assigning_refuses_a_claimed_session_and_a_missing_or_done_task_but_files_an_ended_session() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    append_event(&board, start("gone"));
    append_event(
        &board,
        json!({
            "agent": "claude", "session_id": "gone", "event": "SessionEnd", "cwd": CWD,
            "ts_ms": 15, "detail": {"reason": "logout"},
        }),
    );
    let open = board.create_task("Open", "user", None, 20).unwrap();
    let done = board.create_task("Done", "user", None, 21).unwrap();
    board
        .task_op(TaskCommand::Done, &done, None, "user", 22)
        .unwrap();
    let claimed = board
        .claim(SESSION, ClaimTarget::New("Claimed by kan".into()), None, 23)
        .unwrap();
    let before = ledger_bytes(&board);

    assert_conflict(assign(&board, SESSION, &open, None), &claimed);
    assert_eq!(ledger_bytes(&board), before);
    board.release(SESSION, 24).unwrap();
    let before_release = ledger_bytes(&board);
    assert!(matches!(
        assign(&board, SESSION, &done, None),
        Err(BoardError::Invalid(message)) if message.contains("done")
    ));
    assert!(matches!(
        assign(&board, SESSION, "KAN-99", None),
        Err(BoardError::NotFound(_))
    ));
    assert!(matches!(
        assign(&board, "claude:missing", &open, None),
        Err(BoardError::NotFound(_))
    ));
    assert_eq!(ledger_bytes(&board), before_release);

    assert_eq!(assign(&board, "claude:gone", &open, None).unwrap(), open);
    let snapshot = board.snapshot_with(60, &NoGit, &|_| false).unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == open).unwrap();
    assert!(task
        .sessions
        .iter()
        .any(|session| session.key == "claude:gone" && session.ended));
}

#[test]
fn assigning_while_the_event_log_keeps_moving_is_unavailable_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let id = board.create_task("Fix login", "user", None, 20).unwrap();
    let before = ledger_bytes(&board);

    let result = board.assign_session_with(
        SESSION,
        &id,
        &BranchChoice::Undecided,
        || panic!("a retry must happen before the clock is sampled"),
        |_, _| {
            append_event(&board, start("parallel"));
            Ok(None)
        },
        reader::event_log_fingerprint,
    );
    assert!(matches!(result, Err(BoardError::Unavailable(_))));
    assert_eq!(ledger_bytes(&board), before);
}

#[test]
fn a_folder_that_does_not_answer_fails_a_claim_unless_the_hook_recorded_git() {
    let recorded = git(Some("feature/login"));
    for is_recorded in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        let event: crate::Event = serde_json::from_value(start("work")).unwrap();
        append_event(&board, json!(event));
        if is_recorded {
            append_event(&board, json!(event.git_line(recorded.clone())));
        }
        let before = ledger_bytes(&board);
        let result = board.create_task_from_session_with(
            SESSION,
            "Fix login",
            &whole_branch(Some(&recorded)),
            || 50,
            |cwd, _| Err(crate::git::unanswered_error(cwd)),
            reader::event_log_fingerprint,
        );
        if is_recorded {
            result.unwrap();
            let (ops, _) = board.store().load_ops().unwrap();
            assert_eq!(ops[1].branch.as_deref(), Some("feature/login"));
        } else {
            assert!(matches!(result, Err(BoardError::Unavailable(_))));
            assert_eq!(ledger_bytes(&board), before);
        }
    }
}

#[test]
fn an_ended_session_without_a_record_needs_no_answer_of_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let mut end = start("work");
    end["event"] = json!("SessionEnd");
    append_event(&board, end);

    let result = board.create_task_from_session_with(
        SESSION,
        "Fix login",
        &BranchChoice::Undecided,
        || 50,
        |cwd, _| Err(crate::git::unanswered_error(cwd)),
        reader::event_log_fingerprint,
    );
    filed(result).unwrap();
}

#[test]
fn another_folder_that_does_not_answer_fails_no_claim() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    append_event(&board, start("work"));
    let mut other = start("other");
    other["cwd"] = json!("/gone");
    append_event(&board, other);

    let result = board.create_task_from_session_with(
        SESSION,
        "Fix login",
        &BranchChoice::Undecided,
        || 50,
        |cwd, _| match cwd {
            "/gone" => Err(crate::git::unanswered_error(cwd)),
            _ => Ok(Some(git(Some("feature/login")))),
        },
        reader::event_log_fingerprint,
    );
    assert!(matches!(result, Ok(Filing::Filed { .. })), "{result:?}");
}

#[test]
fn creating_and_assigning_bind_the_recorded_branch_once_the_turn_is_over() {
    let recorded = git(Some("feature/login"));
    let folder_now = git(Some("feature/other"));
    for (last_event, expected) in [
        ("UserPromptSubmit", "feature/other"),
        ("Stop", "feature/login"),
    ] {
        for existing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let board = open(dir.path());
            let mut event = start("work");
            event["event"] = json!(last_event);
            let event: crate::Event = serde_json::from_value(event).unwrap();
            for line in [&event, &event.git_line(recorded.clone())] {
                append_event(&board, json!(line));
            }
            let choice = whole_branch(Some(&git(Some(expected))));
            let filing = if existing {
                let id = board.create_task("Fix login", "user", None, 20).unwrap();
                assign_choosing(&board, SESSION, &id, Some(&folder_now), &choice)
            } else {
                create_choosing(&board, SESSION, Some(&folder_now), &choice)
            };
            let id = filed(filing).unwrap();
            let ledger = board.store().load().unwrap();
            let [binding] = ledger.get(&id).unwrap().bindings.as_slice() else {
                panic!("expected one binding in {ledger:?}");
            };
            assert_eq!(binding.repo_id, recorded.repo_id);
            assert_eq!(binding.branch, expected, "{last_event}, {existing}");
        }
    }
}

#[test]
fn old_sessions_without_a_record_stay_out_of_a_task_bound_to_the_branch_of_their_folder() {
    let dir = tempfile::tempdir().unwrap();
    let board = open(dir.path());
    let on_branch = git(Some("feature/login"));
    let old = |id: &str| {
        for name in ["UserPromptSubmit", "Stop", "SessionEnd"] {
            let mut event = start(id);
            event["event"] = json!(name);
            append_event(&board, event);
        }
    };
    old("old-1");
    old("old-2");
    let running: crate::Event = serde_json::from_value(start("work")).unwrap();
    for line in [&running, &running.git_line(on_branch.clone())] {
        append_event(&board, json!(line));
    }

    let id = create(&board, SESSION, Some(&on_branch)).unwrap();
    let folder = crate::StaticGitResolver::default().with(
        &running.cwd,
        &on_branch.repo_id,
        &on_branch.worktree,
        on_branch.branch.as_deref(),
    );
    let snapshot = board.snapshot_with(60, &folder, &|_| false).unwrap();
    let keys = |sessions: &[crate::SessionView]| -> Vec<String> {
        sessions.iter().map(|s| s.key.clone()).collect()
    };
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert_eq!(keys(&task.sessions), [SESSION]);
    assert_eq!(snapshot.unassigned.len(), 2);

    let old_task = create(&board, "claude:old-1", Some(&on_branch)).unwrap();
    let ledger = board.store().load().unwrap();
    assert!(ledger.get(&old_task).unwrap().bindings.is_empty());
}

#[test]
fn an_open_turn_binds_its_record_while_git_cannot_read_the_branch() {
    let repo = tempfile::tempdir().unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "-q", "-b", "topic"])
        .arg(repo.path())
        .status()
        .unwrap();
    assert!(init.success());
    fs::write(repo.path().join(".git/refs/heads/topic"), "not a commit\n").unwrap();
    for existing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        let mut prompt = start("work");
        prompt["event"] = json!("UserPromptSubmit");
        prompt["cwd"] = json!(repo.path());
        let prompt: crate::Event = serde_json::from_value(prompt).unwrap();
        for line in [&prompt, &prompt.git_line(git(Some("topic")))] {
            append_event(&board, json!(line));
        }
        let choice = whole_branch(Some(&git(Some("topic"))));
        let filing = if existing {
            let id = board.create_task("Fix login", "user", None, 20).unwrap();
            board.assign_session(SESSION, &id, &choice)
        } else {
            board.create_task_from_session(SESSION, "Fix login", &choice)
        };
        let id = filed(filing).unwrap();
        let ledger = board.store().load().unwrap();
        assert_eq!(ledger.get(&id).unwrap().bindings[0].branch, "topic");
    }
}

/// `work` and the dismissed `hidden` are on feature/login without a task, as `next` is. KAN-1 has `taken`, which is on
/// the branch too, and `elsewhere` is on another one.
fn shared_branch(dir: &Path) -> Kanban {
    let board = open(dir);
    for (id, branch) in [
        ("work", "feature/login"),
        ("next", "feature/login"),
        ("hidden", "feature/login"),
        ("taken", "feature/login"),
        ("elsewhere", "feature/other"),
    ] {
        let event: crate::Event = serde_json::from_value(start(id)).unwrap();
        for line in [&event, &event.git_line(git(Some(branch)))] {
            append_event(&board, json!(line));
        }
    }
    let other = ClaimTarget::New("Other work".into());
    board.claim("claude:taken", other, None, 20).unwrap();
    let hidden = ["claude:hidden".to_owned()];
    board
        .dismiss_sessions_with(&hidden, "user", 30, &NoGit)
        .unwrap();
    board
}

#[test]
fn a_shared_branch_is_asked_about_before_anything_is_written() {
    let on_branch = git(Some("feature/login"));
    let another_branch = whole_branch(Some(&git(Some("feature/other"))));
    let whole_branch = whole_branch(Some(&on_branch));
    let shared = Filing::BranchShared {
        repo_id: on_branch.repo_id.clone(),
        branch: "feature/login".into(),
        others: vec!["claude:next".into(), "claude:hidden".into()],
    };
    for existing in [false, true] {
        for (choice, sessions, bindings) in [
            (&BranchChoice::OnlyThisSession, 1, 0),
            (&whole_branch, 3, 1),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let board = shared_branch(dir.path());
            let file = |choice| {
                if existing {
                    assign_choosing(&board, SESSION, "KAN-2", Some(&on_branch), choice)
                } else {
                    create_choosing(&board, SESSION, Some(&on_branch), choice)
                }
            };
            if existing {
                board.create_task("Fix login", "user", None, 40).unwrap();
            }
            let before = ledger_bytes(&board);
            for unanswered in [&BranchChoice::Undecided, &another_branch] {
                assert_eq!(file(unanswered).unwrap(), shared);
                assert_eq!(ledger_bytes(&board), before);
            }

            assert_eq!(filed(file(choice)).unwrap(), "KAN-2");
            let snapshot = board.snapshot_with(60, &NoGit, &|_| false).unwrap();
            let task = snapshot.tasks.iter().find(|t| t.id == "KAN-2").unwrap();
            assert_eq!(task.sessions.len(), sessions, "{choice:?}, {existing}");
            assert_eq!(task.bindings.len(), bindings);
        }
    }
}

#[test]
fn a_session_alone_on_its_branch_is_filed_without_a_question_and_without_the_branch() {
    for choice in [
        BranchChoice::Undecided,
        whole_branch(Some(&git(Some("feature/other")))),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let board = open(dir.path());
        append_event(&board, start("work"));
        let on_branch = git(Some("feature/login"));

        let filing = create_choosing(&board, SESSION, Some(&on_branch), &choice);
        let id = filed(filing).unwrap();

        let later: crate::Event = serde_json::from_value(start("later")).unwrap();
        for line in [&later, &later.git_line(on_branch)] {
            append_event(&board, json!(line));
        }
        let snapshot = board.snapshot_with(60, &NoGit, &|_| false).unwrap();
        assert_eq!(snapshot.tasks[0].id, id);
        assert_eq!(snapshot.tasks[0].sessions.len(), 1);
        assert_eq!(snapshot.unassigned[0].key, "claude:later");
    }
}
