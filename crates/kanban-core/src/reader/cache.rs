use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{
    event_log_fingerprint, generations_changed, parse_bytes, read_raw_bytes, read_raw_log,
    EventLogFingerprint, EventReplay, FileFingerprint, ATTEMPTS,
};
use crate::archive::Archive;
use crate::error::BoardError;
use crate::paths::{EVENTS_FILE, EVENTS_ROTATED_FILE};
use crate::schema::Event;
use crate::session::{Session, SessionFold};

/// How much of what was read from `events.jsonl` the next read compares again, to find a file rewritten in place.
const CHECKED_BYTES: usize = 4096;

/// The event logs as the live worker last read them, so that its next read parses and folds only what changed.
/// Committed archives never change, `events.1.jsonl` changes only when a stalled hook appends to it after a
/// rotation, and hooks only append to `events.jsonl`. Every read gives what [`super::read_all_events`] and a fold
/// would give.
#[derive(Debug, Default)]
pub struct EventLogCache {
    replay: EventReplay,
    archives: Vec<ReadArchive>,
    rotated: Option<ReadLog>,
    current: Option<ReadCurrent>,
    fold: SessionFold,
    /// How many leading events of `replay` are still the ones `fold` folded.
    unchanged: usize,
}

#[derive(Debug)]
struct ReadArchive {
    name: String,
    file: Option<FileFingerprint>,
    events: usize,
    source_rows: usize,
}

#[derive(Debug)]
struct ReadLog {
    file: Option<FileFingerprint>,
    events: usize,
    bad_lines: u64,
}

/// `events.jsonl` through its last newline. A hook can still be writing the line after it, so that line is parsed
/// again on each read until it ends.
#[derive(Debug)]
struct ReadCurrent {
    file: Option<FileFingerprint>,
    read: u64,
    read_end: Vec<u8>,
    events: usize,
    bad_lines: u64,
    unfinished_bad_lines: u64,
}

impl EventLogCache {
    /// The sessions and the count of bad event lines.
    pub(crate) fn read(&mut self, dir: &Path) -> Result<(Vec<Session>, u64), BoardError> {
        self.unchanged = self.replay.events.len();
        if let Err(error) = self.read_events(dir) {
            *self = Self::default();
            return Err(error);
        }
        let replay = &self.replay;
        if self.unchanged < self.fold.folded()
            || !self.fold.extend(&replay.events, |i| replay.position(i))
        {
            self.fold = SessionFold::default();
            self.fold.extend(&replay.events, |i| replay.position(i));
        }
        Ok((self.fold.sessions().to_vec(), replay.bad_lines))
    }

    fn read_events(&mut self, dir: &Path) -> Result<(), BoardError> {
        for _ in 0..ATTEMPTS {
            let before = event_log_fingerprint(dir)?;
            let read = self.update(dir, &before);
            if event_log_fingerprint(dir)?.same_generations(&before) {
                return read;
            }
        }
        Err(generations_changed(dir))
    }

    fn update(&mut self, dir: &Path, before: &EventLogFingerprint) -> Result<(), BoardError> {
        self.update_archives(dir, before);
        if self
            .rotated
            .as_ref()
            .is_none_or(|log| log.file != before.rotated)
        {
            self.drop_raw_logs();
            let parsed = read_raw_log(&dir.join(EVENTS_ROTATED_FILE), &before.rotated)?;
            self.rotated = Some(ReadLog {
                file: before.rotated.clone(),
                events: parsed.events.len(),
                bad_lines: parsed.bad_lines,
            });
            self.replay.events.extend(parsed.events);
        }
        self.update_current(&dir.join(EVENTS_FILE), &before.current)?;
        let rotated = self.rotated.as_ref().map_or(0, |log| log.bad_lines);
        let current = self
            .current
            .as_ref()
            .map_or(0, |log| log.bad_lines + log.unfinished_bad_lines);
        self.replay.bad_lines = rotated + current;
        Ok(())
    }

