//! Times log replay on synthetic data shaped like a real `events.jsonl`.
//!
//! ```text
//! cargo run --release -p kanban-core --example replay -- [--runs N] [--keep DIR] [--split] [SIZE_MB ...]
//! ```
//!
//! For each size it writes `events.jsonl` and `tasks.jsonl` into a new directory, then times the
//! core steps of a replay: parsing the event logs, reading the board logs (parse, session fold,
//! task fold), projecting the board, and a fingerprint, read, and projection after one appended
//! line. `--split` writes the older half of the events to `events.1.jsonl`, as rotation would.
//! `--keep DIR` keeps the logs in a new `DIR/<size>mb`, and refuses one that exists.
//!
//! The release profile matches the shipped app. Git is `NoGit` and the transcript probe always
//! answers false, so the numbers cover core replay alone, without Git, transcripts, or the FFI.
//! Results are medians of `--runs` passes with the file cache warm.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kanban_core::{reader, Kanban, NoGit, TaskStatus};

#[path = "replay/generate.rs"]
mod generator;
use generator::{append_line, generate, Shape};

fn main() {
    let mut runs = 5;
    let mut keep: Option<PathBuf> = None;
    let mut split = false;
    let mut sizes = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).expect("--runs N"),
            "--keep" => keep = Some(args.next().expect("--keep DIR").into()),
            "--split" => split = true,
            size => sizes.push(size.parse::<u64>().expect("size in MB")),
        }
    }
    if sizes.is_empty() {
        sizes = vec![10, 30, 100];
    }

    println!("| Log | Lines | Sessions | Unassigned | Tasks | Parse | Read logs | Project | Core refold after append |");
    println!("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
    for mb in sizes {
        let dir = match &keep {
            Some(root) => {
                fs::create_dir_all(root).unwrap();
                root.join(format!("{mb}mb"))
            }
            None => {
                std::env::temp_dir().join(format!("kanban-replay-{}-{mb}mb", std::process::id()))
            }
        };
        fs::create_dir(&dir)
            .unwrap_or_else(|error| panic!("{} must not exist yet: {error}", dir.display()));
        let shape = generate(&dir, mb * 1_000_000, split, kanban_core::now_ms());
        let row = measure(&dir, runs, &shape);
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
            fs::remove_dir_all(&dir).unwrap();
        }
    }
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

fn measure(dir: &Path, runs: usize, shape: &Shape) -> Row {
    let kanban = Kanban::open(dir);
    let probe = |_: &str| false;
    let now = kanban_core::now_ms();

    let logs = kanban.read_board_logs().unwrap();
    let snapshot = kanban.project_board(&logs, now, &NoGit, &probe);
    assert_eq!((snapshot.bad_event_lines, snapshot.bad_task_lines), (0, 0));
    let claimed = snapshot
        .tasks
        .iter()
        .map(|task| task.sessions.len())
        .sum::<usize>();
    let done = snapshot
        .tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Done)
        .count();
    assert_eq!(
        (claimed, done),
        (shape.claims, shape.done),
        "every claim and done applied"
    );
    let sessions = reader::read_all_events(dir).unwrap().fold_sessions().len();

    let parse = median(runs, || {
        let start = Instant::now();
        let _ = reader::read_all_events(dir).unwrap();
        start.elapsed()
    });
    let read = median(runs, || {
        let start = Instant::now();
        let _ = kanban.read_board_logs().unwrap();
        start.elapsed()
    });
    let project = median(runs, || {
        let start = Instant::now();
        let _ = kanban.project_board(&logs, now, &NoGit, &probe);
        start.elapsed()
    });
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
    let after = kanban.project_board(&kanban.read_board_logs().unwrap(), now, &NoGit, &probe);
    assert_eq!(after.bad_event_lines, 0, "appended lines parse");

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
    let mid = times.len() / 2;
    if times.len() % 2 == 0 {
        (times[mid - 1] + times[mid]) / 2
    } else {
        times[mid]
    }
}

fn ms(duration: Duration) -> String {
    format!("{:.0} ms", duration.as_secs_f64() * 1000.0)
}
