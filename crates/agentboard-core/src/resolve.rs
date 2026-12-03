//! CLI 的「我是哪個 session」解析。順序：
//! 1. `--session`（完整鍵 `claude:<id>`、session id、或唯一前綴）
//! 2. 環境變數 `AGENTBOARD_SESSION`（Claude：shim 在 SessionStart 寫進 `CLAUDE_ENV_FILE`，⚠️ 未實測）
//! 3. cwd：同一個 git worktree（沒有 git 就同目錄或子目錄）裡、還沒結束的 session；
//!    優先 working／needs_input（agent 正在執行 CLI，所以它一定在 working）

use crate::board::{BoardSnapshot, SessionView};
use crate::error::BoardError;
use crate::git::GitResolver;
use crate::session::SessionState;

pub const SESSION_ENV: &str = "AGENTBOARD_SESSION";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedVia {
    Flag,
    Env,
    Cwd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSession {
    pub key: String,
    pub via: ResolvedVia,
    /// log 裡有沒有這個 session（hook 還沒裝時可能沒有）
    pub view: Option<SessionView>,
}

fn lookup(snap: &BoardSnapshot, needle: &str) -> Result<Option<SessionView>, BoardError> {
    let needle = needle.trim();
    if let Some(v) = snap.all_sessions().find(|s| s.key == needle || s.session_id == needle) {
        return Ok(Some(v.clone()));
    }
    let hits: Vec<&SessionView> = snap
        .all_sessions()
        .filter(|s| s.session_id.starts_with(needle) || s.key.starts_with(needle))
        .collect();
    match hits.len() {
        0 => Ok(None),
        1 => Ok(Some(hits[0].clone())),
        _ => Err(BoardError::Ambiguous {
            message: format!("「{needle}」對到多個 session，請給完整的 id："),
            candidates: hits.iter().map(|s| describe(s)).collect(),
        }),
    }
}

fn explicit(snap: &BoardSnapshot, raw: &str, via: ResolvedVia) -> Result<ResolvedSession, BoardError> {
    if let Some(v) = lookup(snap, raw)? {
        return Ok(ResolvedSession { key: v.key.clone(), via, view: Some(v) });
    }
    // log 裡沒有：只接受完整格式 agent:id
    match raw.split_once(':') {
        Some((a, id)) if !a.is_empty() && !id.is_empty() => Ok(ResolvedSession {
            key: crate::schema::session_key(a, id),
            via,
            view: None,
        }),
        _ => Err(BoardError::NotFound(format!(
            "session「{raw}」不在事件紀錄裡；請用完整格式，例如 claude:<session_id>"
        ))),
    }
}

pub fn describe(s: &SessionView) -> String {
    format!(
        "{}  [{}]  {}  {}",
        s.key,
        s.state.as_str(),
        s.branch.as_deref().unwrap_or("-"),
        s.title
    )
}

pub fn resolve_session(
    snap: &BoardSnapshot,
    flag: Option<&str>,
    env: Option<&str>,
    cwd: &str,
    git: &dyn GitResolver,
) -> Result<ResolvedSession, BoardError> {
    if let Some(f) = flag.filter(|f| !f.trim().is_empty()) {
        return explicit(snap, f, ResolvedVia::Flag);
    }
    if let Some(e) = env.filter(|e| !e.trim().is_empty()) {
        return explicit(snap, e, ResolvedVia::Env);
    }
    let here = git.resolve(cwd);
    let matches = |s: &SessionView| -> bool {
        match (&here, &s.worktree) {
            (Some(h), Some(w)) => &h.worktree == w,
            (Some(_), None) => false,
            (None, _) => {
                let base = s.cwd.trim_end_matches('/');
                !base.is_empty() && (cwd == base || cwd.starts_with(&format!("{base}/")))
            }
        }
    };
    let live: Vec<&SessionView> = snap
        .all_sessions()
        .filter(|s| !s.ended && s.state != SessionState::Completed && matches(s))
        .collect();
    let active: Vec<&SessionView> = live
        .iter()
        .copied()
        .filter(|s| matches!(s.state, SessionState::Working | SessionState::NeedsInput))
        .collect();
    let pick = if active.len() == 1 {
        Some(active[0])
    } else if active.is_empty() && live.len() == 1 {
        Some(live[0])
    } else {
        None
    };
    if let Some(s) = pick {
        return Ok(ResolvedSession { key: s.key.clone(), via: ResolvedVia::Cwd, view: Some(s.clone()) });
    }
    if live.is_empty() {
        return Err(BoardError::NotFound(format!(
            "在 {cwd} 找不到進行中的 session。請用 --session <agent:id> 或設定 {SESSION_ENV}"
        )));
    }
    let list = if active.len() > 1 { active } else { live };
    Err(BoardError::Ambiguous {
        message: format!("{cwd} 有多個進行中的 session，請用 --session 指定："),
        candidates: list.iter().map(|s| describe(s)).collect(),
    })
}
