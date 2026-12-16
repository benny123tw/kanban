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
    /// Records text that is already there. The file stays as it is.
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

/// One change as the user previews it. `install_instructions` applies exactly this one or nothing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstructionsChange {
    pub kind: InstructionsChangeKind,
    /// The exact rule file, or the exact block with its markers.
    pub text: String,
    /// Empty for `Adopt`.
    pub diff: String,
    /// `None` when there is no file to back up.
    pub backup_path: Option<String>,
    pub token: String,
    pub timestamp_ms: u64,
}

/// Kanban's unchanged text in the agent's file. `uninstall_instructions` removes exactly this one or nothing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstalledInstructions {
    /// A newer Kanban can have installed it, so it is not always the text that this one would add.
    pub text: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstructionsWarning {
    /// Another file keeps the agent from loading the instructions.
    pub not_loaded: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentInstructions {
    pub agent: HookAgent,
    /// Where the agent looks for the file.
    pub file_path: String,
    /// The file that `file_path` leads to. They differ when a link is on the way.
    pub resolved_path: Option<String>,
    pub state: InstructionsState,
    /// Why Kanban leaves the text alone or cannot read it, and what the user can do.
    pub message: Option<String>,
    pub warnings: Vec<InstructionsWarning>,
    /// `None` when the state is neither `Added` nor `UpdateAvailable`.
    pub installed: Option<InstalledInstructions>,
    /// `None` when there is nothing to change, or nothing that Kanban may change.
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

/// What each agent has, and the change that Kanban could make. Writes nothing.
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

/// Applies a change that `instructions_status` returned. `token` and `timestamp_ms` are the ones in it. If the file,
/// its location, or Kanban's record changed since, this writes nothing and the result has an error.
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

/// Removes the text that `instructions_status` returned as `installed`. `token` is the one in it. If the file, its
/// location, or Kanban's record changed since, this writes nothing and the result has an error.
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
