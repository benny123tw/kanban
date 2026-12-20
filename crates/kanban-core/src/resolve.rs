use crate::board::{BoardSnapshot, SessionView};
use crate::error::BoardError;
use crate::git::GitResolver;
use crate::session::SessionState;

pub const SESSION_ENV: &str = "KANBAN_SESSION";
/// Claude Code exposes the same session ID in hooks and in the command shell.
pub const CLAUDE_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";
/// Codex exposes the same session ID in hooks and in the command shell.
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
    if let Some(v) = snap
        .all_sessions()
        .find(|s| s.key == needle || s.session_id == needle)
    {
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

/// A session on the board, by the same names `--session` accepts: the full key, the session ID, or a
/// unique prefix of either.
pub fn find_session(snap: &BoardSnapshot, name: &str) -> Result<SessionView, BoardError> {
    if name.trim().is_empty() {
        return Err(BoardError::Invalid("session must not be empty".into()));
    }
    lookup(snap, name)?
        .ok_or_else(|| BoardError::NotFound(format!("session '{name}' is not in the event log")))
}

fn explicit(
    snap: &BoardSnapshot,
    raw: &str,
    via: ResolvedVia,
) -> Result<ResolvedSession, BoardError> {
    if let Some(v) = lookup(snap, raw)? {
        return Ok(ResolvedSession {
            key: v.key.clone(),
            via,
            view: Some(v),
        });
    }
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

fn describe(s: &SessionView) -> String {
    format!(
        "{}  [{}]  {}  {}",
        s.key,
        s.state.as_str(),
        s.branch.as_deref().unwrap_or("-"),
        s.title
    )
}

/// Nested agents can inherit the parent’s variable. If both are set, either might identify the caller.
fn from_agent_env(
    snap: &BoardSnapshot,
    env: &SessionEnv,
) -> Result<Option<ResolvedSession>, BoardError> {
    let mut cands: Vec<ResolvedSession> = Vec::new();
    for (agent, id, via) in [
        (
            "claude",
            env.claude_session_id.as_deref(),
            ResolvedVia::ClaudeEnv,
        ),
        (
            "codex",
            env.codex_session_id.as_deref(),
            ResolvedVia::CodexEnv,
        ),
    ] {
        let Some(id) = id.map(str::trim).filter(|i| !i.is_empty()) else {
            continue;
        };
        let key = crate::schema::session_key(agent, id);
        let view = snap.session(&key).cloned();
        cands.push(ResolvedSession { key, via, view });
    }
    match cands.len() {
        0 => Ok(None),
        1 => Ok(cands.pop()),
        _ => Err(BoardError::Ambiguous {
            message: format!(
                "both {CLAUDE_SESSION_ENV} and {CODEX_SESSION_ENV} are set (one agent runs inside the other's shell); \
                 pass --session or set {SESSION_ENV}:"
            ),
            candidates: cands.iter().map(|c| c.key.clone()).collect(),
        }),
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
    if let Some(e) = env
        .kanban_session
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        return explicit(snap, e, ResolvedVia::Env);
    }
    if let Some(r) = from_agent_env(snap, env)? {
        return Ok(r);
    }
    let here = git.resolve(cwd);
    // `s.worktree` can be a past record, and a session that has left that worktree does not match it.
    let matches = |s: &SessionView| -> bool {
        match &here {
            Some(here) => git
                .resolve(&s.cwd)
                .is_some_and(|now| now.worktree == here.worktree),
            None => {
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
        return Ok(ResolvedSession {
            key: s.key.clone(),
            via: ResolvedVia::Cwd,
            view: Some(s.clone()),
        });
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
        Event {
            v: 1,
            ts_ms: ts,
            agent: agent.into(),
            event: name.into(),
            session_id: sid.into(),
            cwd: "/w".into(),
            ..Default::default()
        }
    }

    fn snap(events: &[Event]) -> BoardSnapshot {
        build_board(
            &fold_sessions(events),
            &TaskLedger::default(),
            &[],
            &NoGit,
            2_000_000,
            &StateConfig::default(),
            &|_| false,
        )
    }

    #[test]
    fn both_agent_vars_require_an_explicit_session() {
        let s = snap(&[
            ev("claude", "c1", "UserPromptSubmit", 1_000_000),
            ev("codex", "x1", "UserPromptSubmit", 1_500_000),
        ]);
        let ambiguous = |env: &SessionEnv| {
            matches!(
                resolve_session(&s, None, env, "/w", &NoGit),
                Err(BoardError::Ambiguous { .. })
            )
        };
        for (c, x) in [("c1", "x1"), ("c1", "child"), ("ghost", "x1"), ("g1", "g2")] {
            let env = SessionEnv {
                claude_session_id: Some(c.into()),
                codex_session_id: Some(x.into()),
                ..Default::default()
            };
            assert!(ambiguous(&env), "{c} / {x}");
        }
        let env = SessionEnv {
            claude_session_id: Some("c1".into()),
            codex_session_id: Some("child".into()),
            ..Default::default()
        };
        let r = resolve_session(&s, Some("codex:child"), &env, "/w", &NoGit).unwrap();
        assert_eq!((r.key.as_str(), r.via), ("codex:child", ResolvedVia::Flag));
        let env = SessionEnv {
            kanban_session: Some("codex:child".into()),
            ..env
        };
        let r = resolve_session(&s, None, &env, "/w", &NoGit).unwrap();
        assert_eq!((r.key.as_str(), r.via), ("codex:child", ResolvedVia::Env));
    }
}
