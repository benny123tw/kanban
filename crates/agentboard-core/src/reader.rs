//! 讀 `events.jsonl`：整檔重播與增量 tailer（DESIGN §7.4）。
//!
//! M1 只做「輪詢式」tailer（呼叫端定時 `poll()`）。FSEvents／`notify` 監看留到
//! M2 的 app 再接，⚠️ 在 Linux box 上無法驗證 FSEvents。

use crate::schema::Event;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseOutcome {
    pub events: Vec<Event>,
    /// 壞掉、不是物件、或缺 session_id／事件名的行數。跳過，不 panic。
    pub bad_lines: u64,
}

/// 單行解析結果。
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Empty,
    Event(Box<Event>),
    Bad,
}

/// 解析一行：空白、事件、或壞行（壞 JSON、不是物件、缺 session_id／事件名）。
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

/// 讀整個檔；檔案不存在視為空。非 UTF-8 位元組以替代字元處理（該行多半會變壞行）。
pub fn read_events_file(path: &Path) -> io::Result<ParseOutcome> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(parse_events(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(ParseOutcome::default()),
        Err(e) => Err(e),
    }
}

/// 讀資料目錄下所有事件：先輪替檔再主檔。
pub fn read_all_events(dir: &Path) -> io::Result<ParseOutcome> {
    let mut out = read_events_file(&dir.join(crate::paths::EVENTS_ROTATED_FILE))?;
    let main = read_events_file(&dir.join(crate::paths::EVENTS_FILE))?;
    out.events.extend(main.events);
    out.bad_lines += main.bad_lines;
    Ok(out)
}

/// 增量讀取：記住 offset，最後一行沒換行先暫存，檔案變短就從頭讀。
#[derive(Debug)]
pub struct Tailer {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    bad_lines: u64,
}

impl Tailer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Tailer { path: path.into(), offset: 0, partial: Vec::new(), bad_lines: 0 }
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn bad_lines(&self) -> u64 {
        self.bad_lines
    }

    /// 讀到 EOF，回傳新的完整事件。
    pub fn poll(&mut self) -> io::Result<Vec<Event>> {
        let mut f = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let len = f.metadata()?.len();
        if len < self.offset {
            // 被輪替或截斷 → 從頭來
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