    /// Expiry removes the oldest archives and rotation adds newer ones. Any other change reads every archive again.
    fn update_archives(&mut self, dir: &Path, before: &EventLogFingerprint) {
        let committed: Vec<(&Archive, Option<FileFingerprint>)> = before
            .committed_archives()
            .map(|archive| {
                let file = FileFingerprint::read(&dir.join(&archive.name), &[]);
                (archive, file.ok().flatten())
            })
            .collect();
        let same = |read: &ReadArchive, (archive, file): &(&Archive, Option<FileFingerprint>)| {
            read.name == archive.name && read.file == *file
        };
        let expired = self
            .archives
            .iter()
            .take_while(|read| committed.first().is_none_or(|first| !same(read, first)))
            .count();
        let kept = &self.archives[expired..];
        if kept.len() > committed.len() || !kept.iter().zip(&committed).all(|(r, c)| same(r, c)) {
            *self = Self {
                fold: std::mem::take(&mut self.fold),
                ..Self::default()
            };
        } else if expired > 0 {
            self.expire(expired);
        }
        let kept = self.archives.len();
        if committed.len() == kept {
            return;
        }
        self.drop_raw_logs();
        for (archive, file) in committed.into_iter().skip(kept) {
            // An unreadable segment is skipped, as a full read skips it, and read again next time.
            let Ok(segment) = archive.read(dir) else {
                continue;
            };
            let (events, source_rows) = (segment.rows.len(), segment.source_rows);
            if self.replay.append_archive(segment).is_ok() {
                self.archives.push(ReadArchive {
                    name: archive.name.clone(),
                    file,
                    events,
                    source_rows,
                });
            }
        }
    }

    fn expire(&mut self, count: usize) {
        let expired: Vec<ReadArchive> = self.archives.drain(..count).collect();
        let events: usize = expired.iter().map(|archive| archive.events).sum();
        let rows: usize = expired.iter().map(|archive| archive.source_rows).sum();
        self.replay.events.drain(..events);
        self.replay.archived_positions.drain(..events);
        for (position, _) in &mut self.replay.archived_positions {
            *position -= rows;
        }
        self.replay.archived_rows -= rows;
        self.unchanged = 0;
    }

    fn drop_raw_logs(&mut self) {
        self.truncate(self.replay.archived_positions.len());
        self.rotated = None;
        self.current = None;
    }

    fn truncate(&mut self, events: usize) {
        self.replay.events.truncate(events);
        self.unchanged = self.unchanged.min(events);
    }

    fn update_current(
        &mut self,
        path: &Path,
        file: &Option<FileFingerprint>,
    ) -> Result<(), BoardError> {
        let start = self.replay.archived_positions.len()
            + self.rotated.as_ref().map_or(0, |log| log.events);
        let regular = !file.as_ref().is_some_and(|file| file.special);
        let same_file = |current: &ReadCurrent| FileFingerprint::same_file(&current.file, file);
        if let Some(mut current) = self.current.take().filter(|c| regular && same_file(c)) {
            self.truncate(start + current.events);
            if let Some(appended) = read_after(path, current.read, &current.read_end) {
                current.file = file.clone();
                current.append(&appended, &mut self.replay.events);
                self.current = Some(current);
                return Ok(());
            }
        }
        self.truncate(start);
        let bytes = read_raw_bytes(path, file)?;
        let mut current = ReadCurrent {
            file: file.clone(),
            read: 0,
            read_end: Vec::new(),
            events: 0,
            bad_lines: 0,
            unfinished_bad_lines: 0,
        };
        current.append(&bytes, &mut self.replay.events);
        self.current = Some(current);
        Ok(())
    }
}

impl ReadCurrent {
    /// `events` ends with this file's events from complete lines.
    fn append(&mut self, bytes: &[u8], events: &mut Vec<Event>) {
        let complete = bytes
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |newline| newline + 1);
        let (lines, unfinished) = bytes.split_at(complete);
        let parsed = parse_bytes(lines);
        self.events += parsed.events.len();
        self.bad_lines += parsed.bad_lines;
        self.read += complete as u64;
        self.read_end
            .extend_from_slice(&lines[lines.len().saturating_sub(CHECKED_BYTES)..]);
        let excess = self.read_end.len().saturating_sub(CHECKED_BYTES);
        self.read_end.drain(..excess);
        events.extend(parsed.events);

        let unfinished = parse_bytes(unfinished);
        self.unfinished_bad_lines = unfinished.bad_lines;
        events.extend(unfinished.events);
    }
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
        let (sessions, bad_lines) = cache.read(dir).unwrap();
        let full = read_all_events(dir).unwrap();
        assert_eq!(cache.replay, full);
        assert_eq!(sessions, full.fold_sessions());
        assert_eq!(bad_lines, full.bad_lines);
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
