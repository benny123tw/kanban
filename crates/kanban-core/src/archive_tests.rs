#[path = "../examples/replay/generate.rs"]
mod generator;

use super::*;
use crate::claim_git;
use crate::health::{report, HealthOptions};
use crate::hooks::HookHome;
use crate::reader::{self, log_fingerprint, parse_events};
use crate::schema::{to_line, Detail, EnvInfo};
use crate::session::SessionState;
use crate::{BranchChoice, Event, Kanban, NoGit, RecapPolicy};

const H: u64 = KEEP_ROTATED_FOR.as_millis() as u64;
const NOW: u64 = 1_800_000_000_000;

fn event(session_id: &str, name: &str, ts_ms: u64) -> Event {
    Event {
        session_id: session_id.into(),
        agent: "claude".into(),
        event: name.into(),
        ts_ms,
        cwd: "/tmp".into(),
        env: EnvInfo {
            tmux_pane: Some("%1".into()),
        },
        ..Event::default()
    }
}

fn tool(session: &str, name: &str, ts: u64, id: &str) -> Event {
    Event {
        detail: Detail {
            tool_use_id: Some(id.into()),
            tool_name: Some("Bash".into()),
            ..Detail::default()
        },
        ..event(session, name, ts)
    }
}

fn log(dir: &Path, file: &str, events: &[Event]) {
    fs::write(
        dir.join(file),
        events.iter().map(to_line).collect::<String>(),
    )
    .unwrap();
}

fn rotate(dir: &Path, now: u64) {
    assert!(rotate_with(dir, 1, Duration::ZERO, now).unwrap().rotated);
}

fn publish_rotated(dir: &Path, now: u64) {
    let path = dir.join(EVENTS_ROTATED_FILE);
    let metadata = fs::metadata(&path).unwrap();
    let bytes = fs::read(path).unwrap();
    archive::publish(
        dir,
        &archive::list(dir).unwrap(),
        &metadata,
        &bytes,
        now - H,
        now,
    )
    .unwrap();
}

fn health(dir: &Path, home: &Path) -> crate::health::HealthReport {
    report(&HealthOptions {
        hook_home: &HookHome {
            home: home.to_owned(),
            claude_config_dir: None,
            codex_home: None,
        },
        data_dir: dir,
        reference_tools: None,
        path: None,
        reader: "test",
        git_access: &[],
    })
}

fn assert_equivalent(raw: &Path, compacted: &Path, home: &Path) -> crate::BoardSnapshot {
    let raw_board = Kanban::open(raw).with_recaps(RecapPolicy::Off);
    let archived_board = Kanban::open(compacted).with_recaps(RecapPolicy::Off);
    let raw_logs = raw_board.read_board_logs().unwrap();
    let archived_logs = archived_board.read_board_logs().unwrap();
    assert!(
        raw_logs.same_detail_inputs(&archived_logs),
        "all session fields, counts and exact row order"
    );
    let a = raw_board.project_board(&raw_logs, NOW, &NoGit, &|_| false);
    let b = archived_board.project_board(&archived_logs, NOW, &NoGit, &|_| false);
    assert_eq!(a, b);
    for task in a.tasks.iter().chain(&a.archived_tasks) {
        assert_eq!(
            raw_logs
                .task_detail(&a, &task.id, &RecapPolicy::Off)
                .unwrap(),
            archived_logs
                .task_detail(&b, &task.id, &RecapPolicy::Off)
                .unwrap()
        );
    }
    let raw_health = health(raw, home);
    let archived_health = health(compacted, home);
    assert_eq!(raw_health.agents, archived_health.agents);
    assert_eq!(raw_health.findings, archived_health.findings);
    assert_eq!(raw_health.bad_event_lines, archived_health.bad_event_lines);
    assert_eq!(raw_health.bad_task_lines, archived_health.bad_task_lines);
    a
}

