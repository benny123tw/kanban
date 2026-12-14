use crate::{
    archive::{self, Archive, Segment, Source},
    error::BoardError,
    paths::{EVENTS_FILE, EVENTS_ROTATED_FILE, TASKS_FILE},
    schema::Event,
    session::{self, Session},
};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseOutcome {
    pub events: Vec<Event>,
    /// Count of lines that are corrupt, not an object, or missing session_id / event name. Skipped; never panics.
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
        session::fold_with_positions(&self.events, |index| {
            self.archived_positions
                .get(index)
                .copied()
                .unwrap_or_else(|| {
                    (
                        self.archived_rows + index - self.archived_positions.len(),
                        0,
                    )
                })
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

/// Parse one line: empty, an event, or a bad line (bad JSON, not an object, missing session_id / event name).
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

/// Read the whole file; missing file is empty. Non-UTF-8 bytes become replacement chars (that line usually becomes bad).
pub fn read_events_file(path: &Path) -> Result<ParseOutcome, BoardError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(parse_events(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(ParseOutcome::default()),
        Err(source) => Err(BoardError::io(path, source)),
    }
}

pub fn read_all_events(dir: &Path) -> Result<EventReplay, BoardError> {
    read_all_events_with(dir, || {})
}

fn read_all_events_with(dir: &Path, between: impl FnMut()) -> Result<EventReplay, BoardError> {
    let read = read_event_logs_with(dir, between)?;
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
    read_event_logs_with(dir, || {})
}

fn read_event_logs_with(dir: &Path, mut between: impl FnMut()) -> Result<EventLogRead, BoardError> {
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
        match read_raw_log(&dir.join(EVENTS_FILE), &before.current) {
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
    if file.as_ref().is_some_and(|file| file.special) {
        return Err(BoardError::io(
            path,
            io::Error::new(io::ErrorKind::InvalidData, "not a regular log file"),
        ));
    }
    read_events_file(path)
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
}

#[derive(Debug, PartialEq, Eq)]
struct FileFingerprint {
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

    fn read(path: &Path, archives: &[Archive]) -> Result<Option<Self>, BoardError> {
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
    /// Bytes in `events.jsonl`, the file rotation watches.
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
    let archive_files = events
        .committed_archives()
        .map(|archive| {
            FileFingerprint::read(&dir.join(&archive.name), &[])
                .ok()
                .flatten()
        })
        .collect();
    Ok(LogFingerprint {
        events,
        archive_files,
        tasks: FileFingerprint::read(&dir.join(TASKS_FILE), &[])?,
    })
}

#[derive(Debug)]
pub struct Tailer {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    bad_lines: u64,
}

impl Tailer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Tailer {
            path: path.into(),
            offset: 0,
            partial: Vec::new(),
            bad_lines: 0,
        }
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn bad_lines(&self) -> u64 {
        self.bad_lines
    }

    /// Read to EOF and return newly completed events.
    pub fn poll(&mut self) -> Result<Vec<Event>, BoardError> {
        let io_error = |source| BoardError::io(&self.path, source);
        let mut f = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(io_error(source)),
        };
        let rewind = f.metadata().map_err(io_error)?.len() < self.offset;
        let offset = if rewind { 0 } else { self.offset };
        f.seek(SeekFrom::Start(offset)).map_err(io_error)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(io_error)?;
        if rewind {
            self.partial.clear();
        }
        self.offset = offset + buf.len() as u64;
        self.partial.extend_from_slice(&buf);

        let mut events = Vec::new();
        let last_nl = match self.partial.iter().rposition(|b| *b == b'\n') {
            Some(i) => i,
            None => return Ok(events),
        };
        let complete: Vec<u8> = self.partial.drain(..=last_nl).collect();
        let text = String::from_utf8_lossy(&complete);
        let parsed = parse_events(&text);
        self.bad_lines += parsed.bad_lines;
        events.extend(parsed.events);
        Ok(events)
    }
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

            let error = Tailer::new(&path).poll().unwrap_err();
            assert!(matches!(error, BoardError::Io { path: actual, .. } if actual == path));
            std::fs::remove_dir(path).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn tailer_keeps_its_progress_after_a_failed_rewind() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(EVENTS_FILE);
        let parked = dir.path().join("parked.jsonl");
        std::fs::create_dir(&path).unwrap();
        let directory_len = std::fs::metadata(&path).unwrap().len() as usize;
        std::fs::remove_dir(&path).unwrap();

        let first = r#"{"session_id":"first","event":"SessionStart"}"#;
        let second = r#"{"session_id":"second","event":"Stop"}"#;
        // A smaller directory opens on Unix and triggers a rewind before the read fails.
        let initial = format!("{first}\n{}{}", " ".repeat(directory_len), &second[..10]);
        std::fs::write(&path, &initial).unwrap();
        let mut tailer = Tailer::new(&path);
        assert_eq!(tailer.poll().unwrap()[0].session_id, "first");

        std::fs::rename(&path, &parked).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() < tailer.offset());
        assert!(tailer.poll().is_err());
        assert_eq!(tailer.offset(), initial.len() as u64);

        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(parked, &path).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(file, "{}", &second[10..]).unwrap();

        let events = tailer.poll().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].session_id, "second");
        assert_eq!(tailer.bad_lines(), 0);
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
