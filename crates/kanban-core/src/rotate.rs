//! Rotation of the event log (DESIGN §7.1, M3 plan D4).
//!
//! `events.jsonl` is renamed over `events.1.jsonl` once it reaches [`ROTATE_BYTES`], so readers
//! replay at most two generations. The rename is one atomic step, so a crash leaves either the old
//! pair of files or the new one. Hooks never rotate: each one opens `events.jsonl` with
//! `O_APPEND` for a single write, so a hook that opened the file before the rename writes its whole
//! line into `events.1.jsonl`, which is still read, and the next hook creates a new
//! `events.jsonl`.

use std::fs;
use std::io;
use std::path::Path;

use crate::error::BoardError;
use crate::lock::FileLock;
use crate::paths::{EVENTS_FILE, EVENTS_LOCK_FILE, EVENTS_ROTATED_FILE};

/// About ten days of use at the rate measured in M3 PR 9.
pub const ROTATE_BYTES: u64 = 10_000_000;

/// Rotates `events.jsonl` when it holds at least `max_bytes`. Returns whether it rotated.
///
/// The size is checked again under `events.lock`: a rotator that saw the old file before another
/// one renamed it would otherwise rename the new, small file and drop a whole generation.
pub fn rotate_events(dir: &Path, max_bytes: u64) -> Result<bool, BoardError> {
    let current = dir.join(EVENTS_FILE);
    if !reached(&current, max_bytes)? {
        return Ok(false);
    }
    let _lock = FileLock::acquire(&dir.join(EVENTS_LOCK_FILE))?;
    if !reached(&current, max_bytes)? {
        return Ok(false);
    }
    let rotated = dir.join(EVENTS_ROTATED_FILE);
    fs::rename(&current, &rotated).map_err(|source| BoardError::io(&current, source))?;
    Ok(true)
}

