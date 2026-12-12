//! Where an agent left off, read from the agent's own files when a task's detail is read.
//! These formats are undocumented and can change in any agent update, so anything unexpected
//! yields no recap and never an error. Nothing here writes to those files.

use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::board::SessionView;
use crate::schema::Agent;
use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecapSource {
    /// Claude Code's `away_summary`, written when you come back to a session
    ClaudeRecap,
    /// Codex writes no recap, so its thread title stands in
    CodexThreadTitle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recap {
    pub text: String,
    pub source: RecapSource,
    /// When the agent wrote it; None when the agent's time does not parse
    pub ts_ms: Option<u64>,
    pub session_key: String,
}

/// Claude writes a recap each time you come back, so the current one sits near the end of the
/// transcript. One further back than this is out of date and ignored.
const CLAUDE_TAIL_BYTES: u64 = 1024 * 1024;
/// Codex appends a line on each rename, so the newest name for a thread is near the end.
const CODEX_INDEX_TAIL_BYTES: u64 = 4 * 1024 * 1024;

/// The recap of the first session in `views` order that has one. `sessions` supplies each
/// session's transcript path, which `SessionView` does not carry.
pub(crate) fn session_recap(views: &[SessionView], sessions: &[Session]) -> Option<Recap> {
    views.iter().find_map(|view| {
        let session = sessions.iter().find(|s| s.key == view.key)?;
        let path = Path::new(session.transcript_path.as_deref()?);
        let (source, (text, ts_ms)) = match session.agent {
            Agent::Claude => (RecapSource::ClaudeRecap, claude_recap(path)?),
            Agent::Codex => (
                RecapSource::CodexThreadTitle,
                codex_thread_title(path, &session.session_id)?,
            ),
            Agent::Unknown => return None,
        };
        Some(Recap {
            text,
            source,
            ts_ms,
            session_key: session.key.clone(),
        })
    })
}

fn claude_recap(transcript: &Path) -> Option<(String, Option<u64>)> {
    let tail = read_tail(transcript, CLAUDE_TAIL_BYTES)?;
    tail.lines()
        .rev()
        .filter(|line| line.contains("away_summary"))
        .find_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            if v["type"] != "system" || v["subtype"] != "away_summary" {
                return None;
            }
            let text = v["content"].as_str()?.trim();
            (!text.is_empty()).then(|| {
                let ts_ms = v["timestamp"].as_str().and_then(parse_utc_ms);
                (text.to_owned(), ts_ms)
            })
        })
}

/// Codex keeps each rollout at `<codex home>/sessions/YYYY/MM/DD/rollout-….jsonl` and its thread
/// names in `<codex home>/session_index.jsonl`.
fn codex_thread_title(rollout: &Path, thread_id: &str) -> Option<(String, Option<u64>)> {
    let home = rollout
        .ancestors()
        .skip(1)
        .find(|dir| dir.file_name().is_some_and(|name| name == "sessions"))?
        .parent()?;
    let tail = read_tail(&home.join("session_index.jsonl"), CODEX_INDEX_TAIL_BYTES)?;
    tail.lines()
        .rev()
        .filter(|line| line.contains(thread_id))
        .find_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            if v["id"] != thread_id {
                return None;
            }
            let text = v["thread_name"].as_str()?.trim();
            (!text.is_empty()).then(|| {
                let ts_ms = v["updated_at"].as_str().and_then(parse_utc_ms);
                (text.to_owned(), ts_ms)
            })
        })
}