#[test]
fn equivalent_across_permissions_clear_caps_subagents_and_late_generations() {
    let raw = tempfile::tempdir().unwrap();
    let compacted = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (a, b) = (raw.path(), compacted.path());
    let base = NOW - 8 * H;
    let mut older = vec![
        event("old", "UserPromptSubmit", base),
        tool("old", "PostToolUse", base + 2, "ordinary"),
        tool("old", "PreToolUse", base + 1, "ordinary"),
        event("old", "Notification", base + 3),
        tool("old", "PreToolUse", base + 3, "approval"),
        Event {
            detail: Detail {
                tool_name: Some("Bash".into()),
                ..Detail::default()
            },
            ..event("old", "PermissionRequest", base + 4)
        },
        tool("old", "PostToolUse", base + 5, "someone-else"),
        tool("old", "PostToolUseFailure", base + 6, "approval"),
        Event {
            detail: Detail {
                reason: Some("clear".into()),
                ..Detail::default()
            },
            ..event("old", "SessionEnd", base + 7)
        },
        Event {
            detail: Detail {
                source: Some("clear".into()),
                ..Detail::default()
            },
            ..event("new", "SessionStart", base + 7)
        },
        event("new", "UserPromptSubmit", base + 8),
        tool("new", "PreToolUse", base + 9, "across"),
        Event {
            agent: "codex".into(),
            turn_id: Some("turn".into()),
            ..tool("mid", "PreToolUse", base + 10, "first")
        },
        Event {
            agent: "codex".into(),
            turn_id: Some("turn".into()),
            ..tool("mid", "PostToolUse", base + 11, "first")
        },
        Event {
            agent: "codex".into(),
            ..event("mid", "SessionEnd", base + 12)
        },
        event("sub", "SessionStart", base + 13),
        Event {
            detail: Detail {
                agent_id: Some("subagent".into()),
                ..Detail::default()
            },
            ..tool("sub", "PostToolUse", base + 14, "sub")
        },
        event("sub", "Stop", base + 15),
        event("capped", "UserPromptSubmit", base + 16),
    ];
    for n in 0..33 {
        older.push(tool(
            "capped",
            "PreToolUse",
            base + 17 + n,
            &format!("outstanding{n}"),
        ));
    }
    older.extend([
        tool("capped", "PreToolUse", base + 50, "evicts another"),
        tool("capped", "PostToolUse", base + 51, "evicts another"),
        event("capped", "Notification", base + 52),
        tool("late", "PreToolUse", base + 3 * H, "late"),
    ]);
    let newer = vec![
        tool("new", "PostToolUse", base + 4 * H, "across"),
        event("new", "Stop", base + 4 * H + 1),
        event("late", "Stop", base + 4 * H + 2),
        event("other", "UserPromptSubmit", base + 4 * H + 3),
        tool("other", "PreToolUse", base + 4 * H + 4, "pair"),
        tool("other", "PostToolUse", base + 4 * H + 5, "pair"),
        event("other", "Stop", base + 4 * H + 6),
    ];
    let latest = vec![
        event("new", "UserPromptSubmit", base + 7 * H),
        event("late", "PermissionRequest", base + 7 * H - 1),
    ];
    let tasks = format!(
        "{{\"op\":\"create\",\"task\":\"KAN-1\",\"text\":\"Archive proof\",\"ts_ms\":{base}}}\n\
         {{\"op\":\"claim\",\"task\":\"KAN-1\",\"session\":\"claude:old\",\"ts_ms\":{base}}}\n\
         {{\"op\":\"claim\",\"task\":\"KAN-1\",\"session\":\"codex:mid\",\"ts_ms\":{base}}}\n"
    );
    for dir in [a, b] {
        fs::write(dir.join(crate::paths::TASKS_FILE), &tasks).unwrap();
    }
    log(
        a,
        EVENTS_ROTATED_FILE,
        &[older.clone(), newer.clone()].concat(),
    );
    log(a, EVENTS_FILE, &latest);
    log(b, EVENTS_ROTATED_FILE, &older);
    log(b, EVENTS_FILE, &newer);
    rotate(b, base + 5 * H);
    log(b, EVENTS_FILE, &latest);
    assert_equivalent(a, b, home.path());
    rotate(b, NOW);
    generator::append_line(a, NOW);
    log(b, EVENTS_FILE, &[]);
    generator::append_line(b, NOW);
    assert_equivalent(a, b, home.path());

    let parsed = reader::read_all_events(b).unwrap();
    assert!(!parsed
        .retained_events()
        .iter()
        .any(|event| event.detail.tool_use_id.as_deref() == Some("ordinary")));
    assert!(parsed
        .retained_events()
        .iter()
        .any(
            |event| event.detail.tool_use_id.as_deref() == Some("approval")
                && event.event == "PreToolUse"
        ));
    let sessions = parsed.fold_sessions();
    let session = |key| sessions.iter().find(|session| session.key == key).unwrap();
    assert_eq!(session("claude:capped").in_flight_tools.len(), 31);
    assert!(!session("claude:capped")
        .in_flight_tools
        .iter()
        .any(|(id, _)| id == "outstanding1"));
    assert_eq!(session("codex:mid").open_turns_at_end, ["turn"]);
    for dir in [a, b] {
        let board = Kanban::open(dir);
        let result = board.create_task_from_session_with(
            "claude:new",
            "Must inherit",
            &BranchChoice::Undecided,
            || NOW,
            claim_git(|_, _| Ok(None)),
            reader::event_log_fingerprint,
        );
        assert!(matches!(result, Err(BoardError::Conflict { task_id, .. }) if task_id == "KAN-1"));
        assert_eq!(fs::read_to_string(board.store().path()).unwrap(), tasks);
    }

    let expiry = base + 3 * H + RETENTION_MS + 1;
    assert!(
        rotate_with(b, ROTATE_BYTES, Duration::ZERO, expiry)
            .unwrap()
            .expired
    );
    log(a, EVENTS_ROTATED_FILE, &newer);
    assert_equivalent(a, b, home.path());
}

