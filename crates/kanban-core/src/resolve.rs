//! Resolve "which session am I" for the CLI, in this order:
//! 1. `--session` (full key `claude:<id>`, a session id, or a unique prefix)
//! 2. Env `KANBAN_SESSION` (explicit override; also what the shim exports through `CLAUDE_ENV_FILE`)
//! 3. The agent's own session variable, which both agents put in the shell they run commands in
//!    (✅ verified in M0): `CLAUDE_CODE_SESSION_ID` (== the hook `session_id`, agent claude) and
//!    `CODEX_SESSION_ID` (== the hook `session_id`, agent codex)
//! 4. cwd: unfinished sessions in the same git worktree (or the same directory / a subdirectory if there is no git);
//!    prefer working / needs_input (an agent running the CLI is necessarily working)

use crate::board::{BoardSnapshot, SessionView};
use crate::error::BoardError;
use crate::git::GitResolver;
use crate::session::SessionState;

pub const SESSION_ENV: &str = "KANBAN_SESSION";
/// Set by Claude Code in the shell it runs commands in; equals the hook `session_id` (✅ M0).
pub const CLAUDE_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";
/// Set by Codex in the shell it runs commands in; equals the hook `session_id` (✅ M0).
pub const CODEX_SESSION_ENV: &str = "CODEX_SESSION_ID";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedVia {
    /// `--session`
    Flag,
    /// `KANBAN_SESSION`
    Env,
    /// `CLAUDE_CODE_SESSION_ID`
    ClaudeEnv,
    /// `CODEX_SESSION_ID`
    CodexEnv,
    /// The only active session in the cwd's worktree
    Cwd,
}

impl ResolvedVia {
    /// What `whoami` prints: the flag, the environment variable, or `cwd`.
    pub fn label(&self) -> &'static str {
        match self {
            ResolvedVia::Flag => "--session",
            ResolvedVia::Env => SESSION_ENV,
            ResolvedVia::ClaudeEnv => CLAUDE_SESSION_ENV,
            ResolvedVia::CodexEnv => CODEX_SESSION_ENV,
            ResolvedVia::Cwd => "cwd",
        }
    }
}

/// The session-related environment variables, passed in explicitly so resolution stays a pure function.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionEnv {
    pub kanban_session: Option<String>,
    pub claude_session_id: Option<String>,
    pub codex_session_id: Option<String>,
}

impl SessionEnv {
    pub fn from_process() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        SessionEnv {
            kanban_session: get(SESSION_ENV),
            claude_session_id: get(CLAUDE_SESSION_ENV),
            codex_session_id: get(CODEX_SESSION_ENV),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSession {
    pub key: String,
    pub via: ResolvedVia,
    /// Whether this session appears in the log (it may not, if the hook is not installed yet)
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
            message: format!("'{needle}' matches multiple sessions; give the full id:"),
            candidates: hits.iter().map(|s| describe(s)).collect(),
        }),
    }
}

