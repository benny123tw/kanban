//! Installs the text that tells Claude Code and Codex how to use the board.
//!
//! Claude Code gets a rule file of its own. Codex gets one block in its `AGENTS.md`, which also holds the user's
//! text. DESIGN §6.1 has the reasons for these rules.

mod record;
#[cfg(test)]
mod tests;
mod text;

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::archive::sync_directory;
use crate::config_file::{
    dangling_link, entry_at, exists, next_backup_path, read_file, remove_if_present, FileContents,
    FileEdit,
};
use crate::error::BoardError;
use crate::hooks::{Agent, HookHome};
use crate::tools::sha256_hex;
use record::{Entry, Installed, Store};
use text::{Found, Insertion};
pub use text::{TEMPLATE, TEMPLATE_REVISION};

const CLAUDE_RULE: &str = "rules/kanban.md";
const CODEX_FILE: &str = "AGENTS.md";
const CODEX_OVERRIDE: &str = "AGENTS.override.md";
const CLAIM_COMMAND: &str = "kan claim";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionsState {
    /// The agent has no config directory.
    NotFound,
    NotAdded,
    Added,
    /// Kanban's text, unchanged by the user, but not the current one.
    UpdateAvailable,
    /// Kanban installed the text and the user changed it.
    Edited,
    /// Kanban has no record of the text, or cannot tell which file or text is its own.
    Conflict,
    /// The file or Kanban's record cannot be read.
    Invalid,
}