#[test]
fn horizon_keeps_overlap_and_documents_the_out_of_contract_counterexample() {
    let dir = tempfile::tempdir().unwrap();
    let raw = tempfile::tempdir().unwrap();
    let base = NOW - 4 * H;
    let events = [
        event("s", "UserPromptSubmit", base),
        tool("s", "PreToolUse", base + 10, "compacted"),
        tool("s", "PostToolUse", base + 20, "compacted"),
        event("s", "Notification", base + 30),
        tool("s", "PreToolUse", NOW - 2 * H, "protected"),
        tool("s", "PostToolUse", NOW - 2 * H + 20, "protected"),
        event("s", "Stop", NOW - 2 * H + 30),
    ];
    let mut within = event("s", "PermissionRequest", NOW - 2 * H + 1);
    within.detail.tool_name = Some("Bash".into());
    log(raw.path(), EVENTS_ROTATED_FILE, &events);
    log(dir.path(), EVENTS_ROTATED_FILE, &events);
    let earliest_newer = event("n", "SessionStart", NOW - H);
    log(
        dir.path(),
        EVENTS_FILE,
        std::slice::from_ref(&earliest_newer),
    );
    rotate(dir.path(), NOW);
    // A stalled hook can still append to the file that just became events.1.jsonl.
    log(
        dir.path(),
        EVENTS_ROTATED_FILE,
        &[earliest_newer.clone(), within.clone()],
    );
    log(
        raw.path(),
        EVENTS_FILE,
        &[earliest_newer.clone(), within.clone()],
    );
    assert_eq!(
        reader::read_all_events(dir.path()).unwrap().fold_sessions(),
        reader::read_all_events(raw.path()).unwrap().fold_sessions()
    );
    assert!(reader::read_all_events(dir.path())
        .unwrap()
        .retained_events()
        .iter()
        .any(|event| event.detail.tool_use_id.as_deref() == Some("protected")));

    let mut beyond = within.clone();
    beyond.ts_ms = base + 15;
    log(dir.path(), EVENTS_FILE, std::slice::from_ref(&beyond));
    log(raw.path(), EVENTS_FILE, &[earliest_newer, within, beyond]);
    let working_again = |path| {
        reader::read_all_events(path).unwrap().fold_sessions()[0]
            .transitions
            .iter()
            .any(|row| row.ts_ms == base + 20 && row.state == SessionState::Working)
    };
    assert!(working_again(raw.path()));
    assert!(!working_again(dir.path()));
}

