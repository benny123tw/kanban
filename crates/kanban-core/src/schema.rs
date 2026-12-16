use crate::git::GitInfo;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Schema version we write. Higher versions are still parsed for known fields.
pub const SCHEMA_VERSION: u32 = 1;

/// Target size for a JSONL record that can fit in one write to the shared log.
pub const MAX_LINE_BYTES: usize = 8 * 1024;
pub const PROMPT_CHARS: usize = 200;
/// Retain the end of the last assistant message, where the agent writes `NEXT:`.
pub const LAST_MESSAGE_CHARS: usize = 600;
pub const SHORT_CHARS: usize = 300;

/// Event name of a Git line. The hook writes one after an agent event, to record where the session
/// was at that event (docs/DESIGN.md §4.2).
pub const GIT_INFO_EVENT: &str = "KanbanGitInfo";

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// `tool_input.description` (human-readable reason from Claude Bash / Codex PermissionRequest).
    /// The `tool_input` object itself is not stored.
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
    pub session_title: Option<String>,
    /// Subagent tool events share the parent’s `session_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// Claude permission requests omit the tool ID, so the fold can infer it from `PreToolUse`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmux_pane: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    pub v: u32,
    pub ts_ms: u64,
    /// "claude" | "codex" | "unknown"
    pub agent: String,
    /// Raw hook event name (PascalCase, e.g. "PermissionRequest")
    pub event: String,
    pub session_id: String,
    pub cwd: String,
    /// Only in a Git line: the raw name of the event it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_event: Option<String>,
    /// Only in a Git line: `GitInfo::repo_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    /// `GitInfo::worktree` in a Git line, or the worktree root at a `/clear` boundary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Only in a Git line, where an absent branch means a detached HEAD.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub detail: Detail,
    pub env: EnvInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SessionStart,
    Prompt,
    /// Blocked on you: permission, question, or MCP form
    Blocked,
    ToolDone,
    TurnEnd,
    TurnError,
    Interrupted,
    SessionEnd,
    /// Unknown or uninteresting event: kept in the log, ignored by fold
    Ignored,
}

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

    /// Stable session key: "claude:<session_id>".
    pub fn session_key(&self) -> String {
        session_key(&self.agent, &self.session_id)
    }

    pub fn kind(&self) -> Kind {
        self.kind_of(&self.event)
    }

    fn kind_of(&self, name: &str) -> Kind {
        match name {
            "SessionStart" => Kind::SessionStart,
            "UserPromptSubmit" => Kind::Prompt,
            // Codex signals pending tool approval via PermissionRequest. Claude can also send a Notification.
            "PermissionRequest" | "Elicitation" => Kind::Blocked,
            "Notification" => match self.detail.notification_type.as_deref() {
                Some(t) if BLOCKING_NOTIFICATIONS.contains(&t) => Kind::Blocked,
                // Claude's idle_prompt reports inactivity and must never put a session in needs_input.
                _ => Kind::Ignored,
            },
            "PostToolUse" | "PostToolUseFailure" => Kind::ToolDone,
            "Stop" => Kind::TurnEnd,
            "StopFailure" => Kind::TurnError,
            "Interrupt" => Kind::Interrupted,
            "SessionEnd" => Kind::SessionEnd,
            _ => Kind::Ignored,
        }
    }

    pub fn is_git_line(&self) -> bool {
        self.event == GIT_INFO_EVENT
    }

    /// The Git line for this event. It repeats the time, so replay puts it next to its event however
    /// late it was written.
    pub fn git_line(&self, info: GitInfo) -> Event {
        Event {
            v: self.v,
            ts_ms: self.ts_ms,
            agent: self.agent.clone(),
            event: GIT_INFO_EVENT.into(),
            session_id: self.session_id.clone(),
            cwd: self.cwd.clone(),
            for_event: Some(self.event.clone()),
            repo_id: Some(info.repo_id),
            worktree: Some(info.worktree),
            branch: info.branch,
            ..Event::default()
        }
    }

    /// The content of a Git line: the kind of the event it belongs to, and the Git info.
    pub fn recorded_git(&self) -> Option<(Kind, GitInfo)> {
        if !self.is_git_line() {
            return None;
        }
        let info = GitInfo {
            repo_id: self.repo_id.clone()?,
            worktree: self.worktree.clone()?,
            branch: self.branch.clone(),
        };
        Some((self.kind_of(self.for_event.as_deref()?), info))
    }

    pub fn is_usable(&self) -> bool {
        !self.session_id.trim().is_empty() && !self.event.trim().is_empty()
    }
}

