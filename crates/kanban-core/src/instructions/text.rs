//! Kanban's text for each agent and where it sits in the agent's file. This module works on bytes and never touches
//! the file system.

use std::ops::Range;
use std::path::Path;

use crate::hooks::Agent;

/// The workflow text that both agents get.
pub const TEMPLATE: &str = include_str!("template.md");
/// Raise this with every change to the template, so that an older `kan` leaves a newer text alone.
pub const TEMPLATE_REVISION: u32 = 3;

const BEGIN: &str = "<!-- kanban:begin -->";
const END: &str = "<!-- kanban:end -->";
const BOM: &[u8] = b"\xef\xbb\xbf";
const DIFF_CONTEXT: usize = 3;

/// `\r\n` when the first line of `bytes` ends in it, otherwise `\n`.
fn line_ending(bytes: &[u8]) -> &'static str {
    match bytes.iter().position(|&byte| byte == b'\n') {
        Some(end) if bytes[..end].ends_with(b"\r") => "\r\n",
        _ => "\n",
    }
}

fn render(agent: Agent, line_ending: &str) -> String {
    let text = match agent {
        Agent::Claude => TEMPLATE.to_owned(),
        Agent::Codex => format!("{BEGIN}\n{TEMPLATE}{END}"),
    };
    text.replace('\n', line_ending)
}

/// The current text with the line endings of the installed copy that it replaces.
pub(super) fn replacement(agent: Agent, installed: &[u8]) -> String {
    render(agent, line_ending(installed))
}

/// A rule file can have one final line break more or less, because copying and saving the text by hand can change that.
/// The program that adds one may not follow the line endings of the rest, so an extra one can be of either kind.
pub(super) fn is_current(agent: Agent, text: &[u8]) -> bool {
    let current = replacement(agent, text);
    let current = current.as_bytes();
    let adds = |line_break: &str, longer: &[u8], shorter: &[u8]| {
        longer.strip_suffix(line_break.as_bytes()) == Some(shorter)
    };
    text == current
        || agent == Agent::Claude
            && (adds(line_ending(text), current, text)
                || adds("\n", text, current)
                || adds("\r\n", text, current))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    Absent,
    /// The whole rule file, or the block from its begin marker to its end marker.
    Text(Range<usize>),
    /// The markers do not enclose exactly one block. The value says how.
    Ambiguous(&'static str),
}

pub(super) fn find(agent: Agent, file: &[u8]) -> Found {
    if agent == Agent::Claude {
        return Found::Text(0..file.len());
    }
    let begins = positions(file, BEGIN.as_bytes());
    let ends = positions(file, END.as_bytes());
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => Found::Absent,
        ([begin], [end]) if begin < end => Found::Text(*begin..end + END.len()),
        ([_], [_]) => Found::Ambiguous("an end marker before the begin marker"),
        ([_], []) => Found::Ambiguous("a begin marker without an end marker"),
        ([], [_]) => Found::Ambiguous("an end marker without a begin marker"),
        _ => Found::Ambiguous("more than one begin or end marker"),
    }
}

fn positions(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    bytes
        .windows(needle.len())
        .enumerate()
        .filter_map(|(index, window)| (window == needle).then_some(index))
        .collect()
}

pub(super) fn contains(bytes: &[u8], needle: &str) -> bool {
    !positions(bytes, needle.as_bytes()).is_empty()
}

/// New text for a file, with the bytes that set a block apart from the user's text around it.
pub(super) struct Insertion {
    pub(super) before: String,
    pub(super) text: String,
    pub(super) after: String,
}

impl Insertion {
    pub(super) fn new(agent: Agent, file: &[u8]) -> Self {
        let line_ending = line_ending(file);
        let (before, after) = match agent {
            Agent::Claude => (String::new(), String::new()),
            Agent::Codex => (separator_before(file, line_ending), line_ending.to_owned()),
        };
        Self {
            before,
            text: render(agent, line_ending),
            after,
        }
    }

