//! 事件 schema v1（DESIGN §5.1、§7.3）。
//!
//! `events.jsonl` 每行一個 [`Event`]。shim 只存「原始事件名」，正規化成 [`Kind`]
//! 在讀取時做，這樣對應表修正後重播舊 log 也會套用新規則。
//! 所有欄位都有 `serde(default)`，未知欄位自動忽略（DESIGN §7.5）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 目前寫出的 schema 版本。讀到更高版本仍處理已知欄位。
pub const SCHEMA_VERSION: u32 = 1;

/// 單行上限（DESIGN §4.1：單次 write，約 8KB）。
pub const MAX_LINE_BYTES: usize = 8 * 1024;
/// `prompt` 只存前 200 字（intent 預設值）。
pub const PROMPT_CHARS: usize = 200;
/// `last_assistant_message` 只存最後 600 字（用來抓 `NEXT:`）。
pub const LAST_MESSAGE_CHARS: usize = 600;
/// 其他短字串（message、error、description…）上限。
pub const SHORT_CHARS: usize = 300;

/// 支援的 agent。公司只用 Claude Code 與 Codex（範圍已縮減）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    Unknown,
}

impl Agent {
    pub fn parse(s: &str) -> Agent {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" | "claude_code" => Agent::Claude,
            "codex" => Agent::Codex,
            _ => Agent::Unknown,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Unknown => "unknown",
        }
    }
}

/// 事件細節。全部 Option，shim 已截斷。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// `tool_input.description`（Claude Bash、Codex PermissionRequest 的人類可讀理由）。
    /// 不存 `tool_input` 本身（DESIGN §4.1 第 4 點）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
}

/// hook 程序看到的終端機環境（⚠️ 未確認 hook 子程序一定繼承）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmux_pane: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term_program: Option<String>,
}

/// `events.jsonl` 的一行。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    pub v: u32,
    pub ts_ms: u64,
    /// "claude" | "codex" | "unknown"
    pub agent: String,
    /// 原始 hook 事件名（PascalCase，例如 "PermissionRequest"）
    pub event: String,
    pub session_id: String,
    pub cwd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub detail: Detail,
    pub env: EnvInfo,
}

/// 正規化後的事件種類（DESIGN §5.1，只保留 Claude Code 與 Codex）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SessionStart,
    Prompt,
    /// 卡在你身上：權限、問題、MCP 表單
    Blocked,
    ToolDone,
    TurnEnd,
    TurnError,
    Interrupted,
    /// Claude `Notification` 的 `idle_prompt`
    IdleHint,
    SessionEnd,
    /// 未知或不關心的事件：保留在 log，fold 時忽略
    Ignored,
}

/// Claude `Notification` 中代表「等你」的類型（✅ 官方文件列出的值）。
const BLOCKING_NOTIFICATIONS: &[&str] = &[
    "permission_prompt",
    "elicitation_dialog",
    "elicitation_url_dialog",
    "agent_needs_input",
];

impl Event {
    pub fn agent(&self) -> Agent {
        Agent::parse(&self.agent)
    }

    /// session 的穩定鍵："claude:<session_id>"。
    pub fn session_key(&self) -> String {
        session_key(&self.agent, &self.session_id)
    }

    pub fn kind(&self) -> Kind {
        match self.event.as_str() {
            "SessionStart" => Kind::SessionStart,
            "UserPromptSubmit" => Kind::Prompt,
            // Codex 沒有 Notification，PermissionRequest 是唯一的 needs_input 信號（✅）。
            // Claude 的 PermissionRequest 比 Notification(permission_prompt) 早約 6 秒（✅）。
            "PermissionRequest" | "Elicitation" => Kind::Blocked,
            "Notification" => match self.detail.notification_type.as_deref() {
                Some(t) if BLOCKING_NOTIFICATIONS.contains(&t) => Kind::Blocked,
                Some("idle_prompt") => Kind::IdleHint,
                _ => Kind::Ignored,
            },
            "PostToolUse" | "PostToolUseFailure" => Kind::ToolDone,
            "Stop" => Kind::TurnEnd,
            "StopFailure" => Kind::TurnError,
            // Codex 專有；Claude 按 Esc 沒有任何事件（✅），靠 stale 規則。
            "Interrupt" => Kind::Interrupted,
            "SessionEnd" => Kind::SessionEnd,
            _ => Kind::Ignored,
        }
    }

    /// 能不能用：一定要有 session_id 與事件名。
    pub fn is_usable(&self) -> bool {
        !self.session_id.trim().is_empty() && !self.event.trim().is_empty()
    }
}

pub fn session_key(agent: &str, session_id: &str) -> String {
    format!("{}:{}", Agent::parse(agent).as_str(), session_id)
}

/// 正規化選項（shim 用）。
#[derive(Debug, Clone)]
pub struct NormalizeOptions {
    /// false 時不存 prompt / last_message / message（`AGENTBOARD_NO_TEXT=1`）。
    pub store_text: bool,
}

impl Default for NormalizeOptions {
    fn default() -> Self {
        NormalizeOptions { store_text: true }
    }
}

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

/// 取前 n 個字元（以 char 計，不會切壞 UTF-8）。
pub fn trunc_chars(x: &str, n: usize) -> String {
    x.chars().take(n).collect()
}

/// 取最後 n 個字元。
pub fn tail_chars(x: &str, n: usize) -> String {
    let count = x.chars().count();
    x.chars().skip(count.saturating_sub(n)).collect()
}

fn short(p: &Value, k: &str) -> Option<String> {
    s(p, k).map(|v| trunc_chars(v, SHORT_CHARS))
}