impl InstructionsState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotAdded => "not_added",
            Self::Added => "added",
            Self::UpdateAvailable => "update_available",
            Self::Edited => "edited",
            Self::Conflict => "conflict",
            Self::Invalid => "invalid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Add,
    Update,
    /// Records text that is already there. The file stays as it is.
    Adopt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionsChange {
    pub kind: ChangeKind,
    /// The exact rule file, or the exact block with its markers.
    pub text: String,
    /// A unified diff of the whole file. Empty for `Adopt`.
    pub diff: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningKind {
    /// Another file keeps the agent from loading the instructions.
    NotLoaded,
    /// A file of the user's already tells the agent to use `kan`.
    OtherInstructions,
    /// A file that could cause one of the other warnings cannot be read.
    NotChecked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionsWarning {
    pub kind: WarningKind,
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug)]
pub struct InstructionsReport {
    pub agent: Agent,
    /// Where the agent looks for the file.
    pub file_path: PathBuf,
    /// The file that `file_path` leads to. They differ when a link is on the way.
    pub resolved_path: Option<PathBuf>,
    pub state: InstructionsState,
    /// Why the state is `Edited` or `Conflict`, or why an uninstall left the text, and what the user can do.
    pub reason: Option<String>,
    /// The text is the current one without a matching record, so `InstallRequest::adopt` would record it.
    pub adoptable: bool,
    /// Kanban's unchanged text as it was in the file before the command. A newer Kanban can have installed it.
    pub installed_text: Option<String>,
    pub warnings: Vec<InstructionsWarning>,
    /// What an install would change, or has changed.
    pub change: Option<InstructionsChange>,
    /// Ties an install or an uninstall to its preview. `None` when there was nothing to preview from.
    pub token: Option<String>,
    pub backup_path: Option<PathBuf>,
    /// The agent's file changed.
    pub changed: bool,
    pub error: Option<String>,
}

impl InstructionsReport {
    /// Call this as soon as the state holds, because a later step can still fail.
    fn reached(&mut self, state: InstructionsState) {
        self.state = state;
        self.reason = None;
        self.adoptable = false;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InstallRequest {
    pub agent: Agent,
    /// Take over text that is already current but not recorded.
    pub adopt: bool,
    /// Names the backup. Use the same time for the preview and the install to get the previewed name.
    pub timestamp_ms: u64,
}

pub fn status(home: &HookHome, agent: Agent) -> InstructionsReport {
    let path = file_path(home, agent);
    let inspection = match record::read(&home.home) {
        Ok(entries) => Inspection::new(agent, path, &entries),
        Err(error) => return unreadable_record(agent, path, &error),
    };
    let mut report = inspection.report();
    report.warnings = inspection.warnings();
    report
}

/// Shows what `install` would do with the same request. Writes nothing.
pub fn plan_install(home: &HookHome, request: InstallRequest) -> InstructionsReport {
    let path = file_path(home, request.agent);
    match record::read(&home.home) {
        Ok(entries) => preview(&Inspection::new(request.agent, path, &entries), request).0,
        Err(error) => unreadable_record(request.agent, path, &error),
    }
}

/// Installs or updates exactly what `plan_install` showed. `token` is the one in that report. If the file, its
/// location, or Kanban's record changed since, nothing is written and the report has an error.
pub fn install(home: &HookHome, request: InstallRequest, token: &str) -> InstructionsReport {
    let path = file_path(home, request.agent);
    let confirm = |entries: &[Entry]| {
        let inspection = Inspection::new(request.agent, path.clone(), entries);
        let (mut report, plan) = preview(&inspection, request);
        report.backup_path = None;
        if report.error.is_none() {
            report.error = inspection
                .refusal(&report, token)
                .map(|error| error.to_string());
        }
        (inspection, report, plan)
    };
    // A refused install must not create `~/.kanban`, which the lock does.
    let refused = match record::read(&home.home) {
        Ok(entries) => confirm(&entries).1,
        Err(error) => return unreadable_record(request.agent, path, &error),
    };
    if refused.error.is_some() {
        return refused;
    }
    let mut store = match Store::open(&home.home) {
        Ok(store) => store,
        Err(error) => return unreadable_record(request.agent, path, &error),
    };
    let (inspection, mut report, plan) = confirm(&store.entries);
    if report.error.is_some() {
        return report;
    }
    let result = inspection.discard_staged().and_then(|()| match plan {
        Some(plan) => inspection.apply(&mut store, plan, request.timestamp_ms, &mut report),
        None => inspection.finish(&mut store),
    });
    if let Err(error) = result {
        report.error = Some(error.to_string());
    }
    report
}

/// Removes Kanban's text from the file that `home` names. Text that the user changed stays, and Kanban forgets it.
pub fn uninstall(home: &HookHome, agent: Agent, timestamp_ms: u64) -> InstructionsReport {
    uninstall_unless(home, agent, timestamp_ms, |_| None)
}

/// Like `uninstall`, but only for what the user saw. `token` is the one that `plan_install` reported for the same
/// request. If the file, its location, or Kanban's record changed since, nothing is written and the report has an
/// error.
pub fn uninstall_confirmed(
    home: &HookHome,
    request: InstallRequest,
    token: &str,
) -> InstructionsReport {
    uninstall_unless(home, request.agent, request.timestamp_ms, |inspection| {
        inspection.change_since(&preview(inspection, request).0, token)
    })
}

fn uninstall_unless(
    home: &HookHome,
    agent: Agent,
    timestamp_ms: u64,
    refusal: impl FnOnce(&Inspection) -> Option<BoardError>,
) -> InstructionsReport {
    let path = file_path(home, agent);
    let mut store = match Store::open_existing(&home.home) {
        Ok(store) => store,
        Err(error) => return unreadable_record(agent, path, &error),
    };
    let entries = store.as_ref().map_or(&[][..], |store| &store.entries);
    let inspection = Inspection::new(agent, path, entries);
    if let Some(error) = refusal(&inspection) {
        let mut report = inspection.report();
        report.error = Some(error.to_string());
        return report;
    }
    if let Err(error) = store.as_mut().map_or(Ok(()), Store::clean_up) {
        return unreadable_record(agent, inspection.path, &error);
    }
    inspection.uninstall(store.as_mut(), timestamp_ms)
}

/// Removes Kanban's text from every file it is recorded in, wherever the environment points now.
pub fn uninstall_all(
    home: &HookHome,
    timestamp_ms: u64,
) -> Result<Vec<InstructionsReport>, BoardError> {
    let Some(mut recorded) = RecordedInstructions::open(home)? else {
        return Ok(Vec::new());
    };
    recorded.clean_up()?;
    Ok(recorded.uninstall(timestamp_ms))
}

/// Every recorded file, locked so that no other Kanban process changes one between a check and its removal.
pub(crate) struct RecordedInstructions(Store);

impl RecordedInstructions {
    pub(crate) fn open(home: &HookHome) -> Result<Option<Self>, BoardError> {
        Ok(Store::open_existing(&home.home)?.map(Self))
    }

    /// Reports only the files that an uninstall could not check.
    pub(crate) fn blocked(&self) -> Vec<InstructionsReport> {
        self.inspections()
            .filter_map(|inspection| {
                let error = inspection.uninstall_blocker()?;
                let mut report = inspection.report();
                report.error = Some(error);
                Some(report)
            })
            .collect()
    }

    /// Call this before `uninstall`, so that a record that cannot change stops the command before any file does.
    pub(crate) fn clean_up(&mut self) -> Result<(), BoardError> {
        self.0.clean_up()
    }

    pub(crate) fn uninstall(mut self, timestamp_ms: u64) -> Vec<InstructionsReport> {
        let inspections: Vec<_> = self.inspections().collect();
        inspections
            .into_iter()
            .map(|inspection| inspection.uninstall(Some(&mut self.0), timestamp_ms))
            .collect()
    }

    fn inspections(&self) -> impl Iterator<Item = Inspection> + '_ {
        let entries = &self.0.entries;
        entries
            .iter()
            .map(|entry| Inspection::new(entry.agent, entry.path.clone(), entries))
    }
}

fn file_path(home: &HookHome, agent: Agent) -> PathBuf {
    agent.config_dir(home).join(match agent {
        Agent::Claude => CLAUDE_RULE,
        Agent::Codex => CODEX_FILE,
    })
}

/// `None` when `path` is not one that `file_path` makes.
fn config_dir(agent: Agent, path: &Path) -> Option<&Path> {
    match agent {
        Agent::Claude if path.ends_with(CLAUDE_RULE) => path.parent()?.parent(),
        Agent::Codex if path.ends_with(CODEX_FILE) => path.parent(),
        _ => None,
    }
}

/// Follows every link on the way to `path`, which does not need to exist.
fn resolve(path: &Path) -> Result<PathBuf, BoardError> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) => match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) if error.kind() == io::ErrorKind::NotFound => {
                Ok(resolve(parent)?.join(name))
            }
            _ => Err(BoardError::io(path, error)),
        },
    }
}

