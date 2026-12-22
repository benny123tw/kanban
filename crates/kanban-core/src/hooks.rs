use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::config_file::{
    config_target, dangling_link, directory_exists, invalid_config, next_backup_path, read_file,
    sidecar, FileContents, FileEdit, STAGED_SUFFIX,
};
use crate::instructions::{InstructionsReport, RecordedInstructions};
use crate::login_shell::LoginShell;
use crate::BoardError;

const KANBAN_BIN_PREFIX: &str = "$HOME/.kanban/bin/";
const CODEX_DESCRIPTION: &str = "kanban event logger";

#[derive(Debug)]
pub struct HookHome {
    pub home: PathBuf,
    pub claude_config_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
}

impl HookHome {
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let absolute = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
        Some(Self {
            home: absolute("HOME")?,
            claude_config_dir: absolute("CLAUDE_CONFIG_DIR"),
            codex_home: absolute("CODEX_HOME"),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    pub fn config_dir(self, home: &HookHome) -> PathBuf {
        let (override_dir, default_dir) = match self {
            Self::Claude => (&home.claude_config_dir, ".claude"),
            Self::Codex => (&home.codex_home, ".codex"),
        };
        match override_dir.as_deref().filter(|dir| dir.is_absolute()) {
            Some(dir) => dir.to_path_buf(),
            None => home.home.join(default_dir),
        }
    }

    pub fn config_path(self, home: &HookHome) -> PathBuf {
        self.config_dir(home).join(match self {
            Self::Claude => "settings.json",
            Self::Codex => "hooks.json",
        })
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
    fn handler(self, agent: Agent) -> Value {
        let command = agent.command();
        let mut handler = match self {
            Self::Async => json!({"type": "command", "async": true, "command": command}),
            Self::Sync => json!({"type": "command", "timeout": 2, "command": command}),
        };
        if agent == Agent::Codex {
            handler["statusMessage"] = json!("Kanban");
        }
        handler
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

#[derive(Debug)]
pub struct UninstallAllReport {
    pub hooks: Vec<HookReport>,
    pub instructions: Vec<InstructionsReport>,
}

/// Uninstalls the hooks from every config either agent can use: the ones that `home` and the login shell
/// name, and the defaults. Then removes the agent instructions that Kanban has a record of. Reports the
/// configs that held hooks and every recorded file. Changes nothing if the login shell or the record cannot
/// be read, or if a file cannot be checked, in which case it reports only those files.
pub fn uninstall_all(
    home: &HookHome,
    login_shell: &LoginShell,
    timestamp_ms: u64,
) -> Result<UninstallAllReport, BoardError> {
    let [claude_config_dir, codex_home] = login_shell
        .variables(["CLAUDE_CONFIG_DIR", "CODEX_HOME"])
        .map_err(|error| BoardError::Unavailable(login_shell_advice(&error)))?;
    let in_login_shell = HookHome {
        home: home.home.clone(),
        claude_config_dir: Some(claude_config_dir.into()),
        codex_home: Some(codex_home.into()),
    };
    let default = HookHome {
        home: home.home.clone(),
        claude_config_dir: None,
        codex_home: None,
    };

    let mut found = Vec::new();
    let mut unreadable = Vec::new();
    for agent in Agent::ALL {
        let mut checked = HashSet::new();
        for home in [home, &in_login_shell, &default] {
            let directory = agent.config_dir(home);
            let resolved = fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone());
            if !checked.insert(resolved) {
                continue;
            }
            let mut report = status(home, agent);
            if report.state == HookState::NotFound {
                let error = match dangling_link(&directory) {
                    Ok(None) => continue,
                    Ok(Some(link)) => invalid_config(link, "link to a missing target"),
                    Err(error) => error,
                };
                report.error = Some(error.to_string());
            }
            if report.error.is_some() {
                unreadable.push(report);
            } else {
                found.push((agent, home));
            }
        }
    }
    let mut recorded = RecordedInstructions::open(home)?;
    let blocked = recorded
        .as_ref()
        .map_or_else(Vec::new, RecordedInstructions::blocked);
    if !unreadable.is_empty() || !blocked.is_empty() {
        return Ok(UninstallAllReport {
            hooks: unreadable,
            instructions: blocked,
        });
    }
    if let Some(recorded) = &mut recorded {
        recorded.clean_up()?;
    }
    Ok(UninstallAllReport {
        hooks: found
            .into_iter()
            .map(|(agent, home)| uninstall(home, agent, timestamp_ms))
            .filter(|report| report.changed || report.error.is_some())
            .collect(),
        instructions: recorded.map_or_else(Vec::new, |recorded| recorded.uninstall(timestamp_ms)),
    })
}

fn login_shell_advice(error: &io::Error) -> String {
    format!(
        "could not read CLAUDE_CONFIG_DIR and CODEX_HOME from your login shell: {error}
Nothing was changed, because a config that they name could be missed. To remove the hooks by hand:
  1. Run `~/.kanban/bin/kan hooks uninstall --agent claude --agent codex`. Name only the agents you use.
  2. If you use CLAUDE_CONFIG_DIR or CODEX_HOME, run it once with them set and once with them unset.
  3. Run `~/.kanban/bin/kan instructions uninstall --all`.
  4. Check that no agent config mentions `kanban-hook`, then delete Kanban's tools and only those:
     cd ~/.kanban/bin && rm -f kan kanban-hook .kanban-tools.json .kanban-tools.lock \
         .kanban-tools.recovery.json kan.kanban-tmp kanban-hook.kanban-tmp \
         kan.kanban-previous kanban-hook.kanban-previous \
         .kanban-tools.json.kanban-tmp .kanban-tools.recovery.json.kanban-tmp
If `brew uninstall --zap` ran this, run it again. It skips the hooks when `kan` is gone."
    )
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
    if !directory_exists(directory)? {
        report.state = HookState::NotFound;
        return match action {
            Action::Install(_) | Action::Uninstall(_) => {
                Err(BoardError::NotFound(directory.display().to_string()))
            }
            Action::Status | Action::Plan(_) => Ok(()),
        };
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

    let Comparison {
        installed,
        changes,
        timing_fixes,
    } = compare_handlers(hooks, agent);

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
        .map(|change| change.event.to_owned())
        .collect();
    report.events_to_fix = timing_fixes;
    let mut fragment = Map::new();
    if agent == Agent::Codex && original.is_none() {
        fragment.insert("description".into(), json!(CODEX_DESCRIPTION));
    }
    fragment.insert(
        "hooks".into(),
        Value::Object(
            changes
                .iter()
                .map(|change| (change.event.into(), json!([{"hooks": [change.handler]}])))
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
                document.insert("description".into(), json!(CODEX_DESCRIPTION));
            }
            let hooks = document
                .entry("hooks")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .unwrap();
            for change in changes {
                let groups = hooks
                    .entry(change.event)
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .unwrap();
                install_handler(groups, agent, change.handler, change.position);
            }
            write_config(report, &target, original.as_ref(), &document, timestamp_ms)?;
            report.state = HookState::Connected;
        }
        _ => {}
    }
    Ok(())
}

struct Comparison {
    installed: usize,
    changes: Vec<HandlerChange>,
    timing_fixes: Vec<String>,
}

struct HandlerChange {
    event: &'static str,
    handler: Value,
    /// The group and index of the handler to replace. Without one, the handler gets a group of its own.
    position: Option<(usize, usize)>,
}

fn compare_handlers(hooks: &Map<String, Value>, agent: Agent) -> Comparison {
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
                (timing.handler(agent), first_owned)
            }
        };
        changes.push(HandlerChange {
            event,
            handler,
            position,
        });
    }
    Comparison {
        installed,
        changes,
        timing_fixes,
    }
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
    let edit = FileEdit {
        path,
        target,
        original,
        resolve: config_target,
        timestamp_ms,
    };
    // Every hook edit stages under this name, and creating the file fails if it exists, so only one runs at a time.
    let staged = sidecar(target, STAGED_SUFFIX);
    edit.write(staged, &bytes, &mut report.backup_path)?;
    report.changed = true;
    Ok(())
}
