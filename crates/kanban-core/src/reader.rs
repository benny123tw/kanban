//! Read `events.jsonl`: full-file replay and an incremental tailer (DESIGN §7.4).
//!
//! M1 only has a polling tailer (the caller calls `poll()` on a timer). FSEvents / `notify` watching is left for
//! the M2 app; ⚠️ FSEvents cannot be verified on the Linux box.

use crate::schema::Event;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseOutcome {
    pub events: Vec<Event>,
    /// Count of lines that are corrupt, not an object, or missing session_id / event name. Skipped; never panics.
    pub bad_lines: u64,
}

/// Result of parsing one line.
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
pub fn read_events_file(path: &Path) -> io::Result<ParseOutcome> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(parse_events(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(ParseOutcome::default()),
        Err(e) => Err(e),
    }
}

/// Read every event in the data dir: the rotated file first, then the main file.
pub fn read_all_events(dir: &Path) -> io::Result<ParseOutcome> {
    let mut out = read_events_file(&dir.join(crate::paths::EVENTS_ROTATED_FILE))?;
    let main = read_events_file(&dir.join(crate::paths::EVENTS_FILE))?;
    out.events.extend(main.events);
    out.bad_lines += main.bad_lines;
    Ok(out)
}

/// Incremental read: remember the offset, buffer a trailing partial line, rewind if the file shrinks.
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
    pub fn poll(&mut self) -> io::Result<Vec<Event>> {
        let mut f = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let len = f.metadata()?.len();
        if len < self.offset {
            // Rotated or truncated → start over
            self.offset = 0;
            self.partial.clear();
        }
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        self.offset += buf.len() as u64;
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