/// What is at one agent's path, read once. Every command decides from this.
struct Inspection {
    agent: Agent,
    path: PathBuf,
    entry: Option<Entry>,
    place: Place,
}

enum Place {
    NoConfigDir,
    /// Links lead somewhere that Kanban must not write, or must not write without its record.
    Blocked(Blocked),
    Unreadable(BoardError),
    File {
        resolved: PathBuf,
        original: Option<FileContents>,
        text: Text,
    },
}

enum Blocked {
    /// This link leads nowhere.
    Dangling(PathBuf),
    /// The path led to another file when Kanban wrote it.
    Moved {
        resolved: PathBuf,
        recorded: PathBuf,
    },
    LinkedRule,
    /// The other agent's recorded text is in the same file.
    Shared {
        resolved: PathBuf,
        agent: Agent,
    },
}

enum Text {
    Absent,
    /// A recorded copy.
    Ours {
        range: Range<usize>,
        copy: Installed,
        current: bool,
    },
    /// Recorded, and changed since.
    Edited {
        range: Range<usize>,
        current: bool,
    },
    Unowned {
        range: Range<usize>,
        current: bool,
    },
    Ambiguous(&'static str),
}

impl Inspection {
    fn new(agent: Agent, path: PathBuf, entries: &[Entry]) -> Self {
        let resolved = resolve(&path);
        let leads_here = |entry: &&Entry| resolved.as_ref().ok() == Some(&entry.resolved_path);
        let mut own = entries.iter().filter(|entry| entry.agent == agent);
        let entry = own
            .clone()
            .find(|entry| entry.path == path)
            .or_else(|| own.find(leads_here));
        let other = entries
            .iter()
            .filter(|entry| entry.agent != agent)
            .find(leads_here);
        let place = match Self::blocked(agent, &path, &resolved, entry, other) {
            Ok(Some(blocked)) => Place::Blocked(blocked),
            Ok(None) => resolved
                .and_then(|resolved| Self::read(agent, &path, resolved, entry))
                .unwrap_or_else(Place::Unreadable),
            Err(error) => Place::Unreadable(error),
        };
        Self {
            entry: entry.cloned(),
            agent,
            path,
            place,
        }
    }

