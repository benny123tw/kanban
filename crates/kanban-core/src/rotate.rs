//! Rotation and archive expiry for the event log (DESIGN §7.1).

use std::fs::{self, Metadata};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::archive::{self, Archive};
use crate::error::BoardError;
use crate::lock::FileLock;
use crate::now_ms;
use crate::paths::{EVENTS_FILE, EVENTS_LOCK_FILE, EVENTS_ROTATED_FILE};

pub const ROTATE_BYTES: u64 = 10_000_000;

/// Lateness horizon for a hook that stamped an event before it appended.
pub const KEEP_ROTATED_FOR: Duration = Duration::from_secs(600);
const RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Maintenance {
    pub rotated: bool,
    pub expired: bool,
}

pub(crate) fn archive_expired(newest_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(newest_ms) > RETENTION_MS
}

/// Rotates a full log and expires old archives without waiting for `events.lock`.
pub fn rotate_events(dir: &Path, max_bytes: u64) -> Result<Maintenance, BoardError> {
    rotate_with(dir, max_bytes, KEEP_ROTATED_FOR, now_ms())
}

fn rotate_with(
    dir: &Path,
    max_bytes: u64,
    keep_for: Duration,
    now: u64,
) -> Result<Maintenance, BoardError> {
    if !reached(&dir.join(EVENTS_FILE), max_bytes)?
        && !archive::list(dir)?
            .first()
            .is_some_and(|archive| archive_expired(archive.newest_ms, now))
    {
        return Ok(Maintenance::default());
    }
    let Some(_lock) = FileLock::try_acquire(&dir.join(EVENTS_LOCK_FILE))? else {
        return Ok(Maintenance::default());
    };
    let archives = archive::list(dir)?;
    let rotation = rotate_locked(dir, max_bytes, keep_for, now, &archives);
    let archived = if matches!(rotation, Ok(true)) {
        archive::list(dir)?
    } else {
        archives
    };
    let expired = expire_archives(dir, &archived, now)?;
    Ok(Maintenance {
        rotated: rotation?,
        expired,
    })
}

fn expire_archives(dir: &Path, archives: &[Archive], now: u64) -> Result<bool, BoardError> {
    if !archives
        .first()
        .is_some_and(|archive| archive_expired(archive.newest_ms, now))
    {
        return Ok(false);
    }
    let rotated = dir.join(EVENTS_ROTATED_FILE);
    let source = match rotated_metadata(&rotated)? {
        Some(metadata) => archive::pending_source(&rotated, &metadata, archives)?,
        None => None,
    };
    let mut expired = false;
    for archive in archives {
        if archive.is_pending(source.as_ref()) || !archive_expired(archive.newest_ms, now) {
            break;
        }
        let path = dir.join(&archive.name);
        match fs::remove_file(&path) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(source) => return Err(BoardError::io(&path, source)),
        }
        expired = true;
    }
    Ok(expired)
}

fn rotated_metadata(path: &Path) -> Result<Option<Metadata>, BoardError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

