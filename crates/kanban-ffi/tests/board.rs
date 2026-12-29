use std::fs;

use kanban_core::{paths, Kanban};
use kanban_ffi::{
    Assignment, Board, BoardError, BoardScope, BoardSnapshot, BranchChoice, Filing, Project,
    ScopeMembers, SessionState, TaskOpKind, TaskRollup, TaskStatus, TimelineEntryKind, UniFfiTag,
};
use uniffi::{Lift, Lower};

#[path = "../../kanban-core/tests/fixtures/mixed_board.rs"]
mod mixed_board;

#[test]
fn board_can_be_shared_between_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Board>();
}

#[test]
fn omitted_or_empty_directory_uses_the_core_default() {
    for input in [None, Some(String::new())] {
        assert_eq!(
            Board::new(input, Default::default()).unwrap().data_dir(),
            paths::data_dir().to_string_lossy()
        );
    }
}

#[test]
fn explicit_directory_must_be_absolute() {
    for path in ["fixtures", "./fixtures", "~/kanban-fixture"] {
        let Err(error) = Board::new(Some(path.into()), Default::default()) else {
            panic!("expected {path:?} to be rejected");
        };
        assert_eq!(
            error,
            BoardError::Invalid {
                message: format!("data directory must be an absolute path: {path}"),
            }
        );
    }
}

#[test]
fn missing_directory_has_an_empty_snapshot_and_is_not_created() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("missing");
    let board = Board::new(Some(dir.to_str().unwrap().into()), Default::default()).unwrap();

    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.tasks.is_empty());
    assert!(snapshot.unassigned.is_empty());
    assert!(snapshot.notification_ids.is_empty());
    assert_eq!(snapshot.bad_event_lines, 0);
    assert_eq!(snapshot.bad_task_lines, 0);
    assert!(!dir.exists());
}

#[test]
fn task_detail_matches_the_snapshot_and_returns_not_found_for_unknown_tasks() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(paths::TASKS_FILE),
        r#"{"ts_ms":10,"op":"create","task":"KAN-1","text":"Fix login"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"codex:work"}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join(paths::EVENTS_FILE),
        r#"{"ts_ms":30,"agent":"codex","session_id":"work","event":"SessionStart"}
{"ts_ms":40,"agent":"codex","session_id":"work","event":"Stop","detail":{"last_message":"NEXT: Write docs"}}"#,
    )
    .unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let snapshot = board.snapshot().unwrap();
    let detail = board.task_detail("kan-1".into()).unwrap();
    assert_eq!(detail.task, snapshot.tasks[0]);
    assert!(!detail.timeline.is_empty());
    let core = kanban_core::Kanban::open(tmp.path())
        .task_detail("KAN-1", detail.now_ms)
        .unwrap();
    assert!(core.handoff.contains("> Write docs"));
    assert_eq!(detail.handoff, core.handoff);
    assert_eq!(
        board.task_detail("KAN-404".into()),
        Err(BoardError::NotFound {
            message: "task KAN-404".into(),
        })
    );
}

#[test]
fn session_detail_matches_the_snapshot_whether_or_not_a_task_owns_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(paths::TASKS_FILE),
        r#"{"ts_ms":10,"op":"create","task":"KAN-1","text":"Fix login"}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join(paths::EVENTS_FILE),
        r#"{"ts_ms":20,"agent":"codex","session_id":"loose","event":"SessionStart"}
{"ts_ms":30,"agent":"codex","session_id":"loose","event":"UserPromptSubmit","detail":{"prompt":"Review the code"}}
{"ts_ms":40,"agent":"codex","session_id":"loose","event":"Stop","detail":{"last_message":"NEXT: Write docs"}}"#,
    )
    .unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();

    let detail = board.session_detail("codex:loose".into()).unwrap();
    assert_eq!(detail.session, board.snapshot().unwrap().unassigned[0]);
    assert_eq!(detail.session.intent.as_deref(), Some("Review the code"));
    assert_eq!(detail.next_step.unwrap().text, "Write docs");
    let kinds: Vec<_> = detail.timeline.iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        [
            TimelineEntryKind::SessionStarted,
            TimelineEntryKind::SessionWorking,
            TimelineEntryKind::SessionIdle,
        ]
    );

    board
        .assign_session(
            "codex:loose".into(),
            "KAN-1".into(),
            BranchChoice::Undecided,
        )
        .unwrap();
    let assigned = board.session_detail("codex:loose".into()).unwrap();
    assert_eq!(assigned.session.task_id.as_deref(), Some("KAN-1"));
    assert_eq!(assigned.timeline, detail.timeline);

    assert_eq!(
        board.session_detail("codex:gone".into()),
        Err(BoardError::NotFound {
            message: "session codex:gone".into(),
        })
    );
}

