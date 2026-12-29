//! `TMPDIR=<dir> cargo test --release -p kanban-core live_read_bench -- --ignored --nocapture --test-threads=1`
//!
//! Times one live pass after an appended event, stage by stage, and one task detail read, on a data directory the size
//! of heavy use, and measures the memory that live passes keep. Git is `NoGit` and the interrupt probe answers false,
//! as in `examples/replay.rs`.

use std::fs::{self, File, OpenOptions};
use std::hint::black_box;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::paths::{EVENTS_FILE, EVENTS_ROTATED_FILE, TASKS_FILE};
use crate::reader::{self, log_fingerprint, EventLogCache};
use crate::rotate::rotate_with;
use crate::schema::{to_line, Detail, Event, GIT_INFO_EVENT};
use crate::session::CodexRollouts;
use crate::task::{self, TaskLedger, TaskOp, TaskOpKind};
use crate::{new_notifications, BoardLogs, Kanban, NoGit, RecapPolicy, SeenStore};

const SESSIONS: usize = 40;
/// `codex exec` runs that ended without `Stop`, spread over the retained history. Each has a rollout of 1 to 5 MB.
const ENDED_CODEX: usize = 30;
const ROLLOUT_MB: usize = 5;
const WORKING: usize = 3;
const DETAIL_TASK: &str = "KAN-1";
const DETAIL_SESSIONS: usize = 10;
const GENERATION_BYTES: u64 = 10_000_000;
const ARCHIVED_GENERATIONS: usize = 10;
const TRANSCRIPT_BYTES: usize = 3_000_000;
const RUNS: usize = 9;
const STAGES: [&str; 6] = [
    "  fingerprint the logs, twice",
    "  read the appended events",
    "  read and fold tasks.jsonl",
    "  confirm Codex turns",
    "  project the board",
    "  catch up, notify, and compare",
];
const MINUTE_MS: u64 = 60_000;
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

struct Agent {
    agent: &'static str,
    session_id: String,
    cwd: String,
    transcript: PathBuf,
    turn: u64,
    tools_left: u64,
}

impl Agent {
    fn key(&self) -> String {
        format!("{}:{}", self.agent, self.session_id)
    }

    fn event(&self, name: &str, ts_ms: u64, detail: Detail) -> Event {
        let codex = self.agent == "codex";
        let in_turn = !matches!(name, "SessionStart" | "SessionEnd" | GIT_INFO_EVENT);
        Event {
            v: 1,
            ts_ms,
            agent: self.agent.into(),
            event: name.into(),
            session_id: self.session_id.clone(),
            cwd: self.cwd.clone(),
            transcript_path: Some(self.transcript.to_string_lossy().into_owned()),
            turn_id: (codex && in_turn).then(|| format!("turn-{}-{}", self.session_id, self.turn)),
            detail,
            ..Event::default()
        }
    }

    fn git_line(&self, event: &Event) -> Event {
        Event {
            event: GIT_INFO_EVENT.into(),
            for_event: Some(event.event.clone()),
            repo_id: Some(format!("{}/.git", self.cwd)),
            worktree: Some(self.cwd.clone()),
            branch: Some(format!("feat/work-{}", self.turn % 7)),
            turn_id: None,
            detail: Detail::default(),
            ..event.clone()
        }
    }

    /// The next events of a session that alternates prompts, runs of tools, and stops. A working session never stops.
    fn next(&mut self, ts_ms: u64, rng: &mut Rng, working: bool) -> Vec<Event> {
        if self.tools_left == 0 {
            self.turn += 1;
            self.tools_left = 5 + rng.below(40);
            let prompt = self.event(
                "UserPromptSubmit",
                ts_ms,
                Detail {
                    prompt: Some(words(rng, 30)),
                    ..Detail::default()
                },
            );
            let git = self.git_line(&prompt);
            return vec![prompt, git];
        }
        self.tools_left -= u64::from(!working);
        if self.tools_left == 0 {
            let stop = self.event(
                "Stop",
                ts_ms,
                Detail {
                    last_message: Some(words(rng, 90) + "\nNEXT: rerun the suite"),
                    ..Detail::default()
                },
            );
            let git = self.git_line(&stop);
            return vec![stop, git];
        }
        let tool = ["Bash", "Read", "Edit", "Grep", "Write"][rng.below(5) as usize];
        let detail = Detail {
            tool_name: Some(tool.into()),
            tool_use_id: Some(format!(
                "toolu_{:016x}{:08x}",
                self.turn,
                rng.below(1 << 32)
            )),
            ..Detail::default()
        };
        let mut events = vec![self.event("PreToolUse", ts_ms, detail.clone())];
        if rng.below(25) == 0 {
            let ask = Detail {
                tool_description: Some(words(rng, 8)),
                ..detail.clone()
            };
            events.push(self.event("PermissionRequest", ts_ms + 1, ask));
        }
        events.push(self.event("PostToolUse", ts_ms + 2, detail));
        events
    }
}

