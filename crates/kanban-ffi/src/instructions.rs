use std::path::PathBuf;

use kanban_core::{hooks, instructions as core, now_ms};

use crate::{setup::hook_home, BoardError, HookAgent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InstructionsState {
    NotFound,
    NotAdded,
    Added,
    UpdateAvailable,
    Edited,
    Conflict,
    Invalid,
}

impl From<core::InstructionsState> for InstructionsState {
    fn from(state: core::InstructionsState) -> Self {
        match state {
            core::InstructionsState::NotFound => Self::NotFound,
            core::InstructionsState::NotAdded => Self::NotAdded,
            core::InstructionsState::Added => Self::Added,
            core::InstructionsState::UpdateAvailable => Self::UpdateAvailable,
            core::InstructionsState::Edited => Self::Edited,
            core::InstructionsState::Conflict => Self::Conflict,
            core::InstructionsState::Invalid => Self::Invalid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InstructionsChangeKind {
    Add,
    Update,
    Adopt,
}

impl From<core::ChangeKind> for InstructionsChangeKind {
    fn from(kind: core::ChangeKind) -> Self {
        match kind {
            core::ChangeKind::Add => Self::Add,
            core::ChangeKind::Update => Self::Update,
            core::ChangeKind::Adopt => Self::Adopt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstructionsChange {
    pub kind: InstructionsChangeKind,
    pub text: String,
    pub diff: String,
    pub backup_path: Option<String>,
    pub token: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstalledInstructions {
    pub text: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstructionsWarning {
    pub not_loaded: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentInstructions {
    pub agent: HookAgent,
    pub file_path: String,
    pub resolved_path: Option<String>,
    pub state: InstructionsState,
    pub message: Option<String>,
    pub warnings: Vec<InstructionsWarning>,
    pub installed: Option<InstalledInstructions>,
    pub change: Option<InstructionsChange>,
}

impl AgentInstructions {
    fn new(report: core::InstructionsReport, timestamp_ms: u64) -> Self {
        let backup_path = report.backup_path.map(display);
        let installed = report
            .installed_text
            .zip(report.token.clone())
            .map(|(text, token)| InstalledInstructions { text, token });
        let change = match (report.change, report.token, &report.error) {
            (Some(change), Some(token), None) => Some(InstructionsChange {
                kind: change.kind.into(),
                text: change.text,
                diff: change.diff,
                backup_path,
                token,
                timestamp_ms,
            }),
            _ => None,
        };
        Self {
            agent: report.agent.into(),
            file_path: display(report.file_path),
            resolved_path: report.resolved_path.map(display),
            state: report.state.into(),
            message: report.error.or(report.reason),
            warnings: report
                .warnings
                .into_iter()
                .map(|warning| InstructionsWarning {
                    not_loaded: warning.kind == core::WarningKind::NotLoaded,
                    message: warning.message,
                })
                .collect(),
            installed,
            change,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstructionsResult {
    /// Can be there together with an `error`, when the write failed after the backup.
    pub backup_path: Option<String>,
    pub error: Option<String>,
}

impl From<core::InstructionsReport> for InstructionsResult {
    fn from(report: core::InstructionsReport) -> Self {
        Self {
            backup_path: report.backup_path.map(display),
            error: report.error,
        }
    }
}

#[uniffi::export]
pub fn instructions_status(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
) -> Result<Vec<AgentInstructions>, BoardError> {
    let home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    let timestamp_ms = now_ms();
    Ok(hooks::Agent::ALL
        .into_iter()
        .map(|agent| {
            let request = request(agent, timestamp_ms);
            AgentInstructions::new(core::plan_install(&home, request), timestamp_ms)
        })
        .collect())
}

/// `timestamp_ms` has to be the one of the previewed change, because it names the backup.
#[uniffi::export]
pub fn install_instructions(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
    agent: HookAgent,
    token: String,
    timestamp_ms: u64,
) -> Result<InstructionsResult, BoardError> {
    let home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    Ok(core::install(&home, request(agent.into(), timestamp_ms), &token).into())
}

#[uniffi::export]
pub fn uninstall_instructions(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
    agent: HookAgent,
    token: String,
) -> Result<InstructionsResult, BoardError> {
    let home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    Ok(core::uninstall_confirmed(&home, request(agent.into(), now_ms()), &token).into())
}

/// Always offers adoption, because the preview names it and the token ties the install to that name.
fn request(agent: hooks::Agent, timestamp_ms: u64) -> core::InstallRequest {
    core::InstallRequest {
        agent,
        adopt: true,
        timestamp_ms,
    }
}

fn display(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}
