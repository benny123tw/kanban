//! Session 狀態機（DESIGN §5.2–5.3）：`events → sessions` 的純 fold。

use crate::schema::{Agent, Event, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// agent 正在跑
    Working,
    /// 卡在你身上：權限、問題、MCP 表單
    NeedsInput,
    /// 這一輪結束，等你下一個 prompt
    Idle,
    /// session 結束且沒有未完成事項
    Completed,
    /// working／needs_input 太久沒事件（可能被 Esc 中斷或程序死了）
    Stale,
}

impl SessionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            SessionState::Working => "working",
            SessionState::NeedsInput => "needs_input",
            SessionState::Idle => "idle",
            SessionState::Completed => "completed",
            SessionState::Stale => "stale",
        }
    }
}

/// fold 的結果（內部狀態，不含衍生的 stale／completed）。
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub key: String,
    pub agent: Agent,
    pub session_id: String,
    pub cwd: String,
    pub transcript_path: Option<String>,
    pub started_ms: u64,
    pub last_event_ms: u64,
    /// 只會是 Working／NeedsInput／Idle
    pub raw_state: SessionState,
    pub ended: bool,
    pub end_reason: Option<String>,
    pub state_before_end: Option<SessionState>,
    pub interrupted: bool,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub session_title: Option<String>,
    pub last_message: Option<String>,
    pub next_step: Option<String>,
    pub last_turn_ended_with_question: bool,
    pub blocked_reason: Option<String>,
    pub last_error: Option<String>,
    pub tmux_pane: Option<String>,
    pub event_count: u64,
}

impl Session {
    fn new(ev: &Event) -> Self {
        Session {
            key: ev.session_key(),
            agent: ev.agent(),
            session_id: ev.session_id.clone(),
            cwd: ev.cwd.clone(),
            transcript_path: None,
            started_ms: ev.ts_ms,
            last_event_ms: ev.ts_ms,
            raw_state: SessionState::Idle,
            ended: false,
            end_reason: None,
            state_before_end: None,
            interrupted: false,
            first_prompt: None,
            last_prompt: None,
            session_title: None,
            last_message: None,
            next_step: None,
            last_turn_ended_with_question: false,
            blocked_reason: None,
            last_error: None,
            tmux_pane: None,
            event_count: 0,
        }
    }

    pub fn resume_command(&self) -> Option<String> {
        match self.agent {
            Agent::Claude => Some(format!("claude --resume {}", self.session_id)),
            Agent::Codex => Some(format!("codex resume {}", self.session_id)),
            Agent::Unknown => None,
        }
    }
}

/// 套用一個事件。
pub fn apply(s: &mut Session, ev: &Event) {
    s.event_count += 1;
    s.last_event_ms = s.last_event_ms.max(ev.ts_ms);
    if !ev.cwd.is_empty() {
        s.cwd = ev.cwd.clone();
    }
    if ev.transcript_path.is_some() {
        s.transcript_path = ev.transcript_path.clone();
    }
    if ev.env.tmux_pane.is_some() {
        s.tmux_pane = ev.env.tmux_pane.clone();
    }
    match ev.kind() {
        Kind::SessionStart => {
            // resume／clear 後可能沿用同一個 id：重新開始
            s.ended = false;
            s.end_reason = None;
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            if ev.detail.session_title.is_some() {
                s.session_title = ev.detail.session_title.clone();
            }
        }
        Kind::Prompt => {
            s.raw_state = SessionState::Working;
            s.interrupted = false;
            s.blocked_reason = None;
            s.last_error = None;
            if let Some(p) = ev.detail.prompt.as_ref().filter(|p| !p.trim().is_empty()) {
                if s.first_prompt.is_none() {
                    s.first_prompt = Some(p.clone());
                }
                s.last_prompt = Some(p.clone());
            }
        }
        Kind::Blocked => {
            s.raw_state = SessionState::NeedsInput;
            s.blocked_reason = Some(blocked_reason(ev));
        }
        Kind::ToolDone => {
            // 💡 只有 working／needs_input 會被 tool_done 影響；idle 時不變，
            // 因為 async hook 可能晚到（✅ Codex 文件：背景 hook 完成順序不保證）。
            if s.raw_state == SessionState::NeedsInput {
                s.raw_state = SessionState::Working;
                s.blocked_reason = None;
            }
        }
        Kind::TurnEnd => {
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            if let Some(m) = ev.detail.last_message.as_ref() {
                s.last_message = Some(m.clone());
                s.next_step = parse_next_step(m);
                s.last_turn_ended_with_question = ends_with_question(m);
            }
        }
        Kind::TurnError => {
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            s.last_error = ev.detail.error.clone().or_else(|| Some("error".into()));
        }
        Kind::Interrupted => {
            s.raw_state = SessionState::Idle;
            s.blocked_reason = None;
            s.interrupted = true;
        }
        Kind::IdleHint => {
            // Claude 回覆完約 60 秒後的 idle_prompt：若還在 working，表示漏了 Stop。
            if s.raw_state == SessionState::Working {
                s.raw_state = SessionState::Idle;
            }
        }
        Kind::SessionEnd => {
            if !s.ended {
                s.state_before_end = Some(s.raw_state);
            }
            s.ended = true;
            s.end_reason = ev.detail.reason.clone();
        }
        Kind::Ignored => {}
    }
}

fn blocked_reason(ev: &Event) -> String {
    let d = &ev.detail;
    let what = d
        .tool_description
        .clone()
        .or_else(|| d.tool_name.clone())
        .or_else(|| d.message.clone())
        .unwrap_or_default();
    let head = match ev.event.as_str() {
        "Notification" => d.notification_type.clone().unwrap_or_else(|| "notification".into()),
        other => other.to_string(),
    };
    if what.is_empty() { head } else { format!("{head}: {what}") }
}