fn words(rng: &mut Rng, count: u64) -> String {
    const WORDS: [&str; 10] = [
        "update",
        "the",
        "board",
        "projection",
        "session",
        "state",
        "matches",
        "core",
        "tests",
        "pass",
    ];
    let words: Vec<_> = (0..count).map(|_| WORDS[rng.below(10) as usize]).collect();
    words.join(" ")
}

struct Data {
    root: tempfile::TempDir,
    agents: Vec<Agent>,
    raw_bytes: u64,
    completed_rollouts: usize,
}

impl Data {
    fn dir(&self) -> PathBuf {
        self.root.path().join("data")
    }
}

/// Generations of 10 MB rotate through `events.1.jsonl` into compacted archives, as the app rotates them.
fn generate(now: u64) -> Data {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let transcripts = root.path().join("transcripts");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&transcripts).unwrap();
    let cwds = [
        "/work/kanban",
        "/work/api-gateway",
        "/work/web-console",
        "/work/notes",
    ];
    let mut agents: Vec<Agent> = (0..SESSIONS + ENDED_CODEX)
        .map(|index| {
            let agent = if index < SESSIONS && (index < DETAIL_SESSIONS || index % 3 != 0) {
                "claude"
            } else {
                "codex"
            };
            let session_id = format!("{index:08x}-0000-4000-8000-000000000000");
            let transcript = match agent {
                "claude" => transcripts.join(format!("{session_id}.jsonl")),
                _ => root.path().join(format!(
                    "codex/sessions/2026/12/01/rollout-{session_id}.jsonl"
                )),
            };
            Agent {
                agent,
                session_id,
                cwd: cwds[index % cwds.len()].into(),
                transcript,
                turn: 0,
                tools_left: 0,
            }
        })
        .collect();

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let generations = ARCHIVED_GENERATIONS + 2;
    let span = 20 * DAY_MS / generations as u64;
    let start = now - 20 * DAY_MS - MINUTE_MS;
    let mut raw_bytes = 0;
    for generation in 0..generations {
        let last = generation + 1 == generations;
        let mut out = BufWriter::new(File::create(dir.join(EVENTS_FILE)).unwrap());
        let mut written = 0u64;
        let first = start + generation as u64 * span;
        if generation == 0 {
            for agent in &agents[..SESSIONS] {
                let line = to_line(&agent.event("SessionStart", first, Detail::default()));
                written += line.len() as u64;
                out.write_all(line.as_bytes()).unwrap();
            }
        }
        let ended = agents[SESSIONS..].iter_mut().skip(generation);
        for agent in ended.step_by(generations) {
            let mut events = vec![agent.event("SessionStart", first, Detail::default())];
            events.extend(agent.next(first, &mut rng, true));
            events.extend(agent.next(first + 1, &mut rng, true));
            events.push(agent.event("SessionEnd", first + 3, Detail::default()));
            for event in events {
                let line = to_line(&event);
                written += line.len() as u64;
                out.write_all(line.as_bytes()).unwrap();
            }
        }
        let mut ts = first;
        while written < GENERATION_BYTES {
            ts = first + span * written / GENERATION_BYTES;
            let index = rng.below(SESSIONS as u64) as usize;
            let working = last && index >= SESSIONS - WORKING && written > GENERATION_BYTES / 2;
            for event in agents[index].next(ts, &mut rng, working) {
                let line = to_line(&event);
                written += line.len() as u64;
                out.write_all(line.as_bytes()).unwrap();
            }
        }
        out.flush().unwrap();
        raw_bytes += written;
        if !last {
            assert!(rotate_with(&dir, 1, Duration::ZERO, ts).unwrap().rotated);
        }
    }
    write_tasks(&dir, &agents, start);
    for agent in &agents[..DETAIL_SESSIONS] {
        write_transcript(&agent.transcript);
    }
    let rollouts = agents[SESSIONS..].iter().enumerate();
    let completed_rollouts = rollouts
        .filter(|(i, agent)| write_rollout(agent, *i))
        .count();
    Data {
        root,
        agents,
        raw_bytes,
        completed_rollouts,
    }
}