    fn blocked(
        agent: Agent,
        path: &Path,
        resolved: &Result<PathBuf, BoardError>,
        entry: Option<&Entry>,
        other: Option<&Entry>,
    ) -> Result<Option<Blocked>, BoardError> {
        if let Some(link) = dangling_link(path)? {
            return Ok(Some(Blocked::Dangling(link.to_owned())));
        }
        let is_link = entry_at(path)?.is_some_and(|entry| entry.is_symlink());
        if agent == Agent::Claude && is_link {
            return Ok(Some(Blocked::LinkedRule));
        }
        let Ok(resolved) = resolved else {
            return Ok(None);
        };
        if let Some(Entry { resolved_path, .. }) = entry {
            if resolved_path != resolved && (exists(path)? || exists(resolved_path)?) {
                return Ok(Some(Blocked::Moved {
                    resolved: resolved.clone(),
                    recorded: resolved_path.clone(),
                }));
            }
        }
        Ok(other.map(|other| Blocked::Shared {
            resolved: resolved.clone(),
            agent: other.agent,
        }))
    }

    fn read(
        agent: Agent,
        path: &Path,
        resolved: PathBuf,
        entry: Option<&Entry>,
    ) -> Result<Place, BoardError> {
        let directory = config_dir(agent, path).unwrap();
        match fs::metadata(directory) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                return Err(BoardError::io(
                    directory,
                    io::ErrorKind::NotADirectory.into(),
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Place::NoConfigDir),
            Err(error) => return Err(BoardError::io(directory, error)),
        }
        let original = read_file(&resolved)?;
        let text = match &original {
            Some(file) => Text::of(agent, &file.bytes, entry),
            None => Text::Absent,
        };
        Ok(Place::File {
            resolved,
            original,
            text,
        })
    }

    fn config_dir(&self) -> &Path {
        config_dir(self.agent, &self.path).unwrap()
    }

    fn original(&self) -> Option<&FileContents> {
        match &self.place {
            Place::File { original, .. } => original.as_ref(),
            _ => None,
        }
    }

    fn change_since(&self, report: &InstructionsReport, token: &str) -> Option<BoardError> {
        (report.token.as_deref() != Some(token)).then(|| {
            BoardError::Unavailable(format!(
                "{} or Kanban's record of it changed since the preview, so nothing was written. Try again",
                self.path.display()
            ))
        })
    }

    fn refusal(&self, report: &InstructionsReport, token: &str) -> Option<BoardError> {
        self.change_since(report, token).or_else(|| {
            matches!(self.place, Place::NoConfigDir)
                .then(|| BoardError::NotFound(self.config_dir().display().to_string()))
        })
    }

    fn installed_text(&self) -> Option<String> {
        let Place::File {
            original: Some(original),
            text: Text::Ours { range, .. },
            ..
        } = &self.place
        else {
            return None;
        };
        Some(String::from_utf8_lossy(&original.bytes[range.clone()]).into_owned())
    }

    fn report(&self) -> InstructionsReport {
        let (resolved_path, state, adoptable) = match &self.place {
            Place::NoConfigDir => (None, InstructionsState::NotFound, false),
            Place::Unreadable(_) => (None, InstructionsState::Invalid, false),
            Place::Blocked(blocked) => (blocked.resolved(), InstructionsState::Conflict, false),
            Place::File { resolved, text, .. } => {
                (Some(resolved), text.state(), text.is_adoptable())
            }
        };
        InstructionsReport {
            agent: self.agent,
            file_path: self.path.clone(),
            resolved_path: resolved_path.cloned(),
            state,
            reason: self.reason(),
            adoptable,
            installed_text: self.installed_text(),
            warnings: Vec::new(),
            change: None,
            token: None,
            backup_path: None,
            changed: false,
            error: match &self.place {
                Place::Unreadable(error) => Some(error.to_string()),
                _ => None,
            },
        }
    }

    fn reason(&self) -> Option<String> {
        let path = self.path.display();
        let (what, delete) = match self.agent {
            Agent::Claude => ("file", "delete the file"),
            Agent::Codex => ("block", "delete the block with both markers"),
        };
        let text = match &self.place {
            Place::NoConfigDir | Place::Unreadable(_) => return None,
            Place::Blocked(blocked) => return Some(self.blocked_reason(blocked)),
            Place::File { text, .. } => text,
        };
        Some(match text {
            Text::Absent | Text::Ours { .. } => return None,
            Text::Edited { .. } => format!(
                "You changed Kanban's {what} in {path}, so Kanban keeps your version. To get Kanban's text again, \
                 {delete}, then install."
            ),
            Text::Unowned { current: true, .. } => format!(
                "The {what} in {path} is Kanban's current text, but Kanban has no record of adding it, so Kanban \
                 leaves it alone. Kanban can adopt it as it is."
            ),
            Text::Unowned { current: false, .. } => format!(
                "Kanban has no record of adding the {what} in {path}, so Kanban leaves it alone. To install \
                 Kanban's text, move yours elsewhere or {delete}, then install."
            ),
            Text::Ambiguous(markers) => format!(
                "{path} has {markers}, so Kanban cannot tell which text is its own. Delete the extra markers, \
                 then try again."
            ),
        })
    }

