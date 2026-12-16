use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::error::BoardError;
use crate::reader::{self, Line};
use crate::schema::Event;
use crate::session::{compact_after_prompt, compact_prefix};

pub const PREFIX: &str = "events.archive-";
pub(crate) const TEMP_FILE: &str = ".events.archive.tmp";
const SUFFIX: &str = ".jsonl";
const SAMPLE_BYTES: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Archive {
    pub name: String,
    sequence: u64,
    pub newest_ms: u64,
    source: Source,
}

impl Archive {
    fn from_name(name: &str) -> Option<Self> {
        let fields = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
        let mut fields = fields.splitn(3, '-');
        let sequence = fields.next()?;
        let newest = fields.next()?;
        let source = fields.next()?;
        if sequence.len() != 20 || newest.len() != 20 {
            return None;
        }
        Some(Self {
            name: name.to_owned(),
            sequence: sequence.parse().ok()?,
            newest_ms: newest.parse().ok()?,
            source: Source::parse(source)?,
        })
    }

    pub(crate) fn is_pending(&self, rotated_source: Option<&Source>) -> bool {
        rotated_source == Some(&self.source)
    }

    pub(crate) fn read(&self, dir: &Path) -> Result<Segment, BoardError> {
        let path = dir.join(&self.name);
        read_segment(&path, self.source.len).map_err(|source| BoardError::io(path, source))
    }
}

pub fn is_archive_name(name: &OsStr) -> bool {
    name.to_str().and_then(Archive::from_name).is_some()
}

pub(crate) fn list(dir: &Path) -> Result<Vec<Archive>, BoardError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(BoardError::io(dir, source)),
    };
    let mut archives = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| BoardError::io(dir, source))?;
        if let Some(archive) = entry.file_name().to_str().and_then(Archive::from_name) {
            archives.push(archive);
        }
    }
    archives.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    Ok(archives)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    inode: u64,
    birth_ns: u128,
}

impl FileIdentity {
    fn of(metadata: &Metadata) -> Self {
        Self {
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(not(unix))]
            inode: 0,
            birth_ns: metadata
                .created()
                .ok()
                .and_then(|created| created.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |elapsed| elapsed.as_nanos()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Source {
    file: FileIdentity,
    len: u64,
    hash: u128,
}

impl Source {
    fn parse(fields: &str) -> Option<Self> {
        let mut fields = fields.split('-');
        let inode = u64::from_str_radix(fields.next()?, 16).ok()?;
        let birth_ns = u128::from_str_radix(fields.next()?, 16).ok()?;
        let len = u64::from_str_radix(fields.next()?, 16).ok()?;
        let hash = fields.next()?;
        if hash.len() != 32 || fields.next().is_some() {
            return None;
        }
        Some(Self {
            file: FileIdentity { inode, birth_ns },
            len,
            hash: u128::from_str_radix(hash, 16).ok()?,
        })
    }

    fn encode(&self) -> String {
        format!(
            "{:x}-{:x}-{:x}-{:032x}",
            self.file.inode, self.file.birth_ns, self.len, self.hash,
        )
    }

    fn of(file: FileIdentity, bytes: &[u8]) -> Self {
        Self {
            file,
            len: bytes.len() as u64,
            hash: hash_prefix(bytes),
        }
    }

    fn matches(&self, file: FileIdentity, len: u64) -> bool {
        self.file == file && self.len <= len
    }
}

fn sample_hash(first: &[u8], last: &[u8]) -> u128 {
    let hash = Sha256::new()
        .chain_update(first)
        .chain_update(last)
        .finalize();
    u128::from_be_bytes(hash[..16].try_into().unwrap())
}

fn hash_prefix(bytes: &[u8]) -> u128 {
    let first = SAMPLE_BYTES.min(bytes.len());
    let last = first.max(bytes.len().saturating_sub(SAMPLE_BYTES));
    sample_hash(&bytes[..first], &bytes[last..])
}

pub(crate) fn pending_source(
    path: &Path,
    metadata: &Metadata,
    archives: &[Archive],
) -> Result<Option<Source>, BoardError> {
    let identity = FileIdentity::of(metadata);
    if !metadata.is_file()
        || !archives
            .iter()
            .any(|archive| archive.source.matches(identity, metadata.len()))
    {
        return Ok(None);
    }
    find_pending(path, archives).map_err(|error| BoardError::io(path, error))
}

fn find_pending(path: &Path, archives: &[Archive]) -> io::Result<Option<Source>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(None);
    }
    let identity = FileIdentity::of(&metadata);
    let mut first = [0; SAMPLE_BYTES];
    let mut last = [0; SAMPLE_BYTES];
    for archive in archives {
        let source = archive.source;
        if !source.matches(identity, metadata.len()) {
            continue;
        }
        let first_len = source.len.min(SAMPLE_BYTES as u64);
        let last_start = first_len.max(source.len.saturating_sub(SAMPLE_BYTES as u64));
        let last_len = (source.len - last_start) as usize;
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut first[..first_len as usize])?;
        file.seek(SeekFrom::Start(last_start))?;
        file.read_exact(&mut last[..last_len])?;
        if source.hash == sample_hash(&first[..first_len as usize], &last[..last_len]) {
            return Ok(Some(source));
        }
    }
    Ok(None)
}