fn rotate_locked(
    dir: &Path,
    max_bytes: u64,
    keep_for: Duration,
    now: u64,
    archives: &[Archive],
) -> Result<bool, BoardError> {
    let current = dir.join(EVENTS_FILE);
    if !reached(&current, max_bytes)? {
        return Ok(false);
    }
    let rotated = dir.join(EVENTS_ROTATED_FILE);
    if let Some(metadata) = rotated_metadata(&rotated)? {
        if changed_within(&metadata, keep_for) {
            return Ok(false);
        }
        if !metadata.is_file() {
            return Err(BoardError::io(
                &rotated,
                io::Error::new(io::ErrorKind::InvalidData, "not a regular log file"),
            ));
        }
        let cutoff = archive::cutoff(dir, now, KEEP_ROTATED_FOR.as_millis() as u64)?;
        let bytes = fs::read(&rotated).map_err(|source| BoardError::io(&rotated, source))?;
        archive::publish(dir, archives, &metadata, &bytes, cutoff, now)?;
    }
    fs::rename(&current, &rotated).map_err(|source| BoardError::io(&current, source))?;
    archive::sync_directory(dir)?;
    Ok(true)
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

    fn rotate_now(dir: &Path, max_bytes: u64) -> bool {
        rotate_with(dir, max_bytes, Duration::ZERO, 0)
            .unwrap()
            .rotated
    }

    #[test]
    fn a_log_under_the_limit_stays() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!rotate_now(dir.path(), 10));
        write(dir.path(), EVENTS_FILE, "short\n");
        assert!(!rotate_now(dir.path(), 10));
        assert_eq!(read(dir.path(), EVENTS_FILE).as_deref(), Some("short\n"));
        assert!(read(dir.path(), EVENTS_ROTATED_FILE).is_none());
    }

    #[test]
    fn rotation_replaces_the_older_generation() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), EVENTS_FILE, "first generation\n");
        assert!(rotate_now(dir.path(), 10));
        write(dir.path(), EVENTS_FILE, "second generation\n");

        assert!(rotate_now(dir.path(), 10));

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

        assert!(rotate_now(dir.path(), 10));
        write(dir.path(), EVENTS_FILE, "gen 2\n");
        let lock = FileLock::try_acquire(&dir.path().join(EVENTS_LOCK_FILE))
            .unwrap()
            .unwrap();
        assert!(!rotate_locked(dir.path(), 10, Duration::ZERO, 0, &[]).unwrap());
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

        assert!(!rotate_now(dir.path(), 10));
        assert!(started.elapsed() < Duration::from_secs(1));
        drop(lock);
        assert!(rotate_now(dir.path(), 10));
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

        assert!(rotate_now(dir.path(), 10));
        assert!(!lock.exists());
    }

    #[test]
    fn a_live_rotator_can_hold_the_lock_past_its_stale_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(EVENTS_LOCK_FILE);
        let guard = FileLock::try_acquire(&path).unwrap().unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        write(dir.path(), EVENTS_FILE, "a long enough line\n");
        assert!(!rotate_now(dir.path(), 10));
        drop(guard);
        assert!(rotate_now(dir.path(), 10));
    }

    /// A hook that opened `events.jsonl` just before a rotation still holds the renamed file.
    /// Until the grace period passes, the next rotation must not unlink it.
    #[test]
    fn a_recently_rotated_generation_is_kept_for_a_stalled_hook() {
        let dir = tempfile::tempdir().unwrap();
        let keep = Duration::from_millis(300);
        write(dir.path(), EVENTS_FILE, &line(0, 0));
        let mut stalled = open_append(&dir.path().join(EVENTS_FILE)).unwrap();
        let first = rotate_with(dir.path(), 10, keep, 0).unwrap().rotated;
        assert!(first);
        write(dir.path(), EVENTS_FILE, &line(1, 0));

        assert!(!rotate_with(dir.path(), 10, keep, 0).unwrap().rotated);
        stalled.write_all(line(0, 1).as_bytes()).unwrap();
        assert_eq!(
            stalled.metadata().unwrap().nlink(),
            1,
            "the stalled write is still on disk"
        );
        assert_eq!(
            read_all_events(dir.path()).unwrap().retained_events().len(),
            3
        );

        std::thread::sleep(keep);
        let later = rotate_with(dir.path(), 10, keep, 0).unwrap().rotated;
        assert!(later);
    }

    #[test]
    fn replaying_both_generations_matches_replaying_their_concatenation() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..40).map(|seq| line(seq % 3, seq)).collect();
        write(dir.path(), EVENTS_FILE, &lines[..25].concat());
        assert!(rotate_now(dir.path(), 1));
        let mut log = open_append(&dir.path().join(EVENTS_FILE)).unwrap();
        log.write_all(lines[25..].concat().as_bytes()).unwrap();

        let replayed = read_all_events(dir.path()).unwrap();
        let joined = parse_events(&lines.concat());
        assert_eq!(replayed.retained_events(), joined.events);
        assert_eq!(replayed.bad_lines, joined.bad_lines);
        assert_eq!(
            replayed.fold_sessions(),
            crate::session::fold_sessions(&joined.events)
        );
    }

    #[test]
    fn appends_racing_rotation_tear_no_line_and_keep_order() {
        const WRITERS: usize = 4;
        const MIN_LINES: usize = 400;
        const BATCH: usize = 50;
        const MIN_GENERATIONS: usize = 6;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let done = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + Duration::from_secs(60);
        let generations = Arc::new(AtomicUsize::new(0));
        let rotations = Arc::new(AtomicUsize::new(0));

        let rotator = {
            let (root, done, generations, rotations) = (
                root.clone(),
                done.clone(),
                generations.clone(),
                rotations.clone(),
            );
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    let replaces = root.join(EVENTS_ROTATED_FILE).is_file();
                    if rotate_with(&root, 4_000, Duration::from_millis(50), 0)
                        .unwrap()
                        .rotated
                    {
                        rotations.fetch_add(1, Ordering::Relaxed);
                        if replaces {
                            generations.fetch_add(1, Ordering::Relaxed);
                        }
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
                            "the rotator archived too few generations in time"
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
            "the rotator archived {generations} generations"
        );

        let parsed = read_all_events(&root).unwrap();
        assert_eq!(parsed.bad_lines, 0, "no torn line");
        let mut seen = BTreeMap::<String, Vec<u64>>::new();
        for event in parsed.retained_events() {
            seen.entry(event.session_id.clone())
                .or_default()
                .push(event.ts_ms);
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

#[cfg(test)]
#[path = "archive_tests.rs"]
mod archive_tests;