#[test]
fn replay_generator_compacts_most_tool_rows_and_preserves_projections() {
    let raw = tempfile::tempdir().unwrap();
    let compacted = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (a, b) = (raw.path(), compacted.path());
    let shape = generator::generate(a, 20_000_000, true, NOW - H);
    for name in [EVENTS_ROTATED_FILE, EVENTS_FILE, crate::paths::TASKS_FILE] {
        fs::copy(a.join(name), b.join(name)).unwrap();
    }
    let original = fs::metadata(b.join(EVENTS_ROTATED_FILE)).unwrap().len();
    let source = reader::read_events_file(&b.join(EVENTS_ROTATED_FILE)).unwrap();
    let tools = |events: &[Event]| {
        events
            .iter()
            .filter(|event| crate::session::is_tool_event(event))
            .count()
    };
    rotate(b, NOW);
    let board = assert_equivalent(a, b, home.path());
    assert_eq!(
        board
            .tasks
            .iter()
            .map(|task| task.sessions.len())
            .sum::<usize>(),
        shape.claims
    );
    assert_eq!(
        board
            .tasks
            .iter()
            .filter(|task| task.status == crate::TaskStatus::Done)
            .count(),
        shape.done
    );
    let archives = archive::list(b).unwrap();
    assert_eq!(archives.len(), 1);
    let path = b.join(&archives[0].name);
    let retained = archives[0]
        .read(b)
        .unwrap()
        .rows
        .into_iter()
        .map(|(_, _, event)| event)
        .collect::<Vec<_>>();
    let bytes = fs::metadata(path).unwrap().len();
    let original_tools = tools(&source.events);
    let retained_tools = tools(&retained);
    println!(
        "{} generated rows; archive {original} -> {bytes} bytes ({:.2}% retained); {original_tools} -> {retained_tools} tool rows ({:.2}% retained)",
        shape.lines, 100.0 * bytes as f64 / original as f64, 100.0 * retained_tools as f64 / original_tools as f64
    );
    assert!(retained_tools * 2 < original_tools);
    assert!(bytes * 2 < original);
}

#[test]
#[ignore = "wall-clock timing; run with --ignored on an idle machine"]
fn long_session_checkpoint_work_scales_with_turn_count() {
    fn fastest(turns: usize) -> Duration {
        let events: Vec<_> = (0..turns)
            .flat_map(|turn| {
                let id = turn.to_string();
                let ts = turn as u64 * 4;
                [
                    event("long", "UserPromptSubmit", ts),
                    tool("long", "PreToolUse", ts + 1, &id),
                    tool("long", "PostToolUse", ts + 2, &id),
                    event("long", "Stop", ts + 3),
                ]
                .map(|mut event| {
                    event.agent = "codex".into();
                    event.turn_id = Some(id.clone());
                    event
                })
            })
            .collect();
        let rows: Vec<_> = events.iter().enumerate().collect();
        (0..3)
            .map(|_| {
                let mut retained = vec![Some(0); rows.len()];
                let start = std::time::Instant::now();
                crate::session::compact_prefix(&rows, &mut retained);
                let elapsed = start.elapsed();
                assert_eq!(
                    retained.iter().filter(|row| row.is_some()).count(),
                    turns * 2
                );
                elapsed
            })
            .min()
            .unwrap()
    }

    let small = fastest(1_000);
    let large = fastest(8_000);
    assert!(
        large < 16 * small,
        "1,000 turns took {small:?}; 8,000 took {large:?}"
    );
}

#[test]
fn long_lived_sessions_compact_across_four_archives_and_each_expiry() {
    const DAY: u64 = 24 * 60 * 60 * 1_000;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let generations: Vec<Vec<Event>> = (0..5)
        .map(|generation| {
            (0..256)
                .flat_map(|turn| {
                    ["first", "second"].into_iter().flat_map(move |id| {
                        let ts = NOW - (10 - generation) * DAY + turn * 1_000;
                        let mut rows = vec![event(id, "UserPromptSubmit", ts)];
                        for k in 0..4 {
                            let tool_id = format!("t{generation}-{turn}-{k}");
                            rows.push(tool(id, "PreToolUse", ts + 2 * k + 1, &tool_id));
                            rows.push(tool(id, "PostToolUse", ts + 2 * k + 2, &tool_id));
                        }
                        rows.push(event(id, "Stop", ts + 9));
                        rows
                    })
                })
                .collect()
        })
        .collect();
    log(root, EVENTS_ROTATED_FILE, &generations[0]);
    let mut raw_bytes = 0;
    let mut archive_bytes = 0;
    for generation in &generations[1..] {
        raw_bytes += fs::metadata(root.join(EVENTS_ROTATED_FILE)).unwrap().len();
        log(root, EVENTS_FILE, generation);
        rotate(root, NOW);
        let archives = archive::list(root).unwrap();
        let path = root.join(&archives.last().unwrap().name);
        archive_bytes += fs::metadata(&path).unwrap().len();
        assert_eq!(
            archives.last().unwrap().read(root).unwrap().rows.len(),
            generation.len() / 5
        );
    }
    println!(
        "two sessions across four archives: {raw_bytes} -> {archive_bytes} bytes ({:.2}% retained)",
        100.0 * archive_bytes as f64 / raw_bytes as f64
    );

    for (expired, generation) in generations.iter().enumerate() {
        assert_eq!(
            reader::read_all_events(root).unwrap().fold_sessions(),
            crate::session::fold_sessions(&generations[expired..].concat()),
        );
        if expired < generations.len() - 1 {
            let now = generation.last().unwrap().ts_ms + RETENTION_MS + 1;
            assert!(
                rotate_with(root, ROTATE_BYTES, Duration::ZERO, now)
                    .unwrap()
                    .expired
            );
        }
    }
}

