use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{
    event_log_fingerprint, parse_bytes, read_event_logs_with, read_raw_bytes, EventLogFingerprint,
    EventLogRead, FileFingerprint,
};
use crate::error::BoardError;
use crate::paths::EVENTS_FILE;
use crate::schema::Event;
use crate::session::{CodexRollouts, Keep, Positioned, Session, SessionFold};

/// How much of what was read from `events.jsonl` the next read compares again, to find a file rewritten in place.
const CHECKED_BYTES: usize = 4096;
/// A Git line arrives after the session's next events when its lookup takes longer than they do, and a hook's lookup
/// ends within seconds.
const KEEP: Keep = Keep {
    events: 64,
    idle_ms: 10 * 60 * 1000,
};

/// The sessions of the event logs as the live worker last read them, so that its next read parses and folds only
/// the lines appended to `events.jsonl` since. Every read gives what [`super::read_all_events`] and a fold give. It
/// also keeps what the Codex rollouts confirmed, for [`crate::Kanban::read_board_logs_with`].
#[derive(Debug, Default)]
pub struct EventLogCache {
    folded: Option<Folded>,
    pub(crate) rollouts: CodexRollouts,
    #[cfg(test)]
    full_reads: usize,
}

#[derive(Debug)]
struct Folded {
    logs: EventLogFingerprint,
    archive_files: Vec<Option<FileFingerprint>>,
    /// `events.jsonl` through its last newline. A hook can still be writing the line after it, so that line is parsed
    /// again on each read until it ends.
    read: u64,
    read_end: Vec<u8>,
    next_row: usize,
    bad_lines: u64,
    fold: SessionFold,
}

#[derive(Default)]
struct CurrentRead {
    read: u64,
    read_end: Vec<u8>,
    unfinished_events: usize,
    unfinished_bad_lines: u64,
}

impl EventLogCache {
    /// The sessions and the count of bad event lines.
    pub(crate) fn read(&mut self, dir: &Path) -> Result<(Vec<Session>, u64), BoardError> {
        if let Some(read) = self
            .folded
            .as_mut()
            .and_then(|folded| folded.read_appended(dir))
        {
            return Ok(read);
        }
        self.folded = None;
        #[cfg(test)]
        {
            self.full_reads += 1;
        }
        self.read_in_full(dir)
    }

    fn read_in_full(&mut self, dir: &Path) -> Result<(Vec<Session>, u64), BoardError> {
        let listed = event_log_fingerprint(dir).ok();
        let archive_files = listed.as_ref().map(|logs| logs.archive_files(dir));
        let mut current = CurrentRead::default();
        let read = read_event_logs_with(
            dir,
            || {},
            |path, file| {
                let bytes = read_raw_bytes(path, file)?;
                let (lines, unfinished) = split_lines(&bytes);
                let mut parsed = parse_bytes(lines);
                let unfinished = parse_bytes(unfinished);
                current = CurrentRead {
                    read: lines.len() as u64,
                    read_end: checked_end(lines).to_vec(),
                    unfinished_events: unfinished.events.len(),
                    unfinished_bad_lines: unfinished.bad_lines,
                };
                parsed.events.extend(unfinished.events);
                parsed.bad_lines += unfinished.bad_lines;
                Ok(parsed)
            },
        )?;
        let EventLogRead {
            replay,
            fingerprint,
            raw_errors,
            archive_errors,
        } = read;
        if let Some(error) = raw_errors.into_iter().next() {
            return Err(error);
        }
        let complete = replay.events.len() - current.unfinished_events;
        let fold = SessionFold::new(&replay.events[..complete], |i| replay.position(i), KEEP);
        let sessions = match current.unfinished_events {
            0 => fold.sessions().to_vec(),
            _ => replay.fold_sessions(),
        };
        let archive_files = archive_files
            .filter(|_| archive_errors.is_empty())
            .filter(|_| listed.is_some_and(|listed| listed.archives == fingerprint.archives));
        if let Some(archive_files) = archive_files {
            self.folded = Some(Folded {
                logs: fingerprint,
                archive_files,
                read: current.read,
                read_end: current.read_end,
                next_row: replay.position(complete).0,
                bad_lines: replay.bad_lines - current.unfinished_bad_lines,
                fold,
            });
        }
        Ok((sessions, replay.bad_lines))
    }
}