/// The complete lines in the last `window` bytes of `path`. The path comes from the event log, so
/// only a regular file is opened: a FIFO would block the read.
fn read_tail(path: &Path, window: u64) -> Option<String> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(window);
    // From the byte before the window, the window's lines start after the first newline read,
    // whether that byte ends the previous line or the window starts inside one.
    let from = start.saturating_sub(1);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(len - from).read_to_end(&mut buf).ok()?;
    if start > 0 {
        let first_line = buf
            .iter()
            .position(|&b| b == b'\n')
            .map_or(buf.len(), |i| i + 1);
        buf.drain(..first_line);
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Unix milliseconds for an RFC 3339 time such as `2026-12-12T08:01:02.345Z` or
/// `2026-12-12T16:01:02+08:00`. Digits past milliseconds are dropped.
fn parse_utc_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators.iter().any(|&(i, c)| b.get(i) != Some(&c)) {
        return None;
    }
    let year = digits(s, 0..4)?;
    let month = digits(s, 5..7)?;
    let day = digits(s, 8..10)?;
    let hour = digits(s, 11..13)?;
    let minute = digits(s, 14..16)?;
    let second = digits(s, 17..19)?;

    let mut rest = s.get(19..)?;
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let len = fraction.bytes().take_while(u8::is_ascii_digit).count();
        let kept = len.min(3);
        millis = digits(fraction, 0..kept)? * 10_i64.pow(3 - kept as u32);
        rest = &fraction[len..];
    }
    let offset_minutes = match rest.as_bytes() {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (hours, minutes) = (digits(rest, 1..3)?, digits(rest, 4..6)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let minutes = hours * 60 + minutes;
            if *sign == b'-' {
                -minutes
            } else {
                minutes
            }
        }
        _ => return None,
    };

    let valid = (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !valid {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second
        - offset_minutes * 60;
    u64::try_from(seconds * 1_000 + millis).ok()
}

fn digits(s: &str, range: std::ops::Range<usize>) -> Option<i64> {
    let part = s.get(range)?;
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 in the proleptic Gregorian calendar (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{paths, Kanban, NoGit};
    use serde_json::json;
    use std::path::PathBuf;

    const MIB: usize = 1024 * 1024;

    /// The recap of KAN-1, which claims each `(agent, session id, last event, transcript)` session.
    fn task_recap(sessions: &[(&str, &str, u64, &Path)]) -> Option<Recap> {
        let dir = tempfile::tempdir().unwrap();
        let mut events = String::new();
        let mut ops = json!({"ts_ms": 1, "op": "create", "task": "KAN-1"}).to_string() + "\n";
        for (agent, id, ts_ms, transcript) in sessions {
            let event = json!({"ts_ms": ts_ms, "agent": agent, "session_id": id,
                "event": "SessionStart", "transcript_path": transcript});
            events += &(event.to_string() + "\n");
            let claim = json!({"ts_ms": 2, "op": "claim", "task": "KAN-1",
                "session": format!("{agent}:{id}")});
            ops += &(claim.to_string() + "\n");
        }
        std::fs::write(dir.path().join(paths::EVENTS_FILE), events).unwrap();
        std::fs::write(dir.path().join(paths::TASKS_FILE), ops).unwrap();
        Kanban::open(dir.path())
            .task_detail_with("KAN-1", 10_000, &NoGit, &|_| false)
            .unwrap()
            .resume
            .recap
    }

    fn write(path: &Path, contents: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
        path.to_owned()
    }

    fn away(content: &str, timestamp: &str) -> String {
        json!({"type": "system", "subtype": "away_summary", "content": content,
            "timestamp": timestamp, "uuid": "u1"})
        .to_string()
    }

    fn claude_recap(text: &str, ts_ms: Option<u64>, session: &str) -> Option<Recap> {
        Some(Recap {
            text: text.into(),
            source: RecapSource::ClaudeRecap,
            ts_ms,
            session_key: session.into(),
        })
    }

    const USER: &str =
        r#"{"type":"user","message":{"role":"user","content":"away_summary is a word"}}"#;

    #[test]
    fn the_last_claude_recap_wins_with_its_time() {
        let tmp = tempfile::tempdir().unwrap();
        let lines = [
            away("Old recap.", "2026-12-12T06:00:00Z"),
            USER.into(),
            away(
                "  Fixed the login redirect; tests pass.\n",
                "2026-12-12T08:01:02.345Z",
            ),
            r#"{"type":"assistant","message":{"content":"ok"}}"#.into(),
        ];
        let transcript = write(&tmp.path().join("t.jsonl"), &(lines.join("\n") + "\n"));
        assert_eq!(
            task_recap(&[("claude", "s", 100, &transcript)]),
            claude_recap(
                "Fixed the login redirect; tests pass.",
                Some(1_797_062_462_345),
                "claude:s"
            )
        );
    }

    #[test]
    fn a_claude_transcript_without_a_usable_recap_has_none() {
        let tmp = tempfile::tempdir().unwrap();
        let cases = [
            vec![USER.to_owned()],
            vec![away(" \n\t ", "2026-12-12T08:00:00Z")],
            vec![r#"{"type":"system","subtype":"away_summary"}"#.to_owned()],
            vec![r#"{"type":"user","subtype":"away_summary","content":"Not system"}"#.to_owned()],
        ];
        for lines in cases {
            let transcript = write(&tmp.path().join("t.jsonl"), &(lines.join("\n") + "\n"));
            assert_eq!(
                task_recap(&[("claude", "s", 100, &transcript)]),
                None,
                "{lines:?}"
            );
        }
        let missing = tmp.path().join("missing.jsonl");
        assert_eq!(task_recap(&[("claude", "s", 100, &missing)]), None);
        assert_eq!(task_recap(&[("claude", "s", 100, tmp.path())]), None);
    }

    #[test]
    fn malformed_lines_and_a_recap_without_a_time_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let lines = [
            away("Usable recap.", "not a time"),
            r#"{"type":"system","subtype":"away_summary","content":"Cut off"#.into(),
            r#"{"type":"system","subtype":"away_summary","content":42}"#.into(),
            "\u{fffd}away_summary\u{0}".into(),
        ];
        let transcript = write(&tmp.path().join("t.jsonl"), &lines.join("\n"));
        assert_eq!(
            task_recap(&[("claude", "s", 100, &transcript)]),
            claude_recap("Usable recap.", None, "claude:s")
        );
    }

    #[test]
    fn only_the_last_mebibyte_of_a_claude_transcript_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let filler = |bytes: usize| {
            let pad = bytes - r#"{"type":"assistant","pad":""}"#.len() - 1;
            format!(
                "{{\"type\":\"assistant\",\"pad\":\"{}\"}}\n",
                "x".repeat(pad)
            )
        };

        let beyond = away("Out of date.", "2026-12-01T00:00:00Z") + "\n" + &filler(MIB);
        let transcript = write(&tmp.path().join("beyond.jsonl"), &beyond);
        assert_eq!(task_recap(&[("claude", "s", 100, &transcript)]), None);

        // The window starts at the `{` of a malformed line, where the rest of the line parses.
        let cut = away("From a cut line.", "2026-12-01T00:00:00Z");
        let partial = format!("garbage {cut}\n{}", filler(MIB - cut.len() - 1));
        let transcript = write(&tmp.path().join("partial.jsonl"), &partial);
        assert_eq!(partial.len() - MIB, "garbage ".len());
        assert_eq!(task_recap(&[("claude", "s", 100, &transcript)]), None);

        // The byte before the window ends a line, so the window's first line is whole.
        let first = away("First in the window.", "2026-12-12T08:00:00Z");
        let whole = filler(100) + &first + "\n" + &filler(MIB - first.len() - 1);
        let transcript = write(&tmp.path().join("whole.jsonl"), &whole);
        assert_eq!(whole.len() - MIB, 100);
        assert_eq!(
            task_recap(&[("claude", "s", 100, &transcript)]).map(|r| r.text),
            Some("First in the window.".into())
        );

        let inside = filler(MIB) + &away("Recent.", "2026-12-12T08:00:00Z") + "\n";
        let transcript = write(&tmp.path().join("inside.jsonl"), &inside);
        assert_eq!(
            task_recap(&[("claude", "s", 100, &transcript)]).map(|r| r.text),
            Some("Recent.".into())
        );
    }

    #[test]
    fn a_codex_session_shows_the_latest_title_for_its_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("codex");
        let rollout = home.join("sessions/2026/12/12/rollout-2026-12-12T08-00-00-thr_1.jsonl");
        let index = [
            json!({"id": "thr_1", "thread_name": "Add rate limits", "updated_at": "2026-12-12T07:00:00Z"}),
            json!({"id": "thr_2", "thread_name": "Another thread", "updated_at": "2026-12-12T09:00:00Z"}),
            json!({"id": "thr_1", "thread_name": "Add per-minute rate limits", "updated_at": "2026-12-12T08:01:02.345678Z"}),
            json!({"id": "thr_10", "thread_name": "Similar id", "updated_at": "2026-12-12T09:30:00Z"}),
        ];
        let lines: Vec<_> = index.iter().map(|line| line.to_string()).collect();
        write(
            &home.join("session_index.jsonl"),
            &(lines.join("\n") + "\n"),
        );

        assert_eq!(
            task_recap(&[("codex", "thr_1", 100, &rollout)]),
            Some(Recap {
                text: "Add per-minute rate limits".into(),
                source: RecapSource::CodexThreadTitle,
                ts_ms: Some(1_797_062_462_345),
                session_key: "codex:thr_1".into(),
            })
        );
        assert_eq!(task_recap(&[("codex", "thr_3", 100, &rollout)]), None);

        let elsewhere = tmp
            .path()
            .join("other/sessions/2026/12/12/rollout-thr_1.jsonl");
        assert_eq!(task_recap(&[("codex", "thr_1", 100, &elsewhere)]), None);
        let outside = tmp.path().join("codex/rollout-thr_1.jsonl");
        assert_eq!(task_recap(&[("codex", "thr_1", 100, &outside)]), None);
    }

    #[test]
    fn the_newest_session_with_a_recap_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let newest = write(&tmp.path().join("newest.jsonl"), &(USER.to_owned() + "\n"));
        let older = write(
            &tmp.path().join("older.jsonl"),
            &(away("Older recap.", "2026-12-11T08:00:00Z") + "\n"),
        );
        let oldest = write(
            &tmp.path().join("oldest.jsonl"),
            &(away("Oldest recap.", "2026-12-10T08:00:00Z") + "\n"),
        );
        let older_ms = parse_utc_ms("2026-12-11T08:00:00Z");
        assert_eq!(
            task_recap(&[
                ("claude", "oldest", 100, &oldest),
                ("claude", "newest", 300, &newest),
                ("claude", "older", 200, &older),
            ]),
            claude_recap("Older recap.", older_ms, "claude:older")
        );

        write(&newest, &(away("Newest recap.", "bad") + "\n"));
        assert_eq!(
            task_recap(&[
                ("claude", "older", 200, &older),
                ("claude", "newest", 300, &newest),
            ]),
            claude_recap("Newest recap.", None, "claude:newest")
        );
    }

    #[test]
    fn parses_utc_times_with_fractions_and_offsets() {
        let instant = 1_797_062_462_345;
        assert_eq!(parse_utc_ms("2026-12-12T08:01:02.345Z"), Some(instant));
        assert_eq!(parse_utc_ms("2026-12-12T08:01:02.345678Z"), Some(instant));
        assert_eq!(parse_utc_ms("2026-12-12T16:01:02.345+08:00"), Some(instant));
        assert_eq!(parse_utc_ms("2026-12-12T03:01:02.345-05:00"), Some(instant));
        assert_eq!(parse_utc_ms("2026-12-12T08:01:02Z"), Some(instant - 345));
        assert_eq!(parse_utc_ms("2026-12-12T08:01:02.3Z"), Some(instant - 45));
        assert_eq!(parse_utc_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_utc_ms("2024-02-29T00:00:00Z"),
            Some(1_709_164_800_000)
        );
        assert_eq!(parse_utc_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
    }

    #[test]
    fn rejects_times_that_are_not_rfc_3339_utc_or_offset() {
        for garbage in [
            "",
            "yesterday",
            "2026-12-12T08:01:02",
            "2026-12-12 08:01:02Z",
            "2026-12-12T08:01:02.Z",
            "2026-12-12T08:01:02+0800",
            "2026-12-12T08:01:02+24:00",
            "2026-12-12T08:01:02Zjunk",
            "2026-13-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-12-32T00:00:00Z",
            "2026-12-12T24:00:00Z",
            "2026-12-12T08:60:00Z",
            "2026-12-12T08:01:60Z",
            "+026-12-12T08:01:02Z",
            "1969-12-31T23:59:59Z",
            "２０２６-12-12T08:01:02Z",
            "2026-12-12T08:01:0２Z",
        ] {
            assert_eq!(parse_utc_ms(garbage), None, "{garbage:?}");
        }
    }
}