#[test]
fn spanning_sessions_keep_runs_with_overlap_turn_ids_or_unsuperseded_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = NOW - 8 * H;
    let earlier = [
        event("overlap", "SessionStart", base + 5),
        event("turn", "SessionStart", base),
        event("cwd", "SessionStart", base),
    ];
    let mut middle = Vec::new();
    for id in ["overlap", "turn", "cwd"] {
        let mut pre = tool(id, "PreToolUse", base + 3, id);
        let mut post = tool(id, "PostToolUse", base + 4, id);
        let mut stop = event(id, "Stop", base + 7);
        if id == "turn" {
            pre.turn_id = Some("live".into());
        }
        if id == "cwd" {
            pre.cwd = "/other".into();
            post.cwd.clear();
            stop.cwd.clear();
        }
        middle.extend([event(id, "UserPromptSubmit", base + 2), pre, post, stop]);
    }
    let latest = [event("latest", "Stop", NOW)];
    log(root, EVENTS_ROTATED_FILE, &earlier);
    log(root, EVENTS_FILE, &middle);
    rotate(root, NOW);
    log(root, EVENTS_FILE, &latest);
    rotate(root, NOW);

    let segment = archive::list(root).unwrap()[1].read(root).unwrap();
    assert_eq!(segment.rows.len(), middle.len());
    assert_eq!(
        reader::read_all_events(root).unwrap().fold_sessions(),
        crate::session::fold_sessions(&[&earlier[..], &middle, &latest].concat())
    );
}

#[test]
fn compaction_keeps_git_lines_and_still_drops_the_tools_between_them() {
    let (raw, compacted) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let home = tempfile::tempdir().unwrap();
    let base = NOW - 8 * H;
    let recorded = |id: &str, name: &str, ts: u64, branch: &str| {
        let event = event(id, name, ts);
        let line = event.git_line(crate::GitInfo {
            repo_id: "/work/app/.git".into(),
            worktree: "/work/app".into(),
            branch: Some(branch.into()),
        });
        [event, line]
    };
    let earlier = [
        recorded("spanning", "UserPromptSubmit", base, "feature/a"),
        recorded("spanning", "Stop", base + 1, "feature/a"),
    ]
    .concat();
    let mut later = Vec::new();
    for id in ["spanning", "new"] {
        later.extend(recorded(id, "UserPromptSubmit", base + 2, "feature/a"));
        later.push(tool(id, "PreToolUse", base + 3, id));
        later.push(tool(id, "PostToolUse", base + 4, id));
        later.extend(recorded(id, "Stop", base + 5, "feature/b"));
    }
    let latest = [event("latest", "Stop", NOW)];
    log(
        raw.path(),
        EVENTS_ROTATED_FILE,
        &[&earlier[..], &later].concat(),
    );
    log(raw.path(), EVENTS_FILE, &latest);
    let root = compacted.path();
    log(root, EVENTS_ROTATED_FILE, &earlier);
    log(root, EVENTS_FILE, &later);
    rotate(root, NOW);
    log(root, EVENTS_FILE, &latest);
    rotate(root, NOW);

    let segment = archive::list(root).unwrap()[1].read(root).unwrap();
    let kept: Vec<_> = segment
        .rows
        .iter()
        .map(|row| row.2.event.as_str())
        .collect();
    let turn = ["UserPromptSubmit", "KanbanGitInfo", "Stop", "KanbanGitInfo"];
    assert_eq!(kept, [turn, turn].concat());

    assert_equivalent(raw.path(), root, home.path());
    let sessions = reader::read_all_events(root).unwrap().fold_sessions();
    for id in ["spanning", "new"] {
        let session = sessions.iter().find(|s| s.session_id == id).unwrap();
        let branch = session
            .recorded_git
            .as_ref()
            .unwrap()
            .info
            .branch
            .as_deref();
        assert_eq!(branch, Some("feature/b"), "{id}");
    }
}