#[test]
fn snapshot_preserves_the_core_board_projection() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let board = Board::new(Some(dir.into()), Default::default()).unwrap();
    assert_eq!(board.data_dir(), dir);

    assert!(board.snapshot().unwrap().tasks.is_empty());

    mixed_board::write(tmp.path());
    fs::write(
        tmp.path().join(paths::SEEN_FILE),
        r#"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{}}"#,
    )
    .unwrap();

    let snapshot = board.snapshot().unwrap();
    let core = Kanban::open(dir).snapshot(snapshot.now_ms).unwrap();
    assert!(!snapshot.catch_up.is_empty());
    let projection = BoardSnapshot {
        catch_up: Vec::new(),
        ..snapshot.clone()
    };
    assert_eq!(projection, BoardSnapshot::new(core, &Default::default()));

    let mut bytes = Vec::new();
    <BoardSnapshot as Lower<UniFfiTag>>::write(snapshot.clone(), &mut bytes);
    let mut input = bytes.as_slice();
    let decoded = <BoardSnapshot as Lift<UniFfiTag>>::try_read(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(decoded, snapshot);

    assert_eq!(snapshot.bad_event_lines, 1);
    assert_eq!(snapshot.bad_task_lines, 1);
    assert_eq!(snapshot.notification_ids, ["needs-input:claude:work"]);

    let [active, done] = snapshot.tasks.as_slice() else {
        panic!("expected an active task and a done task");
    };
    assert_eq!(active.id, "KAN-1");
    assert_eq!(active.rollup, TaskRollup::NeedsYou);
    assert_eq!(active.bindings[0].branch, "feature/login");
    assert_eq!(active.activity.last().unwrap().op, TaskOpKind::Note);
    assert_eq!(done.id, "KAN-2");
    assert_eq!(done.status, TaskStatus::Done);
    assert_eq!(done.done_ms, Some(50));

    let assigned = &active.sessions[0];
    assert_eq!(assigned.key, "claude:work");
    assert_eq!(assigned.state, SessionState::NeedsInput);
    assert_eq!(assigned.assignment, Assignment::Claimed);
    assert_eq!(assigned.intent.as_deref(), Some("Fix redirect"));
    assert_eq!(
        assigned.blocked_reason.as_deref(),
        Some("PermissionRequest: Run tests")
    );
    assert_eq!(
        assigned.resume_command.as_deref(),
        Some("claude --resume work")
    );

    let unassigned = &snapshot.unassigned[0];
    assert_eq!(unassigned.key, "codex:scratch");
    assert_eq!(unassigned.assignment, Assignment::Unassigned);
    assert_eq!(unassigned.task_id, None);
}

#[test]
fn snapshot_io_error_preserves_the_failed_path_and_message() {
    let tmp = tempfile::tempdir().unwrap();
    let events = tmp.path().join(paths::EVENTS_FILE);
    fs::create_dir(&events).unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();

    let error = board.snapshot().unwrap_err();
    let BoardError::Io { path, message } = error else {
        panic!("expected a typed I/O error, got {error:?}");
    };
    assert_eq!(path, events.to_str().unwrap());
    assert_eq!(message, fs::read_to_string(events).unwrap_err().to_string());
}

#[test]
fn ambiguous_error_preserves_the_candidate_list() {
    let core = kanban_core::BoardError::Ambiguous {
        message: "multiple matching sessions".into(),
        candidates: vec!["claude:work".into(), "codex:scratch".into()],
    };
    let expected_display = core.to_string();
    let error = BoardError::from(core);
    assert_eq!(error.to_string(), expected_display);
    assert_eq!(
        error,
        BoardError::Ambiguous {
            message: "multiple matching sessions".into(),
            candidates: vec!["claude:work".into(), "codex:scratch".into()],
        }
    );
}

