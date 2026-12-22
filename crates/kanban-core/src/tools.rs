//! `kanban-hook` is never run to learn its version: it would treat its input as a hook event. A replacement is a small
//! transaction. It writes a journal, stages the new files, keeps a copy of each file it replaces, renames the staged
//! files into place, writes the record, then removes the journal and the copies. The next install or launch reads a
//! leftover journal and finishes the transaction, or rolls it back, but only when every tool is still in one of the two
//! states the journal names.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config_file::{remove_if_present, sidecar, STAGED_SUFFIX};
use crate::error::BoardError;
use crate::lock::lock_exclusive;

pub const TOOL_NAMES: [&str; 2] = ["kan", "kanban-hook"];
const BIN_DIR: &str = ".kanban/bin";
pub const RECORD_FILE: &str = ".kanban-tools.json";
pub const RECOVERY_FILE: &str = ".kanban-tools.recovery.json";
const LOCK_FILE: &str = ".kanban-tools.lock";
const PREVIOUS_SUFFIX: &str = ".kanban-previous";
#[cfg(unix)]
const TOOL_MODE: u32 = 0o755;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleVersion {
    pub version: String,
    pub build: u64,
}

impl BundleVersion {
    pub fn is_newer_than(&self, other: &BundleVersion) -> bool {
        match (parse_version(&self.version), parse_version(&other.version)) {
            (Some(mine), Some(theirs)) => (mine, self.build) > (theirs, other.build),
            _ => false,
        }
    }
}

fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    let parsed = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(parsed)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRecord {
    pub version: String,
    pub build: u64,
    pub sha256: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_from: Option<BundleVersion>,
}