#[test]
fn interruption_before_and_after_each_rename_replays_once_and_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let older = event("older", "Stop", NOW - 2 * H);
    let newer = event("newer", "Stop", NOW - H);
    log(root, EVENTS_ROTATED_FILE, std::slice::from_ref(&older));
    log(root, EVENTS_FILE, std::slice::from_ref(&newer));
    let expect_once = || {
        let actual = reader::read_all_events(root).unwrap();
        let expected = parse_events(&[to_line(&older), to_line(&newer)].concat());
        assert_eq!(actual.retained_events(), expected.events);
        assert_eq!(
            actual.fold_sessions(),
            crate::session::fold_sessions(&expected.events)
        );
    };

    fs::write(root.join(archive::TEMP_FILE), "interrupted archive write").unwrap();
    expect_once();
    let temporary = root.join(archive::TEMP_FILE);
    fs::remove_file(&temporary).unwrap();
    fs::create_dir(&temporary).unwrap();
    assert!(rotate_with(root, 1, Duration::ZERO, NOW).is_err());
    expect_once();
    fs::remove_dir(&temporary).unwrap();

    let file = fs::File::create(&temporary).unwrap();
    archive::write_segment(file, &[to_line(&older).trim()], &[Some(0)]).unwrap();
    expect_once();
    publish_rotated(root, NOW);
    expect_once();
    let pending = archive::list(root).unwrap();
    let filename = &pending[0].name;
    let archive_bytes = fs::read(root.join(filename)).unwrap();
    rotate(root, NOW);
    expect_once();
    assert_eq!(archive::list(root).unwrap(), pending);
    assert_eq!(fs::read(root.join(filename)).unwrap(), archive_bytes);
    assert!(!root.join(archive::TEMP_FILE).exists());

    let latest = event("latest", "Stop", NOW);
    log(root, EVENTS_FILE, std::slice::from_ref(&latest));
    rotate(root, NOW);
    let segments = archive::list(root).unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].name, *filename);
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [older, newer, latest]
    );
}

#[test]
fn a_new_archive_can_expire_in_the_rotation_that_creates_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = event("old", "Stop", NOW - RETENTION_MS - 1);
    let new = event("new", "Stop", NOW);
    log(root, EVENTS_ROTATED_FILE, &[old]);
    log(root, EVENTS_FILE, std::slice::from_ref(&new));
    let maintenance = rotate_with(root, 1, Duration::ZERO, NOW).unwrap();
    assert_eq!(
        maintenance,
        Maintenance {
            rotated: true,
            expired: true
        }
    );
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [new]
    );
    assert!(archive::list(root).unwrap().is_empty());
}

#[test]
fn pending_source_survives_metadata_changes_and_a_late_append() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = dir.path();
    let older = event("older", "Stop", NOW - 2 * H);
    let newer = event("newer", "Stop", NOW);
    let late = event("late", "Stop", NOW - H);
    log(root, EVENTS_ROTATED_FILE, std::slice::from_ref(&older));
    log(root, EVENTS_FILE, std::slice::from_ref(&newer));
    let path = root.join(EVENTS_ROTATED_FILE);
    let mut stalled = fs::OpenOptions::new().append(true).open(&path).unwrap();
    publish_rotated(root, NOW);
    let pending = archive::list(root).unwrap();
    let original_archive = fs::read(root.join(&pending[0].name)).unwrap();

    stalled
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "com.kanban.archive-test", "changed"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [older.clone(), newer.clone()]
    );
    stalled.write_all(to_line(&late).as_bytes()).unwrap();
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [older.clone(), late, newer.clone()]
    );
    let report = health(root, home.path());
    assert_eq!((report.archive_count, report.archive_bytes), (0, 0));

    rotate(root, NOW);
    assert_eq!(archive::list(root).unwrap(), pending);
    assert_eq!(
        fs::read(root.join(&pending[0].name)).unwrap(),
        original_archive
    );
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [older, newer]
    );
    assert_eq!(health(root, home.path()).archive_count, 1);
}

