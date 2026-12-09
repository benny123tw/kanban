use std::ffi::OsString;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::BoardError;

const KANBAN_BIN_PREFIX: &str = "$HOME/.kanban/bin/";

#[derive(Debug)]
pub struct HookHome {
    pub home: PathBuf,
    pub claude_config_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    pub fn config_path(self, home: &HookHome) -> PathBuf {
        let (override_dir, default_dir, file) = match self {
            Self::Claude => (&home.claude_config_dir, ".claude", "settings.json"),
            Self::Codex => (&home.codex_home, ".codex", "hooks.json"),
        };
        match override_dir.as_deref().filter(|dir| dir.is_absolute()) {
            Some(dir) => dir.join(file),
            None => home.home.join(default_dir).join(file),
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Claude => "$HOME/.kanban/bin/kanban-hook --agent claude",
            Self::Codex => "$HOME/.kanban/bin/kanban-hook --agent codex",
        }
    }

    fn owns_handler(self, handler: &Value) -> bool {
        if handler["type"] != "command" {
            return false;
        }
        let (executable, args) = self
            .command()
            .strip_prefix(KANBAN_BIN_PREFIX)
            .unwrap()
            .split_at("kanban-hook".len());
        let Some(path) = handler["command"]
            .as_str()
            .and_then(|command| command.trim().strip_suffix(args))
        else {
            return false;
        };
        if let Some(prefix) = path.strip_suffix(executable) {
            return prefix.is_empty()
                || prefix.ends_with('/')
                || prefix.ends_with(char::is_whitespace);
        }
        ['"', '\''].into_iter().any(|quote| {
            path.strip_suffix(quote)
                .and_then(|path| path.strip_suffix(executable))
                .and_then(|prefix| prefix.rsplit_once(quote))
                .is_some_and(|(before_quote, directory)| {
                    (before_quote.is_empty() || before_quote.ends_with(char::is_whitespace))
                        && (directory.is_empty() || directory.ends_with('/'))
                })
        })
    }

    fn events(self) -> &'static [(&'static str, Timing)] {
        use Timing::{Async, Sync};
        match self {
            Self::Claude => &[
                ("SessionStart", Sync),
                ("UserPromptSubmit", Async),
                ("PermissionRequest", Async),
                ("PreToolUse", Async),
                ("PostToolUse", Async),
                ("PostToolUseFailure", Async),
                ("Notification", Async),
                ("Stop", Async),
                ("StopFailure", Async),
                ("SessionEnd", Sync),
            ],
            Self::Codex => &[
                ("SessionStart", Async),
                ("UserPromptSubmit", Async),
                ("PermissionRequest", Async),
                ("PostToolUse", Async),
                ("Stop", Sync),
                ("Interrupt", Sync),
                ("SessionEnd", Sync),
            ],
        }
    }
}

#[derive(Clone, Copy)]
enum Timing {
    Async,
    Sync,
}

impl Timing {
    fn handler(self, command: &str) -> Value {
        match self {
            Self::Async => json!({"type": "command", "async": true, "command": command}),
            Self::Sync => json!({"type": "command", "timeout": 2, "command": command}),
        }
    }

    fn matches(self, handler: &Value) -> bool {
        let asynchronous = &handler["async"];
        match self {
            Self::Async => asynchronous == &Value::Bool(true),
            Self::Sync => {
                handler["timeout"]
                    .as_f64()
                    .is_some_and(|timeout| timeout > 0.0)
                    && !is_truthy(asynchronous)
            }
        }
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64() != Some(0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookState {
    NotFound,
    NotConnected,
    Partial,
    Connected,
    Invalid,
}

impl HookState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotConnected => "not_connected",
            Self::Partial => "partial",
            Self::Connected => "connected",
            Self::Invalid => "invalid",
        }
    }
}

#[derive(Debug)]
pub struct HookReport {
    pub agent: Agent,
    pub file_path: PathBuf,
    pub state: HookState,
    pub events_to_add: Vec<String>,
    pub events_to_fix: Vec<String>,
    pub kept_count: usize,
    pub backup_path: Option<PathBuf>,
    pub json_fragment: Option<Value>,
    pub changed: bool,
    pub error: Option<String>,
}

pub fn status(home: &HookHome, agent: Agent) -> HookReport {
    report(home, agent, Action::Status)
}

/// Backup names use UTC. If a name exists, use the next available second.
pub fn plan_install(home: &HookHome, agent: Agent, timestamp_ms: u64) -> HookReport {
    report(home, agent, Action::Plan(timestamp_ms))
}

pub fn install(home: &HookHome, agent: Agent, timestamp_ms: u64) -> HookReport {
    report(home, agent, Action::Install(timestamp_ms))
}

