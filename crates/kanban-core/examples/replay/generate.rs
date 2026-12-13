use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

const DAY_MS: u64 = 86_400_000;
const MINUTE_MS: u64 = 60_000;
/// Measured on a real log on 2026-12-10: about 30 sessions and 1 MB a day.
const SESSIONS_PER_DAY: u64 = 30;
const TASKS_PER_DAY: usize = 3;
const SESSIONS_PER_TASK: usize = 3;
/// Sessions at the end of the newest day that are still running, the last one waiting on you.
const LIVE_SESSIONS: u64 = 3;

pub struct Shape {
    pub lines: u64,
    pub claims: usize,
    pub done: usize,
}

pub fn append_line(dir: &Path, ts: u64) {
    let mut file = OpenOptions::new()
        .append(true)
        .open(dir.join("events.jsonl"))
        .unwrap();
    let detail = json!({"tool_name": "Bash", "tool_use_id": format!("toolu_appended{ts}")});
    let line = event(
        ts,
        "claude",
        "appended",
        None,
        "PreToolUse",
        CWDS[0],
        detail,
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

fn event(
    ts: u64,
    agent: &str,
    sid: &str,
    turn: Option<&str>,
    name: &str,
    cwd: &str,
    detail: Value,
) -> String {
    let mut line = json!({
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
    });
    if let Some(turn) = turn {
        line["turn_id"] = json!(turn);
    }
    line.to_string()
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

struct Day {
    events: Vec<String>,
    bytes: u64,
    tasks: Vec<(u64, String)>,
}

/// One session's lines and its start. A live session never stops, and the last live one ends on
/// a permission request.
fn session(
    rng: &mut Rng,
    number: u64,
    start: u64,
    live: bool,
    waiting: bool,
) -> (String, Vec<String>) {
    let agent = if rng.below(10) < 7 { "claude" } else { "codex" };
    let sid = format!("s{number:07}");
    let cwd = CWDS[rng.below(CWDS.len() as u64) as usize];
    let gap = if live { 2_000 } else { 20_000 };
    let mut ts = start;
    let mut lines = Vec::new();
    let mut push = |name: &str, turn: Option<&str>, detail: Value, ts: &mut u64, rng: &mut Rng| {
        *ts += 1_000 + rng.below(gap);
        lines.push(event(*ts, agent, &sid, turn, name, cwd, detail));
    };
    push(
        "SessionStart",
        None,
        json!({"source": "startup"}),
        &mut ts,
        rng,
    );
    let turns = 1 + rng.below(3);
    for turn_no in 0..turns {
        let turn_id = format!("turn-{number}-{turn_no}");
        let turn = (agent == "codex").then_some(turn_id.as_str());
        let words = 30 + rng.below(20);
        let prompt = json!({"prompt": filler(rng, words), "permission_mode": "default"});
        push("UserPromptSubmit", turn, prompt, &mut ts, rng);
        for call in 0..8 + rng.below(16) {
            let tool = TOOLS[rng.below(TOOLS.len() as u64) as usize];
            let id = format!("toolu_{number:07}{turn_no}{call:04}abcdefghijklmnop");
            let detail =
                json!({"tool_name": tool, "tool_use_id": id, "permission_mode": "default"});
            push("PreToolUse", turn, detail.clone(), &mut ts, rng);
            if rng.below(30) == 0 {
                let ask = json!({"tool_name": tool, "tool_description": filler(rng, 8), "permission_mode": "default"});
                push("PermissionRequest", turn, ask, &mut ts, rng);
            }
            let post = if rng.below(70) == 0 {
                "PostToolUseFailure"
            } else {
                "PostToolUse"
            };
            push(post, turn, detail, &mut ts, rng);
        }
        if live && turn_no + 1 == turns {
            if waiting {
                let ask = json!({"tool_name": "Bash", "tool_description": "cargo test --locked", "permission_mode": "default"});
                push("PermissionRequest", turn, ask, &mut ts, rng);
            }
            break;
        }
        let words = 120 + rng.below(80);
        let mut message = filler(rng, words);
        if rng.below(3) == 0 {
            message.push_str("\nNEXT: rerun the suite after rebasing");
        }
        let stop = json!({"last_message": message, "permission_mode": "default"});
        push("Stop", turn, stop, &mut ts, rng);
    }
    if !live && rng.below(10) < 7 {
        push("SessionEnd", None, json!({"reason": "exit"}), &mut ts, rng);
    }
    (format!("{agent}:{sid}"), lines)
}

/// Builds days from the newest back until the events reach `target` bytes, then writes them
/// oldest first, so nothing is dated after now. The newest day ends with live sessions. About a
/// third of each day's sessions are claimed by that day's tasks, after each session starts, and
/// most tasks older than two days are done.
pub fn generate(dir: &Path, target: u64, split: bool, now: u64) -> Shape {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut days: Vec<Day> = Vec::new();
    let (mut bytes, mut session_no, mut task_no) = (0u64, 0u64, 0u64);
    let (mut claims, mut done) = (0usize, 0usize);

    for days_ago in 0.. {
        if bytes >= target {
            break;
        }
        let day_start = now - days_ago * DAY_MS - DAY_MS / 2;
        let mut day = Day {
            events: Vec::new(),
            bytes: 0,
            tasks: Vec::new(),
        };
        let mut started = Vec::new();
        for slot in 0..SESSIONS_PER_DAY {
            session_no += 1;
            let live = days_ago == 0 && slot >= SESSIONS_PER_DAY - LIVE_SESSIONS;
            let start = if live {
                now - 4 * MINUTE_MS + (slot + LIVE_SESSIONS - SESSIONS_PER_DAY) * MINUTE_MS
            } else {
                day_start + slot * (DAY_MS / SESSIONS_PER_DAY) / 2
            };
            let waiting = live && slot == SESSIONS_PER_DAY - 1;
            let (key, lines) = session(&mut rng, session_no, start, live, waiting);
            day.bytes += lines.iter().map(|line| line.len() as u64 + 1).sum::<u64>();
            day.events.extend(lines);
            started.push((key, start));
        }
        bytes += day.bytes;

        for chunk in started.chunks(SESSIONS_PER_TASK).take(TASKS_PER_DAY) {
            task_no += 1;
            let id = format!("KAN-{task_no}");
            let created = chunk[0].1 - MINUTE_MS;
            let title = filler(&mut rng, 6);
            day.tasks.push((
                created,
                json!({"v": 1, "ts_ms": created, "op": "create", "task": id, "text": title})
                    .to_string(),
            ));
            for (key, start) in chunk {
                let ts = start + 2_000;
                day.tasks.push((
                    ts,
                    json!({"v": 1, "ts_ms": ts, "op": "claim", "task": id, "session": key})
                        .to_string(),
                ));
                claims += 1;
            }
            if days_ago >= 2 && rng.below(10) < 8 {
                let ts = day_start + DAY_MS / 2;
                day.tasks.push((
                    ts,
                    json!({"v": 1, "ts_ms": ts, "op": "done", "task": id}).to_string(),
                ));
                done += 1;
            }
        }
        days.push(day);
    }

    days.reverse();
    let older = File::create(dir.join("events.1.jsonl")).unwrap();
    let current = File::create(dir.join("events.jsonl")).unwrap();
    let (mut older, mut current) = (BufWriter::new(older), BufWriter::new(current));
    let mut tasks = BufWriter::new(File::create(dir.join("tasks.jsonl")).unwrap());
    let (mut written, mut lines) = (0u64, 0u64);
    for mut day in days {
        let out = if split && written < bytes / 2 {
            &mut older
        } else {
            &mut current
        };
        for line in &day.events {
            writeln!(out, "{line}").unwrap();
        }
        written += day.bytes;
        lines += day.events.len() as u64;
        day.tasks.sort_by_key(|(ts, _)| *ts);
        for (_, line) in &day.tasks {
            writeln!(tasks, "{line}").unwrap();
        }
    }
    older.flush().unwrap();
    current.flush().unwrap();
    tasks.flush().unwrap();
    if !split {
        fs::remove_file(dir.join("events.1.jsonl")).unwrap();
    }
    Shape {
        lines,
        claims,
        done,
    }
}