    fn blocked_reason(&self, blocked: &Blocked) -> String {
        let path = self.path.display();
        match blocked {
            Blocked::Dangling(link) => format!(
                "{} is a link to a missing target. Restore the target or delete the link, then try again.",
                link.display()
            ),
            Blocked::Moved { resolved, recorded } => {
                let (resolved, recorded) = (resolved.display(), recorded.display());
                format!(
                    "Kanban added its text to {recorded}, but {path} now leads to {resolved}. Make it lead to \
                     {recorded} again, then try again. If you do not want that, delete Kanban's text from both \
                     files by hand, then delete the entry for {path} from ~/.kanban/instructions.json."
                )
            }
            Blocked::LinkedRule => format!(
                "{path} is a link, and Kanban writes this rule only as a file. Delete the link, then try again."
            ),
            Blocked::Shared { agent, .. } => format!(
                "{path} is the same file as Kanban's instructions for {}. Give each agent its own file, then try \
                 again.",
                agent.display_name()
            ),
        }
    }

    fn warnings(&self) -> Vec<InstructionsWarning> {
        let directory = self.config_dir();
        let mut warnings = Vec::new();
        let not_checked = |path: PathBuf, error: BoardError| InstructionsWarning {
            kind: WarningKind::NotChecked,
            message: format!("{} could not be checked: {error}", path.display()),
            path,
        };
        let mut check = |path: PathBuf, kind, applies: &dyn Fn(&[u8]) -> bool, message: &str| {
            warnings.push(match read_file(&path) {
                Ok(Some(file)) if applies(&file.bytes) => InstructionsWarning {
                    kind,
                    message: format!("{} {message}", path.display()),
                    path,
                },
                Ok(_) => return,
                Err(error) => not_checked(path, error),
            });
        };
        let mentions_claim = |bytes: &[u8]| text::contains(bytes, CLAIM_COMMAND);
        let duplicate = "also tells the agent to use `kan claim`. Kanban does not change that text, so the agent \
                         can get both.";
        match self.agent {
            Agent::Claude => {
                let rules = directory.join("rules");
                let listed = fs::read_dir(&rules).and_then(Iterator::collect::<Result<Vec<_>, _>>);
                let (entries, error) = match listed {
                    Ok(entries) => (entries, None),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), None),
                    Err(error) => (Vec::new(), Some(error)),
                };
                let mut files: Vec<_> = entries
                    .into_iter()
                    .map(|rule| rule.path())
                    .filter(|rule| rule.extension().is_some_and(|extension| extension == "md"))
                    .filter(|rule| *rule != self.path && !rule.is_dir())
                    .collect();
                files.sort();
                files.insert(0, directory.join("CLAUDE.md"));
                for file in files {
                    check(
                        file,
                        WarningKind::OtherInstructions,
                        &mentions_claim,
                        duplicate,
                    );
                }
                if let Some(error) = error {
                    let error = BoardError::io(&rules, error);
                    warnings.push(not_checked(rules, error));
                }
            }
            Agent::Codex => {
                check(
                    directory.join(CODEX_OVERRIDE),
                    WarningKind::NotLoaded,
                    &|bytes| !bytes.trim_ascii().is_empty(),
                    "is not empty, so Codex reads it instead of AGENTS.md and does not load Kanban's block.",
                );
                if matches!(&self.place, Place::File { .. }) {
                    check(
                        self.path.clone(),
                        WarningKind::OtherInstructions,
                        &|bytes| match text::find(Agent::Codex, bytes) {
                            Found::Text(block) => {
                                mentions_claim(&bytes[..block.start])
                                    || mentions_claim(&bytes[block.end..])
                            }
                            Found::Absent => mentions_claim(bytes),
                            Found::Ambiguous(_) => false,
                        },
                        duplicate,
                    );
                }
            }
        }
        warnings
    }

    /// The change that `adopt` and the current text call for, or `None` if there is nothing to do.
    fn plan(&self, adopt: bool) -> Option<Plan> {
        let Place::File {
            resolved,
            original,
            text,
        } = &self.place
        else {
            return None;
        };
        let file = original.as_ref().map_or(&[][..], |file| &file.bytes);
        let entry = |installed, replacing| Entry {
            agent: self.agent,
            path: match &self.entry {
                Some(entry) => entry.path.clone(),
                None => self.path.clone(),
            },
            resolved_path: resolved.clone(),
            installed,
            replacing,
            staged: None,
        };
        match text {
            Text::Absent => {
                let insertion = Insertion::new(self.agent, file);
                let installed = Installed {
                    sha256: sha256_hex(insertion.text.as_bytes()),
                    revision: TEMPLATE_REVISION,
                    separator_before: insertion.before.clone(),
                    separator_after: insertion.after.clone(),
                    created_file: original.is_none(),
                };
                Some(Plan {
                    kind: ChangeKind::Add,
                    file: insertion.append_to(file),
                    text: insertion.text,
                    entry: entry(installed, None),
                })
            }
            Text::Ours { range, copy, .. }
                if text.state() == InstructionsState::UpdateAvailable =>
            {
                let replacement = text::replacement(self.agent, &file[range.clone()]);
                let installed = Installed {
                    sha256: sha256_hex(replacement.as_bytes()),
                    revision: TEMPLATE_REVISION,
                    ..copy.clone()
                };
                Some(Plan {
                    kind: ChangeKind::Update,
                    file: [
                        &file[..range.start],
                        replacement.as_bytes(),
                        &file[range.end..],
                    ]
                    .concat(),
                    text: replacement,
                    entry: entry(installed, Some(copy.clone())),
                })
            }
            Text::Edited {
                range,
                current: true,
            }
            | Text::Unowned {
                range,
                current: true,
            } if adopt => {
                let text = &file[range.clone()];
                let installed = Installed {
                    sha256: sha256_hex(text),
                    revision: TEMPLATE_REVISION,
                    separator_before: String::new(),
                    separator_after: String::new(),
                    created_file: false,
                };
                Some(Plan {
                    kind: ChangeKind::Adopt,
                    file: file.to_vec(),
                    text: String::from_utf8_lossy(text).into_owned(),
                    entry: entry(installed, None),
                })
            }
            _ => None,
        }
    }

    fn apply(
        &self,
        store: &mut Store,
        plan: Plan,
        timestamp_ms: u64,
        report: &mut InstructionsReport,
    ) -> Result<(), BoardError> {
        let added = InstructionsState::Added;
        if plan.kind != ChangeKind::Adopt {
            self.write(store, &plan.entry, &plan.file, added, timestamp_ms, report)?;
        }
        store.put(Entry {
            replacing: None,
            ..plan.entry
        })?;
        report.reached(added);
        Ok(())
    }

    /// Replaces the agent's file, which brings it to `state`. Saves `entry` first, so that the record always covers
    /// what is on the disk.
    fn write(
        &self,
        store: &mut Store,
        entry: &Entry,
        bytes: &[u8],
        state: InstructionsState,
        timestamp_ms: u64,
        report: &mut InstructionsReport,
    ) -> Result<(), BoardError> {
        let before = store.entries.clone();
        let entry = Entry {
            // Random, because a Kanban with another home, and so another lock, can write the same file.
            staged: Some(RandomState::new().hash_one(())),
            ..entry.clone()
        };
        let target = &entry.resolved_path;
        let staged = entry.staged_path().unwrap();
        store.put(entry.clone())?;
        checkpoint(Step::Recorded);
        let edit = self.edit(target, self.original(), timestamp_ms);
        let written =
            create_parent(target).and_then(|()| edit.write(staged, bytes, &mut report.backup_path));
        if let Err(error) = written {
            // An entry that is ahead of its file is harmless, so a failure to undo it is not worth reporting.
            let _ = store.save(before);
            return Err(error);
        }
        report.changed = true;
        report.reached(state);
        checkpoint(Step::Written);
        sync_directory(target.parent().unwrap())
    }

    /// Completes the record of an install that stopped after it wrote the file.
    fn finish(&self, store: &mut Store) -> Result<(), BoardError> {
        match (&self.entry, &self.place) {
            (
                Some(entry),
                Place::File {
                    text: Text::Ours { copy, .. },
                    ..
                },
            ) if entry.replacing.is_some() || entry.staged.is_some() => store.put(Entry {
                installed: copy.clone(),
                replacing: None,
                staged: None,
                ..entry.clone()
            }),
            _ => Ok(()),
        }
    }

    /// Removes the staged file that an interrupted write left. The record names it, so no other file can go.
    fn discard_staged(&self) -> Result<(), BoardError> {
        let Some(staged) = self.entry.as_ref().and_then(Entry::staged_path) else {
            return Ok(());
        };
        if entry_at(&staged)?.is_some() {
            remove_if_present(&staged)?;
            // The record drops the name next, and then nothing could identify the file if it came back.
            sync_directory(staged.parent().unwrap())?;
        }
        Ok(())
    }

    /// Why an uninstall must keep the record and change nothing here.
    fn uninstall_blocker(&self) -> Option<String> {
        match &self.place {
            Place::Unreadable(error) => Some(error.to_string()),
            Place::Blocked(blocked @ Blocked::Dangling(_)) => Some(self.blocked_reason(blocked)),
            Place::Blocked(blocked) if self.entry.is_some() => Some(self.blocked_reason(blocked)),
            Place::Blocked(_) | Place::NoConfigDir | Place::File { .. } => None,
        }
    }

    fn uninstall(&self, store: Option<&mut Store>, timestamp_ms: u64) -> InstructionsReport {
        let mut report = self.report();
        if let Some(error) = self.uninstall_blocker() {
            report.error = Some(error);
            return report;
        }
        if let (Some(store), Some(entry)) = (store, &self.entry) {
            let removed = self
                .discard_staged()
                .and_then(|()| self.remove_text(store, entry, timestamp_ms, &mut report))
                .and_then(|()| store.remove(entry));
            if let Err(error) = removed {
                report.error = Some(error.to_string());
                return report;
            }
        }
        let path = self.path.display();
        report.reason = match (&self.place, &self.entry) {
            (Place::File { text, .. }, _) if !text.is_kept() => None,
            (Place::File { .. }, Some(_)) => Some(format!(
                "You changed Kanban's text in {path}, so it stays there and Kanban no longer tracks it. Delete it \
                 by hand if you do not want it."
            )),
            (Place::File { .. }, None) => Some(format!(
                "Kanban has no record of adding the text in {path}, so it stays there. Delete it by hand if you do \
                 not want it."
            )),
            _ => report.reason,
        };
        report
    }

    fn remove_text(
        &self,
        store: &mut Store,
        entry: &Entry,
        timestamp_ms: u64,
        report: &mut InstructionsReport,
    ) -> Result<(), BoardError> {
        let Place::File {
            resolved,
            original: Some(original),
            text: Text::Ours { range, copy, .. },
        } = &self.place
        else {
            return Ok(());
        };
        let rest = text::remove(
            &original.bytes,
            range.clone(),
            &copy.separator_before,
            &copy.separator_after,
        );
        let not_added = InstructionsState::NotAdded;
        // A rule file is Kanban's text and nothing else, even if Kanban adopted it.
        if rest.is_empty() && (copy.created_file || self.agent == Agent::Claude) {
            self.edit(resolved, Some(original), timestamp_ms).delete()?;
            report.changed = true;
            report.reached(not_added);
            checkpoint(Step::Written);
            sync_directory(resolved.parent().unwrap())
        } else {
            self.write(store, entry, &rest, not_added, timestamp_ms, report)
        }
    }

    fn edit<'a>(
        &'a self,
        target: &'a Path,
        original: Option<&'a FileContents>,
        timestamp_ms: u64,
    ) -> FileEdit<'a> {
        FileEdit {
            path: &self.path,
            target,
            original,
            resolve,
            timestamp_ms,
        }
    }
}

