//! Times log replay on synthetic data shaped like a real `events.jsonl`.
//!
//! ```text
//! cargo run --release -p kanban-core --example replay -- [--runs N] [--keep DIR] [SIZE_MB ...]
//! ```
//!
//! For each size it writes `events.jsonl` and `tasks.jsonl` into a scratch directory, then times
//! the steps the app's live worker repeats: parsing the event logs, reading the board logs (parse,
//! session fold, task fold), projecting the board, and the whole refold after one appended line.
//! The release profile matches the shipped app. Git is `NoGit` and the transcript probe always
//! answers false, so the numbers cover replay alone. Results are medians of `--runs` passes with
//! the file cache warm.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kanban_core::{reader, session, Kanban, NoGit};
use serde_json::{json, Value};

const DAY_MS: u64 = 86_400_000;
/// Measured on a real log on 2026-12-10: about 30 sessions and 1 MB a day.
const SESSIONS_PER_DAY: u64 = 30;
const TASKS_PER_DAY: u64 = 3;

fn main() {
    let mut runs = 5;
    let mut keep: Option<PathBuf> = None;
    let mut sizes = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).expect("--runs N"),
            "--keep" => keep = Some(args.next().expect("--keep DIR").into()),
            size => sizes.push(size.parse::<u64>().expect("size in MB")),
        }
    }
    if sizes.is_empty() {
        sizes = vec![10, 30, 100];
    }

    println!(
        "| Log | Lines | Sessions | Unassigned | Tasks | Parse | Read logs | Project | Refold after append |"
    );
    println!("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
    for mb in sizes {
        let dir = match &keep {
            Some(root) => root.join(format!("{mb}mb")),
            None => {
                std::env::temp_dir().join(format!("kanban-replay-{}-{mb}mb", std::process::id()))
            }
        };
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let shape = generate(&dir, mb * 1_000_000);
        let row = measure(&dir, runs);
        println!(
            "| {mb} MB | {} | {} | {} | {} | {} | {} | {} | {} |",
            shape.lines,
            row.sessions,
            row.unassigned,
            row.tasks,
            ms(row.parse),
            ms(row.read),
            ms(row.project),
            ms(row.refold),
        );
        if keep.is_none() {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

struct Shape {
    lines: u64,
}

struct Row {
    sessions: usize,
    unassigned: usize,
    tasks: usize,
    parse: Duration,
    read: Duration,
    project: Duration,
    refold: Duration,
}

fn measure(dir: &Path, runs: usize) -> Row {
    let kanban = Kanban::open(dir);
    let probe = |_: &str| false;
    let now = kanban_core::now_ms();

    let parse = median(runs, || {
        let start = Instant::now();
        let parsed = reader::read_all_events(dir).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(parsed.bad_lines, 0);
        elapsed
    });
    let read = median(runs, || {
        let start = Instant::now();
        let _ = kanban.read_board_logs().unwrap();
        start.elapsed()
    });
    let logs = kanban.read_board_logs().unwrap();
    let project = median(runs, || {
        let start = Instant::now();
        let _ = kanban.project_board(&logs, now, &NoGit, &probe);
        start.elapsed()
    });
    let snapshot = kanban.project_board(&logs, now, &NoGit, &probe);
    let sessions = session::fold_sessions(&reader::read_all_events(dir).unwrap().events).len();

    // What the worker does after a hook appends: fingerprint, read both logs, project.
    let mut appended = 0u64;
    let refold = median(runs, || {
        appended += 1;
        append_line(dir, now + appended);
        let start = Instant::now();
        let _ = reader::log_fingerprint(dir).unwrap();
        let logs = kanban.read_board_logs().unwrap();
        let _ = kanban.project_board(&logs, now + appended, &NoGit, &probe);
        start.elapsed()
    });

    Row {
        sessions,
        unassigned: snapshot.unassigned.len(),
        tasks: snapshot.tasks.len(),
        parse,
        read,
        project,
        refold,
    }
}

fn median(runs: usize, mut pass: impl FnMut() -> Duration) -> Duration {
    let mut times: Vec<Duration> = (0..runs.max(1)).map(|_| pass()).collect();
    times.sort();
    times[times.len() / 2]
}

fn ms(duration: Duration) -> String {
    format!("{:.0} ms", duration.as_secs_f64() * 1000.0)
}

fn append_line(dir: &Path, ts: u64) {
    let mut file = OpenOptions::new()
        .append(true)
        .open(dir.join("events.jsonl"))
        .unwrap();
    let line = event(
        ts,
        "claude",
        "appended",
        "PreToolUse",
        CWDS[0],
        json!({"tool_name": "Bash"}),
    );
    writeln!(file, "{line}").unwrap();
}

const CWDS: [&str; 5] = [
    "/Users/me/Documents/Projects/toys/kanban",
    "/Users/me/Documents/Projects/work/api-gateway",
    "/Users/me/Documents/Projects/work/web-console",
    "/Users/me/.claude/worktrees/kanban-feat-timeline",
    "/Users/me/Documents/Projects/notes",
];
const TOOLS: [&str; 6] = ["Bash", "Read", "Edit", "Grep", "Write", "Glob"];

/// A small deterministic generator, so every run writes the same logs.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn event(ts: u64, agent: &str, sid: &str, name: &str, cwd: &str, detail: Value) -> String {
    json!({
        "v": 1,
        "ts_ms": ts,
        "agent": agent,
        "session_id": sid,
        "event": name,
        "cwd": cwd,
        "transcript_path": format!(
            "/Users/me/.claude/projects/-Users-me-Documents-Projects-toys-kanban/{sid}-0000-4000-8000-000000000000.jsonl"
        ),
        "env": {},
        "detail": detail,
    })
    .to_string()
}

fn filler(rng: &mut Rng, words: u64) -> String {
    const WORDS: [&str; 12] = [
        "update",
        "the",
        "board",
        "projection",
        "so",
        "session",
        "state",
        "matches",
        "core",
        "and",
        "tests",
        "pass",
    ];
    (0..words)
        .map(|_| WORDS[rng.below(12) as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes sessions day by day, oldest first, until `events.jsonl` reaches `target` bytes. The
/// last day ends now, so its newest sessions are live. About a third of each day's sessions are
/// claimed by that day's tasks; most older tasks are done.
fn generate(dir: &Path, target: u64) -> Shape {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let now = kanban_core::now_ms();
    let days = (target / 1_000_000).max(1);
    let mut events = BufWriter::new(File::create(dir.join("events.jsonl")).unwrap());
    let mut tasks = BufWriter::new(File::create(dir.join("tasks.jsonl")).unwrap());
    let (mut bytes, mut lines, mut session_no, mut task_no) = (0u64, 0u64, 0u64, 0u64);
    let mut day = 0;

    while bytes < target {
        // The size target wins over the day estimate: extra days are dated after now.
        let day_start = (now + DAY_MS / 2).saturating_sub(days.saturating_sub(day) * DAY_MS);
        let mut day_sessions = Vec::new();
        for slot in 0..SESSIONS_PER_DAY {
            if bytes >= target {
                break;
            }
            session_no += 1;
            let agent = if rng.below(10) < 7 { "claude" } else { "codex" };
            let sid = format!("s{session_no:07}");
            let cwd = CWDS[rng.below(CWDS.len() as u64) as usize];
            let mut ts = day_start + slot * (DAY_MS / SESSIONS_PER_DAY) / 2;
            let mut write = |line: String, ts: &mut u64, rng: &mut Rng| {
                *ts += 1_000 + rng.below(20_000);
                bytes += line.len() as u64 + 1;
                lines += 1;
                writeln!(events, "{line}").unwrap();
            };
            write(
                event(
                    ts,
                    agent,
                    &sid,
                    "SessionStart",
                    cwd,
                    json!({"source": "startup"}),
                ),
                &mut ts,
                &mut rng,
            );
            for _ in 0..1 + rng.below(3) {
                let words = 30 + rng.below(20);
                let prompt = filler(&mut rng, words);
                write(
                    event(
                        ts,
                        agent,
                        &sid,
                        "UserPromptSubmit",
                        cwd,
                        json!({"prompt": prompt, "permission_mode": "default"}),
                    ),
                    &mut ts,
                    &mut rng,
                );
                for call in 0..8 + rng.below(16) {
                    let tool = TOOLS[rng.below(TOOLS.len() as u64) as usize];
                    let id = format!("toolu_{session_no:07}{call:04}abcdefghijklmnop");
                    let detail =
                        json!({"tool_name": tool, "tool_use_id": id, "permission_mode": "default"});
                    write(
                        event(ts, agent, &sid, "PreToolUse", cwd, detail.clone()),
                        &mut ts,
                        &mut rng,
                    );
                    if rng.below(30) == 0 {
                        let ask = json!({"tool_name": tool, "tool_description": filler(&mut rng, 8), "permission_mode": "default"});
                        write(
                            event(ts, agent, &sid, "PermissionRequest", cwd, ask),
                            &mut ts,
                            &mut rng,
                        );
                    }
                    let post = if rng.below(70) == 0 {
                        "PostToolUseFailure"
                    } else {
                        "PostToolUse"
                    };
                    write(event(ts, agent, &sid, post, cwd, detail), &mut ts, &mut rng);
                }
                let words = 120 + rng.below(80);
                let mut message = filler(&mut rng, words);
                if rng.below(3) == 0 {
                    message.push_str("\nNEXT: rerun the suite after rebasing");
                }
                write(
                    event(
                        ts,
                        agent,
                        &sid,
                        "Stop",
                        cwd,
                        json!({"last_message": message, "permission_mode": "default"}),
                    ),
                    &mut ts,
                    &mut rng,
                );
            }
            if rng.below(10) < 7 {
                write(
                    event(
                        ts,
                        agent,
                        &sid,
                        "SessionEnd",
                        cwd,
                        json!({"reason": "exit"}),
                    ),
                    &mut ts,
                    &mut rng,
                );
            }
            day_sessions.push(format!("{agent}:{sid}"));
        }

        for (i, keys) in day_sessions
            .chunks((SESSIONS_PER_DAY / TASKS_PER_DAY / 3).max(1) as usize)
            .enumerate()
        {
            if i as u64 >= TASKS_PER_DAY {
                break;
            }
            task_no += 1;
            let id = format!("KAN-{task_no}");
            let ts = day_start + i as u64;
            writeln!(tasks, "{}", json!({"v": 1, "ts_ms": ts, "op": "create", "task": id, "text": filler(&mut rng, 6)})).unwrap();
            for key in keys {
                writeln!(
                    tasks,
                    "{}",
                    json!({"v": 1, "ts_ms": ts + 1, "op": "claim", "task": id, "session": key})
                )
                .unwrap();
            }
            if day + 2 < days && rng.below(10) < 8 {
                writeln!(
                    tasks,
                    "{}",
                    json!({"v": 1, "ts_ms": day_start + DAY_MS / 2, "op": "done", "task": id})
                )
                .unwrap();
            }
        }
        day += 1;
    }
    events.flush().unwrap();
    tasks.flush().unwrap();
    Shape { lines }
}
