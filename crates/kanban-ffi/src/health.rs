use std::ffi::OsStr;
use std::fs;

use kanban_core::health as core;
use kanban_core::paths::{is_archive_name, EVENTS_FILE, EVENTS_ROTATED_FILE};

use crate::setup::{absolute_path, hook_home};
use crate::{BoardError, HookAgent, HookState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HealthLevel {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HealthFinding {
    pub level: HealthLevel,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LogFileSize {
    pub name: String,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentHealth {
    pub agent: HookAgent,
    pub config_path: String,
    pub hook_state: HookState,
    pub last_event_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolHealth {
    pub name: String,
    pub path: String,
    pub present: bool,
    pub executable: bool,
    pub matches_app: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PathHealth {
    pub source: String,
    pub bin_on_path: bool,
    pub kan: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HealthReport {
    pub data_dir: String,
    pub data_dir_exists: bool,
    pub log_files: Vec<LogFileSize>,
    pub bad_event_lines: u64,
    pub bad_task_lines: u64,
    pub agents: Vec<AgentHealth>,
    pub tools: Vec<ToolHealth>,
    pub path: Option<PathHealth>,
    pub findings: Vec<HealthFinding>,
}

/// The bytes of the event log in `data_dir`: the current and rotated files and every archive that
/// compaction wrote. `None` unless `data_dir` is an absolute path to a directory that can be listed,
/// so a relative path never measures the app's working directory.
#[uniffi::export]
pub fn event_log_bytes(data_dir: String) -> Option<u64> {
    let entries = fs::read_dir(absolute_path(&data_dir, "data directory").ok()?).ok()?;
    Some(
        entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                name == EVENTS_FILE || name == EVENTS_ROTATED_FILE || is_archive_name(&name)
            })
            .filter_map(|entry| entry.metadata().ok())
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.len())
            .sum(),
    )
}

/// The report `kan doctor` prints. `path` is one `PATH` value and `path_source` names whose it is.
/// `app_name` is the app macOS lists under Files & Folders.
#[uniffi::export]
#[allow(
    clippy::too_many_arguments,
    reason = "UniFFI exports plain arguments to Swift"
)]
pub fn health_report(
    home: String,
    claude_config_dir: Option<String>,
    codex_home: Option<String>,
    data_dir: String,
    app_tools: Option<String>,
    path: Option<String>,
    path_source: String,
    app_name: String,
) -> Result<HealthReport, BoardError> {
    let hook_home = hook_home(&home, claude_config_dir.as_deref(), codex_home.as_deref())?;
    let data_dir = absolute_path(&data_dir, "data directory")?;
    let app_tools = app_tools
        .as_deref()
        .map(|dir| absolute_path(dir, "app tools directory"))
        .transpose()?;
    let report = core::report(&core::HealthOptions {
        hook_home: &hook_home,
        data_dir,
        reference_tools: app_tools,
        path: path
            .as_deref()
            .map(|value| (OsStr::new(value), path_source.as_str())),
        reader: &app_name,
        git_access: &kanban_core::git::access_failures(),
    });
    Ok(report.into())
}

fn text(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

impl From<core::HealthReport> for HealthReport {
    fn from(report: core::HealthReport) -> Self {
        Self {
            data_dir: text(&report.data_dir),
            data_dir_exists: report.data_dir_exists,
            log_files: report
                .log_files
                .into_iter()
                .map(|file| LogFileSize {
                    name: file.name.into(),
                    bytes: file.bytes,
                })
                .collect(),
            bad_event_lines: report.bad_event_lines,
            bad_task_lines: report.bad_task_lines,
            agents: report
                .agents
                .into_iter()
                .map(|agent| AgentHealth {
                    agent: agent.agent.into(),
                    config_path: text(&agent.config_path),
                    hook_state: agent.hook_state.into(),
                    last_event_ms: agent.last_event_ms,
                })
                .collect(),
            tools: report
                .tools
                .into_iter()
                .map(|tool| ToolHealth {
                    name: tool.name.into(),
                    path: text(&tool.path),
                    present: tool.present,
                    executable: tool.executable,
                    matches_app: tool.matches_app,
                })
                .collect(),
            path: report.path.map(|path| PathHealth {
                source: path.source,
                bin_on_path: path.bin_on_path,
                kan: path.kan.as_deref().map(text),
            }),
            findings: report
                .findings
                .into_iter()
                .map(|finding| HealthFinding {
                    level: match finding.level {
                        core::Level::Info => HealthLevel::Info,
                        core::Level::Warning => HealthLevel::Warning,
                    },
                    code: finding.code.into(),
                    message: finding.message,
                })
                .collect(),
        }
    }
}