#[test]
fn create_task_writes_a_user_task_and_rejects_empty_titles() {
    let tmp = tempfile::tempdir().unwrap();
    mixed_board::write(tmp.path());
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();

    let id = board
        .create_task("  Plan the popover  ".into(), None)
        .unwrap();
    assert_eq!(id, "KAN-3");

    let snapshot = board.snapshot().unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert_eq!(task.title, "Plan the popover");
    assert_eq!(task.status, TaskStatus::Open);
    assert_eq!(task.rollup, TaskRollup::Open);
    assert!(task.sessions.is_empty());

    let log = fs::read_to_string(tmp.path().join("tasks.jsonl")).unwrap();
    let created = log.lines().last().unwrap();
    assert!(created.contains(r#""op":"create""#), "{created}");
    assert!(created.contains(r#""by":"user""#), "{created}");

    assert_eq!(
        board.create_task("   ".into(), None),
        Err(BoardError::Invalid {
            message: "task title must not be empty".into(),
        })
    );
}

#[test]
fn create_task_from_session_updates_the_board_and_returns_typed_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    mixed_board::write(tmp.path());
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();

    let create = |title: &str| {
        board.create_task_from_session(
            "codex:scratch".into(),
            title.into(),
            BranchChoice::Undecided,
        )
    };
    let id = "KAN-3".to_owned();
    assert_eq!(
        create("Turn scratch into a task"),
        Ok(Filing::Filed {
            task_id: id.clone()
        })
    );

    let snapshot = board.snapshot().unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert_eq!(task.title, "Turn scratch into a task");
    assert_eq!(task.sessions[0].key, "codex:scratch");
    assert_eq!(task.sessions[0].assignment, Assignment::Claimed);
    assert!(snapshot.unassigned.is_empty());

    assert_eq!(
        create("Duplicate"),
        Err(BoardError::Conflict {
            message: "session codex:scratch is already assigned to KAN-3".into(),
            task_id: id,
        })
    );
}

#[test]
fn assign_session_moves_an_unassigned_session_onto_a_task_and_returns_typed_errors() {
    let tmp = tempfile::tempdir().unwrap();
    mixed_board::write(tmp.path());
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let id = board.create_task("Scratch work".into(), None).unwrap();

    let assign = |key: &str, task_id: &str| {
        board.assign_session(key.into(), task_id.into(), BranchChoice::Undecided)
    };
    assert_eq!(
        assign("codex:scratch", &id.to_lowercase()),
        Ok(Filing::Filed {
            task_id: id.clone()
        })
    );
    let snapshot = board.snapshot().unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert_eq!(task.sessions[0].key, "codex:scratch");
    assert_eq!(task.sessions[0].assignment, Assignment::Claimed);
    assert!(snapshot.unassigned.is_empty());

    assert_eq!(
        assign("codex:scratch", &id),
        Err(BoardError::Conflict {
            message: format!("session codex:scratch is already assigned to {id}"),
            task_id: id.clone(),
        })
    );
    assert!(matches!(
        assign("codex:missing", &id),
        Err(BoardError::NotFound { .. })
    ));
}

#[test]
fn dismissed_sessions_cross_the_bindings_and_undo_takes_the_returned_keys() {
    let tmp = tempfile::tempdir().unwrap();
    mixed_board::write(tmp.path());
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let original = board.snapshot().unwrap().unassigned;

    let hidden = board
        .dismiss_sessions(vec!["claude:work".into(), "codex:scratch".into()])
        .unwrap();
    assert_eq!(hidden, ["codex:scratch"], "a task owns claude:work");
    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.unassigned.is_empty());
    assert_eq!(snapshot.dismissed, original);
    let mut bytes = Vec::new();
    <BoardSnapshot as Lower<UniFfiTag>>::write(snapshot.clone(), &mut bytes);
    let decoded = <BoardSnapshot as Lift<UniFfiTag>>::try_read(&mut bytes.as_slice()).unwrap();
    assert_eq!(decoded, snapshot);

    assert_eq!(board.undismiss_sessions(hidden.clone()), Ok(hidden));
    let snapshot = board.snapshot().unwrap();
    assert_eq!(snapshot.unassigned, original);
    assert!(snapshot.dismissed.is_empty());
}

#[test]
fn edits_done_and_reopen_write_user_ops_and_show_on_the_task() {
    let tmp = tempfile::tempdir().unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let id = board.create_task("Fix login".into(), None).unwrap();

    assert_eq!(
        board.set_intent("kan-1".into(), " Land SSO users ".into()),
        Ok(id.clone())
    );
    assert_eq!(
        board.set_next_step(id.clone(), "Check staging".into()),
        Ok(id.clone())
    );
    let task = board.task_detail(id.clone()).unwrap().task;
    assert_eq!(task.intent.map(|i| i.text), Some("Land SSO users".into()));
    assert_eq!(task.next_step.map(|n| n.text), Some("Check staging".into()));

    assert_eq!(board.set_next_step(id.clone(), "  ".into()), Ok(id.clone()));
    assert_eq!(board.task_detail(id.clone()).unwrap().task.next_step, None);

    assert_eq!(board.mark_done(id.clone(), Vec::new()), Ok(id.clone()));
    assert_eq!(
        board.task_detail(id.clone()).unwrap().task.status,
        TaskStatus::Done
    );
    assert_eq!(board.reopen(id.clone()), Ok(id.clone()));
    assert_eq!(
        board.task_detail(id.clone()).unwrap().task.status,
        TaskStatus::Open
    );

    let log = fs::read_to_string(tmp.path().join("tasks.jsonl")).unwrap();
    for line in log.lines().skip(1) {
        assert!(
            line.contains(r#""by":"user""#) && !line.contains("session"),
            "{line}"
        );
    }
    assert!(matches!(
        board.mark_done("KAN-9".into(), Vec::new()),
        Err(BoardError::NotFound { .. })
    ));
}

#[test]
fn pins_and_snoozes_are_written_as_yours_and_show_on_the_task() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let board = Board::new(Some(dir.into()), Default::default()).unwrap();
    let id = board.create_task("Fix login".into(), None).unwrap();
    let marks = || {
        let task = board.snapshot().unwrap().tasks.remove(0);
        (task.pinned, task.snoozed_until_ms)
    };
    let end = kanban_core::now_ms() + kanban_core::DAY_MS;
    assert_eq!(board.pin("kan-1".into()), Ok(id.clone()));
    assert_eq!(board.snooze(id.clone(), end), Ok(id.clone()));
    assert_eq!(marks(), (true, Some(end)));
    assert_eq!(board.unpin(id.clone()), Ok(id.clone()));
    assert_eq!(board.unsnooze(id.clone()), Ok(id.clone()));
    assert_eq!(marks(), (false, None));
    assert!(matches!(
        board.snooze(id, 1),
        Err(BoardError::Invalid { .. })
    ));
}

#[test]
fn auto_archive_done_archives_tasks_finished_more_than_the_given_days_ago_as_kanban() {
    let tmp = tempfile::tempdir().unwrap();
    let day = kanban_core::DAY_MS;
    let now = kanban_core::now_ms();
    fs::write(
        tmp.path().join(paths::TASKS_FILE),
        format!(
            r#"{{"ts_ms":1,"op":"create","task":"KAN-1","text":"Finished 8 days ago"}}
{{"ts_ms":{},"op":"done","task":"KAN-1"}}
{{"ts_ms":1,"op":"create","task":"KAN-2","text":"Finished 6 days ago"}}
{{"ts_ms":{},"op":"done","task":"KAN-2"}}
"#,
            now - 8 * day,
            now - 6 * day
        ),
    )
    .unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();

    assert_eq!(board.auto_archive_done().unwrap(), 0);
    board.set_auto_archive_days(Some(7));
    assert_eq!(board.auto_archive_done().unwrap(), 1);

    let (ops, _) = Kanban::open(tmp.path()).store().load_ops().unwrap();
    let archived: Vec<_> = ops
        .iter()
        .filter(|op| op.op == kanban_core::TaskOpKind::Archive)
        .map(|op| (op.task.as_deref(), op.by.as_deref(), op.session.as_deref()))
        .collect();
    assert_eq!(archived, [(Some("KAN-1"), Some("auto"), None)]);
}

#[test]
fn a_pass_waiting_for_the_ledger_lock_follows_the_threshold_set_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    let now = kanban_core::now_ms();
    fs::write(
        tmp.path().join(paths::TASKS_FILE),
        format!(
            r#"{{"ts_ms":1,"op":"create","task":"KAN-1","text":"Finished 8 days ago"}}
{{"ts_ms":{},"op":"done","task":"KAN-1"}}
"#,
            now - 8 * kanban_core::DAY_MS
        ),
    )
    .unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let lock = tmp.path().join(paths::TASKS_LOCK_FILE);

    for later in [None, Some(30)] {
        board.set_auto_archive_days(Some(1));
        fs::write(&lock, "held by the test").unwrap();
        let archived = std::thread::scope(|scope| {
            let pass = scope.spawn(|| board.auto_archive_done());
            std::thread::sleep(std::time::Duration::from_millis(300));
            board.set_auto_archive_days(later);
            fs::remove_file(&lock).unwrap();
            pass.join().unwrap()
        });
        assert_eq!(archived.unwrap(), 0, "{later:?}");
    }
    let (ops, _) = Kanban::open(tmp.path()).store().load_ops().unwrap();
    assert!(ops
        .iter()
        .all(|op| op.op != kanban_core::TaskOpKind::Archive));
}

#[test]
fn without_live_updates_a_mark_is_in_the_next_read() {
    let tmp = tempfile::tempdir().unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    assert!(board.snapshot().unwrap().catch_up.is_empty());

    let kanban = Kanban::open(tmp.path());
    let later = kanban_core::now_ms() + 1_000;
    let id = kanban
        .create_task("From an agent", "agent", None, None, later)
        .unwrap();
    fs::write(
        tmp.path().join(paths::EVENTS_FILE),
        format!(
            r#"{{"ts_ms":{later},"agent":"codex","session_id":"loose","event":"UserPromptSubmit"}}"#
        ),
    )
    .unwrap();

    let entries = board.snapshot().unwrap().catch_up;
    assert_eq!(entries.len(), 2);
    let task = board.task_detail(id.clone()).unwrap();
    assert_eq!(task.unseen, entries[1].marks);
    let session = board.session_detail("codex:loose".into()).unwrap();
    assert_eq!(session.unseen, entries[0].marks);

    assert_eq!(board.mark_seen(task.unseen), Ok(None));
    assert_eq!(board.snapshot().unwrap().catch_up, entries[..1]);
    assert!(board.task_detail(id).unwrap().unseen.is_empty());
    assert_eq!(board.mark_seen(session.unseen), Ok(None));
    assert!(board.snapshot().unwrap().catch_up.is_empty());
}

#[test]
fn a_seen_file_from_a_newer_version_makes_catch_up_unavailable_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let board = Board::new(
        Some(tmp.path().to_str().unwrap().into()),
        Default::default(),
    )
    .unwrap();
    let id = board.create_task("Title".into(), None).unwrap();
    assert!(!board.snapshot().unwrap().catch_up_unavailable);

    fs::write(tmp.path().join(paths::SEEN_FILE), r#"{"version":2}"#).unwrap();
    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.catch_up_unavailable);
    assert_eq!(snapshot.tasks[0].id, id);
    assert!(board.task_detail(id).unwrap().unseen.is_empty());
}