impl Folded {
    /// None when the logs have to be read in full.
    fn read_appended(&mut self, dir: &Path) -> Option<(Vec<Session>, u64)> {
        let before = event_log_fingerprint(dir).ok()?;
        let current = before.current.as_ref();
        let same_current = match &self.logs.current {
            None => self.read == 0,
            Some(_) => FileFingerprint::same_file(&self.logs.current, &before.current),
        };
        if before.archives != self.logs.archives
            || before.rotated != self.logs.rotated
            || !same_current
            || current.is_some_and(|file| file.special)
            || before.archive_files(dir) != self.archive_files
        {
            return None;
        }
        let appended = match current {
            Some(_) => read_after(&dir.join(EVENTS_FILE), self.read, &self.read_end)?,
            None => Vec::new(),
        };
        if !event_log_fingerprint(dir).ok()?.same_generations(&before) {
            return None;
        }
        let (lines, unfinished) = split_lines(&appended);
        let parsed = parse_bytes(lines);
        let rows = parsed.events.len();
        if !self.fold.extend(positioned(parsed.events, self.next_row)) {
            return None;
        }
        self.logs = before;
        self.next_row += rows;
        self.bad_lines += parsed.bad_lines;
        self.read += lines.len() as u64;
        let mut read_end = std::mem::take(&mut self.read_end);
        read_end.extend_from_slice(checked_end(lines));
        self.read_end = checked_end(&read_end).to_vec();

        let unfinished = parse_bytes(unfinished);
        let sessions = match unfinished.events.is_empty() {
            true => self.fold.sessions().to_vec(),
            false => {
                let mut fold = self.fold.clone();
                if !fold.extend(positioned(unfinished.events, self.next_row)) {
                    return None;
                }
                fold.sessions().to_vec()
            }
        };
        Some((sessions, self.bad_lines + unfinished.bad_lines))
    }
}

fn positioned(events: Vec<Event>, first_row: usize) -> Vec<Positioned> {
    events
        .into_iter()
        .enumerate()
        .map(|(row, event)| Positioned {
            event,
            position: (first_row + row, 0),
        })
        .collect()
}

/// The complete lines, and the unfinished line after them.
fn split_lines(bytes: &[u8]) -> (&[u8], &[u8]) {
    let complete = bytes
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |newline| newline + 1);
    bytes.split_at(complete)
}

fn checked_end(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.len().saturating_sub(CHECKED_BYTES)..]
}

