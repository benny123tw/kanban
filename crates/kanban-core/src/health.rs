//! One read-only report on whether Kanban is wired up, for `kan doctor` and the app's settings.
//!
//! It never runs `kanban-hook`: the shim treats whatever it reads as a hook event. Every crate
//! shares one version number, so installed tools are compared byte for byte with the app's copies
//! instead of by version.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::hooks::{self, Agent, HookHome, HookState, TOOL_NAMES};
use crate::{paths, reader, TaskStore};

const REINSTALL: &str = "Reinstall the tools from Kanban › Set Up Agents…";
const LOG_FILES: [&str; 3] = [
    paths::EVENTS_FILE,
    paths::EVENTS_ROTATED_FILE,
    paths::TASKS_FILE,
];

pub struct HealthOptions<'a> {
    pub hook_home: &'a HookHome,
    pub data_dir: &'a Path,
    /// The directory holding the app's bundled `kan` and `kanban-hook`, when known.
    pub reference_tools: Option<&'a Path>,
    /// A `PATH` value and who it belongs to, such as "this shell". The app's own environment is not
    /// the login shell's, so each caller reports the one it can see.
    pub path: Option<(&'a OsStr, &'a str)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub level: Level,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogFile {
    pub name: &'static str,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentHealth {
    pub agent: Agent,
    pub config_path: PathBuf,
    pub hook_state: HookState,
    pub events_to_add: Vec<String>,
    pub events_to_fix: Vec<String>,
    pub error: Option<String>,
    pub last_event_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolHealth {
    pub name: &'static str,
    pub path: PathBuf,
    pub present: bool,
    pub executable: bool,
    /// None when there is no app copy to compare with.
    pub matches_app: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathHealth {
    pub source: String,
    pub bin_on_path: bool,
    /// The first `kan` on that `PATH`.
    pub kan: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthReport {
    pub data_dir: PathBuf,
    pub data_dir_exists: bool,
    pub log_files: Vec<LogFile>,
    pub bad_event_lines: u64,
    pub bad_task_lines: u64,
    pub agents: Vec<AgentHealth>,
    pub tools: Vec<ToolHealth>,
    pub reference_tools: Option<PathBuf>,
    pub path: Option<PathHealth>,
    /// Warnings first, then notes, each in check order.
    pub findings: Vec<Finding>,
}

impl HealthReport {
    pub fn warnings(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.level == Level::Warning)
            .count()
    }
}

pub fn report(options: &HealthOptions<'_>) -> HealthReport {
    let mut findings = Vec::new();
    let data_dir = options.data_dir.to_path_buf();
    let data_dir_exists = data_dir.is_dir();
    if !data_dir_exists {
        findings.push(info(
            "no_data_yet",
            format!(
                "{} does not exist yet. It appears with the first hook event.",
                data_dir.display()
            ),
        ));
    }
    let log_files = LOG_FILES
        .into_iter()
        .map(|name| LogFile {
            name,
            bytes: fs::metadata(data_dir.join(name))
                .ok()
                .map(|meta| meta.len()),
        })
        .collect();

    let (last_events, bad_event_lines) = if data_dir_exists {
        match reader::read_all_events(&data_dir) {
            Ok(parsed) => {
                let mut last = BTreeMap::<String, u64>::new();
                for event in &parsed.events {
                    let entry = last.entry(event.agent.clone()).or_default();
                    *entry = (*entry).max(event.ts_ms);
                }
                (last, parsed.bad_lines)
            }
            Err(error) => {
                findings.push(warning(
                    "event_log_unreadable",
                    format!("The event log could not be read: {error}"),
                ));
                (BTreeMap::new(), 0)
            }
        }
    } else {
        (BTreeMap::new(), 0)
    };
    if bad_event_lines > 0 {
        findings.push(warning(
            "bad_event_lines",
            format!("{bad_event_lines} event log lines could not be read and were skipped."),
        ));
    }

    let bad_task_lines = if data_dir_exists {
        match TaskStore::new(&data_dir).load_ops() {
            Ok((_, bad)) => bad,
            Err(error) => {
                findings.push(warning(
                    "task_log_unreadable",
                    format!("The task log could not be read: {error}"),
                ));
                0
            }
        }
    } else {
        0
    };
    if bad_task_lines > 0 {
        findings.push(warning(
            "bad_task_lines",
            format!(
                "{bad_task_lines} task log lines could not be read and were skipped. \
                 An older kan skips operations it does not know."
            ),
        ));
    }

    let agents = Agent::ALL
        .into_iter()
        .map(|agent| {
            let status = hooks::status(options.hook_home, agent);
            let health = AgentHealth {
                agent,
                config_path: status.file_path,
                hook_state: status.state,
                events_to_add: status.events_to_add,
                events_to_fix: status.events_to_fix,
                error: status.error,
                last_event_ms: last_events.get(agent.as_str()).copied(),
            };
            agent_findings(&health, &mut findings);
            health
        })
        .collect();

    let bin = options.hook_home.home.join(".kanban/bin");
    let tools = TOOL_NAMES
        .into_iter()
        .map(|name| {
            let tool = tool_health(name, &bin, options.reference_tools);
            tool_findings(&tool, options.reference_tools, &mut findings);
            tool
        })
        .collect();
    if options.reference_tools.is_none() {
        findings.push(info(
            "no_app_copy",
            "No Kanban.app was found, so the installed tools were not compared with the app's copies."
                .into(),
        ));
    }

    let path = options.path.map(|(value, source)| {
        let dirs: Vec<PathBuf> = std::env::split_paths(value).collect();
        let health = PathHealth {
            source: source.to_owned(),
            bin_on_path: dirs.iter().any(|dir| same_dir(dir, &bin)),
            kan: dirs
                .iter()
                .map(|dir| dir.join("kan"))
                .find(|candidate| is_executable(candidate)),
        };
        if !health.bin_on_path {
            findings.push(warning(
                "bin_not_on_path",
                format!(
                    "{} is not on PATH for {source}, so agents there cannot run kan.",
                    bin.display()
                ),
            ));
        } else if let Some(kan) = health.kan.as_ref().filter(|kan| **kan != bin.join("kan")) {
            findings.push(info(
                "other_kan_first",
                format!(
                    "{} comes before {} on PATH for {source}.",
                    kan.display(),
                    bin.join("kan").display()
                ),
            ));
        }
        health
    });

    findings.sort_by_key(|finding| std::cmp::Reverse(finding.level));
    HealthReport {
        data_dir,
        data_dir_exists,
        log_files,
        bad_event_lines,
        bad_task_lines,
        agents,
        tools,
        reference_tools: options.reference_tools.map(Path::to_path_buf),
        path,
        findings,
    }
}

fn agent_findings(health: &AgentHealth, findings: &mut Vec<Finding>) {
    let name = agent_name(health.agent);
    let flag = health.agent.as_str();
    let config = health.config_path.display();
    match health.hook_state {
        HookState::NotFound => findings.push(info(
            "agent_not_set_up",
            format!(
                "{name} is not set up on this Mac: {} does not exist.",
                health.config_path.parent().unwrap_or(&health.config_path).display()
            ),
        )),
        HookState::NotConnected => findings.push(warning(
            "hooks_not_installed",
            format!("{name} hooks are not installed. Run `kan hooks install --agent {flag}`."),
        )),
        HookState::Partial => findings.push(warning(
            "hooks_partial",
            format!(
                "{name} hooks are missing or outdated for {}. Run `kan hooks install --agent {flag}`.",
                health.events_to_add.join(", ")
            ),
        )),
        HookState::Invalid => findings.push(warning(
            "hooks_config_invalid",
            format!(
                "{config} could not be read: {}",
                health.error.as_deref().unwrap_or("invalid configuration")
            ),
        )),
        HookState::Connected => {
            if health.agent == Agent::Codex {
                findings.push(info(
                    "codex_trust_unknown",
                    "Codex hooks are configured. Whether Codex trusts them, and whether the Codex \
                     desktop app runs them, cannot be checked from here."
                        .into(),
                ));
            }
            if health.last_event_ms.is_none() {
                findings.push(info(
                    "no_events_yet",
                    format!("No {name} events have been recorded yet."),
                ));
            }
        }
    }
}

fn tool_health(name: &'static str, bin: &Path, reference: Option<&Path>) -> ToolHealth {
    let path = bin.join(name);
    let installed = fs::read(&path).ok();
    let matches_app = reference.map(|dir| {
        let app_copy = fs::read(dir.join(name)).ok();
        installed.is_some() && installed == app_copy
    });
    ToolHealth {
        name,
        present: installed.is_some(),
        executable: is_executable(&path),
        path,
        matches_app,
    }
}

fn tool_findings(tool: &ToolHealth, reference: Option<&Path>, findings: &mut Vec<Finding>) {
    let path = tool.path.display();
    if !tool.present {
        findings.push(warning(
            "tool_missing",
            format!("{path} is missing. {REINSTALL}"),
        ));
    } else if !tool.executable {
        findings.push(warning(
            "tool_not_executable",
            format!("{path} is not executable. {REINSTALL}"),
        ));
    } else if tool.matches_app == Some(false) {
        let app = reference.map(Path::display);
        findings.push(warning(
            "tool_differs_from_app",
            format!(
                "{path} differs from the copy in {}. {REINSTALL}",
                app.map(|dir| dir.to_string()).unwrap_or_default()
            ),
        ));
    }
}

fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || fs::canonicalize(a)
            .ok()
            .is_some_and(|a| Some(a) == fs::canonicalize(b).ok())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn info(code: &'static str, message: String) -> Finding {
    Finding {
        level: Level::Info,
        code,
        message,
    }
}

fn warning(code: &'static str, message: String) -> Finding {
    Finding {
        level: Level::Warning,
        code,
        message,
    }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