#[test]
fn pending_source_checks_the_end_of_the_published_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join(EVENTS_ROTATED_FILE);
    let prefix = format!("{}\n", " ".repeat(12_000));
    let old = event("old", "Stop", NOW - H);
    let other = event("new", "Stop", NOW - H);
    fs::write(&path, format!("{prefix}{}", to_line(&old))).unwrap();
    publish_rotated(root, NOW);
    let archives = archive::list(root).unwrap();
    assert!(
        archive::pending_source(&path, &fs::metadata(&path).unwrap(), &archives)
            .unwrap()
            .is_some()
    );
    fs::write(&path, format!("{prefix}{}", to_line(&other))).unwrap();
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [old, other]
    );
}

#[test]
fn corrupt_pending_archive_is_rebuilt_before_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let older = event("older", "Stop", NOW - H);
    let newer = event("newer", "Stop", NOW);
    log(root, EVENTS_ROTATED_FILE, std::slice::from_ref(&older));
    log(root, EVENTS_FILE, std::slice::from_ref(&newer));
    publish_rotated(root, NOW);
    let pending = archive::list(root).unwrap();
    fs::write(root.join(&pending[0].name), "truncated").unwrap();

    rotate(root, NOW);

    assert_eq!(archive::list(root).unwrap(), pending);
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [older, newer]
    );
}

#[test]
fn damaged_committed_archive_is_skipped_and_newer_generations_rotate_without_compaction() {
    for unreadable in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = event("old", "Stop", NOW - 5 * H);
        let intact = event("intact", "Stop", NOW - 4 * H);
        let middle = [
            event("middle", "UserPromptSubmit", NOW - 3 * H),
            tool("middle", "PreToolUse", NOW - 3 * H + 1, "pair"),
            tool("middle", "PostToolUse", NOW - 3 * H + 2, "pair"),
            event("middle", "Stop", NOW - 3 * H + 3),
        ];
        let latest = event("latest", "Stop", NOW);
        log(root, EVENTS_ROTATED_FILE, std::slice::from_ref(&old));
        log(root, EVENTS_FILE, std::slice::from_ref(&intact));
        rotate(root, NOW);
        log(root, EVENTS_FILE, &middle);
        rotate(root, NOW);
        let before = log_fingerprint(root).unwrap();
        let archive = root.join(&archive::list(root).unwrap()[0].name);
        if unreadable {
            fs::remove_file(&archive).unwrap();
            fs::create_dir(&archive).unwrap();
        } else {
            fs::write(
                &archive,
                format!("2\n[0,0,{}]\nbad row\n", to_line(&old).trim()),
            )
            .unwrap();
        }
        assert_ne!(log_fingerprint(root).unwrap(), before);
        log(root, EVENTS_FILE, std::slice::from_ref(&latest));
        rotate(root, NOW);

        let archives = archive::list(root).unwrap();
        assert_eq!(archives.len(), 3);
        let segment = archives[2].read(root).unwrap();
        assert_eq!(segment.rows.len(), middle.len());
        assert!(segment.rows.iter().all(|(_, omitted, _)| *omitted == 0));
        let expected = [&[intact][..], &middle, &[latest]].concat();
        assert_eq!(
            reader::read_all_events(root).unwrap().retained_events(),
            expected
        );
        let report = health(root, home.path());
        assert_eq!(report.bad_event_lines, 0);
        assert!(report.findings.iter().any(|finding| {
            finding.level == crate::health::Level::Warning
                && finding.code == "event_archive_unreadable"
                && finding.message.contains(&archives[0].name)
        }));
    }
}

#[test]
fn archive_envelope_preserves_events_with_deep_json_fields() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let json = format!(
        r#"{{"session_id":"deep","event":"Stop","ts_ms":{},"future_field":{}0{}}}"#,
        NOW - H,
        "[".repeat(256),
        "]".repeat(256)
    );
    let raw = parse_events(&json);
    assert_eq!(raw.events.len(), 1);
    fs::write(root.join(EVENTS_ROTATED_FILE), &json).unwrap();
    log(root, EVENTS_FILE, &[event("new", "Stop", NOW)]);
    rotate(root, NOW);
    let archive = archive::list(root).unwrap().remove(0);
    assert_eq!(archive.read(root).unwrap().rows[0].2, raw.events[0]);
    assert!(fs::read_to_string(root.join(archive.name))
        .unwrap()
        .contains(&json));
}