/// The bytes after the first `read`, or None when the bytes before them are no longer `read_end`.
fn read_after(path: &Path, read: u64, read_end: &[u8]) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(read - read_end.len() as u64))
        .ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    if !bytes.starts_with(read_end) {
        return None;
    }
    bytes.drain(..read_end.len());
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::paths::EVENTS_ROTATED_FILE;
    use crate::reader::read_all_events;
    use crate::rotate::rotate_with;
    use crate::schema::{to_line, Detail, GIT_INFO_EVENT};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::time::Duration;

    const NOW: u64 = 1_800_000_000_000;
    const DAY: u64 = 86_400_000;

    fn event(session: &str, name: &str, ts_ms: u64) -> String {
        to_line(&Event {
            v: 1,
            ts_ms,
            agent: "claude".into(),
            event: name.into(),
            session_id: session.into(),
            cwd: "/work".into(),
            ..Event::default()
        })
    }

    fn tool(session: &str, name: &str, ts_ms: u64, id: &str) -> String {
        to_line(&Event {
            v: 1,
            ts_ms,
            agent: "claude".into(),
            event: name.into(),
            session_id: session.into(),
            cwd: "/work".into(),
            detail: Detail {
                tool_name: Some("Bash".into()),
                tool_use_id: Some(id.into()),
                ..Detail::default()
            },
            ..Event::default()
        })
    }

    fn git(session: &str, for_event: &str, ts_ms: u64, branch: &str) -> String {
        to_line(&Event {
            v: 1,
            ts_ms,
            agent: "claude".into(),
            event: GIT_INFO_EVENT.into(),
            session_id: session.into(),
            cwd: "/work".into(),
            for_event: Some(for_event.into()),
            repo_id: Some("/work/.git".into()),
            worktree: Some("/work".into()),
            branch: Some(branch.into()),
            ..Event::default()
        })
    }

    fn turn(session: &str, ts_ms: u64) -> String {
        [
            event(session, "UserPromptSubmit", ts_ms),
            tool(
                session,
                "PreToolUse",
                ts_ms + 1,
                &format!("{session}{ts_ms}"),
            ),
            tool(
                session,
                "PostToolUse",
                ts_ms + 2,
                &format!("{session}{ts_ms}"),
            ),
            event(session, "Stop", ts_ms + 3),
        ]
        .concat()
    }

    fn append(path: &Path, text: &str) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    #[track_caller]
    fn assert_reads_as_in_full(cache: &mut EventLogCache, dir: &Path) {
        let read = cache.read(dir);
        let full = read_all_events(dir).map(|full| (full.fold_sessions(), full.bad_lines));
        assert_eq!(read.is_err(), full.is_err());
        assert_eq!(read.ok(), full.ok());
    }

    fn clear(session: &str, ts_ms: u64) -> String {
        to_line(&Event {
            v: 1,
            ts_ms,
            agent: "claude".into(),
            event: "SessionStart".into(),
            session_id: session.into(),
            cwd: "/work".into(),
            worktree: Some("/work".into()),
            detail: Detail {
                source: Some("clear".into()),
                ..Detail::default()
            },
            ..Event::default()
        })
    }

    #[test]
    fn a_late_event_folds_again_from_what_its_session_keeps() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        append(
            &log,
            &(event("a", "SessionStart", NOW)
                + &turn("a", NOW + 10)
                + &event("b", "SessionStart", NOW + 11)),
        );
        assert_reads_as_in_full(&mut cache, root);
        let read_in_full = cache.full_reads;

        let late = [
            // A prompt's Git line comes after the tools that its lookup outlasted.
            event("a", "UserPromptSubmit", NOW + 20) + &tool("a", "PreToolUse", NOW + 21, "t2"),
            git("a", "UserPromptSubmit", NOW + 20, "feature"),
            clear("a", NOW + 30) + &tool("a", "PreToolUse", NOW + 40, "t3"),
            event("a", "Notification", NOW + 35),
            git("a", "SessionStart", NOW + 30, "after-clear")
                + &tool("b", "PreToolUse", NOW + 41, "t4"),
            // Older than the start of session b, so the fold drops it.
            git("b", "UserPromptSubmit", NOW + 5, "dropped"),
        ];
        for text in late {
            append(&log, &text);
            assert_reads_as_in_full(&mut cache, root);
        }
        assert_eq!(cache.full_reads, read_in_full);

        let busy: String = (0..KEEP.events as u64)
            .map(|n| tool("a", "PostToolUse", NOW + 100 + n, &format!("u{n}")))
            .collect();
        append(&log, &busy);
        assert_reads_as_in_full(&mut cache, root);
        append(&log, &git("a", "UserPromptSubmit", NOW + 25, "too-late"));
        assert_reads_as_in_full(&mut cache, root);
        assert_eq!(cache.full_reads, read_in_full + 1);

        append(
            &log,
            &(event("c", "SessionStart", NOW + 500) + &turn("c", NOW + 501)),
        );
        assert_reads_as_in_full(&mut cache, root);
        // Moves the start of session c, which every later session has to follow.
        append(&log, &event("c", "UserPromptSubmit", NOW + 400));
        assert_reads_as_in_full(&mut cache, root);
        assert_eq!(cache.full_reads, read_in_full + 2);

        // Sessions idle this long keep nothing, after a full read too.
        let later = NOW + 1_000 + KEEP.idle_ms;
        append(&log, &event("d", "SessionStart", later));
        assert_reads_as_in_full(&mut cache, root);
        for (ts, branch) in [(NOW + 500, "idle"), (NOW + 502, "still idle")] {
            append(&log, &git("c", "SessionStart", ts, branch));
            assert_reads_as_in_full(&mut cache, root);
        }
        assert_eq!(cache.full_reads, read_in_full + 4);
        append(
            &log,
            &(tool("d", "PreToolUse", later + 2, "v") + &git("d", "SessionStart", later, "main")),
        );
        assert_reads_as_in_full(&mut cache, root);
        assert_eq!(cache.full_reads, read_in_full + 4);
    }

    #[test]
    fn a_late_event_after_a_rotation_folds_with_its_archived_place() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        append(
            &log,
            &(event("a", "SessionStart", NOW) + &clear("a", NOW + 1)),
        );
        for generation in 1..=3 {
            let ts = NOW + generation * DAY;
            assert!(rotate_with(root, 1, Duration::ZERO, ts).unwrap().rotated);
            append(&log, &(turn("a", ts) + &clear("a", ts + 10)));
        }
        assert_reads_as_in_full(&mut cache, root);
        let read_in_full = cache.full_reads;
        append(&log, &tool("a", "PreToolUse", NOW + 3 * DAY + 20, "t"));
        append(&log, &git("a", "SessionStart", NOW + 3 * DAY + 10, "late"));
        assert_reads_as_in_full(&mut cache, root);
        assert_eq!(cache.full_reads, read_in_full);
    }

    #[test]
    fn appended_events_read_and_fold_as_a_full_read_does() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        assert_reads_as_in_full(&mut cache, root);

        append(
            &log,
            &(event("a", "SessionStart", NOW) + &turn("a", NOW + 10)),
        );
        assert_reads_as_in_full(&mut cache, root);
        let appends = [
            tool("a", "PreToolUse", NOW + 20, "t1"),
            event("b", "SessionStart", NOW + 21) + &git("b", "SessionStart", NOW + 21, "main"),
            // Older than what session a already folded.
            event("a", "Notification", NOW + 15),
            tool("a", "PostToolUse", NOW + 22, "t1") + &turn("b", NOW + 30),
            // Session c starts before its Git line, which a full fold then records.
            git("c", "Stop", NOW + 50, "feature"),
            event("c", "SessionStart", NOW + 40),
            // Session d starts before session c did.
            event("d", "SessionStart", NOW + 35),
            turn("c", NOW + 60) + &turn("d", NOW + 60),
        ];
        for text in appends {
            append(&log, &text);
            assert_reads_as_in_full(&mut cache, root);
        }
    }

    #[test]
    fn an_unfinished_last_line_reads_as_in_a_full_read_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        append(&log, &event("a", "SessionStart", NOW));
        assert_reads_as_in_full(&mut cache, root);

        let line = turn("a", NOW + 10);
        let (start, rest) = line.split_at(30);
        let ended = event("a", "UserPromptSubmit", NOW + 20);
        for text in [
            start,
            rest,
            "not json\n",
            ended.trim_end(),
            "\n",
            "  ",
            "\n",
        ] {
            append(&log, text);
            assert_reads_as_in_full(&mut cache, root);
        }
    }

    #[test]
    fn rotation_into_events_1_and_archives_reads_as_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        append(
            &log,
            &(event("long", "SessionStart", NOW) + &turn("long", NOW + 1)),
        );
        assert_reads_as_in_full(&mut cache, root);
        for generation in 1..=4 {
            let ts = NOW + generation * DAY;
            assert!(rotate_with(root, 1, Duration::ZERO, ts).unwrap().rotated);
            assert_reads_as_in_full(&mut cache, root);
            let session = format!("s{generation}");
            append(
                &log,
                &(event(&session, "SessionStart", ts) + &turn("long", ts + 1)),
            );
            assert_reads_as_in_full(&mut cache, root);
            // A hook that opened the log before the rotation writes into the rotated file.
            append(&root.join(EVENTS_ROTATED_FILE), &turn(&session, ts + 100));
            assert_reads_as_in_full(&mut cache, root);
        }
        assert_eq!(archive::list(root).unwrap().len(), 3);
    }

    #[test]
    fn expired_archives_read_as_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        for generation in 0..5 {
            let ts = NOW + generation * 7 * DAY;
            let session = format!("s{generation}");
            append(
                &log,
                &(event(&session, "SessionStart", ts) + &turn("long", ts + 1)),
            );
            assert_reads_as_in_full(&mut cache, root);
            if generation < 4 {
                assert!(
                    rotate_with(root, 1, Duration::ZERO, ts + 1_000)
                        .unwrap()
                        .rotated
                );
            }
        }
        assert_eq!(archive::list(root).unwrap().len(), 3);
        assert_reads_as_in_full(&mut cache, root);

        let expire = |now: u64| rotate_with(root, u64::MAX, Duration::ZERO, now).unwrap();
        assert!(expire(NOW + 35 * DAY).expired);
        assert_eq!(archive::list(root).unwrap().len(), 2);
        assert_reads_as_in_full(&mut cache, root);
        append(&log, &turn("long", NOW + 41 * DAY));
        assert_reads_as_in_full(&mut cache, root);
        assert!(expire(NOW + 70 * DAY).expired);
        assert!(archive::list(root).unwrap().is_empty());
        assert_reads_as_in_full(&mut cache, root);
    }

    #[test]
    fn a_truncated_rewritten_or_replaced_log_reads_as_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        let lines: String = (0..20).map(|n| turn("a", NOW + n * 10)).collect();
        append(&log, &lines);
        assert_reads_as_in_full(&mut cache, root);

        let file = OpenOptions::new().write(true).open(&log).unwrap();
        file.set_len(lines.len() as u64 / 2).unwrap();
        assert_reads_as_in_full(&mut cache, root);
        append(&log, "\n");
        assert_reads_as_in_full(&mut cache, root);

        fs::write(
            &log,
            lines.replace("\"a\"", "\"b\"") + &turn("b", NOW + 500),
        )
        .unwrap();
        assert_reads_as_in_full(&mut cache, root);

        let last = turn("b", NOW + 600);
        append(&log, &last);
        assert_reads_as_in_full(&mut cache, root);
        let mut same_length = fs::read_to_string(&log).unwrap();
        same_length.truncate(same_length.len() - last.len());
        same_length += &last.replace("\"b\"", "\"c\"");
        fs::write(&log, &same_length).unwrap();
        append(&log, &turn("c", NOW + 700));
        assert_reads_as_in_full(&mut cache, root);

        let replacement = root.join("replacement.jsonl");
        fs::write(
            &replacement,
            same_length.replace("\"c\"", "\"d\"") + &turn("d", NOW + 800),
        )
        .unwrap();
        fs::rename(&replacement, &log).unwrap();
        assert_reads_as_in_full(&mut cache, root);
    }

    #[test]
    fn unreadable_logs_fail_or_are_skipped_as_in_a_full_read() {
        let dir = tempfile::tempdir().unwrap();
        let (root, log) = (dir.path(), dir.path().join(EVENTS_FILE));
        let mut cache = EventLogCache::default();
        append(
            &log,
            &(event("a", "SessionStart", NOW) + &turn("a", NOW + 1)),
        );
        assert!(
            rotate_with(root, 1, Duration::ZERO, NOW + DAY)
                .unwrap()
                .rotated
        );
        append(&log, &turn("a", NOW + DAY));
        assert!(
            rotate_with(root, 1, Duration::ZERO, NOW + 2 * DAY)
                .unwrap()
                .rotated
        );
        append(&log, &turn("a", NOW + 2 * DAY));
        assert_reads_as_in_full(&mut cache, root);

        let archive = root.join(&archive::list(root).unwrap()[0].name);
        fs::write(&archive, "1\n[0,0,garbage]\n").unwrap();
        assert_reads_as_in_full(&mut cache, root);
        // A full read tries the archive again each time.
        let read_in_full = cache.full_reads;
        append(&log, &turn("a", NOW + 2 * DAY + 10));
        assert_reads_as_in_full(&mut cache, root);
        assert_eq!(cache.full_reads, read_in_full + 1);

        fs::rename(&log, root.join("aside.jsonl")).unwrap();
        fs::create_dir(&log).unwrap();
        assert!(cache.read(root).is_err());
        assert!(read_all_events(root).is_err());
        fs::remove_dir(&log).unwrap();
        fs::rename(root.join("aside.jsonl"), &log).unwrap();
        append(&log, &turn("a", NOW + 3 * DAY));
        assert_reads_as_in_full(&mut cache, root);
    }
}