pub fn uninstall(home: &HookHome, agent: Agent, timestamp_ms: u64) -> HookReport {
    report(home, agent, Action::Uninstall(timestamp_ms))
}

#[derive(Clone, Copy)]
enum Action {
    Status,
    Plan(u64),
    Install(u64),
    Uninstall(u64),
}

fn report(home: &HookHome, agent: Agent, action: Action) -> HookReport {
    let mut report = HookReport {
        agent,
        file_path: agent.config_path(home),
        state: HookState::Invalid,
        events_to_add: Vec::new(),
        events_to_fix: Vec::new(),
        kept_count: 0,
        backup_path: None,
        json_fragment: None,
        changed: false,
        error: None,
    };
    if let Err(error) = process_config(&mut report, action) {
        report.error = Some(error.to_string());
    }
    report
}

fn process_config(report: &mut HookReport, action: Action) -> Result<(), BoardError> {
    let agent = report.agent;
    let path = &report.file_path;
    let directory = path.parent().unwrap();
    match fs::metadata(directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(BoardError::io(
                directory,
                io::ErrorKind::NotADirectory.into(),
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            report.state = HookState::NotFound;
            return match action {
                Action::Install(_) | Action::Uninstall(_) => {
                    Err(BoardError::NotFound(directory.display().to_string()))
                }
                Action::Status | Action::Plan(_) => Ok(()),
            };
        }
        Err(error) => return Err(BoardError::io(directory, error)),
    }

    let target = config_target(path)?;
    let original = read_file(&target)?;
    let mut document = match &original {
        Some(original) => parse_config(path, &original.bytes)?,
        None => Map::new(),
    };
    let empty = Map::new();
    let hooks = document
        .get("hooks")
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    let mut installed = 0;
    let mut changes = Vec::new();
    let mut timing_fixes = Vec::new();
    for &(event, timing) in agent.events() {
        let mut owned_count = 0;
        let mut first_owned = None;
        let mut preferred = None;
        let groups = hooks.get(event).and_then(Value::as_array);
        for (group_index, group) in groups.into_iter().flatten().enumerate() {
            let Some(handlers) = group["hooks"].as_array() else {
                continue;
            };
            let without_matcher = group.get("matcher").is_none();
            for (handler_index, handler) in handlers.iter().enumerate() {
                if !agent.owns_handler(handler) {
                    continue;
                }
                owned_count += 1;
                let position = (group_index, handler_index);
                first_owned.get_or_insert(position);
                let priority = (handler["command"] == agent.command(), without_matcher);
                if timing.matches(handler)
                    && preferred.is_none_or(|(best_priority, _, _)| priority > best_priority)
                {
                    preferred = Some((priority, position, handler));
                }
            }
        }
        let (handler, position) = match preferred {
            Some((_, position, handler)) => {
                installed += 1;
                if owned_count == 1 {
                    continue;
                }
                (handler.clone(), Some(position))
            }
            None => {
                if first_owned.is_some() {
                    timing_fixes.push(event.to_owned());
                }
                (timing.handler(agent.command()), first_owned)
            }
        };
        changes.push((event, handler, position));
    }

    report.state = match installed {
        0 => HookState::NotConnected,
        _ if changes.is_empty() => HookState::Connected,
        _ => HookState::Partial,
    };
    report.kept_count = hooks
        .values()
        .flat_map(|groups| handlers(Some(groups)))
        .filter(|handler| !agent.owns_handler(handler))
        .count();

    if let Action::Uninstall(timestamp_ms) = action {
        if remove_handlers(&mut document, agent) {
            write_config(report, &target, original.as_ref(), &document, timestamp_ms)?;
            report.state = HookState::NotConnected;
        }
        return Ok(());
    }
    if changes.is_empty() {
        return Ok(());
    }

    report.events_to_add = changes
        .iter()
        .map(|(event, _, _)| (*event).to_owned())
        .collect();
    report.events_to_fix = timing_fixes;
    let mut fragment = Map::new();
    if agent == Agent::Codex && original.is_none() {
        fragment.insert("description".into(), json!("kanban event logger"));
    }
    fragment.insert(
        "hooks".into(),
        Value::Object(
            changes
                .iter()
                .map(|(event, handler, _)| ((*event).into(), json!([{"hooks": [handler]}])))
                .collect(),
        ),
    );
    report.json_fragment = Some(Value::Object(fragment));

    match action {
        Action::Plan(timestamp_ms) if original.is_some() => {
            report.backup_path = Some(next_backup_path(path, timestamp_ms)?);
        }
        Action::Install(timestamp_ms) => {
            if original.is_none() && agent == Agent::Codex {
                document.insert("description".into(), json!("kanban event logger"));
            }
            let hooks = document
                .entry("hooks")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .unwrap();
            for (event, handler, position) in changes {
                let groups = hooks
                    .entry(event)
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .unwrap();
                install_handler(groups, agent, handler, position);
            }
            write_config(report, &target, original.as_ref(), &document, timestamp_ms)?;
            report.state = HookState::Connected;
        }
        _ => {}
    }
    Ok(())
}

fn invalid_config(path: &Path, message: impl std::fmt::Display) -> BoardError {
    BoardError::Invalid(format!("{}: {message}", path.display()))
}

fn parse_config(path: &Path, bytes: &[u8]) -> Result<Map<String, Value>, BoardError> {
    let value = serde_json::from_slice(bytes).map_err(|error| invalid_config(path, error))?;
    let Value::Object(document) = value else {
        return Err(invalid_config(path, "expected a JSON object"));
    };
    if let Some(hooks) = document.get("hooks") {
        let hooks = hooks
            .as_object()
            .ok_or_else(|| invalid_config(path, "hooks must be an object"))?;
        for (event, groups) in hooks {
            if !groups.is_array() {
                return Err(invalid_config(
                    path,
                    format!("hooks.{event} must be an array"),
                ));
            }
        }
    }
    Ok(document)
}

fn handlers(groups: Option<&Value>) -> impl Iterator<Item = &Value> {
    groups
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| group["hooks"].as_array())
        .flatten()
}