impl Blocked {
    fn resolved(&self) -> Option<&PathBuf> {
        match self {
            Self::Moved { resolved, .. } | Self::Shared { resolved, .. } => Some(resolved),
            Self::Dangling(_) | Self::LinkedRule => None,
        }
    }
}

impl Text {
    fn of(agent: Agent, file: &[u8], entry: Option<&Entry>) -> Self {
        let range = match text::find(agent, file) {
            Found::Absent => return Self::Absent,
            Found::Ambiguous(markers) => return Self::Ambiguous(markers),
            Found::Text(range) => range,
        };
        let found = &file[range.clone()];
        let current = text::is_current(agent, found);
        let Some(entry) = entry else {
            return Self::Unowned { range, current };
        };
        match entry.copy_matching(found).cloned() {
            None => Self::Edited { range, current },
            Some(copy) => Self::Ours {
                range,
                copy,
                current,
            },
        }
    }

    fn state(&self) -> InstructionsState {
        match self {
            Self::Absent => InstructionsState::NotAdded,
            // An older `kan` must not put an older text back.
            Self::Ours { copy, current, .. } if *current || copy.revision > TEMPLATE_REVISION => {
                InstructionsState::Added
            }
            Self::Ours { .. } => InstructionsState::UpdateAvailable,
            Self::Edited { .. } => InstructionsState::Edited,
            Self::Unowned { .. } | Self::Ambiguous(_) => InstructionsState::Conflict,
        }
    }

