use crate::{
    archive::{self, Archive, Segment, Source},
    error::BoardError,
    paths::{EVENTS_FILE, EVENTS_ROTATED_FILE, TASKS_FILE},
    schema::Event,
    session::{self, Session},
};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;

mod cache;
pub use cache::EventLogCache;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseOutcome {
    pub events: Vec<Event>,
    pub bad_lines: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventReplay {
    events: Vec<Event>,
    pub bad_lines: u64,
    archived_positions: Vec<(usize, u64)>,
    archived_rows: usize,
}

impl EventReplay {
    pub fn fold_sessions(&self) -> Vec<Session> {
        session::fold_with_positions(&self.events, |index| self.position(index))
    }

    fn position(&self, index: usize) -> (usize, u64) {
        self.archived_positions
            .get(index)
            .copied()
            .unwrap_or_else(|| {
                (
                    self.archived_rows + index - self.archived_positions.len(),
                    0,
                )
            })
    }

    fn append_archive(&mut self, segment: Segment) -> io::Result<()> {
        let total = self
            .archived_rows
            .checked_add(segment.source_rows)
            .filter(|&rows| rows <= isize::MAX as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "too many archive rows"))?;
        for (index, omitted, event) in segment.rows {
            self.archived_positions
                .push((self.archived_rows + index, omitted));
            self.events.push(event);
        }
        self.archived_rows = total;
        Ok(())
    }

    pub(crate) fn retained_events(&self) -> &[Event] {
        &self.events
    }

    fn append_raw(&mut self, parsed: ParseOutcome) {
        self.events.extend(parsed.events);
        self.bad_lines += parsed.bad_lines;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Empty,
    Event(Box<Event>),
    Bad,
}

pub fn parse_line(line: &str) -> Line {
    let t = line.trim();
    if t.is_empty() {
        return Line::Empty;
    }
    match serde_json::from_str::<Event>(t) {
        Ok(ev) if ev.is_usable() => Line::Event(Box::new(ev)),
        _ => Line::Bad,
    }
}

pub fn parse_events(text: &str) -> ParseOutcome {
    let mut out = ParseOutcome::default();
    for line in text.lines() {
        match parse_line(line) {
            Line::Event(ev) => out.events.push(*ev),
            Line::Empty => {}
            Line::Bad => out.bad_lines += 1,
        }
    }
    out
}

pub fn read_events_file(path: &Path) -> Result<ParseOutcome, BoardError> {
    Ok(parse_bytes(&read_log_bytes(path)?))
}

fn parse_bytes(bytes: &[u8]) -> ParseOutcome {
    parse_events(&String::from_utf8_lossy(bytes))
}

fn read_log_bytes(path: &Path) -> Result<Vec<u8>, BoardError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

pub fn read_all_events(dir: &Path) -> Result<EventReplay, BoardError> {
    read_all_events_with(dir, || {})
}

fn read_all_events_with(dir: &Path, between: impl FnMut()) -> Result<EventReplay, BoardError> {
    let read = read_event_logs_with(dir, between, read_raw_log)?;
    match read.raw_errors.into_iter().next() {
        Some(error) => Err(error),
        None => Ok(read.replay),
    }
}

pub(crate) struct EventLogRead {
    pub replay: EventReplay,
    pub fingerprint: EventLogFingerprint,
    pub raw_errors: Vec<BoardError>,
    pub archive_errors: Vec<BoardError>,
}

pub(crate) fn read_event_logs(dir: &Path) -> Result<EventLogRead, BoardError> {
    read_event_logs_with(dir, || {}, read_raw_log)
}

fn read_event_logs_with(
    dir: &Path,
    mut between: impl FnMut(),
    mut read_current: impl FnMut(&Path, &Option<FileFingerprint>) -> Result<ParseOutcome, BoardError>,
) -> Result<EventLogRead, BoardError> {
    const ATTEMPTS: usize = 3;
    for _ in 0..ATTEMPTS {
        let before = event_log_fingerprint(dir)?;
        let mut replay = EventReplay::default();
        let mut raw_errors = Vec::new();
        let mut archive_errors = Vec::new();
        for archive in before.committed_archives() {
            if let Err(error) = archive.read(dir).and_then(|segment| {
                replay
                    .append_archive(segment)
                    .map_err(|source| BoardError::io(dir.join(&archive.name), source))
            }) {
                archive_errors.push(error);
            }
        }
        match read_raw_log(&dir.join(EVENTS_ROTATED_FILE), &before.rotated) {
            Ok(parsed) => replay.append_raw(parsed),
            Err(error) => raw_errors.push(error),
        }
        between();
        match read_current(&dir.join(EVENTS_FILE), &before.current) {
            Ok(parsed) => replay.append_raw(parsed),
            Err(error) => raw_errors.push(error),
        }
        if event_log_fingerprint(dir)?.same_generations(&before) {
            return Ok(EventLogRead {
                replay,
                fingerprint: before,
                raw_errors,
                archive_errors,
            });
        }
    }
    Err(BoardError::io(
        dir,
        io::Error::new(
            io::ErrorKind::Interrupted,
            "event log generations changed during replay",
        ),
    ))
}

fn read_raw_log(path: &Path, file: &Option<FileFingerprint>) -> Result<ParseOutcome, BoardError> {
    Ok(parse_bytes(&read_raw_bytes(path, file)?))
}

fn read_raw_bytes(path: &Path, file: &Option<FileFingerprint>) -> Result<Vec<u8>, BoardError> {
    if file.as_ref().is_some_and(|file| file.special) {
        return Err(BoardError::io(
            path,
            io::Error::new(io::ErrorKind::InvalidData, "not a regular log file"),
        ));
    }
    read_log_bytes(path)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EventLogFingerprint {
    archives: Vec<Archive>,
    rotated: Option<FileFingerprint>,
    current: Option<FileFingerprint>,
}

impl EventLogFingerprint {
    fn same_generations(&self, other: &Self) -> bool {
        self.archives == other.archives
            && self.committed_archives().eq(other.committed_archives())
            && FileFingerprint::same_file(&self.rotated, &other.rotated)
            && FileFingerprint::same_file(&self.current, &other.current)
    }

    pub(crate) fn committed_archives(&self) -> impl Iterator<Item = &Archive> {
        self.archives
            .iter()
            .filter(|archive| !archive.is_pending(self.pending_source()))
    }

    fn pending_source(&self) -> Option<&Source> {
        self.rotated.as_ref().and_then(|file| file.source.as_ref())
    }

    pub(crate) fn current_len(&self) -> u64 {
        self.current.as_ref().map_or(0, |file| file.len)
    }

    fn archive_files(&self, dir: &Path) -> Vec<Option<FileFingerprint>> {
        self.committed_archives()
            .map(|archive| {
                FileFingerprint::read(&dir.join(&archive.name), &[])
                    .ok()
                    .flatten()
            })
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FileFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    special: bool,
    source: Option<Source>,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
}

impl FileFingerprint {
    #[cfg(unix)]
    fn same_file(left: &Option<Self>, right: &Option<Self>) -> bool {
        left.as_ref().map(|file| file.identity) == right.as_ref().map(|file| file.identity)
    }

    #[cfg(not(unix))]
    fn same_file(left: &Option<Self>, right: &Option<Self>) -> bool {
        left.is_some() == right.is_some()
    }

    pub(crate) fn read(path: &Path, archives: &[Archive]) -> Result<Option<Self>, BoardError> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(BoardError::io(path, error)),
        };
        Ok(Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            special: !metadata.is_file() && !metadata.is_dir(),
            source: archive::pending_source(path, &metadata, archives)?,
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }))
    }
}