fn install_handler(
    groups: &mut Vec<Value>,
    agent: Agent,
    mut handler: Value,
    position: Option<(usize, usize)>,
) {
    let Some(position) = position else {
        groups.push(json!({"hooks": [handler]}));
        return;
    };
    retain_group_handlers(groups, |index, existing| {
        if index == position {
            *existing = std::mem::take(&mut handler);
            true
        } else {
            !agent.owns_handler(existing)
        }
    });
}

fn retain_group_handlers(
    groups: &mut Vec<Value>,
    mut retain: impl FnMut((usize, usize), &mut Value) -> bool,
) -> bool {
    let mut changed = false;
    let mut group_index = 0;
    groups.retain_mut(|group| {
        let index = group_index;
        group_index += 1;
        let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
            return true;
        };
        let previous_handlers = handlers.len();
        let mut handler_index = 0;
        handlers.retain_mut(|handler| {
            let keep = retain((index, handler_index), handler);
            handler_index += 1;
            keep
        });
        let removed = handlers.len() != previous_handlers;
        changed |= removed;
        !removed || !handlers.is_empty()
    });
    changed
}

fn remove_handlers(document: &mut Map<String, Value>, agent: Agent) -> bool {
    let Some(hooks) = document.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut changed = false;
    hooks.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let removed = retain_group_handlers(groups, |_, handler| !agent.owns_handler(handler));
        changed |= removed;
        !removed || !groups.is_empty()
    });
    changed
}

fn config_target(path: &Path) -> Result<PathBuf, BoardError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => {
            fs::canonicalize(path).map_err(|error| BoardError::io(path, error))
        }
        Ok(_) => Ok(path.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.into()),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

#[derive(PartialEq, Eq)]
struct FileContents {
    bytes: Vec<u8>,
    permissions: Permissions,
}

fn read_file(path: &Path) -> Result<Option<FileContents>, BoardError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err(invalid_config(path, "expected a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BoardError::io(path, error)),
    };
    let bytes = fs::read(path).map_err(|error| BoardError::io(path, error))?;
    Ok(Some(FileContents {
        bytes,
        permissions: metadata.permissions(),
    }))
}

fn write_config(
    report: &mut HookReport,
    target: &Path,
    original: Option<&FileContents>,
    document: &Map<String, Value>,
    timestamp_ms: u64,
) -> Result<(), BoardError> {
    let path = &report.file_path;
    let mut bytes =
        serde_json::to_vec_pretty(document).map_err(|error| invalid_config(path, error))?;
    bytes.push(b'\n');
    parse_config(path, &bytes)?;

    // Exclusive staging serializes Kanban writers. Re-read before replacement to detect external edits.
    let permissions = original.map(|file| file.permissions.clone());
    let staged = StagedFile::write(sidecar(target, ".kanban-tmp"), &bytes, permissions)?;
    let ensure_original = || {
        if config_target(path)? != target || read_file(target)?.as_ref() != original {
            return Err(BoardError::Unavailable(format!(
                "{} changed during the hook edit; retry the command",
                path.display()
            )));
        }
        Ok(())
    };
    ensure_original()?;
    if let Some(original) = original {
        let backup = next_backup_path(path, timestamp_ms)?;
        static BACKUP_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let sequence = BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = sidecar(&backup, &format!(".tmp-{}-{sequence}", std::process::id()));
        let copy = StagedFile::write(
            temporary,
            &original.bytes,
            Some(original.permissions.clone()),
        )?;
        fs::hard_link(copy.path(), &backup).map_err(|error| BoardError::io(&backup, error))?;
        report.backup_path = Some(backup);
        ensure_original()?;
    }
    staged.rename(target)?;
    report.changed = true;
    Ok(())
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.file_name().unwrap());
    name.push(suffix);
    path.with_file_name(name)
}

