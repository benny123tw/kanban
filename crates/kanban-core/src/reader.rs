use crate::{
    error::BoardError,
    paths::{EVENTS_FILE, EVENTS_ROTATED_FILE, TASKS_FILE},
    schema::Event,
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

/// Read every event in the data dir: the rotated file first, then the main file.
///
/// A rotation between the two reads would pair the dropped generation with the new, empty main
/// file and lose the generation that was just renamed, so the read is retried when either file
/// was replaced meanwhile. Rotations are at least `rotate::KEEP_ROTATED_FOR` apart, so the
/// second attempt already reads one consistent pair; the third is a margin.
pub fn read_all_events(dir: &Path) -> Result<ParseOutcome, BoardError> {
    read_all_events_with(dir, || {})
}

fn read_all_events_with(dir: &Path, mut between: impl FnMut()) -> Result<ParseOutcome, BoardError> {
    const ATTEMPTS: usize = 3;
    for attempt in 1.. {
        let before = event_log_fingerprint(dir)?;
        let mut out = read_events_file(&dir.join(EVENTS_ROTATED_FILE))?;
        between();
        let main = read_events_file(&dir.join(EVENTS_FILE))?;
        out.events.extend(main.events);
        out.bad_lines += main.bad_lines;
        if attempt == ATTEMPTS || event_log_fingerprint(dir)?.same_generations(&before) {
            return Ok(out);
        }
    }
    unreachable!()
}

/// Metadata for both paths in the event log. A missing file is distinct from an empty one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EventLogFingerprint {
    rotated: Option<FileFingerprint>,
    current: Option<FileFingerprint>,
}

impl EventLogFingerprint {
    /// Whether both paths still name the same files, however much was appended to them.
    fn same_generations(&self, other: &Self) -> bool {
        FileFingerprint::same_file(&self.rotated, &other.rotated)
            && FileFingerprint::same_file(&self.current, &other.current)
    }

    pub(crate) fn current_len(&self) -> u64 {
        self.current.as_ref().map_or(0, |file| file.len)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileFingerprint {
    len: u64,
    modified: Option<SystemTime>,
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

    fn read(path: &Path) -> Result<Option<Self>, BoardError> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(BoardError::io(path, error)),
        };
        Ok(Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }))
    }
}

pub(crate) fn event_log_fingerprint(dir: &Path) -> Result<EventLogFingerprint, BoardError> {
    Ok(EventLogFingerprint {
        rotated: FileFingerprint::read(&dir.join(EVENTS_ROTATED_FILE))?,
        current: FileFingerprint::read(&dir.join(EVENTS_FILE))?,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub struct LogFingerprint {
    events: EventLogFingerprint,
    tasks: Option<FileFingerprint>,
}

impl LogFingerprint {
    /// Bytes in `events.jsonl`, the file rotation watches.
    pub fn current_events_len(&self) -> u64 {
        self.events.current_len()
    }
}

pub fn log_fingerprint(dir: &Path) -> Result<LogFingerprint, BoardError> {
    Ok(LogFingerprint {
        events: event_log_fingerprint(dir)?,
        tasks: FileFingerprint::read(&dir.join(TASKS_FILE))?,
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
    fn a_rotation_between_the_two_reads_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let event = |sid: &str| {
            format!(r#"{{"v":1,"ts_ms":1,"agent":"claude","session_id":"{sid}","event":"Stop"}}"#)
                + "\n"
        };
        fs::write(dir.path().join(EVENTS_ROTATED_FILE), event("dropped")).unwrap();
        fs::write(dir.path().join(EVENTS_FILE), event("renamed")).unwrap();

        let mut rotations = 0;
        let parsed = read_all_events_with(dir.path(), || {
            if rotations == 0 {
                fs::rename(
                    dir.path().join(EVENTS_FILE),
                    dir.path().join(EVENTS_ROTATED_FILE),
                )
                .unwrap();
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
        assert_eq!(sessions, ["renamed", "newest"]);
        assert_eq!(rotations, 2);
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
        let event = r#"{"v":1,"ts_ms":1,"agent":"claude","event":"SessionStart","session_id":"s","cwd":"/w","detail":{"source":"startup"},"env":{"tmux_pane":"%1","term_program":"Apple_Terminal"},"start_source":"startup"}"#;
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