fn write_tasks(dir: &Path, agents: &[Agent], start: u64) {
    let mut ts = start;
    let mut op = |kind: TaskOpKind, task: usize| {
        ts += MINUTE_MS;
        TaskOp {
            task: Some(format!("KAN-{task}")),
            by: Some("user".into()),
            ..TaskOp::new(kind, ts)
        }
    };
    let mut ops = Vec::new();
    for task in 1..=60 {
        let title = Some(format!("Task number {task}"));
        ops.push(TaskOp {
            text: title,
            ..op(TaskOpKind::Create, task)
        });
    }
    for (index, agent) in agents.iter().enumerate() {
        let task = if index < DETAIL_SESSIONS {
            1
        } else {
            2 + index % 20
        };
        ops.push(TaskOp {
            session: Some(agent.key()),
            ..op(TaskOpKind::Claim, task)
        });
    }
    for note in 0..150 {
        let text = Some(format!("Note {note} about the work"));
        ops.push(TaskOp {
            text,
            ..op(TaskOpKind::Note, 1 + note % 30)
        });
    }
    ops.extend((40..=60).map(|task| op(TaskOpKind::Done, task)));
    ops.extend((1..=5).map(|task| op(TaskOpKind::Pin, task)));
    let lines: String = ops
        .iter()
        .map(|op| serde_json::to_string(op).unwrap() + "\n")
        .collect();
    fs::write(dir.join(TASKS_FILE), lines).unwrap();
}

/// Claude's own format: no line is an `away_summary`, so a recap read finds none in the tail window.
fn write_transcript(path: &Path) {
    let line = serde_json::json!({"type": "assistant", "message": {"content": "x".repeat(900)}})
        .to_string()
        + "\n";
    fs::write(path, line.repeat(TRANSCRIPT_BYTES / line.len())).unwrap();
}

/// The first line holds the session's metadata with its base instructions, and the turn's marker sits near the end.
/// Every sixth run was killed before its turn ended, so its check reads the whole tail window, and every sixth
/// aborted its turn. True when the rollout confirms the turn.
fn write_rollout(agent: &Agent, index: usize) -> bool {
    let header = serde_json::json!({
        "type": "session_meta",
        "payload": {"id": agent.session_id, "instructions": "Follow the repository's rules. ".repeat(500)},
    });
    let output = "test result: ok. 12 passed; 0 failed\n".repeat(50);
    let item = serde_json::json!({
        "type": "response_item",
        "payload": {"type": "function_call_output", "call_id": "call_0123456789", "output": output},
    })
    .to_string()
        + "\n";
    let turn = format!("turn-{}-{}", agent.session_id, agent.turn);
    let marker = |kind: &str| {
        serde_json::json!({"type": "event_msg", "payload": {"type": kind, "turn_id": turn}})
            .to_string()
            + "\n"
    };
    let bytes = (1 + index % ROLLOUT_MB) * 1_000_000;
    let mut text = header.to_string() + "\n" + &item.repeat(bytes / item.len());
    let completed = match index % 6 {
        4 => {
            text += &marker("turn_aborted");
            false
        }
        5 => false,
        _ => {
            text += &marker("task_complete");
            true
        }
    };
    text += &item.repeat(2);
    fs::create_dir_all(agent.transcript.parent().unwrap()).unwrap();
    fs::write(&agent.transcript, text).unwrap();
    completed
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn median(mut times: Vec<Duration>) -> (Duration, Duration, Duration) {
    times.sort();
    (times[times.len() / 2], times[0], times[times.len() - 1])
}

fn show(name: &str, times: Vec<Duration>) {
    let (median, low, high) = median(times);
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{name:<44} median {:8.2} ms  range {:8.2} to {:8.2} ms",
        ms(median),
        ms(low),
        ms(high)
    );
}

fn bytes(dir: &Path, matches: impl Fn(&str) -> bool) -> u64 {
    fs::read_dir(dir)
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| matches(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.metadata().unwrap().len())
        .sum()
}

