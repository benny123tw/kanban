//! Rotation of the event log (DESIGN §7.1, M3 plan D4).
//!
//! `events.jsonl` is renamed over `events.1.jsonl` once it reaches [`ROTATE_BYTES`], so readers
//! replay at most two generations. The rename is one atomic step, so a crash leaves either the old
//! pair of files or the new one. Hooks never rotate: each one opens `events.jsonl` with
//! `O_APPEND` and writes its line, so a hook that opened the file before a rename writes into
//! `events.1.jsonl`, which is still read. That file is dropped by the next rename only after
//! [`KEEP_ROTATED_FOR`], so a hook stalled between its open and its write does not write into a
//! file nobody reads.

use std::fs::{self, Metadata};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::error::BoardError;
use crate::lock::FileLock;
use crate::paths::{EVENTS_FILE, EVENTS_LOCK_FILE, EVENTS_ROTATED_FILE};

pub const ROTATE_BYTES: u64 = 10_000_000;

/// Longer than any hook stays between opening the log and writing to it.
pub const KEEP_ROTATED_FOR: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    /// The log is under the limit, another process holds `events.lock`, or the previous
    /// generation is still within [`KEEP_ROTATED_FOR`].
    Skipped,
    /// `events.jsonl` became `events.1.jsonl`. `dropped` says an older generation was replaced.
    Rotated { dropped: bool },
}

/// Rotates `events.jsonl` when it holds at least `max_bytes`. Never waits for `events.lock`.
pub fn rotate_events(dir: &Path, max_bytes: u64) -> Result<Rotation, BoardError> {
    rotate_with(dir, max_bytes, KEEP_ROTATED_FOR)
}

fn rotate_with(dir: &Path, max_bytes: u64, keep_for: Duration) -> Result<Rotation, BoardError> {
    if !reached(&dir.join(EVENTS_FILE), max_bytes)? {
        return Ok(Rotation::Skipped);
    }
    let Some(_lock) = FileLock::try_acquire(&dir.join(EVENTS_LOCK_FILE))? else {
        return Ok(Rotation::Skipped);
    };
    rotate_locked(dir, max_bytes, keep_for)
}

/// Checks the size again under the lock: a rotator that saw the old file before another one
/// renamed it would otherwise rename the new, small file and drop a whole generation.
fn rotate_locked(dir: &Path, max_bytes: u64, keep_for: Duration) -> Result<Rotation, BoardError> {
    let current = dir.join(EVENTS_FILE);
    if !reached(&current, max_bytes)? {
        return Ok(Rotation::Skipped);
    }
    let rotated = dir.join(EVENTS_ROTATED_FILE);
    let dropped = match fs::metadata(&rotated) {
        Ok(metadata) if changed_within(&metadata, keep_for) => return Ok(Rotation::Skipped),
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(source) => return Err(BoardError::io(&rotated, source)),
    };
    fs::rename(&current, &rotated).map_err(|source| BoardError::io(&current, source))?;
    Ok(Rotation::Rotated { dropped })
}

fn reached(path: &Path, max_bytes: u64) -> Result<bool, BoardError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() >= max_bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