/// 抓最後一個 `NEXT:`／`下一步：` 行（DESIGN §6）。`NEXT: done` 也照實回傳。
pub fn parse_next_step(msg: &str) -> Option<String> {
    msg.lines().rev().find_map(|line| {
        let t = line.trim().trim_start_matches(['*', '-', '>', ' ']);
        let rest = t
            .strip_prefix("NEXT")
            .or_else(|| t.strip_prefix("Next"))
            .or_else(|| t.strip_prefix("下一步"))?;
        let rest = rest.trim_start().strip_prefix(':').or_else(|| rest.trim_start().strip_prefix('：'))?;
        let v = rest.trim().trim_matches('*').trim();
        if v.is_empty() { None } else { Some(v.to_string()) }
    })
}

fn ends_with_question(msg: &str) -> bool {
    let t = msg.trim_end();
    t.ends_with('?') || t.ends_with('？')
}

/// 把事件依時間（同時間保持檔案順序）fold 成 sessions。
/// 💡 用 ts 排序是為了處理 async hook 寫入順序和發生順序不一致。
pub fn fold_sessions(events: &[Event]) -> Vec<Session> {
    let mut order: Vec<&Event> = events.iter().filter(|e| e.is_usable()).collect();
    order.sort_by_key(|e| e.ts_ms); // stable
    let mut map: HashMap<String, Session> = HashMap::new();
    let mut keys: Vec<String> = Vec::new();
    for ev in order {
        let key = ev.session_key();
        let s = map.entry(key.clone()).or_insert_with(|| {
            keys.push(key.clone());
            Session::new(ev)
        });
        apply(s, ev);
    }
    keys.into_iter().filter_map(|k| map.remove(&k)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateConfig {
    /// DESIGN §5.3：沿用 Pitwall 的 10 分鐘
    pub stale_after_ms: u64,
    /// Claude working 超過這麼久沒事件，就去看 transcript 尾端有沒有中斷記號
    pub transcript_check_after_ms: u64,
}

impl Default for StateConfig {
    fn default() -> Self {
        StateConfig { stale_after_ms: 10 * 60 * 1000, transcript_check_after_ms: 90 * 1000 }
    }
}

/// 「做到一半」：有下一步、最後是問句、或在進行中被結束。
pub fn half_done(s: &Session) -> bool {
    if s.next_step.as_deref().map(|n| n.eq_ignore_ascii_case("done")).unwrap_or(false) {
        return false;
    }
    s.next_step.is_some()
        || s.last_turn_ended_with_question
        || matches!(
            s.state_before_end,
            Some(SessionState::Working) | Some(SessionState::NeedsInput)
        )
}

/// 衍生狀態。`interrupt_probe` 給 Claude 的中斷補救用（傳入 transcript 路徑）。
pub fn effective_state(
    s: &Session,
    now_ms: u64,
    cfg: &StateConfig,
    interrupt_probe: &dyn Fn(&str) -> bool,
) -> SessionState {
    if s.ended {
        return if half_done(s) { SessionState::Idle } else { SessionState::Completed };
    }
    let quiet = now_ms.saturating_sub(s.last_event_ms);
    match s.raw_state {
        SessionState::Working
            if s.agent == Agent::Claude && quiet >= cfg.transcript_check_after_ms =>
        {
            // ✅ Claude 按 Esc 不會觸發 Stop。看 transcript 最後是不是中斷記號。
            if s.transcript_path.as_deref().map(interrupt_probe).unwrap_or(false) {
                SessionState::Idle
            } else if quiet > cfg.stale_after_ms {
                SessionState::Stale
            } else {
                SessionState::Working
            }
        }
        SessionState::Working | SessionState::NeedsInput if quiet > cfg.stale_after_ms => {
            SessionState::Stale
        }
        other => other,
    }
}

/// 讀 Claude transcript 尾端（最多 64KB），最後一則 user／assistant 訊息是
/// `[Request interrupted by user…]` 就回 true（做法與字串取自 Pitwall 的
/// `ClaudeTranscript.swift` ✅；⚠️ transcript 格式不是穩定介面，壞了只是退回 stale）。
pub fn claude_transcript_shows_interrupt(path: &str) -> bool {
    tail_shows_interrupt(Path::new(path)).unwrap_or(false)
}

fn tail_shows_interrupt(path: &Path) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(64 * 1024);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("user") => return Ok(user_line_is_interrupt(&v)),
            Some("assistant") => return Ok(false),
            _ => continue,
        }
    }
    Ok(false)
}

fn user_line_is_interrupt(v: &serde_json::Value) -> bool {
    let content = v.get("message").and_then(|m| m.get("content"));
    let is_marker = |t: &str| t.trim_start().starts_with("[Request interrupted by user");
    match content {
        Some(serde_json::Value::String(t)) => is_marker(t),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|i| i.get("text").and_then(|t| t.as_str()))
            .any(is_marker),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_step_parsing() {
        assert_eq!(parse_next_step("做完了\nNEXT: 寫測試"), Some("寫測試".into()));
        assert_eq!(parse_next_step("下一步：部署到 staging"), Some("部署到 staging".into()));
        assert_eq!(parse_next_step("**NEXT:** done"), Some("done".into()));
        assert_eq!(parse_next_step("no marker"), None);
        assert_eq!(parse_next_step("NEXT: a\nmore\nNEXT: b"), Some("b".into()));
    }
}