/// 把 Claude／Codex 的 hook stdin JSON 轉成 [`Event`]。payload 不是物件時回 `None`。
///
/// 兩家的共同欄位相同（✅）：`session_id` `transcript_path` `cwd` `hook_event_name`。
pub fn normalize(
    agent: &str,
    payload: &Value,
    ts_ms: u64,
    env: EnvInfo,
    opts: &NormalizeOptions,
) -> Option<Event> {
    if !payload.is_object() {
        return None;
    }
    let p = payload;
    let text = opts.store_text;
    let tool_description = p
        .get("tool_input")
        .and_then(|t| t.get("description"))
        .and_then(Value::as_str)
        .map(|d| trunc_chars(d, SHORT_CHARS));
    let mut ev = Event {
        v: SCHEMA_VERSION,
        ts_ms,
        agent: Agent::parse(agent).as_str().to_string(),
        event: s(p, "hook_event_name").unwrap_or("unknown").to_string(),
        session_id: s(p, "session_id").unwrap_or("").to_string(),
        cwd: s(p, "cwd").unwrap_or("").to_string(),
        transcript_path: s(p, "transcript_path").map(str::to_string),
        turn_id: s(p, "turn_id").map(str::to_string),
        detail: Detail {
            notification_type: short(p, "notification_type"),
            tool_name: short(p, "tool_name"),
            tool_description,
            message: if text { short(p, "message") } else { None },
            prompt: if text {
                s(p, "prompt").map(|m| trunc_chars(m, PROMPT_CHARS))
            } else {
                None
            },
            last_message: if text {
                s(p, "last_assistant_message").map(|m| tail_chars(m, LAST_MESSAGE_CHARS))
            } else {
                None
            },
            reason: short(p, "reason"),
            source: short(p, "source"),
            error: short(p, "error"),
            permission_mode: short(p, "permission_mode"),
            model: short(p, "model"),
            session_title: if text { short(p, "session_title") } else { None },
        },
        env,
    };
    enforce_line_cap(&mut ev, MAX_LINE_BYTES);
    Some(ev)
}

/// 序列化成一行（含結尾換行）。
pub fn to_line(ev: &Event) -> String {
    let mut line = serde_json::to_string(ev).unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    line
}

/// 確保整行不超過 `cap` 位元組：依序縮短再丟棄長文字欄位。
pub fn enforce_line_cap(ev: &mut Event, cap: usize) {
    let fits = |e: &Event| to_line(e).len() <= cap;
    if fits(ev) {
        return;
    }
    let d = &mut ev.detail;
    d.last_message = d.last_message.take().map(|m| tail_chars(&m, 200));
    d.prompt = d.prompt.take().map(|m| trunc_chars(&m, 80));
    d.message = d.message.take().map(|m| trunc_chars(&m, 100));
    d.tool_description = d.tool_description.take().map(|m| trunc_chars(&m, 100));
    if fits(ev) {
        return;
    }
    let d = &mut ev.detail;
    d.last_message = None;
    d.prompt = None;
    d.message = None;
    d.tool_description = None;
    d.session_title = None;
    d.error = d.error.take().map(|m| trunc_chars(&m, 80));
    if fits(ev) {
        return;
    }
    // 最後手段：路徑異常長
    ev.transcript_path = None;
    ev.cwd = trunc_chars(&ev.cwd, 1024);
    ev.session_id = trunc_chars(&ev.session_id, 256);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truncation_is_char_safe() {
        assert_eq!(trunc_chars("中文字串", 2), "中文");
        assert_eq!(tail_chars("中文字串", 2), "字串");
        assert_eq!(tail_chars("ab", 5), "ab");
    }

    #[test]
    fn normalize_rejects_non_object() {
        let o = NormalizeOptions::default();
        assert!(normalize("claude", &json!([1, 2]), 1, EnvInfo::default(), &o).is_none());
        assert!(normalize("claude", &json!("x"), 1, EnvInfo::default(), &o).is_none());
    }

    #[test]
    fn normalize_caps_huge_payload() {
        let big = "字".repeat(100_000);
        let p = json!({"session_id":"s","hook_event_name":"Stop","cwd":"/x",
                       "last_assistant_message": big, "prompt": big, "message": big});
        let ev = normalize("claude", &p, 1, EnvInfo::default(), &NormalizeOptions::default()).unwrap();
        assert!(to_line(&ev).len() <= MAX_LINE_BYTES);
        assert!(ev.detail.last_message.as_deref().unwrap_or("").chars().count() <= LAST_MESSAGE_CHARS);
    }

    #[test]
    fn no_text_option_drops_prompt() {
        let p = json!({"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"secret"});
        let ev = normalize("codex", &p, 1, EnvInfo::default(), &NormalizeOptions { store_text: false }).unwrap();
        assert_eq!(ev.detail.prompt, None);
        assert_eq!(ev.kind(), Kind::Prompt);
    }

    #[test]
    fn kind_mapping() {
        let mk = |name: &str, nt: Option<&str>| Event {
            event: name.into(),
            detail: Detail { notification_type: nt.map(Into::into), ..Default::default() },
            ..Default::default()
        };
        assert_eq!(mk("Notification", Some("permission_prompt")).kind(), Kind::Blocked);
        assert_eq!(mk("Notification", Some("idle_prompt")).kind(), Kind::IdleHint);
        assert_eq!(mk("Notification", Some("auth_success")).kind(), Kind::Ignored);
        assert_eq!(mk("PermissionRequest", None).kind(), Kind::Blocked);
        assert_eq!(mk("Interrupt", None).kind(), Kind::Interrupted);
        assert_eq!(mk("PreCompact", None).kind(), Kind::Ignored);
    }
}