fn explicit(snap: &BoardSnapshot, raw: &str, via: ResolvedVia) -> Result<ResolvedSession, BoardError> {
    if let Some(v) = lookup(snap, raw)? {
        return Ok(ResolvedSession { key: v.key.clone(), via, view: Some(v) });
    }
    // Not in the log: only a full agent:id is accepted
    match raw.split_once(':') {
        Some((a, id)) if !a.is_empty() && !id.is_empty() => Ok(ResolvedSession {
            key: crate::schema::session_key(a, id),
            via,
            view: None,
        }),
        _ => Err(BoardError::NotFound(format!(
            "session '{raw}' is not in the event log; use the full form, e.g. claude:<session_id>"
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

/// Resolve from the agent's own session variable(s). Normally exactly one is set. If both are (an agent started
/// from inside another agent's shell), prefer the one that is in the log, then the most recently active.
fn from_agent_env(snap: &BoardSnapshot, env: &SessionEnv) -> Result<Option<ResolvedSession>, BoardError> {
    let mut cands: Vec<ResolvedSession> = Vec::new();
    for (agent, id, via) in [
        ("claude", env.claude_session_id.as_deref(), ResolvedVia::ClaudeEnv),
        ("codex", env.codex_session_id.as_deref(), ResolvedVia::CodexEnv),
    ] {
        let Some(id) = id.map(str::trim).filter(|i| !i.is_empty()) else { continue };
        let key = crate::schema::session_key(agent, id);
        let view = snap.all_sessions().find(|s| s.key == key).cloned();
        cands.push(ResolvedSession { key, via, view });
    }
    match cands.len() {
        0 => Ok(None),
        1 => Ok(cands.pop()),
        _ => {
            let mut known: Vec<ResolvedSession> = cands.iter().filter(|c| c.view.is_some()).cloned().collect();
            known.sort_by_key(|c| std::cmp::Reverse(c.view.as_ref().map(|v| v.last_event_ms)));
            match known.len() {
                0 => Err(BoardError::Ambiguous {
                    message: format!(
                        "both {CLAUDE_SESSION_ENV} and {CODEX_SESSION_ENV} are set and neither session is in the log; pass --session:"
                    ),
                    candidates: cands.iter().map(|c| c.key.clone()).collect(),
                }),
                _ => Ok(Some(known.remove(0))),
            }
        }
    }
}

pub fn resolve_session(
    snap: &BoardSnapshot,
    flag: Option<&str>,
    env: &SessionEnv,
    cwd: &str,
    git: &dyn GitResolver,
) -> Result<ResolvedSession, BoardError> {
    if let Some(f) = flag.filter(|f| !f.trim().is_empty()) {
        return explicit(snap, f, ResolvedVia::Flag);
    }
    if let Some(e) = env.kanban_session.as_deref().filter(|e| !e.trim().is_empty()) {
        return explicit(snap, e, ResolvedVia::Env);
    }
    if let Some(r) = from_agent_env(snap, env)? {
        return Ok(r);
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
            "no active session found in {cwd}; use --session <agent:id> or set {SESSION_ENV}"
        )));
    }
    let list = if active.len() > 1 { active } else { live };
    Err(BoardError::Ambiguous {
        message: format!("multiple active sessions in {cwd}; pick one with --session:"),
        candidates: list.iter().map(|s| describe(s)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::build_board;
    use crate::git::NoGit;
    use crate::schema::Event;
    use crate::session::{fold_sessions, StateConfig};
    use crate::task::TaskLedger;

    fn ev(agent: &str, sid: &str, name: &str, ts: u64) -> Event {
        Event { v: 1, ts_ms: ts, agent: agent.into(), event: name.into(), session_id: sid.into(), cwd: "/w".into(), ..Default::default() }
    }

    fn snap(events: &[Event]) -> BoardSnapshot {
        build_board(&fold_sessions(events), &TaskLedger::default(), &NoGit, 2_000_000, &StateConfig::default(), &|_| false)
    }

    #[test]
    fn both_agent_vars_prefer_the_logged_and_most_recent_session() {
        let s = snap(&[ev("claude", "c1", "UserPromptSubmit", 1_000_000), ev("codex", "x1", "UserPromptSubmit", 1_500_000)]);
        let env = SessionEnv { claude_session_id: Some("c1".into()), codex_session_id: Some("x1".into()), ..Default::default() };
        let r = resolve_session(&s, None, &env, "/elsewhere", &NoGit).unwrap();
        assert_eq!((r.key.as_str(), r.via), ("codex:x1", ResolvedVia::CodexEnv));
        // only one of them is in the log: that one wins
        let env = SessionEnv { claude_session_id: Some("ghost".into()), codex_session_id: Some("x1".into()), ..Default::default() };
        assert_eq!(resolve_session(&s, None, &env, "/elsewhere", &NoGit).unwrap().key, "codex:x1");
        // neither is in the log: ambiguous, ask for --session
        let env = SessionEnv { claude_session_id: Some("g1".into()), codex_session_id: Some("g2".into()), ..Default::default() };
        assert!(matches!(resolve_session(&s, None, &env, "/elsewhere", &NoGit), Err(BoardError::Ambiguous { .. })));
    }
}