#[test]
fn bad_lines_are_counted_only_while_their_generation_is_raw() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = event("old", "Stop", NOW - H);
    let new = event("new", "Stop", NOW);
    let mut old_json = serde_json::to_value(&old).unwrap();
    old_json["future_field"] = serde_json::json!({"extra": true});
    fs::write(
        root.join(EVENTS_ROTATED_FILE),
        format!("{old_json}\ndamaged\n"),
    )
    .unwrap();
    fs::write(
        root.join(EVENTS_FILE),
        format!("{}damaged\n", to_line(&new)),
    )
    .unwrap();
    assert_eq!(health(root, home.path()).bad_event_lines, 2);
    rotate(root, NOW);
    let parsed = reader::read_all_events(root).unwrap();
    assert_eq!(parsed.bad_lines, 1);
    assert_eq!(parsed.retained_events(), [old, new]);
    assert_eq!(health(root, home.path()).bad_event_lines, 1);
    let archive = archive::list(root).unwrap().remove(0);
    assert!(fs::read_to_string(root.join(archive.name))
        .unwrap()
        .contains("\"future_field\":{\"extra\":true}"));
}

#[test]
fn expiry_uses_newest_timestamp_is_strict_and_runs_without_a_full_current_log() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let boundary = NOW - RETENTION_MS;
    let older = [
        event("too-old", "Stop", boundary - 10),
        event("boundary", "Stop", boundary),
    ];
    let newer = event("raw", "Stop", NOW - H);
    log(root, EVENTS_ROTATED_FILE, &older);
    log(root, EVENTS_FILE, std::slice::from_ref(&newer));
    rotate(root, NOW);
    let before = log_fingerprint(root).unwrap();
    assert!(!before.has_expired_archives(NOW));
    assert!(before.has_expired_archives(NOW + 1));
    let lock = FileLock::try_acquire(&root.join(EVENTS_LOCK_FILE))
        .unwrap()
        .unwrap();
    assert_eq!(
        rotate_with(root, ROTATE_BYTES, Duration::ZERO, NOW + 1).unwrap(),
        Maintenance::default()
    );
    assert_eq!(
        reader::read_all_events(root)
            .unwrap()
            .retained_events()
            .len(),
        3
    );
    drop(lock);
    assert_eq!(
        rotate_with(root, ROTATE_BYTES, Duration::ZERO, NOW + 1).unwrap(),
        Maintenance {
            rotated: false,
            expired: true
        }
    );
    let after = log_fingerprint(root).unwrap();
    assert!(after.lost_archives_since(&before));
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [newer]
    );
}

#[test]
fn expiry_waits_for_the_oldest_sequence_and_caps_future_timestamps() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let future = event("future", "Stop", u64::MAX);
    let past = event("past", "Stop", NOW - RETENTION_MS - 1);
    let raw = event("raw", "Stop", NOW);
    log(root, EVENTS_ROTATED_FILE, std::slice::from_ref(&future));
    log(root, EVENTS_FILE, std::slice::from_ref(&past));
    rotate(root, NOW);
    log(root, EVENTS_FILE, std::slice::from_ref(&raw));
    rotate(root, NOW);

    let archives = archive::list(root).unwrap();
    assert_eq!(archives.len(), 2);
    assert_eq!(archives[0].newest_ms, NOW);
    assert_eq!(archives[1].newest_ms, past.ts_ms);
    assert!(!log_fingerprint(root).unwrap().has_expired_archives(NOW));
    assert!(
        !rotate_with(root, ROTATE_BYTES, Duration::ZERO, NOW)
            .unwrap()
            .expired
    );
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [future, past, raw.clone()]
    );

    fs::remove_file(root.join(&archives[0].name)).unwrap();
    assert!(expire_archives(root, &archives, NOW + RETENTION_MS + 1).unwrap());
    assert!(archive::list(root).unwrap().is_empty());
    assert_eq!(
        reader::read_all_events(root).unwrap().retained_events(),
        [raw]
    );
}
