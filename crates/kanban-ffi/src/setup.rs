use std::path::Path;

use kanban_core::{hooks as core, now_ms, tools};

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
    /// The guide's Install found a tool already there and changed nothing.
    Kept,
}

impl From<tools::ToolInstallState> for ToolInstallState {
    fn from(state: tools::ToolInstallState) -> Self {
        match state {
            tools::ToolInstallState::Installed => Self::Installed,
            tools::ToolInstallState::Same => Self::Same,
            tools::ToolInstallState::MissingSource => Self::MissingSource,
            tools::ToolInstallState::Kept => Self::Kept,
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

/// The app's version and build number, from its `Info.plist`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BundleVersion {
    pub version: String,
    pub build: u64,
}

impl From<BundleVersion> for tools::BundleVersion {
    fn from(bundle: BundleVersion) -> Self {
        Self {
            version: bundle.version,
            build: bundle.build,
        }
    }
}

impl From<tools::BundleVersion> for BundleVersion {
    fn from(bundle: tools::BundleVersion) -> Self {
        Self {
            version: bundle.version,
            build: bundle.build,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ToolsState {
    Current,
    Missing,
    Upgradable,
    NotRecorded,
    Changed,
    NotAFile,
    NotNewer,
    NoSource,
    LinkedFolder,
    Interrupted,
}

impl From<tools::ToolsState> for ToolsState {
    fn from(state: tools::ToolsState) -> Self {
        match state {
            tools::ToolsState::Current => Self::Current,
            tools::ToolsState::Missing => Self::Missing,
            tools::ToolsState::Upgradable => Self::Upgradable,
            tools::ToolsState::NotRecorded => Self::NotRecorded,
            tools::ToolsState::Changed => Self::Changed,
            tools::ToolsState::NotAFile => Self::NotAFile,
            tools::ToolsState::NotNewer => Self::NotNewer,
            tools::ToolsState::NoSource => Self::NoSource,
            tools::ToolsState::LinkedFolder => Self::LinkedFolder,
            tools::ToolsState::Interrupted => Self::Interrupted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolFile {
    pub name: String,
    pub path: String,
    pub present: bool,
    pub matches_app: bool,
}

/// The pair Kanban last installed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolRecord {
    pub installed: BundleVersion,
    /// The recorded pair this one replaced at launch.
    pub updated_from: Option<BundleVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolsAssessment {
    pub state: ToolsState,
    pub files: Vec<ToolFile>,
    pub record: Option<ToolRecord>,
    /// Both tools are the ones the record names.
    pub record_matches: bool,
}

impl From<tools::ToolsAssessment> for ToolsAssessment {
    fn from(assessment: tools::ToolsAssessment) -> Self {
        Self {
            state: assessment.state.into(),
            files: assessment
                .files
                .into_iter()
                .map(|file| ToolFile {
                    name: file.name.to_string(),
                    path: file.path.to_string_lossy().into_owned(),
                    present: file.present,
                    matches_app: file.matches_app,
                })
                .collect(),
            record: assessment.record.map(|record| ToolRecord {
                installed: record.bundle().into(),
                updated_from: record.updated_from.map(Into::into),
            }),
            record_matches: assessment.record_matches,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ToolsRecovery {
    Finished,
    RolledBack,
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolsLaunchUpdate {
    pub recovered: Option<ToolsRecovery>,
    pub updated: bool,
    pub assessment: ToolsAssessment,
}

#[uniffi::export]
pub fn assess_tools(
    source_dir: String,
    home: String,
    bundle: Option<BundleVersion>,
) -> Result<ToolsAssessment, BoardError> {
    let source_dir = absolute_path(&source_dir, "source directory")?;
    let home = absolute_path(&home, "home")?;
    Ok(tools::assess(source_dir, home, bundle.map(Into::into).as_ref())?.into())
}

/// Finishes an interrupted replacement, then replaces the recorded pair if this app is newer.
#[uniffi::export]
pub fn update_tools_at_launch(
    source_dir: String,
    home: String,
    bundle: Option<BundleVersion>,
) -> Result<ToolsLaunchUpdate, BoardError> {
    let source_dir = absolute_path(&source_dir, "source directory")?;
    let home = absolute_path(&home, "home")?;
    let update = tools::update_at_launch(source_dir, home, bundle.map(Into::into).as_ref())?;
    Ok(ToolsLaunchUpdate {
        recovered: update.recovered.map(|recovered| match recovered {
            tools::Recovered::Finished => ToolsRecovery::Finished,
            tools::Recovered::RolledBack => ToolsRecovery::RolledBack,
            tools::Recovered::Abandoned => ToolsRecovery::Abandoned,
        }),
        updated: update.updated,
        assessment: update.assessment.into(),
    })
}

/// Installs the app's copies and records the pair. The guide's Install passes `replace: false`, so it changes
/// nothing once a tool is there; Settings' and the guide's Replace Tools pass `true`.
#[uniffi::export]
pub fn install_tools(
    source_dir: String,
    home: String,
    bundle: Option<BundleVersion>,
    replace: bool,
) -> Result<Vec<ToolInstallResult>, BoardError> {
    let source_dir = absolute_path(&source_dir, "source directory")?;
    let home = absolute_path(&home, "home")?;
    let mode = if replace {
        tools::InstallMode::Replace
    } else {
        tools::InstallMode::IfMissing
    };
    Ok(
        tools::install_tools(source_dir, home, bundle.map(Into::into).as_ref(), mode)
            .into_iter()
            .map(|result| ToolInstallResult {
                file_path: result.file_path.to_string_lossy().into_owned(),
                state: result.state.map(Into::into),
                error: result.error,
            })
            .collect(),
    )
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