/// A rename updates the status-change time, and so does every later append.
fn changed_within(metadata: &Metadata, window: Duration) -> bool {
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        let nanos = metadata.ctime_nsec().clamp(0, 999_999_999) as u32;
        SystemTime::UNIX_EPOCH + Duration::new(metadata.ctime().max(0) as u64, nanos)
    };
    #[cfg(not(unix))]
    let changed = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    SystemTime::now()
        .duration_since(changed)
        .map_or(true, |age| age < window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::{parse_events, read_all_events};
    use crate::session::fold_sessions;
    use crate::task::open_append;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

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

    fn rotate_now(dir: &Path, max_bytes: u64) -> Rotation {
        rotate_with(dir, max_bytes, Duration::ZERO).unwrap()
    }

    #[test]
    fn a_log_under_the_limit_stays() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(rotate_now(dir.path(), 10), Rotation::Skipped);
        write(dir.path(), EVENTS_FILE, "short\n");
        assert_eq!(rotate_now(dir.path(), 10), Rotation::Skipped);
        assert_eq!(read(dir.path(), EVENTS_FILE).as_deref(), Some("short\n"));
        assert!(read(dir.path(), EVENTS_ROTATED_FILE).is_none());
    }

    #[test]
    fn rotation_replaces_the_older_generation() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), EVENTS_FILE, "first generation\n");
        assert_eq!(
            rotate_now(dir.path(), 10),
            Rotation::Rotated { dropped: false }
        );
        write(dir.path(), EVENTS_FILE, "second generation\n");

        assert_eq!(
            rotate_now(dir.path(), 10),
            Rotation::Rotated { dropped: true }
        );

        assert_eq!(
            read(dir.path(), EVENTS_ROTATED_FILE).as_deref(),
            Some("second generation\n")
        );
        assert!(read(dir.path(), EVENTS_FILE).is_none());
        assert!(!dir.path().join(EVENTS_LOCK_FILE).exists());
    }

    #[test]
    fn a_rotator_that_got_the_lock_late_does_not_drop_a_generation() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), EVENTS_ROTATED_FILE, "generation 0\n");
        write(dir.path(), EVENTS_FILE, "generation 1 is long\n");
        assert!(reached(&dir.path().join(EVENTS_FILE), 10).unwrap());

        assert_eq!(
            rotate_now(dir.path(), 10),
            Rotation::Rotated { dropped: true }
        );
        write(dir.path(), EVENTS_FILE, "gen 2\n");
        let lock = FileLock::try_acquire(&dir.path().join(EVENTS_LOCK_FILE))
            .unwrap()
            .unwrap();
        assert_eq!(
            rotate_locked(dir.path(), 10, Duration::ZERO).unwrap(),
            Rotation::Skipped
        );
        drop(lock);

        assert_eq!(
            read(dir.path(), EVENTS_ROTATED_FILE).as_deref(),
            Some("generation 1 is long\n")
        );
        assert_eq!(read(dir.path(), EVENTS_FILE).as_deref(), Some("gen 2\n"));
    }

    #[test]
    fn a_held_lock_skips_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), EVENTS_FILE, "a long enough line\n");
        let lock = FileLock::try_acquire(&dir.path().join(EVENTS_LOCK_FILE))
            .unwrap()
            .unwrap();
        let started = std::time::Instant::now();

        assert_eq!(rotate_now(dir.path(), 10), Rotation::Skipped);
        assert!(started.elapsed() < Duration::from_secs(1));
        drop(lock);
        assert_eq!(
            rotate_now(dir.path(), 10),
            Rotation::Rotated { dropped: false }
        );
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

        assert_eq!(
            rotate_now(dir.path(), 10),
            Rotation::Rotated { dropped: false }
        );
        assert!(!lock.exists());
    }

    /// A hook that opened `events.jsonl` just before a rotation still holds the renamed file.
    /// Until the grace period passes, the next rotation must not unlink it.
    #[test]
    fn a_recently_rotated_generation_is_kept_for_a_stalled_hook() {
        let dir = tempfile::tempdir().unwrap();
        let keep = Duration::from_millis(300);
        write(dir.path(), EVENTS_FILE, &line(0, 0));
        let mut stalled = open_append(&dir.path().join(EVENTS_FILE)).unwrap();
        let first = rotate_with(dir.path(), 10, keep).unwrap();
        assert_eq!(first, Rotation::Rotated { dropped: false });
        write(dir.path(), EVENTS_FILE, &line(1, 0));

        assert_eq!(
            rotate_with(dir.path(), 10, keep).unwrap(),
            Rotation::Skipped
        );
        stalled.write_all(line(0, 1).as_bytes()).unwrap();
        assert_eq!(
            stalled.metadata().unwrap().nlink(),
            1,
            "the stalled write is still on disk"
        );
        assert_eq!(read_all_events(dir.path()).unwrap().events.len(), 3);

        std::thread::sleep(keep);
        let later = rotate_with(dir.path(), 10, keep).unwrap();
        assert_eq!(later, Rotation::Rotated { dropped: true });
    }

    #[test]
    fn replaying_both_generations_matches_replaying_their_concatenation() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..40).map(|seq| line(seq % 3, seq)).collect();
        write(dir.path(), EVENTS_FILE, &lines[..25].concat());
        assert_eq!(
            rotate_now(dir.path(), 1),
            Rotation::Rotated { dropped: false }
        );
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
    /// every few kilobytes with no grace period. Each dropped generation is hard-linked first so the
    /// test can still see it: no line may tear, repeat, or fall out of its writer's order. A line a
    /// stalled writer could lose to a dropped generation is covered by the grace-period test.
    #[test]
    fn appends_racing_rotation_tear_no_line_and_keep_order() {
        const WRITERS: usize = 4;
        const MIN_LINES: usize = 400;
        const BATCH: usize = 50;
        const MIN_GENERATIONS: usize = 6;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let archive = root.join("archive");
        fs::create_dir(&archive).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + Duration::from_secs(60);
        let generations = Arc::new(AtomicUsize::new(0));
        let rotations = Arc::new(AtomicUsize::new(0));

        let rotator = {
            let (root, archive, done, generations, rotations) = (
                root.clone(),
                archive.clone(),
                done.clone(),
                generations.clone(),
                rotations.clone(),
            );
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    let generation = generations.load(Ordering::Relaxed);
                    let link = archive.join(generation.to_string());
                    let linked = fs::hard_link(root.join(EVENTS_ROTATED_FILE), &link).is_ok();
                    let rotation = rotate_with(&root, 4_000, Duration::ZERO).unwrap();
                    if matches!(rotation, Rotation::Rotated { .. }) {
                        rotations.fetch_add(1, Ordering::Relaxed);
                    }
                    if rotation == (Rotation::Rotated { dropped: true }) {
                        generations.store(generation + 1, Ordering::Relaxed);
                    } else if linked {
                        fs::remove_file(&link).unwrap();
                    }
                    std::thread::yield_now();
                }
            })
        };
        // Writers append in batches and wait for a rotation after each one, so the race is
        // exercised however fast the machine writes or however long the rotator is descheduled.
        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                let (root, generations, rotations) =
                    (root.clone(), generations.clone(), rotations.clone());
                std::thread::spawn(move || {
                    let mut seq = 0;
                    loop {
                        let before = rotations.load(Ordering::Relaxed);
                        for _ in 0..BATCH {
                            let mut file = open_append(&root.join(EVENTS_FILE)).unwrap();
                            file.write_all(line(writer, seq).as_bytes()).unwrap();
                            seq += 1;
                        }
                        if seq >= MIN_LINES
                            && generations.load(Ordering::Relaxed) >= MIN_GENERATIONS
                        {
                            return seq;
                        }
                        while rotations.load(Ordering::Relaxed) == before {
                            assert!(Instant::now() < deadline, "the rotator made no progress");
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        assert!(
                            Instant::now() < deadline,
                            "the rotator dropped too few generations in time"
                        );
                    }
                })
            })
            .collect();
        let results: Vec<_> = writers.into_iter().map(|w| w.join()).collect();
        done.store(true, Ordering::Relaxed);
        rotator.join().unwrap();
        let written: Vec<usize> = results.into_iter().map(|r| r.unwrap()).collect();
        let generations = generations.load(Ordering::Relaxed);
        assert!(
            generations >= MIN_GENERATIONS,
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
        for (writer, count) in written.into_iter().enumerate() {
            let expected: Vec<u64> = (0..count as u64).collect();
            assert_eq!(
                seen[&format!("w{writer}")],
                expected,
                "w{writer} kept every line in order"
            );
        }
    }
}
