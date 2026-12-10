use std::path::Path;

use kanban_core::{hooks as core, now_ms};

use crate::BoardError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HookAgent {
    Claude,
    Codex,
}

impl From<HookAgent> for core::Agent {
    fn from(agent: HookAgent) -> Self {
        match agent {
            HookAgent::Claude => Self::Claude,
            HookAgent::Codex => Self::Codex,
        }
    }
}

impl From<core::Agent> for HookAgent {
    fn from(agent: core::Agent) -> Self {
        match agent {
            core::Agent::Claude => Self::Claude,
            core::Agent::Codex => Self::Codex,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HookState {
    NotFound,
    NotConnected,
    Partial,
    Connected,
    Invalid,
}

impl From<core::HookState> for HookState {
    fn from(state: core::HookState) -> Self {
        match state {
            core::HookState::NotFound => Self::NotFound,
            core::HookState::NotConnected => Self::NotConnected,
            core::HookState::Partial => Self::Partial,
            core::HookState::Connected => Self::Connected,
            core::HookState::Invalid => Self::Invalid,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentHookStatus {
    pub agent: HookAgent,
    pub file_path: String,
    pub state: HookState,
    pub events_to_add: Vec<String>,
    pub events_to_fix: Vec<String>,
    pub kept_count: u64,
    pub backup_path: Option<String>,
    pub json_fragment: Option<String>,
    pub error: Option<String>,
}

impl From<core::HookReport> for AgentHookStatus {
    fn from(report: core::HookReport) -> Self {
        Self {
            agent: report.agent.into(),
            file_path: report.file_path.to_string_lossy().into_owned(),
            state: report.state.into(),
            events_to_add: report.events_to_add,
            events_to_fix: report.events_to_fix,
            kept_count: report.kept_count as u64,
            backup_path: report
                .backup_path
                .map(|path| path.to_string_lossy().into_owned()),
            json_fragment: report.json_fragment.map(|fragment| format!("{fragment:#}")),
            error: report.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentInstallResult {
    pub status: AgentHookStatus,
    pub changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ToolInstallState {
    Installed,
    Same,
    MissingSource,
}

impl From<core::ToolInstallState> for ToolInstallState {
    fn from(state: core::ToolInstallState) -> Self {
        match state {
            core::ToolInstallState::Installed => Self::Installed,
            core::ToolInstallState::Same => Self::Same,
            core::ToolInstallState::MissingSource => Self::MissingSource,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolInstallResult {
    pub file_path: String,
    pub state: Option<ToolInstallState>,
    pub error: Option<String>,
}

#[uniffi::export]
pub fn hook_status(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
) -> Result<Vec<AgentHookStatus>, BoardError> {
    let home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    let timestamp = now_ms();
    Ok(core::Agent::ALL
        .into_iter()
        .map(|agent| core::plan_install(&home, agent, timestamp).into())
        .collect())
}

#[uniffi::export]
pub fn install_hooks(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
    agents: Vec<HookAgent>,
) -> Result<Vec<AgentInstallResult>, BoardError> {
    let home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    let timestamp = now_ms();
    Ok(agents
        .into_iter()
        .map(|agent| {
            let report = core::install(&home, agent.into(), timestamp);
            AgentInstallResult {
                changed: report.changed,
                status: report.into(),
            }
        })
        .collect())
}

#[uniffi::export]
pub fn install_tools(
    source_dir: String,
    home: String,
) -> Result<Vec<ToolInstallResult>, BoardError> {
    let source_dir = absolute_path(&source_dir, "source directory")?;
    let home = absolute_path(&home, "home")?;
    Ok(core::install_tools(source_dir, home)
        .into_iter()
        .map(|result| ToolInstallResult {
            file_path: result.file_path.to_string_lossy().into_owned(),
            state: result.state.map(Into::into),
            error: result.error,
        })
        .collect())
}

pub(crate) fn hook_home(
    home: &str,
    claude_config_dir: Option<&str>,
    codex_home: Option<&str>,
) -> Result<core::HookHome, BoardError> {
    Ok(core::HookHome {
        home: absolute_path(home, "home")?.to_path_buf(),
        claude_config_dir: claude_config_dir
            .map(|path| absolute_path(path, "Claude config directory"))
            .transpose()?
            .map(Path::to_path_buf),
        codex_home: codex_home
            .map(|path| absolute_path(path, "Codex home"))
            .transpose()?
            .map(Path::to_path_buf),
    })
}

pub(crate) fn absolute_path<'a>(path: &'a str, name: &str) -> Result<&'a Path, BoardError> {
    let absolute = Path::new(path);
    if !absolute.is_absolute() || path.contains('\0') {
        return Err(BoardError::Invalid {
            message: format!("{name} must be a valid absolute path: {path:?}"),
        });
    }
    Ok(absolute)
}