    /// An uninstall leaves text that is not a recorded copy.
    fn is_kept(&self) -> bool {
        !matches!(self, Self::Absent | Self::Ours { .. })
    }

    fn is_adoptable(&self) -> bool {
        matches!(
            self,
            Self::Unowned { current: true, .. } | Self::Edited { current: true, .. }
        )
    }
}

struct Plan {
    kind: ChangeKind,
    text: String,
    /// The whole file after the change.
    file: Vec<u8>,
    entry: Entry,
}

/// The report for a planned install, with an error if the state does not allow one.
fn preview(inspection: &Inspection, request: InstallRequest) -> (InstructionsReport, Option<Plan>) {
    let mut report = inspection.report();
    report.warnings = inspection.warnings();
    if report.error.is_some() {
        return (report, None);
    }
    let plan = inspection.plan(request.adopt);
    match &plan {
        Some(plan) => {
            let old = inspection.original().map(|file| file.bytes.as_slice());
            let mut diff = String::new();
            if plan.kind != ChangeKind::Adopt {
                diff = text::unified_diff(&inspection.path, old, &plan.file);
                if old.is_some() {
                    match next_backup_path(&inspection.path, request.timestamp_ms) {
                        Ok(backup) => report.backup_path = Some(backup),
                        Err(error) => report.error = Some(error.to_string()),
                    }
                }
            }
            report.change = Some(InstructionsChange {
                kind: plan.kind,
                text: plan.text.clone(),
                diff,
            });
        }
        None => {
            let refused = matches!(
                report.state,
                InstructionsState::Edited | InstructionsState::Conflict
            );
            if refused {
                report.error.clone_from(&report.reason);
            }
        }
    }
    report.token = Some(token(inspection, plan.as_ref()));
    (report, plan)
}

