//! One read-only report on whether Kanban is wired up, for `kan doctor` and the app's settings.
//!
//! It never runs `kanban-hook`: the shim treats whatever it reads as a hook event. Every crate
//! shares one version number, so installed tools are compared byte for byte with the app's copies
//! instead of by version.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::hooks::{self, Agent, HookHome, HookState};
use crate::rotate::ROTATE_BYTES;
use crate::tools::TOOL_NAMES;
use crate::{paths, reader, TaskStore};

const REINSTALL: &str = "Choose Replace Tools in Kanban’s Settings to replace them.";
const INSTALL: &str = "Install the tools from Kanban › Set Up Agents…";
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
    /// What macOS asks about folder access for this check: "Kanban" in the app, the terminal for `kan doctor`.
    /// Folder access is granted per app, so each caller can only report its own.
    pub reader: &'a str,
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
    /// None when there was no app copy to compare with.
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
    let data_dir_state = check_data_dir(&data_dir, &mut findings);
    let data_dir_exists = data_dir_state == Some(true);
    let log_files = LOG_FILES
        .into_iter()
        .map(|name| LogFile {
            name,
            bytes: fs::metadata(data_dir.join(name))
                .ok()
                .filter(|meta| meta.is_file())
                .map(|meta| meta.len()),
        })
        .collect();

    let current_events = data_dir.join(paths::EVENTS_FILE);
    if let Some(bytes) = fs::metadata(&current_events)
        .ok()
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .filter(|&bytes| bytes >= 2 * ROTATE_BYTES)
    {
        findings.push(warning(
            "event_log_not_rotated",
            format!(
                "{} holds {} MB, and every board read replays all of it. The app rotates it \
                 at {} MB while it runs. If Kanban is open and this stays, check that the data \
                 directory can be written.",
                current_events.display(),
                bytes / 1_000_000,
                ROTATE_BYTES / 1_000_000
            ),
        ));
    }

    let mut events_known = data_dir_state.is_some();
    let mut last_events = BTreeMap::<&'static str, u64>::new();
    let mut session_folders = BTreeMap::<String, u64>::new();
    let mut bad_event_lines = 0;
    if data_dir_exists {
        for name in [paths::EVENTS_ROTATED_FILE, paths::EVENTS_FILE] {
            let path = data_dir.join(name);
            match read_log(&path, reader::read_events_file) {
                Ok(parsed) => {
                    for event in &parsed.events {
                        let last = last_events.entry(event.agent().as_str()).or_default();
                        *last = (*last).max(event.ts_ms);
                        if !event.cwd.is_empty() {
                            let seen = session_folders.entry(event.cwd.clone()).or_default();
                            *seen = (*seen).max(event.ts_ms);
                        }
                    }
                    bad_event_lines += parsed.bad_lines;
                }
                Err(error) => {
                    events_known = false;
                    findings.push(warning(
                        "event_log_unreadable",
                        format!("{} could not be read: {error}", path.display()),
                    ));
                }
            }
        }
    }
    if bad_event_lines > 0 {
        findings.push(warning(
            "bad_event_lines",
            format!(
                "{} in the event log could not be parsed and {} skipped.",
                lines(bad_event_lines),
                if bad_event_lines == 1 { "was" } else { "were" }
            ),
        ));
    }

    let mut bad_task_lines = 0;
    if data_dir_exists {
        let path = data_dir.join(paths::TASKS_FILE);
        match read_log(&path, |_| TaskStore::new(&data_dir).load_ops()) {
            Ok((_, bad)) => bad_task_lines = bad,
            Err(error) => findings.push(warning(
                "task_log_unreadable",
                format!("{} could not be read: {error}", path.display()),
            )),
        }
    }
    if bad_task_lines > 0 {
        findings.push(warning(
            "bad_task_lines",
            format!(
                "{} in the task log could not be parsed and {} skipped. \
                 A torn write or an operation from a newer kan can cause this.",
                lines(bad_task_lines),
                if bad_task_lines == 1 { "was" } else { "were" }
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
            agent_findings(&health, events_known, &mut findings);
            health
        })
        .collect();

    let home = std::env::var_os("HOME").map(PathBuf::from);
    check_folder_access(
        session_folders,
        options.reader,
        home.as_deref(),
        &mut findings,
    );

    let bin = options.hook_home.home.join(".kanban/bin");
    // The guide installs into an empty folder; anything else is Replace Tools, as in kanban-core's tools module.
    let empty_bin = TOOL_NAMES
        .iter()
        .all(|name| fs::symlink_metadata(bin.join(name)).is_err());
    let missing_action = if empty_bin { INSTALL } else { REINSTALL };
    let tools = TOOL_NAMES
        .into_iter()
        .map(|name| {
            check_tool(
                name,
                &bin,
                options.reference_tools,
                missing_action,
                &mut findings,
            )
        })
        .collect();
    if options.reference_tools.is_none() {
        findings.push(info(
            "no_app_copy",
            "No Kanban.app was found, so the installed tools were not compared with the app's copies."
                .into(),
        ));
    }

    let path = options
        .path
        .map(|(value, source)| check_path(value, source, &bin, &mut findings));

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

/// Whether the data dir exists, or None when the path is there but unusable.
fn check_data_dir(data_dir: &Path, findings: &mut Vec<Finding>) -> Option<bool> {
    match fs::metadata(data_dir) {
        Ok(meta) if meta.is_dir() => Some(true),
        Ok(_) => {
            findings.push(warning(
                "data_dir_not_directory",
                format!(
                    "{} is not a directory, so no events can be recorded.",
                    data_dir.display()
                ),
            ));
            None
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            findings.push(info(
                "no_data_yet",
                format!(
                    "{} does not exist yet. It appears with the first hook event.",
                    data_dir.display()
                ),
            ));
            Some(false)
        }
        Err(error) => {
            findings.push(warning(
                "data_dir_unreadable",
                format!("{} could not be read: {error}", data_dir.display()),
            ));
            None
        }
    }
}

/// Reads a log only when it is a regular file, so a FIFO or a directory at the path cannot block
/// or fail the report. A missing log reads as empty.
fn read_log<T: Default>(
    path: &Path,
    read: impl FnOnce(&Path) -> Result<T, crate::BoardError>,
) -> Result<T, String> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => read(path).map_err(|error| error.to_string()),
        Ok(_) => Err("it is not a regular file".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn agent_findings(health: &AgentHealth, events_known: bool, findings: &mut Vec<Finding>) {
    let name = agent_name(health.agent);
    let fix = format!("Run `kan hooks install --agent {}`.", health.agent.as_str());
    let needs_repair = || {
        let events = if health.events_to_add.is_empty() {
            String::new()
        } else {
            format!(" for {}", health.events_to_add.join(", "))
        };
        warning(
            "hooks_need_repair",
            format!("{name} hooks need repair{events}. {fix}"),
        )
    };
    match health.hook_state {
        HookState::NotFound => findings.push(info(
            "agent_not_set_up",
            format!(
                "{name} is not set up on this Mac: {} does not exist.",
                health
                    .config_path
                    .parent()
                    .unwrap_or(&health.config_path)
                    .display()
            ),
        )),
        HookState::NotConnected if health.events_to_fix.is_empty() => findings.push(warning(
            "hooks_not_installed",
            format!("{name} hooks are not installed. {fix}"),
        )),
        HookState::NotConnected | HookState::Partial => findings.push(needs_repair()),
        HookState::Invalid => findings.push(warning(
            "hooks_config_invalid",
            format!(
                "{} could not be read: {}",
                health.config_path.display(),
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
            if events_known && health.last_event_ms.is_none() {
                findings.push(info(
                    "no_events_yet",
                    format!("No {name} events have been recorded yet."),
                ));
            }
        }
    }
}

fn check_tool(
    name: &'static str,
    bin: &Path,
    reference: Option<&Path>,
    missing_action: &str,
    findings: &mut Vec<Finding>,
) -> ToolHealth {
    let path = bin.join(name);
    let shown = path.display();
    let mut tool = ToolHealth {
        name,
        present: false,
        executable: false,
        matches_app: None,
        path: path.clone(),
    };
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            findings.push(warning(
                "tool_missing",
                format!("{shown} is missing. {missing_action}"),
            ));
            return tool;
        }
        Err(error) => {
            findings.push(warning(
                "tool_unreadable",
                format!("{shown} could not be read: {error}"),
            ));
            return tool;
        }
    };
    tool.present = true;
    if !meta.is_file() {
        findings.push(warning(
            "tool_not_a_file",
            format!("{shown} is not a regular file. {REINSTALL}"),
        ));
        return tool;
    }
    tool.executable = has_execute_bit(&meta);
    if !tool.executable {
        findings.push(warning(
            "tool_not_executable",
            format!("{shown} is not executable. {REINSTALL}"),
        ));
    }
    let Some(app_copy) = reference.map(|dir| dir.join(name)) else {
        return tool;
    };
    if !fs::metadata(&app_copy).is_ok_and(|meta| meta.is_file()) {
        findings.push(info(
            "app_copy_missing",
            format!(
                "{} is missing, so {name} was not compared with the app.",
                app_copy.display()
            ),
        ));
        return tool;
    }
    match same_bytes(&path, &app_copy) {
        Ok(same) => {
            tool.matches_app = Some(same);
            if !same {
                findings.push(warning(
                    "tool_differs_from_app",
                    format!("{shown} differs from {}. {REINSTALL}", app_copy.display()),
                ));
            }
        }
        Err(error) => findings.push(warning(
            "tool_unreadable",
            format!(
                "{shown} could not be compared with {}: {error}",
                app_copy.display()
            ),
        )),
    }
    tool
}

fn check_path(value: &OsStr, source: &str, bin: &Path, findings: &mut Vec<Finding>) -> PathHealth {
    // A shell searches an empty PATH entry as the current directory.
    let dirs: Vec<PathBuf> = std::env::split_paths(value)
        .map(|dir| {
            if dir.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                dir
            }
        })
        .collect();
    let installed = bin.join("kan");
    let health = PathHealth {
        source: source.to_owned(),
        bin_on_path: dirs.iter().any(|dir| same_file(dir, bin)),
        kan: dirs
            .iter()
            .map(|dir| dir.join("kan"))
            .find(|candidate| fs::metadata(candidate).is_ok_and(|meta| is_program(&meta))),
    };
    match &health.kan {
        None => findings.push(warning(
            "kan_not_on_path",
            format!(
                "No kan is on PATH for {source}, so agents there cannot run it. Add {} to PATH.",
                bin.display()
            ),
        )),
        Some(kan) if same_file(kan, &installed) => {}
        Some(kan) if health.bin_on_path => findings.push(info(
            "other_kan_first",
            format!(
                "{} comes before {} on PATH for {source}.",
                kan.display(),
                installed.display()
            ),
        )),
        Some(kan) => findings.push(warning(
            "bin_not_on_path",
            format!(
                "{} is not on PATH for {source}, so kan there runs {}.",
                bin.display(),
                kan.display()
            ),
        )),
    }
    health
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        let read = fill(&mut a, &mut left)?;
        let other = fill(&mut b, &mut right)?;
        if left[..read] != right[..other] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

fn fill(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

fn lines(count: u64) -> String {
    if count == 1 {
        "1 line".into()
    } else {
        format!("{count} lines")
    }
}

fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || fs::canonicalize(a)
            .ok()
            .is_some_and(|a| Some(a) == fs::canonicalize(b).ok())
}

fn is_program(meta: &fs::Metadata) -> bool {
    meta.is_file() && has_execute_bit(meta)
}

/// Any execute bit counts: std cannot ask whether this process may execute a file without
/// running it, and `install_tools` always writes mode 755.
#[cfg(unix)]
fn has_execute_bit(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_execute_bit(_meta: &fs::Metadata) -> bool {
    true
}

/// Git lookups run inside the process that asks, so a folder this process cannot open is one whose
/// sessions never reach their branch. Folders on volumes are not opened: a dead network mount can block.
fn check_folder_access(
    folders: BTreeMap<String, u64>,
    reader: &str,
    home: Option<&Path>,
    findings: &mut Vec<Finding>,
) {
    let mut newest: Vec<(String, u64)> = folders.into_iter().collect();
    newest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut privacy = BTreeMap::<PathBuf, Vec<String>>::new();
    let mut permissions = BTreeMap::<PathBuf, Vec<String>>::new();
    for (folder, _) in newest {
        let path = Path::new(&folder);
        if !path.is_absolute() || on_volume(path) {
            continue;
        }
        let Some((failed, error)) = denied(path) else {
            continue;
        };
        if error.raw_os_error() == Some(EPERM) {
            let resolved = resolve_reachable(&failed);
            let root = protected_root(&resolved, home).unwrap_or(resolved);
            privacy.entry(root).or_default().push(folder);
        } else {
            permissions.entry(failed).or_default().push(folder);
        }
    }
    for (root, folders) in privacy {
        findings.push(warning(
            "folder_access_denied",
            format!(
                "{reader} cannot open {}, so sessions in {} there, such as {}, are not matched to \
                 their Git branches. Allow {reader} to open it in System Settings › Privacy & \
                 Security › Files & Folders, then quit and reopen {reader}.",
                root.display(),
                plural(folders.len(), "folder"),
                folders[0]
            ),
        ));
    }
    for (failed, folders) in permissions {
        findings.push(warning(
            "folder_access_denied",
            format!(
                "{reader} does not have permission to open {}, so sessions in {}, such as {}, are \
                 not matched to their Git branches. Check the permissions of that folder.",
                failed.display(),
                plural(folders.len(), "folder"),
                folders[0]
            ),
        ));
    }
}

/// `EPERM`: macOS reports a privacy denial this way, while missing Unix permissions are `EACCES`.
const EPERM: i32 = 1;

/// The folder, or the Git metadata its `.git` file points to, that cannot be opened for lack of permission.
fn denied(folder: &Path) -> Option<(PathBuf, io::Error)> {
    match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return Some((folder.to_path_buf(), error))
        }
        Err(_) => return None,
        Ok(_) => {}
    }
    let gitdir = linked_git_dir(folder)?;
    match fs::read_dir(&gitdir) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Some((gitdir, error)),
        _ => None,
    }
}

/// A linked worktree's `.git` is a file naming its metadata, which may sit in a protected folder.
fn linked_git_dir(folder: &Path) -> Option<PathBuf> {
    for dir in folder.ancestors() {
        let dot_git = dir.join(".git");
        match fs::symlink_metadata(&dot_git) {
            Ok(metadata) if metadata.is_file() => {
                let text = fs::read_to_string(&dot_git).ok()?;
                let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
                return Some(dir.join(target));
            }
            Ok(_) => return None,
            Err(_) => {}
        }
    }
    None
}

/// Resolves links in the longest part of `path` that can be resolved, so a link into a protected folder
/// is named by that folder.
fn resolve_reachable(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(resolved) = fs::canonicalize(ancestor) {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return if rest.as_os_str().is_empty() {
                resolved
            } else {
                resolved.join(rest)
            };
        }
    }
    path.to_path_buf()
}

fn on_volume(path: &Path) -> bool {
    [
        "/Volumes",
        "/net",
        "/Network",
        "/System/Volumes/Data/Volumes",
    ]
    .iter()
    .any(|root| path.starts_with(root))
}

/// The folder macOS asks about: Desktop, Documents, Downloads, or iCloud Drive.
fn protected_root(folder: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let home = home.map(resolve_reachable)?;
    [
        "Desktop",
        "Documents",
        "Downloads",
        "Library/Mobile Documents",
    ]
    .iter()
    .map(|name| home.join(name))
    .find(|root| folder.starts_with(root))
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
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