#[test]
#[ignore = "wall-clock timing; run with --ignored on an idle machine"]
fn live_pass_and_detail_read_on_a_large_data_directory() {
    let now = crate::now_ms();
    let generated = Instant::now();
    let data = generate(now);
    let dir = data.dir();
    let kanban = Kanban::open(&dir);
    let probe = |_: &str| false;
    let archives = bytes(&dir, |name| name.starts_with(crate::archive::PREFIX));
    println!(
        "generated in {:.1} s: {} MB raw events, events.jsonl {} MB, events.1.jsonl {} MB, archives {} MB in {} files, tasks.jsonl {} KB",
        generated.elapsed().as_secs_f64(),
        data.raw_bytes / 1_000_000,
        bytes(&dir, |name| name == EVENTS_FILE) / 1_000_000,
        bytes(&dir, |name| name == EVENTS_ROTATED_FILE) / 1_000_000,
        archives / 1_000_000,
        crate::archive::list(&dir).unwrap().len(),
        bytes(&dir, |name| name == TASKS_FILE) / 1_000,
    );

    let logs = kanban.read_board_logs().unwrap();
    let snapshot = kanban.project_board(&logs, now, &NoGit, &probe);
    assert_eq!((snapshot.bad_event_lines, snapshot.bad_task_lines), (0, 0));
    assert_eq!(snapshot.all_sessions().count(), SESSIONS + ENDED_CODEX);
    let open = logs
        .sessions
        .iter()
        .filter(|s| !s.open_turns_at_end.is_empty());
    let confirmed = open.clone().filter(|s| s.open_turns_completed).count();
    assert_eq!(
        (open.count(), confirmed),
        (ENDED_CODEX, data.completed_rollouts)
    );
    let rollouts = data.agents[SESSIONS].transcript.parent().unwrap();
    println!(
        "{ENDED_CODEX} Codex sessions ended mid-turn, {confirmed} confirmed, rollouts {} MB",
        bytes(rollouts, |_| true) / 1_000_000
    );
    let detail_task = snapshot.task(DETAIL_TASK).unwrap();
    assert_eq!(detail_task.sessions.len(), DETAIL_SESSIONS);
    let retained = reader::read_all_events(&dir)
        .unwrap()
        .retained_events()
        .len();
    println!("{retained} retained events, {} tasks", snapshot.tasks.len());

    let worker = &data.agents[SESSIONS - 1];
    let events = dir.join(EVENTS_FILE);
    let mut appended = now;
    let mut append_event = || {
        appended += 1;
        let detail = Detail {
            tool_name: Some("Bash".into()),
            tool_use_id: Some(format!("toolu_appended{appended}")),
            ..Detail::default()
        };
        append(
            &events,
            &to_line(&worker.event("PreToolUse", appended, detail)),
        );
        appended
    };

    let live_pass = |read: &mut dyn FnMut() -> BoardLogs, ts: u64| {
        let start = Instant::now();
        let fingerprint = log_fingerprint(&dir).unwrap();
        let read_start = Instant::now();
        let logs = read();
        let read_time = read_start.elapsed();
        assert!(log_fingerprint(&dir).unwrap() == fingerprint);
        let snapshot = kanban.project_board(&logs, ts, &NoGit, &probe);
        let elapsed = start.elapsed();
        assert_eq!(snapshot.session(&worker.key()).unwrap().last_event_ms, ts);
        (elapsed, read_time, snapshot)
    };
    let mut cache = EventLogCache::default();
    kanban.read_board_logs_with(&mut cache).unwrap();
    let (mut full, mut cached, mut cached_reads) = (vec![], vec![], vec![]);
    let (mut read, mut ops, mut fold, mut project) = (vec![], vec![], vec![], vec![]);
    let mut late_git = vec![];
    let projects = kanban.project_store().load().unwrap();
    let copies = kanban.issue_copies().load();
    let seen = SeenStore::new(&dir);
    let mut staged_cache = EventLogCache::default();
    let mut previous_logs = kanban.read_board_logs_with(&mut staged_cache).unwrap();
    let mut previous = kanban.project_board(&previous_logs, now, &NoGit, &probe);
    let (mut staged, mut stages): (_, [Vec<Duration>; STAGES.len()]) = (vec![], Default::default());
    for _ in 0..RUNS {
        let ts = append_event();
        let (elapsed, _, _) = live_pass(&mut || kanban.read_board_logs().unwrap(), ts);
        full.push(elapsed);

        let ts = append_event();
        let (elapsed, read_time, snapshot) =
            live_pass(&mut || kanban.read_board_logs_with(&mut cache).unwrap(), ts);
        cached.push(elapsed);
        cached_reads.push(read_time);
        let full_read = kanban.read_board_logs().unwrap();
        assert!(snapshot == kanban.project_board(&full_read, ts, &NoGit, &probe));

        let prompt = worker.event("UserPromptSubmit", ts - 1, Detail::default());
        append(&events, &to_line(&worker.git_line(&prompt)));
        let (elapsed, _, snapshot) =
            live_pass(&mut || kanban.read_board_logs_with(&mut cache).unwrap(), ts);
        late_git.push(elapsed);
        let full_read = kanban.read_board_logs().unwrap();
        assert!(snapshot == kanban.project_board(&full_read, ts, &NoGit, &probe));

        let ts = append_event();
        let mut run = [Duration::ZERO; STAGES.len()];
        let mut lap = Instant::now();
        let mut split = |stage: usize| {
            run[stage] += lap.elapsed();
            lap = Instant::now();
        };
        let fingerprint = log_fingerprint(&dir).unwrap();
        split(0);
        let (mut sessions, bad_event_lines) = staged_cache.read(&dir).unwrap();
        split(1);
        assert!(log_fingerprint(&dir).unwrap() == fingerprint);
        split(0);
        let (task_ops, bad_lines) = kanban.store().load_ops().unwrap();
        let ledger = TaskLedger {
            bad_lines,
            ..task::fold_tasks(&task_ops)
        };
        split(2);
        staged_cache.rollouts.confirm(&mut sessions);
        split(3);
        let logs = BoardLogs {
            sessions,
            ops: task_ops,
            ledger,
            bad_event_lines,
        };
        let snapshot = kanban.project_board_with(&logs, &projects, &copies, ts, &NoGit, &probe);
        split(4);
        let catch_up = logs.catch_up(&snapshot, &seen.read_or_create(ts).unwrap());
        let notifications = new_notifications(Some(&previous), &snapshot);
        let same = previous == snapshot && previous_logs.same_detail_inputs(&logs);
        split(5);
        black_box((catch_up, notifications, same));
        staged.push(run.iter().sum());
        for (times, time) in stages.iter_mut().zip(run) {
            times.push(time);
        }
        assert!(
            snapshot
                == kanban.project_board(&kanban.read_board_logs().unwrap(), ts, &NoGit, &probe)
        );
        (previous, previous_logs) = (snapshot, logs);

        let start = Instant::now();
        let parsed = black_box(reader::read_all_events(&dir).unwrap());
        read.push(start.elapsed());
        let start = Instant::now();
        black_box(kanban.store().load_ops().unwrap());
        ops.push(start.elapsed());
        let start = Instant::now();
        let mut sessions = parsed.fold_sessions();
        CodexRollouts::default().confirm(&mut sessions);
        fold.push(start.elapsed());
        black_box(sessions);
        let start = Instant::now();
        black_box(kanban.project_board(&full_read, ts, &NoGit, &probe));
        project.push(start.elapsed());
    }
    show("live pass, full read", full);
    show("  read and parse the event logs", read);
    show("  read tasks.jsonl", ops);
    show("  fold sessions and confirm Codex turns", fold);
    show("  project the board", project);
    show("live pass, cached read", cached);
    show("  read_board_logs_with", cached_reads);
    show("live pass, a Git line older than its session", late_git);
    show("live pass by stage, cached read", staged);
    for (stage, times) in STAGES.into_iter().zip(stages) {
        show(stage, times);
    }

    let month_ago = now - 30 * crate::DAY_MS;
    let catch_up_since = |name: &str, others_seen_ms: Option<u64>| {
        let seen_at = |keys: Vec<&str>| -> serde_json::Map<String, serde_json::Value> {
            let seen_ms = others_seen_ms.into_iter();
            keys.into_iter()
                .flat_map(|key| seen_ms.clone().map(move |ms| (key.to_owned(), ms.into())))
                .collect()
        };
        let tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
        let seen = serde_json::json!({
            "version": 1, "baseline_ms": month_ago, "warnings_since_ms": month_ago,
            "tasks": seen_at(tasks.map(|task| task.id.as_str()).collect()),
            "sessions": seen_at(snapshot.all_sessions().map(|s| s.key.as_str()).collect()),
        });
        let seen_dir = dir.join(name);
        fs::create_dir_all(&seen_dir).unwrap();
        fs::write(seen_dir.join(crate::paths::SEEN_FILE), seen.to_string()).unwrap();
        let seen = SeenStore::new(&seen_dir).read_or_create(now).unwrap();
        let mut times = vec![];
        for _ in 0..RUNS {
            let start = Instant::now();
            black_box(logs.catch_up(&snapshot, &seen));
            times.push(start.elapsed());
        }
        times
    };
    show(
        "Catch Up with the warnings of 30 days new",
        catch_up_since("seen-warnings-a-month-ago", Some(now)),
    );
    show(
        "Catch Up with everything of 30 days new",
        catch_up_since("seen-a-month-ago", None),
    );

    let recaps = RecapPolicy::default();
    let live_transcript = &data.agents[0].transcript;
    let (mut cold, mut warm) = (vec![], vec![]);
    let detail = |times: &mut Vec<Duration>| {
        append(
            live_transcript,
            "{\"type\":\"user\",\"message\":{\"content\":\"next\"}}\n",
        );
        let start = Instant::now();
        let read = logs.task_detail(&snapshot, DETAIL_TASK, &recaps).unwrap();
        times.push(start.elapsed());
        assert_eq!(read.resume.recap, None);
    };
    for _ in 0..RUNS {
        crate::recap::forget_found();
        detail(&mut cold);
        detail(&mut warm);
    }
    show("task detail, no recaps kept", cold);
    show("task detail, one transcript changed", warm);
}