pub fn session_key(agent: &str, session_id: &str) -> String {
    format!("{}:{}", Agent::parse(agent).as_str(), session_id)
}

#[derive(Debug, Clone)]
pub struct NormalizeOptions {
    /// When false, do not store prompt / last_message / message (`KANBAN_NO_TEXT=1`).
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

pub fn trunc_chars(x: &str, n: usize) -> String {
    x.chars().take(n).collect()
}

pub fn tail_chars(x: &str, n: usize) -> String {
    let count = x.chars().count();
    x.chars().skip(count.saturating_sub(n)).collect()
}

fn short(p: &Value, k: &str) -> Option<String> {
    s(p, k).map(|v| trunc_chars(v, SHORT_CHARS))
}

/// Turn Claude / Codex hook stdin JSON into an [`Event`]. Returns `None` if the payload is not an object.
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
        for_event: None,
        repo_id: None,
        worktree: None,
        branch: None,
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
            session_title: if text {
                short(p, "session_title")
            } else {
                None
            },
            agent_id: short(p, "agent_id"),
            tool_use_id: short(p, "tool_use_id"),
        },
        env,
    };
    enforce_line_cap(&mut ev, MAX_LINE_BYTES);
    Some(ev)
}

pub fn to_line(ev: &Event) -> String {
    let mut line = serde_json::to_string(ev).unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    line
}

/// Target `cap` bytes while preserving hook fields such as `turn_id` verbatim.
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
    ev.transcript_path = None;
    ev.worktree = None;
    ev.cwd = trunc_chars(&ev.cwd, 1024);
    ev.session_id = trunc_chars(&ev.session_id, 256);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truncation_is_char_safe() {
        // Multi-byte (3-byte UTF-8) characters: cutting must never split one
        assert_eq!(trunc_chars("→←↑↓", 2), "→←");
        assert_eq!(tail_chars("→←↑↓", 2), "↑↓");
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
        let big = "€".repeat(100_000);
        let p = json!({"session_id":"s","hook_event_name":"Stop","cwd":"/x",
                       "last_assistant_message": big, "prompt": big, "message": big});
        let ev = normalize(
            "claude",
            &p,
            1,
            EnvInfo::default(),
            &NormalizeOptions::default(),
        )
        .unwrap();
        assert!(to_line(&ev).len() <= MAX_LINE_BYTES);
        assert!(
            ev.detail
                .last_message
                .as_deref()
                .unwrap_or("")
                .chars()
                .count()
                <= LAST_MESSAGE_CHARS
        );
    }

    #[test]
    fn no_text_option_drops_prompt() {
        let p = json!({"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"secret"});
        let ev = normalize(
            "codex",
            &p,
            1,
            EnvInfo::default(),
            &NormalizeOptions { store_text: false },
        )
        .unwrap();
        assert_eq!(ev.detail.prompt, None);
        assert_eq!(ev.kind(), Kind::Prompt);
    }

    #[test]
    fn kind_mapping() {
        let mk = |name: &str, nt: Option<&str>| Event {
            event: name.into(),
            detail: Detail {
                notification_type: nt.map(Into::into),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            mk("Notification", Some("permission_prompt")).kind(),
            Kind::Blocked
        );
        assert_eq!(
            mk("Notification", Some("idle_prompt")).kind(),
            Kind::Ignored
        );
        assert_eq!(
            mk("Notification", Some("auth_success")).kind(),
            Kind::Ignored
        );
        assert_eq!(mk("PermissionRequest", None).kind(), Kind::Blocked);
        assert_eq!(mk("Interrupt", None).kind(), Kind::Interrupted);
        assert_eq!(mk("PreCompact", None).kind(), Kind::Ignored);
    }
}