fn reached(path: &Path, max_bytes: u64) -> Result<bool, BoardError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() >= max_bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::{parse_events, read_all_events};
    use crate::session::fold_sessions;
    use crate::task::open_append;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    fn line(writer: usize, seq: usize) -> String {
        format!(
            "{{\"v\":1,\"ts_ms\":{seq},\"agent\":\"claude\",\"session_id\":\"w{writer}\",\"event\":\"PreToolUse\",\"cwd\":\"/tmp\",\"detail\":{{\"tool_name\":\"Bash\",\"tool_use_id\":\"t{seq}\",\"pad\":\"{}\"}}}}\n",
            "x".repeat(200)
        )
    }

    fn write(dir: &Path, name: &str, text: &str) {
        fs::write(dir.join(name), text).unwrap();
    }

    fn read(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok()
    }

    #[test]
    fn a_log_under_the_limit_stays() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!rotate_events(dir.path(), 10).unwrap());
        write(dir.path(), EVENTS_FILE, "short\n");
        assert!(!rotate_events(dir.path(), 10).unwrap());
        assert_eq!(read(dir.path(), EVENTS_FILE).as_deref(), Some("short\n"));
        assert!(read(dir.path(), EVENTS_ROTATED_FILE).is_none());
    }

    #[test]
    fn rotation_replaces_the_older_generation() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), EVENTS_ROTATED_FILE, "oldest\n");
        write(dir.path(), EVENTS_FILE, "newer line\n");

        assert!(rotate_events(dir.path(), 10).unwrap());

        assert_eq!(
            read(dir.path(), EVENTS_ROTATED_FILE).as_deref(),
            Some("newer line\n")
        );
        assert!(read(dir.path(), EVENTS_FILE).is_none());
        assert!(!dir.path().join(EVENTS_LOCK_FILE).exists());
    }

    #[test]
    fn a_rotator_that_waited_for_the_lock_does_not_drop_a_generation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write(&root, EVENTS_ROTATED_FILE, "generation 0\n");
        write(&root, EVENTS_FILE, "generation 1 is long\n");

        let lock = FileLock::acquire(&root.join(EVENTS_LOCK_FILE)).unwrap();
        let waiting = {
            let root = root.clone();
            std::thread::spawn(move || rotate_events(&root, 10).unwrap())
        };
        std::thread::sleep(Duration::from_millis(100));
        fs::rename(root.join(EVENTS_FILE), root.join(EVENTS_ROTATED_FILE)).unwrap();
        write(&root, EVENTS_FILE, "gen 2\n");
        drop(lock);

        assert!(!waiting.join().unwrap());
        assert_eq!(
            read(&root, EVENTS_ROTATED_FILE).as_deref(),
            Some("generation 1 is long\n")
        );
        assert_eq!(read(&root, EVENTS_FILE).as_deref(), Some("gen 2\n"));
    }

    #[test]
    fn a_lock_left_by_a_crashed_rotator_is_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join(EVENTS_LOCK_FILE);
        fs::write(&lock, "1\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&lock)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        write(dir.path(), EVENTS_FILE, "a long enough line\n");

        assert!(rotate_events(dir.path(), 10).unwrap());
        assert!(!lock.exists());
    }

    #[test]
    fn replaying_both_generations_matches_replaying_their_concatenation() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..40).map(|seq| line(seq % 3, seq)).collect();
        write(dir.path(), EVENTS_FILE, &lines[..25].concat());
        assert!(rotate_events(dir.path(), 1).unwrap());
        let mut log = open_append(&dir.path().join(EVENTS_FILE)).unwrap();
        log.write_all(lines[25..].concat().as_bytes()).unwrap();

        let replayed = read_all_events(dir.path()).unwrap();
        let joined = parse_events(&lines.concat());
        assert_eq!(replayed, joined);
        assert_eq!(
            fold_sessions(&replayed.events),
            fold_sessions(&joined.events)
        );
    }

    /// Writers open, append one line, and close, as the hook does, while a rotator renames the log
    /// every few kilobytes. Each dropped generation is hard-linked first so the test can still see
    /// it: every line must survive exactly once, whole, and in each writer's order.
    #[test]
    fn appends_racing_rotation_lose_and_tear_no_line() {
        const WRITERS: usize = 4;
        const LINES: usize = 400;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let archive = root.join("archive");
        fs::create_dir(&archive).unwrap();
        let done = Arc::new(AtomicBool::new(false));

        let rotator = {
            let (root, archive, done) = (root.clone(), archive.clone(), done.clone());
            std::thread::spawn(move || {
                let mut generations = 0;
                while !done.load(Ordering::Relaxed) {
                    let link = archive.join(generations.to_string());
                    let linked = fs::hard_link(root.join(EVENTS_ROTATED_FILE), &link).is_ok();
                    if rotate_events(&root, 4_000).unwrap() && linked {
                        generations += 1;
                    } else if linked {
                        fs::remove_file(&link).unwrap();
                    }
                    std::thread::yield_now();
                }
                generations
            })
        };
        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                let root = root.clone();
                std::thread::spawn(move || {
                    for seq in 0..LINES {
                        let mut file = open_append(&root.join(EVENTS_FILE)).unwrap();
                        file.write_all(line(writer, seq).as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        done.store(true, Ordering::Relaxed);
        let generations = rotator.join().unwrap();
        assert!(
            generations > 5,
            "the rotator dropped {generations} generations"
        );

        let mut text = String::new();
        for generation in 0..generations {
            text.push_str(&fs::read_to_string(archive.join(generation.to_string())).unwrap());
        }
        text.push_str(&read(&root, EVENTS_ROTATED_FILE).unwrap_or_default());
        text.push_str(&read(&root, EVENTS_FILE).unwrap_or_default());
        let parsed = parse_events(&text);
        assert_eq!(parsed.bad_lines, 0, "no torn line");
        let mut seen = BTreeMap::<String, Vec<u64>>::new();
        for event in parsed.events {
            seen.entry(event.session_id).or_default().push(event.ts_ms);
        }
        assert_eq!(seen.len(), WRITERS);
        for (writer, seqs) in seen {
            assert_eq!(
                seqs,
                (0..LINES as u64).collect::<Vec<_>>(),
                "{writer} kept every line in order"
            );
        }
    }
}