fn next_backup_path(path: &Path, timestamp_ms: u64) -> Result<PathBuf, BoardError> {
    let mut seconds = timestamp_ms / 1000;
    loop {
        let suffix = utc_suffix(seconds)
            .ok_or_else(|| invalid_config(path, "backup timestamp exceeds year 9999"))?;
        let backup = sidecar(path, &format!(".kanban-backup-{suffix}"));
        match fs::symlink_metadata(&backup) {
            Ok(_) => seconds += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(backup),
            Err(error) => return Err(BoardError::io(backup, error)),
        }
    }
}

fn utc_suffix(seconds: u64) -> Option<String> {
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let month_days = |year| {
        [
            31,
            if leap_year(year) { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ]
    };
    while year <= 9999 {
        for (month, length) in month_days(year).into_iter().enumerate() {
            if days < length {
                let day = days + 1;
                let month = month + 1;
                let hour = seconds / 3600 % 24;
                let minute = seconds / 60 % 60;
                let second = seconds % 60;
                return Some(format!(
                    "{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}"
                ));
            }
            days -= length;
        }
        year += 1;
    }
    None
}

fn leap_year(year: u32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

struct StagedFile(Option<PathBuf>);

impl StagedFile {
    fn write(
        path: PathBuf,
        bytes: &[u8],
        permissions: Option<Permissions>,
    ) -> Result<Self, BoardError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options
            .open(&path)
            .map_err(|error| BoardError::io(&path, error))?;
        let staged = Self(Some(path));
        file.write_all(bytes)
            .map_err(|error| BoardError::io(staged.path(), error))?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)
                .map_err(|error| BoardError::io(staged.path(), error))?;
        }
        file.sync_all()
            .map_err(|error| BoardError::io(staged.path(), error))?;
        Ok(staged)
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap()
    }

    fn rename(mut self, destination: &Path) -> Result<(), BoardError> {
        fs::rename(self.path(), destination).map_err(|error| BoardError::io(destination, error))?;
        self.0 = None;
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolInstallState {
    Installed,
    Same,
    MissingSource,
}

#[derive(Debug, Serialize)]
pub struct ToolInstallResult {
    pub file_path: PathBuf,
    pub state: Option<ToolInstallState>,
    pub error: Option<String>,
}

pub const TOOL_NAMES: [&str; 2] = ["kan", "kanban-hook"];

pub fn install_tools(source_dir: &Path, home: &Path) -> Vec<ToolInstallResult> {
    let bin = home.join(".kanban/bin");
    TOOL_NAMES
        .into_iter()
        .map(|name| {
            let file_path = bin.join(name);
            let result = install_tool(&source_dir.join(name), &file_path);
            let (state, error) = match result {
                Ok(state) => (Some(state), None),
                Err(error) => (None, Some(error.to_string())),
            };
            ToolInstallResult {
                file_path,
                state,
                error,
            }
        })
        .collect()
}

fn install_tool(source: &Path, destination: &Path) -> Result<ToolInstallState, BoardError> {
    let Some(source) = read_file(source)? else {
        return Ok(ToolInstallState::MissingSource);
    };
    if read_file(destination)?.is_some_and(|existing| {
        #[cfg(unix)]
        if existing.permissions.mode() & 0o7777 != TOOL_MODE {
            return false;
        }
        existing.bytes == source.bytes
    }) {
        return Ok(ToolInstallState::Same);
    }
    let bin = destination.parent().unwrap();
    fs::create_dir_all(bin).map_err(|error| BoardError::io(bin, error))?;
    #[cfg(unix)]
    let permissions = Some(Permissions::from_mode(TOOL_MODE));
    #[cfg(not(unix))]
    let permissions = None;
    StagedFile::write(
        sidecar(destination, ".kanban-tmp"),
        &source.bytes,
        permissions,
    )?
    .rename(destination)?;
    Ok(ToolInstallState::Installed)
}

#[cfg(unix)]
const TOOL_MODE: u32 = 0o755;