    pub(super) fn append_to(&self, file: &[u8]) -> Vec<u8> {
        [
            file,
            self.before.as_bytes(),
            self.text.as_bytes(),
            self.after.as_bytes(),
        ]
        .concat()
    }
}

/// The line breaks that leave one blank line between `preceding` and a block after it.
fn separator_before(preceding: &[u8], line_ending: &str) -> String {
    let text = preceding.strip_prefix(BOM).unwrap_or(preceding);
    if text.is_empty() || text.ends_with(b"\n\n") || text.ends_with(b"\n\r\n") {
        String::new()
    } else if text.ends_with(b"\n") {
        line_ending.to_owned()
    } else {
        line_ending.repeat(2)
    }
}

/// `file` without the text at `range` and without the recorded separators that are still next to it.
pub(super) fn remove(file: &[u8], range: Range<usize>, before: &str, after: &str) -> Vec<u8> {
    let line_ending = line_ending(format!("{before}{after}").as_bytes());
    let outside = file.len() - range.len();
    let mut kept_before = &file[..range.start];
    let mut kept_after = &file[range.end..];
    if let Some(rest) = kept_before.strip_suffix(before.as_bytes()) {
        // The same bytes can also be the end of a line that the user added later.
        if separator_before(rest, line_ending) == before {
            kept_before = rest;
        }
    }
    if let Some(rest) = kept_after.strip_prefix(after.as_bytes()) {
        kept_after = rest;
    }
    // One of Kanban's own line breaks stays if two lines of the user's would otherwise become one.
    let removed_separator = kept_before.len() + kept_after.len() < outside;
    let joins_lines = !kept_before.is_empty()
        && !kept_before.ends_with(b"\n")
        && !kept_after.is_empty()
        && !kept_after.starts_with(b"\n")
        && !kept_after.starts_with(b"\r\n");
    let line_break = if removed_separator && joins_lines {
        line_ending
    } else {
        ""
    };
    [kept_before, line_break.as_bytes(), kept_after].concat()
}

/// One hunk from the first line that differs to the last.
pub(super) fn unified_diff(path: &Path, old: Option<&[u8]>, new: &[u8]) -> String {
    let path = path.display();
    let from = match old {
        Some(_) => path.to_string(),
        None => "/dev/null".to_owned(),
    };
    let old = lines(old.unwrap_or_default());
    let new = lines(new);
    let same = |pairs: &mut dyn Iterator<Item = (&&[u8], &&[u8])>| {
        pairs.take_while(|(old, new)| old == new).count()
    };
    let leading = same(&mut old.iter().zip(&new));
    let trailing = same(&mut old[leading..].iter().rev().zip(new[leading..].iter().rev()));
    let start = leading.saturating_sub(DIFF_CONTEXT);
    let trailing_context = trailing.min(DIFF_CONTEXT);
    let side = |lines: &[&[u8]]| {
        let count = lines.len() - trailing + trailing_context - start;
        let first = if count == 0 { start } else { start + 1 };
        format!("{first},{count}")
    };

    let mut diff = format!(
        "--- {from}\n+++ {path}\n@@ -{} +{} @@\n",
        side(&old),
        side(&new)
    );
    let mut push = |mark: char, lines: &[&[u8]]| {
        for line in lines {
            diff.push(mark);
            diff.push_str(&String::from_utf8_lossy(line));
            if !line.ends_with(b"\n") {
                diff.push_str("\n\\ No newline at end of file\n");
            }
        }
    };
    push(' ', &old[start..leading]);
    push('-', &old[leading..old.len() - trailing]);
    push('+', &new[leading..new.len() - trailing]);
    push(
        ' ',
        &old[old.len() - trailing..old.len() - trailing + trailing_context],
    );
    diff
}

fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split_inclusive(|&byte| byte == b'\n').collect()
}