pub(crate) type ArchiveRow = (usize, u64, Event);

pub(crate) struct Segment {
    pub source_rows: usize,
    pub rows: Vec<ArchiveRow>,
}

pub(crate) fn write_segment(
    file: File,
    lines: &[&str],
    retained: &[Option<u64>],
) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    writeln!(writer, "{}", lines.len())?;
    for (index, (line, omitted)) in lines.iter().zip(retained).enumerate() {
        if let Some(omitted) = omitted {
            writeln!(writer, "[{index},{omitted},{line}]")?;
        }
    }
    writer.flush()?;
    writer.get_ref().sync_all()
}

fn read_segment(path: &Path, source_bytes: u64) -> io::Result<Segment> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular archive file",
        ));
    }
    let mut lines = BufReader::new(File::open(path)?).lines();
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid event archive");
    let source_rows: usize = serde_json::from_str(&lines.next().ok_or_else(invalid)??)?;
    if source_rows == 0 || source_rows as u64 > source_bytes {
        return Err(invalid());
    }
    let mut rows: Vec<ArchiveRow> = Vec::new();
    let mut represented = 0u64;
    for line in lines {
        let line = line?;
        let payload = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
            .ok_or_else(invalid)?;
        let mut fields = payload.splitn(3, ',');
        let index = serde_json::from_str(fields.next().ok_or_else(invalid)?)?;
        let omitted = serde_json::from_str(fields.next().ok_or_else(invalid)?)?;
        // Deserialize the event at the same depth as a raw log line.
        let event: Event = serde_json::from_str(fields.next().ok_or_else(invalid)?)?;
        let row = (index, omitted, event);
        if row.0 >= source_rows
            || rows.last().is_some_and(|previous| previous.0 >= row.0)
            || !row.2.is_usable()
        {
            return Err(invalid());
        }
        represented = represented
            .checked_add(1)
            .and_then(|count| count.checked_add(row.1))
            .ok_or_else(invalid)?;
        rows.push(row);
    }
    if represented != source_rows as u64 {
        return Err(invalid());
    }
    Ok(Segment { source_rows, rows })
}