fn git_repo(path: &std::path::Path) -> String {
    fs::create_dir_all(path).unwrap();
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(path)
        .status()
        .unwrap();
    assert!(status.success());
    fs::canonicalize(path.join(".git"))
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn scope(snapshot: &BoardSnapshot, scope: &BoardScope) -> ScopeMembers {
    let mut members = snapshot
        .scopes
        .iter()
        .find(|s| &s.scope == scope)
        .unwrap()
        .clone();
    members.task_ids.sort();
    members
}

#[test]
fn projects_group_repositories_and_each_scope_lists_what_it_shows() {
    let tmp = tempfile::tempdir().unwrap();
    let web = git_repo(&tmp.path().join("src/web"));
    let api = git_repo(&tmp.path().join("src/api"));
    let dir = tmp.path().join("data");
    fs::create_dir_all(&dir).unwrap();
    let now = kanban_core::now_ms();
    let start = |id: &str, folder: &str| {
        let cwd = tmp.path().join(folder);
        format!(
            "{{\"ts_ms\":{now},\"agent\":\"codex\",\"session_id\":\"{id}\",\"event\":\"SessionStart\",\"cwd\":{:?}}}\n",
            cwd.to_str().unwrap()
        )
    };
    let events = start("loose", "src/web") + &start("scratch", "src/api");
    fs::write(dir.join(paths::EVENTS_FILE), events).unwrap();
    fs::write(
        dir.join(paths::TASKS_FILE),
        format!(
            "{{\"ts_ms\":1,\"op\":\"create\",\"task\":\"KAN-1\",\"text\":\"Fix login\",\"repo_id\":{web:?}}}\n\
             {{\"ts_ms\":2,\"op\":\"create\",\"task\":\"KAN-2\",\"text\":\"Rate-limit export\",\"repo_id\":{api:?}}}\n\
             {{\"ts_ms\":3,\"op\":\"create\",\"task\":\"KAN-3\",\"text\":\"Plan the quarter\"}}\n\
             {{\"ts_ms\":4,\"op\":\"done\",\"task\":\"KAN-2\"}}\n\
             {{\"ts_ms\":5,\"op\":\"archive\",\"task\":\"KAN-2\"}}\n\
             {{\"ts_ms\":6,\"op\":\"dismiss\",\"session\":\"codex:scratch\"}}\n"
        ),
    )
    .unwrap();
    let board = Board::new(Some(dir.to_str().unwrap().into()), Default::default()).unwrap();

    let snapshot = board.snapshot().unwrap();
    assert!(snapshot.projects.is_empty());
    let names: Vec<_> = snapshot
        .repositories
        .iter()
        .map(|r| (r.name.as_str(), r.id.as_str(), r.project_id.clone()))
        .collect();
    assert_eq!(
        names,
        [("api", api.as_str(), None), ("web", web.as_str(), None)]
    );
    assert_eq!(
        snapshot.unassigned[0].repo_id.as_deref(),
        Some(web.as_str())
    );

    let acme = board.create_project(" Acme ".into()).unwrap();
    let tools = board.create_project("Tools".into()).unwrap();
    assert!(matches!(
        board.create_project("acme".into()),
        Err(BoardError::Invalid { .. })
    ));
    board.add_repository(tools.clone(), web.clone()).unwrap();
    board.add_repository(acme.clone(), web.clone()).unwrap();
    board.set_project_favorite(acme.clone(), true).unwrap();
    board
        .rename_project(acme.clone(), "Acme web".into())
        .unwrap();
    let guide = board
        .create_task("Write the guide".into(), Some(acme.clone()))
        .unwrap();
    assert!(matches!(
        board.create_task("Lost".into(), Some("p0".into())),
        Err(BoardError::NotFound { .. })
    ));

    let snapshot = board.snapshot().unwrap();
    assert_eq!(
        snapshot.projects,
        [
            Project {
                id: acme.clone(),
                name: "Acme web".into(),
                favorite: true,
            },
            Project {
                id: tools.clone(),
                name: "Tools".into(),
                favorite: false,
            },
        ]
    );
    let in_project: Vec<_> = snapshot
        .repositories
        .iter()
        .map(|r| (r.name.as_str(), r.project_id.as_deref()))
        .collect();
    assert_eq!(in_project, [("api", None), ("web", Some(acme.as_str()))]);
    let tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
    let task = |id: &str| tasks.clone().find(|t| t.id == id).unwrap();
    assert_eq!(task("KAN-1").project_ids, [acme.as_str()]);
    assert!(task("KAN-2").project_ids.is_empty());
    assert_eq!(task(&guide).project_ids, [acme.as_str()]);

    let in_acme = scope(&snapshot, &BoardScope::Project { id: acme.clone() });
    assert_eq!(in_acme.task_ids, ["KAN-1", "KAN-3", guide.as_str()]);
    assert_eq!(in_acme.session_keys, ["codex:loose"]);
    let in_tools = scope(&snapshot, &BoardScope::Project { id: tools.clone() });
    assert_eq!(in_tools.task_ids, ["KAN-3"]);
    assert!(in_tools.session_keys.is_empty());
    let in_api = scope(&snapshot, &BoardScope::Repository { id: api.clone() });
    assert_eq!(in_api.task_ids, ["KAN-2", "KAN-3"], "an archived task too");
    assert_eq!(
        in_api.session_keys,
        ["codex:scratch"],
        "a dismissed session too"
    );
    assert_eq!(
        snapshot.scopes.len(),
        4,
        "one for each project and repository"
    );

    board.remove_repository(acme.clone(), web.clone()).unwrap();
    board.delete_project(acme.clone()).unwrap();
    let snapshot = board.snapshot().unwrap();
    assert_eq!(snapshot.projects.len(), 1);
    assert!(snapshot.repositories.iter().all(|r| r.project_id.is_none()));
    assert!(matches!(
        board.delete_project(acme),
        Err(BoardError::NotFound { .. })
    ));
}

#[test]
fn a_folder_gives_its_repository_with_the_project_that_has_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let web = root.join("web");
    fs::create_dir_all(web.join("src")).unwrap();
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&web)
        .status()
        .unwrap();
    assert!(status.success());
    let notes = root.join("notes");
    fs::create_dir_all(&notes).unwrap();
    let board = Board::new(
        Some(root.join("data").to_string_lossy().into()),
        Default::default(),
    )
    .unwrap();
    let in_src = || {
        board
            .repository_for_folder(web.join("src").to_string_lossy().into())
            .unwrap()
    };

    let repository = in_src();
    assert_eq!(
        (
            repository.id.as_str(),
            repository.name.as_str(),
            repository.folder.as_str(),
            repository.project_id.as_deref()
        ),
        (
            web.join(".git").to_str().unwrap(),
            "web",
            web.to_str().unwrap(),
            None
        )
    );
    let acme = board.create_project("Acme".into()).unwrap();
    board.add_repository(acme.clone(), repository.id).unwrap();
    assert_eq!(in_src().project_id, Some(acme));

    let Err(BoardError::Invalid { message }) =
        board.repository_for_folder(notes.to_string_lossy().into())
    else {
        panic!("a folder outside Git has no repository");
    };
    assert!(
        message.ends_with("/notes is not in a Git repository."),
        "{message}"
    );
}