pub(crate) fn event_log_fingerprint(dir: &Path) -> Result<EventLogFingerprint, BoardError> {
    let archives = archive::list(dir)?;
    Ok(EventLogFingerprint {
        rotated: FileFingerprint::read(&dir.join(EVENTS_ROTATED_FILE), &archives)?,
        current: FileFingerprint::read(&dir.join(EVENTS_FILE), &[])?,
        archives,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub struct LogFingerprint {
    events: EventLogFingerprint,
    archive_files: Vec<Option<FileFingerprint>>,
    tasks: Option<FileFingerprint>,
}

impl LogFingerprint {
    pub fn current_events_len(&self) -> u64 {
        self.events.current_len()
    }

    pub fn has_expired_archives(&self, now_ms: u64) -> bool {
        self.events.archives.first().is_some_and(|archive| {
            !archive.is_pending(self.events.pending_source())
                && crate::rotate::archive_expired(archive.newest_ms, now_ms)
        })
    }

    pub fn lost_archives_since(&self, previous: &Self) -> bool {
        previous
            .events
            .committed_archives()
            .any(|old| !self.events.archives.contains(old))
    }
}

pub fn log_fingerprint(dir: &Path) -> Result<LogFingerprint, BoardError> {
    let events = event_log_fingerprint(dir)?;
    let archive_files = events.archive_files(dir);
    Ok(LogFingerprint {
        events,
        archive_files,
        tasks: FileFingerprint::read(&dir.join(TASKS_FILE), &[])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{EVENTS_FILE, EVENTS_ROTATED_FILE};
    use std::error::Error;

    #[test]
    fn archive_publication_and_rotation_during_replay_are_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let event = |sid: &str| {
            format!(r#"{{"v":1,"ts_ms":1,"agent":"claude","session_id":"{sid}","event":"Stop"}}"#)
                + "\n"
        };
        let rotated = dir.path().join(EVENTS_ROTATED_FILE);
        fs::write(&rotated, event("archived")).unwrap();
        fs::write(dir.path().join(EVENTS_FILE), event("renamed")).unwrap();

        let mut rotations = 0;
        let parsed = read_all_events_with(dir.path(), || {
            if rotations == 0 {
                let metadata = fs::metadata(&rotated).unwrap();
                archive::publish(
                    dir.path(),
                    &[],
                    &metadata,
                    event("archived").as_bytes(),
                    0,
                    1,
                )
                .unwrap();
                fs::rename(dir.path().join(EVENTS_FILE), &rotated).unwrap();
                fs::write(dir.path().join(EVENTS_FILE), event("newest")).unwrap();
            }
            rotations += 1;
        })
        .unwrap();

        let sessions: Vec<_> = parsed
            .events
            .iter()
            .map(|e| e.session_id.as_str())
            .collect();
        assert_eq!(sessions, ["archived", "renamed", "newest"]);
        assert_eq!(rotations, 2);
    }

    #[test]
    fn an_archive_expiring_during_replay_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let events = r#"{"session_id":"expired","event":"Stop"}"#;
        let source = root.join("removed.jsonl");
        fs::write(&source, events).unwrap();
        archive::publish(
            root,
            &[],
            &fs::metadata(source).unwrap(),
            events.as_bytes(),
            0,
            0,
        )
        .unwrap();
        let archive = root.join(&archive::list(root).unwrap()[0].name);
        let mut reads = 0;
        let parsed = read_all_events_with(root, || {
            if reads == 0 {
                fs::remove_file(&archive).unwrap();
            }
            reads += 1;
        })
        .unwrap();
        assert!(parsed.events.is_empty());
        assert_eq!(reads, 2);
    }

    #[test]
    fn event_log_errors_expose_the_path_and_original_io_error() {
        let dir = tempfile::tempdir().unwrap();
        for filename in [EVENTS_FILE, EVENTS_ROTATED_FILE] {
            let path = dir.path().join(filename);
            std::fs::create_dir(&path).unwrap();
            let original = std::fs::read(&path).unwrap_err();
            let error = read_all_events(dir.path()).unwrap_err();
            let source = error.source().unwrap().downcast_ref::<io::Error>().unwrap();

            assert_eq!(source.kind(), original.kind());
            assert_eq!(source.raw_os_error(), original.raw_os_error());
            assert!(error.to_string().contains(&*path.to_string_lossy()));
            assert!(matches!(error, BoardError::Io { path: actual, .. } if actual == path));
            std::fs::remove_dir(path).unwrap();
        }
    }

    #[test]
    fn old_lines_with_removed_keys_still_load() {
        let event = r#"{"v":1,"ts_ms":1,"agent":"claude","event":"SessionStart","session_id":"s","cwd":"/w","detail":{"source":"startup","permission_mode":"default","model":"gpt-5"},"env":{"tmux_pane":"%1","term_program":"Apple_Terminal"},"start_source":"startup"}"#;
        let Line::Event(ev) = parse_line(event) else {
            panic!("old event line did not load");
        };
        assert_eq!(ev.session_id, "s");
        assert_eq!(ev.env.tmux_pane.as_deref(), Some("%1"));
        assert_eq!(ev.detail.source.as_deref(), Some("startup"));

        let tasks = r#"{"v":1,"ts_ms":1,"op":"create","task":"KAN-1","text":"kept","by":"user","created_by":"user"}"#;
        let (ops, bad) = crate::task::parse_task_ops(tasks);
        assert_eq!(bad, 0);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].task.as_deref(), Some("KAN-1"));
        assert_eq!(ops[0].by.as_deref(), Some("user"));
        assert_eq!(ops[0].text.as_deref(), Some("kept"));
    }
}