impl ToolRecord {
    pub fn bundle(&self) -> BundleVersion {
        BundleVersion {
            version: self.version.clone(),
            build: self.build,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    target: Option<BundleVersion>,
    updated_from: Option<BundleVersion>,
    sha256: BTreeMap<String, String>,
    previous: BTreeMap<String, Prior>,
}

/// Recovery tells this apart from anything that appeared at the path later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Prior {
    Missing,
    File { sha256: String },
    Link { target: PathBuf },
}

impl Prior {
    fn of(installed: Option<&Installed>) -> Option<Prior> {
        match installed {
            None => Some(Prior::Missing),
            Some(tool) => match (&tool.link_target, tool.regular, tool.hash()) {
                (Some(target), _, _) => Some(Prior::Link {
                    target: target.clone(),
                }),
                (None, true, Some(sha256)) => Some(Prior::File { sha256 }),
                _ => None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolFile {
    pub name: &'static str,
    pub path: PathBuf,
    pub present: bool,
    pub matches_app: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolsAssessment {
    pub state: ToolsState,
    pub files: Vec<ToolFile>,
    pub record: Option<ToolRecord>,
    pub record_matches: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolInstallState {
    Installed,
    Same,
    MissingSource,
    Kept,
}

#[derive(Debug, Serialize)]
pub struct ToolInstallResult {
    pub file_path: PathBuf,
    pub state: Option<ToolInstallState>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    IfMissing,
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovered {
    Finished,
    RolledBack,
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchUpdate {
    pub recovered: Option<Recovered>,
    pub updated: bool,
    pub assessment: ToolsAssessment,
}

pub fn bin_dir(home: &Path) -> PathBuf {
    home.join(BIN_DIR)
}

pub fn assess(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
) -> Result<ToolsAssessment, BoardError> {
    let bin = bin_dir(home);
    let linked_folder = linked_folder(home)?;
    let mut files = Vec::new();
    let mut hashes = BTreeMap::new();
    let mut missing_source = false;
    let mut not_a_file = false;
    for name in TOOL_NAMES {
        let source = read_tool(&source_dir.join(name))?;
        missing_source |= source.is_none();
        let path = bin.join(name);
        let installed = read_installed(&path)?;
        not_a_file |= installed.as_ref().is_some_and(|tool| !tool.regular);
        let matches_app = !linked_folder
            && matches!((&source, &installed), (Some(app), Some(tool)) if tool.same_as(app));
        hashes.insert(name, installed.as_ref().and_then(Installed::hash));
        files.push(ToolFile {
            name,
            path,
            present: installed.is_some(),
            matches_app,
        });
    }
    let record = if linked_folder {
        None
    } else {
        read_json::<ToolRecord>(&bin.join(RECORD_FILE))
    };
    let record_matches = record
        .as_ref()
        .is_some_and(|record| matches_record(record, &hashes));
    let interrupted = !linked_folder && fs::symlink_metadata(bin.join(RECOVERY_FILE)).is_ok();
    let state = if missing_source {
        ToolsState::NoSource
    } else if linked_folder {
        ToolsState::LinkedFolder
    } else if interrupted {
        ToolsState::Interrupted
    } else if files.iter().all(|file| file.matches_app) {
        ToolsState::Current
    } else if files.iter().all(|file| !file.present) {
        ToolsState::Missing
    } else if not_a_file {
        ToolsState::NotAFile
    } else {
        match &record {
            None => ToolsState::NotRecorded,
            Some(record) if !matches_record(record, &hashes) => ToolsState::Changed,
            Some(record) if bundle.is_some_and(|bundle| bundle.is_newer_than(&record.bundle())) => {
                ToolsState::Upgradable
            }
            Some(_) => ToolsState::NotNewer,
        }
    };
    Ok(ToolsAssessment {
        state,
        files,
        record,
        record_matches,
    })
}

fn matches_record(record: &ToolRecord, hashes: &BTreeMap<&str, Option<String>>) -> bool {
    TOOL_NAMES
        .iter()
        .all(|name| hashes[name].is_some() && record.sha256.get(*name) == hashes[name].as_ref())
}

/// Writes through a link would land somewhere Kanban does not own.
fn linked_folder(home: &Path) -> Result<bool, BoardError> {
    for path in [home.join(".kanban"), bin_dir(home)] {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(BoardError::io(path, error)),
        }
    }
    Ok(false)
}

fn refuse_linked_folder(home: &Path) -> Result<(), BoardError> {
    if linked_folder(home)? {
        return Err(BoardError::Invalid(format!(
            "{} or {} is a link, so Kanban does not install through it. Make it a folder, then try again.",
            home.join(".kanban").display(),
            bin_dir(home).display()
        )));
    }
    Ok(())
}

pub fn install_tools(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
    mode: InstallMode,
) -> Vec<ToolInstallResult> {
    install_with(source_dir, home, bundle, mode, &mut |from, to| {
        fs::rename(from, to)
    })
}

#[doc(hidden)]
pub fn install_with(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
    mode: InstallMode,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Vec<ToolInstallResult> {
    let bin = bin_dir(home);
    let result = refuse_linked_folder(home)
        .and_then(|()| fs::create_dir_all(&bin).map_err(|error| BoardError::io(&bin, error)))
        .and_then(|()| ToolsLock::acquire(&bin))
        .and_then(|_lock| {
            refuse_linked_folder(home)?;
            recover(source_dir, &bin, rename)?;
            Ok(install_locked(source_dir, &bin, bundle, None, mode, rename))
        });
    result.unwrap_or_else(|error| failed_results(&bin, &error))
}

fn failed_results(bin: &Path, error: &BoardError) -> Vec<ToolInstallResult> {
    TOOL_NAMES
        .iter()
        .map(|name| ToolInstallResult {
            file_path: bin.join(name),
            state: None,
            error: Some(error.to_string()),
        })
        .collect()
}

pub fn update_at_launch(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
) -> Result<LaunchUpdate, BoardError> {
    update_at_launch_with(source_dir, home, bundle, &mut |from, to| {
        fs::rename(from, to)
    })
}

#[doc(hidden)]
pub fn update_at_launch_with(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<LaunchUpdate, BoardError> {
    let bin = bin_dir(home);
    if linked_folder(home)? || !bin.is_dir() {
        return Ok(LaunchUpdate {
            recovered: None,
            updated: false,
            assessment: assess(source_dir, home, bundle)?,
        });
    }
    let _lock = ToolsLock::acquire(&bin)?;
    refuse_linked_folder(home)?;
    let recovered = recover(source_dir, &bin, rename)?;
    let before = assess(source_dir, home, bundle)?;
    if before.state != ToolsState::Upgradable {
        return Ok(LaunchUpdate {
            recovered,
            updated: false,
            assessment: before,
        });
    }
    let from = before.record.as_ref().map(ToolRecord::bundle);
    let results = install_locked(source_dir, &bin, bundle, from, InstallMode::Replace, rename);
    if let Some(error) = results.iter().find_map(|result| result.error.clone()) {
        return Err(BoardError::Unavailable(error));
    }
    Ok(LaunchUpdate {
        recovered,
        updated: true,
        assessment: assess(source_dir, home, bundle)?,
    })
}

/// The caller holds the lock and has run `recover`.
fn install_locked(
    source_dir: &Path,
    bin: &Path,
    bundle: Option<&BundleVersion>,
    updated_from: Option<BundleVersion>,
    mode: InstallMode,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Vec<ToolInstallResult> {
    let mut results: Vec<ToolInstallResult> = TOOL_NAMES
        .iter()
        .map(|name| ToolInstallResult {
            file_path: bin.join(name),
            state: None,
            error: None,
        })
        .collect();

    let mut sources = Vec::new();
    let mut installed = Vec::new();
    for (index, name) in TOOL_NAMES.iter().enumerate() {
        let source = read_tool(&source_dir.join(name));
        let existing = read_installed(&results[index].file_path);
        match (source, existing) {
            (Ok(source), Ok(existing)) => {
                sources.push(source);
                installed.push(existing);
            }
            (Err(error), _) | (_, Err(error)) => return failed_results(bin, &error),
        }
    }
    // A pair is replaced together or not at all, so one missing app copy stops both.
    if let Some(missing) = TOOL_NAMES
        .iter()
        .zip(&sources)
        .find_map(|(name, source)| source.is_none().then_some(*name))
    {
        for (index, source) in sources.iter().enumerate() {
            if source.is_none() {
                results[index].state = Some(ToolInstallState::MissingSource);
            } else {
                results[index].error = Some(format!(
                    "Not changed, because this app has no copy of {missing}"
                ));
            }
        }
        return results;
    }
    let sources: Vec<Tool> = sources.into_iter().map(Option::unwrap).collect();
    if mode == InstallMode::IfMissing && installed.iter().any(Option::is_some) {
        for result in &mut results {
            result.state = Some(ToolInstallState::Kept);
        }
        return results;
    }

    let pending: Vec<usize> = (0..TOOL_NAMES.len())
        .filter(|&index| {
            !installed[index]
                .as_ref()
                .is_some_and(|tool| tool.same_as(&sources[index]))
        })
        .collect();
    let mut previous = BTreeMap::new();
    for &index in &pending {
        let Some(prior) = Prior::of(installed[index].as_ref()) else {
            let error = BoardError::Invalid(format!(
                "{} is not a file or a link, so Kanban leaves it alone",
                results[index].file_path.display()
            ));
            return failed_results(bin, &error);
        };
        previous.insert(TOOL_NAMES[index].to_string(), prior);
    }
    // Recording the same pair again keeps how it got there.
    let updated_from = updated_from.or_else(|| {
        let record = read_json::<ToolRecord>(&bin.join(RECORD_FILE))?;
        let same_pair = Some(&record.bundle()) == bundle
            && TOOL_NAMES
                .iter()
                .zip(&sources)
                .all(|(name, source)| record.sha256.get(*name) == Some(&sha256_hex(&source.bytes)));
        if same_pair {
            record.updated_from
        } else {
            None
        }
    });
    let journal = Journal {
        target: bundle.cloned(),
        updated_from,
        sha256: TOOL_NAMES
            .iter()
            .zip(&sources)
            .map(|(name, source)| (name.to_string(), sha256_hex(&source.bytes)))
            .collect(),
        previous,
    };
    let journal_path = bin.join(RECOVERY_FILE);
    let prepared = remove_leftovers(bin)
        .and_then(|()| write_json(&journal_path, &journal))
        .and_then(|()| {
            pending.iter().try_for_each(|&index| {
                let destination = &results[index].file_path;
                stage(destination, &sources[index])?;
                keep_previous(destination)
            })
        });
    if let Err(error) = prepared {
        let _ = remove_leftovers(bin);
        let _ = remove_if_present(&journal_path);
        return failed_results(bin, &error);
    }
    for (index, result) in results.iter_mut().enumerate() {
        if !pending.contains(&index) {
            result.state = Some(ToolInstallState::Same);
        }
    }
    for &index in &pending {
        let destination = results[index].file_path.clone();
        if let Err(error) = rename(&sidecar(&destination, STAGED_SUFFIX), &destination) {
            let error = BoardError::io(&destination, error);
            for result in results.iter_mut().filter(|result| result.state.is_none()) {
                result.error = Some(error.to_string());
            }
            return results;
        }
        results[index].state = Some(ToolInstallState::Installed);
    }
    if let Err(error) = commit(bin, &journal) {
        for result in &mut results {
            result.error = Some(error.to_string());
        }
    }
    results
}

fn commit(bin: &Path, journal: &Journal) -> Result<(), BoardError> {
    if let Some(target) = &journal.target {
        let record = ToolRecord {
            version: target.version.clone(),
            build: target.build,
            sha256: journal.sha256.clone(),
            updated_from: journal.updated_from.clone(),
        };
        write_json(&bin.join(RECORD_FILE), &record)?;
    }
    remove_leftovers(bin)?;
    remove_if_present(&bin.join(RECOVERY_FILE))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Previous,
    Target,
}

/// The caller holds the lock.
fn recover(
    source_dir: &Path,
    bin: &Path,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<Option<Recovered>, BoardError> {
    let journal_path = bin.join(RECOVERY_FILE);
    match fs::symlink_metadata(&journal_path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BoardError::io(journal_path, error)),
    }
    // A journal that cannot be read now may be readable later, so its copies stay; one that does not parse never will.
    if !fs::symlink_metadata(&journal_path).is_ok_and(|metadata| metadata.is_file()) {
        return abandon(bin);
    }
    let bytes = fs::read(&journal_path).map_err(|error| BoardError::io(&journal_path, error))?;
    let Ok(journal) = serde_json::from_slice::<Journal>(&bytes) else {
        return abandon(bin);
    };

    let mut phases = BTreeMap::new();
    for name in TOOL_NAMES {
        let Some(target) = journal.sha256.get(name) else {
            return abandon(bin);
        };
        let installed = read_installed(&bin.join(name))?;
        let phase = if installed
            .as_ref()
            .is_some_and(|tool| tool.is_target(target))
        {
            Phase::Target
        } else if journal
            .previous
            .get(name)
            .is_some_and(|prior| Prior::of(installed.as_ref()).as_ref() == Some(prior))
        {
            Phase::Previous
        } else {
            return abandon(bin);
        };
        phases.insert(name, phase);
    }

    // Finish when every tool still to be renamed has a staged file with the right bytes and mode, or this app
    // still ships those bytes. Everything is prepared before the first rename, so a second crash can still recover.
    let mut sources = BTreeMap::new();
    for (name, phase) in &phases {
        if *phase == Phase::Target {
            continue;
        }
        let target = &journal.sha256[*name];
        let staged = sidecar(&bin.join(name), STAGED_SUFFIX);
        if read_installed(&staged)?.is_some_and(|tool| tool.is_target(target)) {
            sources.insert(*name, None);
        } else if let Some(app) =
            read_tool(&source_dir.join(name))?.filter(|tool| &sha256_hex(&tool.bytes) == target)
        {
            sources.insert(*name, Some(app));
        }
    }
    let can_finish = phases
        .iter()
        .all(|(name, phase)| *phase == Phase::Target || sources.contains_key(name));
    if can_finish {
        for (name, app) in &sources {
            let destination = bin.join(name);
            if !previous_copy_matches(&destination, &journal.previous[*name])? {
                remove_if_present(&sidecar(&destination, PREVIOUS_SUFFIX))?;
                keep_previous(&destination)?;
            }
            if let Some(app) = app {
                remove_if_present(&sidecar(&destination, STAGED_SUFFIX))?;
                stage(&destination, app)?;
            }
        }
        for name in sources.keys() {
            let destination = bin.join(name);
            rename(&sidecar(&destination, STAGED_SUFFIX), &destination)
                .map_err(|error| BoardError::io(&destination, error))?;
        }
        commit(bin, &journal)?;
        return Ok(Some(Recovered::Finished));
    }

    // Roll back the tools already renamed, from the copies kept before each rename. A tool the journal does not
    // list was already in place and stays.
    let mut restore = Vec::new();
    for (name, phase) in &phases {
        let Some(prior) = journal.previous.get(*name) else {
            continue;
        };
        if *phase == Phase::Previous {
            continue;
        }
        let destination = bin.join(name);
        if *prior != Prior::Missing && !previous_copy_matches(&destination, prior)? {
            return abandon(bin);
        }
        restore.push((destination, prior));
    }
    for (destination, prior) in restore {
        if *prior == Prior::Missing {
            remove_if_present(&destination)?;
        } else {
            rename(&sidecar(&destination, PREVIOUS_SUFFIX), &destination)
                .map_err(|error| BoardError::io(&destination, error))?;
        }
    }
    remove_leftovers(bin)?;
    remove_if_present(&journal_path)?;
    Ok(Some(Recovered::RolledBack))
}

fn previous_copy_matches(destination: &Path, prior: &Prior) -> Result<bool, BoardError> {
    let copy = read_installed(&sidecar(destination, PREVIOUS_SUFFIX))?;
    Ok(match prior {
        Prior::Missing => true,
        prior => Prior::of(copy.as_ref()).as_ref() == Some(prior),
    })
}

fn abandon(bin: &Path) -> Result<Option<Recovered>, BoardError> {
    remove_leftovers(bin)?;
    remove_if_present(&bin.join(RECOVERY_FILE))?;
    Ok(Some(Recovered::Abandoned))
}

struct ToolsLock {
    _file: File,
}

impl ToolsLock {
    fn acquire(bin: &Path) -> Result<Self, BoardError> {
        let path = bin.join(LOCK_FILE);
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
        let file = options
            .open(&path)
            .map_err(|error| BoardError::io(&path, error))?;
        if !file
            .metadata()
            .map_err(|error| BoardError::io(&path, error))?
            .is_file()
        {
            return Err(BoardError::Invalid(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        lock_exclusive(&file, &path)?;
        Ok(Self { _file: file })
    }
}

struct Installed {
    regular: bool,
    executable: bool,
    link_target: Option<PathBuf>,
    contents: Option<Tool>,
}

impl Installed {
    fn is_target(&self, sha256: &str) -> bool {
        self.regular && self.executable && self.hash().as_deref() == Some(sha256)
    }

    fn same_as(&self, app: &Tool) -> bool {
        self.regular && self.contents.as_ref().is_some_and(|tool| tool.same_as(app))
    }

    fn hash(&self) -> Option<String> {
        self.contents.as_ref().map(|tool| sha256_hex(&tool.bytes))
    }
}

fn read_installed(path: &Path) -> Result<Option<Installed>, BoardError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BoardError::io(path, error)),
    };
    // A link's target may be out of reach; the link itself can still be kept and replaced.
    let contents = if metadata.file_type().is_symlink() {
        read_tool(path).ok().flatten()
    } else {
        read_tool(path)?
    };
    let link_target = if metadata.file_type().is_symlink() {
        Some(fs::read_link(path).map_err(|error| BoardError::io(path, error))?)
    } else {
        None
    };
    Ok(Some(Installed {
        regular: metadata.is_file(),
        link_target,
        executable: contents.as_ref().is_some_and(|tool| tool.executable),
        contents,
    }))
}

struct Tool {
    bytes: Vec<u8>,
    executable: bool,
}

impl Tool {
    fn same_as(&self, app: &Tool) -> bool {
        self.executable && self.bytes == app.bytes
    }
}

fn read_tool(path: &Path) -> Result<Option<Tool>, BoardError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BoardError::io(path, error)),
    };
    #[cfg(unix)]
    let executable = metadata.permissions().mode() & 0o7777 == TOOL_MODE;
    #[cfg(not(unix))]
    let executable = true;
    let bytes = fs::read(path).map_err(|error| BoardError::io(path, error))?;
    Ok(Some(Tool { bytes, executable }))
}

fn stage(destination: &Path, tool: &Tool) -> Result<(), BoardError> {
    let path = sidecar(destination, STAGED_SUFFIX);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .open(&path)
        .map_err(|error| BoardError::io(&path, error))?;
    file.write_all(&tool.bytes)
        .map_err(|error| BoardError::io(&path, error))?;
    #[cfg(unix)]
    file.set_permissions(Permissions::from_mode(TOOL_MODE))
        .map_err(|error| BoardError::io(&path, error))?;
    file.sync_all()
        .map_err(|error| BoardError::io(&path, error))
}

fn keep_previous(destination: &Path) -> Result<(), BoardError> {
    let previous = sidecar(destination, PREVIOUS_SUFFIX);
    let metadata = match fs::symlink_metadata(destination) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(BoardError::io(destination, error)),
    };
    #[cfg(unix)]
    if metadata.file_type().is_symlink() {
        let target =
            fs::read_link(destination).map_err(|error| BoardError::io(destination, error))?;
        return std::os::unix::fs::symlink(target, &previous)
            .map_err(|error| BoardError::io(&previous, error));
    }
    let _ = metadata;
    fs::hard_link(destination, &previous).map_err(|error| BoardError::io(&previous, error))
}

fn remove_leftovers(bin: &Path) -> Result<(), BoardError> {
    TOOL_NAMES.iter().try_for_each(|name| {
        let tool = bin.join(name);
        remove_if_present(&sidecar(&tool, STAGED_SUFFIX))?;
        remove_if_present(&sidecar(&tool, PREVIOUS_SUFFIX))
    })
}

/// A file that is missing, unreadable, or does not parse proves nothing about who installed the pair.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), BoardError> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("tool records serialize");
    bytes.push(b'\n');
    let staged = sidecar(path, STAGED_SUFFIX);
    remove_if_present(&staged)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o644);
    let mut file = options
        .open(&staged)
        .map_err(|error| BoardError::io(&staged, error))?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&staged, path))
        .map_err(|error| {
            let _ = fs::remove_file(&staged);
            BoardError::io(path, error)
        })
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