#[test]
fn mark_done_records_the_uncommitted_changes_that_the_check_found_and_the_card_keeps_them() {
    use kanban_ffi::{ChangedFile, FileChange, TaskWarning, UncommittedWorktree};
    use std::process::Command;

    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let api = tmp.path().join("api");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&api).unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git").arg("-C").arg(&api).args(args).status();
        assert!(done.unwrap().success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "feat/audit-paging"]);
    fs::write(api.join("list.rs"), "fn list() {}\n").unwrap();
    let worktree = api.to_str().unwrap();
    let now = kanban_core::now_ms();
    let events: String = [("UserPromptSubmit", now - 2_000), ("Stop", now - 1_000)]
        .iter()
        .map(|(event, ts_ms)| {
            let session = format!(r#""ts_ms":{ts_ms},"agent":"claude","session_id":"c","cwd":"{worktree}""#);
            format!(
                "{{{session},\"event\":\"{event}\"}}\n{{{session},\"event\":\"KanbanGitInfo\",\"for_event\":\"{event}\",\"repo_id\":\"{worktree}/.git\",\"worktree\":\"{worktree}\",\"branch\":\"feat/audit-paging\"}}\n"
            )
        })
        .collect();
    fs::write(data.join(paths::EVENTS_FILE), events).unwrap();
    let board = Board::new(Some(data.to_str().unwrap().into()), Default::default()).unwrap();
    let id = board.create_task("Add paging".into(), None).unwrap();
    Kanban::open(&data)
        .claim(
            "claude:c",
            kanban_core::ClaimTarget::Existing(id.clone()),
            None,
            now,
        )
        .unwrap();

    let found = board.uncommitted_changes(id.clone()).unwrap();
    let new_file = ChangedFile {
        change: FileChange::New,
        path: "list.rs".into(),
    };
    assert_eq!(
        found,
        [UncommittedWorktree {
            worktree: worktree.into(),
            branch: "feat/audit-paging".into(),
            head: None,
            files: Some(vec![new_file.clone()]),
        }]
    );
    board.mark_done(id.clone(), found).unwrap();

    let snapshot = board.snapshot().unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert!(matches!(
        &task.warnings[..],
        [TaskWarning::Uncommitted { worktree: w, recorded: 1, files: Some(files), .. }]
            if w == worktree && files == std::slice::from_ref(&new_file)
    ));

    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "paging",
    ]);
    let snapshot = board.snapshot().unwrap();
    let task = snapshot.tasks.iter().find(|task| task.id == id).unwrap();
    assert_eq!(task.warnings, []);
}