const CHILD_DIR: &str = "KANBAN_BENCH_DIR";
const CHILD_READ: &str = "KANBAN_BENCH_READ";

/// Each way of reading runs in a fresh process, so that what one leaves on the heap does not count for the other.
#[test]
#[ignore = "spawns the test binary; run with --ignored"]
fn memory_held_after_live_passes() {
    let data = generate(crate::now_ms());
    for read in ["full", "cached"] {
        let output = Command::new("/usr/bin/time")
            .arg("-l")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "live_read_bench::live_passes_in_a_child",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD_DIR, data.dir())
            .env(CHILD_READ, read)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        let kept: Vec<&str> = stdout
            .lines()
            .filter_map(|line| line.strip_prefix("FOOTPRINT_MB "))
            .collect();
        let peak = |name: &str| -> u64 {
            let line = stderr.lines().find(|line| line.ends_with(name)).unwrap();
            line.split_whitespace()
                .next()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                / 1_048_576
        };
        println!(
            "{read:<6} reads: footprint MB after each of {} passes {}; peak footprint {} MB, peak resident {} MB",
            kept.len(),
            kept.join(" "),
            peak("peak memory footprint"),
            peak("maximum resident set size")
        );
    }
}

/// Holds what the live worker holds between passes: the newest logs, their snapshot, and the cache.
#[test]
#[ignore = "run by memory_held_after_live_passes"]
fn live_passes_in_a_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR).map(PathBuf::from) else {
        return;
    };
    let cached = std::env::var(CHILD_READ).unwrap() == "cached";
    let kanban = Kanban::open(&dir);
    let mut cache = EventLogCache::default();
    let mut held = None;
    let now = crate::now_ms();
    for pass in 0..6u64 {
        if pass > 0 {
            let probe = Event {
                v: 1,
                ts_ms: now + pass,
                agent: "claude".into(),
                event: "PreToolUse".into(),
                session_id: "memory-probe".into(),
                cwd: "/work/kanban".into(),
                ..Event::default()
            };
            append(&dir.join(EVENTS_FILE), &to_line(&probe));
        }
        let logs = Arc::new(match cached {
            true => kanban.read_board_logs_with(&mut cache).unwrap(),
            false => kanban.read_board_logs().unwrap(),
        });
        let snapshot = kanban.project_board(&logs, now + pass, &NoGit, &|_: &str| false);
        held = Some((logs, snapshot));
        println!("FOOTPRINT_MB {:.0}", footprint_mb());
    }
    black_box((held, cache));
}

/// The memory footprint that Activity Monitor shows, in MB. Resident size also counts freed pages that the allocator
/// has not handed back yet.
fn footprint_mb() -> f64 {
    let pid = std::process::id().to_string();
    let output = Command::new("footprint")
        .args(["-p", &pid])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let mut words = text.split("Footprint:").nth(1).unwrap().split_whitespace();
    let amount: f64 = words.next().unwrap().parse().unwrap();
    match words.next().unwrap() {
        "B" => amount / 1_048_576.0,
        "KB" => amount / 1024.0,
        "MB" => amount,
        "GB" => amount * 1024.0,
        unit => panic!("unknown unit {unit}"),
    }
}