/// Covers everything that a change depends on: both paths, the file's bytes, the record entry, and the new text.
fn token(inspection: &Inspection, plan: Option<&Plan>) -> String {
    let resolved = match &inspection.place {
        Place::File { resolved, .. } => Some(resolved),
        _ => None,
    };
    let path_bytes = |path: &PathBuf| path.as_os_str().as_encoded_bytes().to_vec();
    let parts = [
        Some(path_bytes(&inspection.path)),
        resolved.map(path_bytes),
        inspection.original().map(|file| file.bytes.clone()),
        inspection
            .entry
            .as_ref()
            .map(|entry| format!("{entry:?}").into_bytes()),
        plan.map(|plan| format!("{:?} {}", plan.kind, plan.text).into_bytes()),
    ];
    let mut hash = Sha256::new();
    for part in parts {
        match part {
            None => hash.update([0]),
            Some(bytes) => {
                hash.update([1]);
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
        }
    }
    sha256_hex(&hash.finalize())
}

fn unreadable_record(agent: Agent, path: PathBuf, error: &BoardError) -> InstructionsReport {
    InstructionsReport {
        agent,
        file_path: path,
        resolved_path: None,
        state: InstructionsState::Invalid,
        reason: None,
        adoptable: false,
        installed_text: None,
        warnings: Vec::new(),
        change: None,
        token: None,
        backup_path: None,
        changed: false,
        error: Some(error.to_string()),
    }
}

fn create_parent(path: &Path) -> Result<(), BoardError> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent).map_err(|error| BoardError::io(parent, error))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Recorded,
    Written,
}

#[cfg(test)]
thread_local! {
    static CRASH_AT: std::cell::Cell<Option<Step>> = const { std::cell::Cell::new(None) };
}

/// Lets a test stop between two steps, as a crash would.
fn checkpoint(step: Step) {
    #[cfg(test)]
    assert!(CRASH_AT.get() != Some(step), "crashed at {step:?}");
    #[cfg(not(test))]
    let _ = step;
}