fn compact(
    events: &[Event],
    older_sessions: &HashMap<String, u64>,
    cutoff: u64,
) -> Vec<Option<u64>> {
    let mut sessions: HashMap<String, Vec<(usize, &Event)>> = HashMap::new();
    for (index, event) in events
        .iter()
        .enumerate()
        // Nothing but the session's Git record depends on a Git line, so each one stays and splits no run.
        .filter(|(_, event)| event.ts_ms < cutoff && !event.is_git_line())
    {
        sessions
            .entry(event.session_key())
            .or_default()
            .push((index, event));
    }
    let mut retained = vec![Some(0); events.len()];
    for (key, events) in &mut sessions {
        events.sort_by_key(|(_, event)| event.ts_ms);
        match older_sessions.get(key) {
            Some(&newest) => compact_after_prompt(events, newest, &mut retained),
            None => compact_prefix(events, &mut retained),
        }
    }
    retained
}

pub(crate) fn publish(
    dir: &Path,
    archives: &[Archive],
    metadata: &Metadata,
    bytes: &[u8],
    cutoff: u64,
    now_ms: u64,
) -> Result<(), BoardError> {
    let identity = FileIdentity::of(metadata);
    let pending = archives.iter().find(|archive| {
        let source = archive.source;
        source.matches(identity, bytes.len() as u64)
            && source.hash == hash_prefix(&bytes[..source.len as usize])
    });
    if let Some(archive) = pending {
        if archive.read(dir).is_ok() {
            return sync_directory(dir);
        }
    }
    let bytes = pending.map_or(bytes, |archive| &bytes[..archive.source.len as usize]);
    let source_text = String::from_utf8_lossy(bytes);
    let (lines, events): (Vec<_>, Vec<_>) = source_text
        .lines()
        .map(str::trim)
        .filter_map(|line| match reader::parse_line(line) {
            Line::Event(event) => Some((line, *event)),
            Line::Empty | Line::Bad => None,
        })
        .unzip();
    let Some(newest) = events.iter().map(|event| event.ts_ms).max() else {
        return Ok(());
    };
    let name = if let Some(archive) = pending {
        archive.name.clone()
    } else {
        let sequence = match archives.last() {
            None => 1,
            Some(archive) => archive
                .sequence
                .checked_add(1)
                .ok_or_else(|| BoardError::Invalid("event archive sequence exhausted".into()))?,
        };
        let newest = newest.min(now_ms);
        let source = Source::of(identity, bytes).encode();
        format!("{PREFIX}{sequence:020}-{newest:020}-{source}{SUFFIX}")
    };
    let path = dir.join(name);
    let temporary = dir.join(TEMP_FILE);
    match fs::remove_file(&temporary) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(source) => return Err(BoardError::io(&temporary, source)),
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|source| BoardError::io(&temporary, source))?;
    let retained = match older_sessions(dir, archives) {
        Ok(sessions) => compact(&events, &sessions, cutoff),
        Err(_) => vec![Some(0); events.len()],
    };
    write_segment(file, &lines, &retained).map_err(|source| BoardError::io(&temporary, source))?;
    fs::rename(&temporary, &path).map_err(|source| BoardError::io(&path, source))?;
    sync_directory(dir)
}

fn older_sessions(dir: &Path, archives: &[Archive]) -> Result<HashMap<String, u64>, BoardError> {
    let mut sessions = HashMap::<String, u64>::new();
    for archive in archives {
        for (_, _, event) in archive.read(dir)?.rows {
            let newest = sessions.entry(event.session_key()).or_default();
            *newest = (*newest).max(event.ts_ms);
        }
    }
    Ok(sessions)
}

pub(crate) fn sync_directory(dir: &Path) -> Result<(), BoardError> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| BoardError::io(dir, source))?;
    Ok(())
}

pub(crate) fn cutoff(dir: &Path, now_ms: u64, horizon_ms: u64) -> Result<u64, BoardError> {
    let current = reader::read_events_file(&dir.join(crate::paths::EVENTS_FILE))?;
    Ok(current
        .events
        .iter()
        .map(|event| event.ts_ms)
        .min()
        .unwrap_or(now_ms)
        .min(now_ms)
        .saturating_sub(horizon_ms))
}
