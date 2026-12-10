//! Installs `kan` and `kanban-hook` into `~/.kanban/bin` and keeps them in step with the app (release plan D1).
//!
//! Every install records the pair it wrote in `.kanban-tools.json`. At launch the app replaces the pair on its own
//! only when both files are still the recorded ones and the app is newer; anything else waits for the user to choose
//! Replace Tools. `kanban-hook` is never run to learn its version: it would treat its input as a hook event.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::BoardError;
use crate::hooks::sidecar;
use crate::lock::FileLock;

pub const TOOL_NAMES: [&str; 2] = ["kan", "kanban-hook"];
pub const BIN_DIR: &str = ".kanban/bin";
pub const RECORD_FILE: &str = ".kanban-tools.json";
pub const RECOVERY_FILE: &str = ".kanban-tools.recovery.json";
const LOCK_FILE: &str = ".kanban-tools.lock";
const STAGED_SUFFIX: &str = ".kanban-tmp";
#[cfg(unix)]
const TOOL_MODE: u32 = 0o755;

/// The app's version and build number, from its `Info.plist`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleVersion {
    pub version: String,
    pub build: u64,
}

impl BundleVersion {
    /// A higher version, or the same version with a higher build number. An unparsable version is never newer.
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

/// The pair Kanban last installed, in `~/.kanban/bin/.kanban-tools.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRecord {
    pub version: String,
    pub build: u64,
    /// SHA-256 of each tool, in lowercase hex.
    pub sha256: BTreeMap<String, String>,
    /// The recorded pair this one replaced at launch, so Settings can say what changed.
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

/// Written before a replacement renames anything, and removed once the record is written.
#[derive(Debug, Serialize, Deserialize)]
struct Recovery {
    /// What each tool becomes.
    sha256: BTreeMap<String, String>,
    /// What each tool was, or `None` when it was missing.
    previous: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolsState {
    /// Both tools match the app's copies byte for byte.
    Current,
    /// `~/.kanban/bin` holds neither tool: the setup guide installs them.
    Missing,
    /// Both tools are the recorded pair and the app is newer: replaced at launch.
    Upgradable,
    /// No record, so Kanban did not install this pair.
    NotRecorded,
    /// A tool differs from the record: edited, from another build, or missing.
    Changed,
    /// A tool is a link or not a regular file.
    NotAFile,
    /// The recorded pair, and the app is not newer.
    NotNewer,
    /// The app has no copy of a tool to compare with.
    NoSource,
}

impl ToolsState {
    /// Waits for the user to choose Replace Tools.
    pub fn needs_replace(self) -> bool {
        matches!(
            self,
            Self::NotRecorded | Self::Changed | Self::NotAFile | Self::NotNewer
        )
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovered {
    /// An interrupted replacement from this app was finished.
    Finished,
    /// An interrupted replacement had renamed nothing, so its staged files were removed.
    RolledBack,
    /// An interrupted replacement left a pair this app cannot finish; it waits for Replace Tools.
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchUpdate {
    pub recovered: Option<Recovered>,
    /// The pair was replaced with the app's because it was the recorded pair and the app is newer.
    pub updated: bool,
    pub assessment: ToolsAssessment,
}

pub fn bin_dir(home: &Path) -> PathBuf {
    home.join(BIN_DIR)
}

/// Compares the installed pair with the app's copies and the record, without changing anything.
pub fn assess(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
) -> Result<ToolsAssessment, BoardError> {
    let bin = bin_dir(home);
    let mut files = Vec::new();
    let mut installed = BTreeMap::new();
    let mut missing_source = false;
    let mut not_a_file = false;
    for name in TOOL_NAMES {
        let source = read_tool(&source_dir.join(name))?;
        missing_source |= source.is_none();
        let path = bin.join(name);
        let present = match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                not_a_file |= !metadata.is_file();
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(BoardError::io(&path, error)),
        };
        let contents = if present { read_tool(&path)? } else { None };
        let matches_app =
            matches!((&source, &contents), (Some(app), Some(tool)) if tool.same_as(app));
        installed.insert(name, contents.map(|tool| sha256_hex(&tool.bytes)));
        files.push(ToolFile {
            name,
            path,
            present,
            matches_app,
        });
    }
    let record = read_json::<ToolRecord>(&bin.join(RECORD_FILE))?;
    let state = if missing_source {
        ToolsState::NoSource
    } else if files.iter().all(|file| file.matches_app) {
        ToolsState::Current
    } else if files.iter().all(|file| !file.present) {
        ToolsState::Missing
    } else if not_a_file {
        ToolsState::NotAFile
    } else {
        match &record {
            None => ToolsState::NotRecorded,
            Some(record) if !matches_record(record, &installed) => ToolsState::Changed,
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
    })
}

fn matches_record(record: &ToolRecord, installed: &BTreeMap<&str, Option<String>>) -> bool {
    TOOL_NAMES.iter().all(|name| {
        installed[name].is_some() && record.sha256.get(*name) == installed[name].as_ref()
    })
}

/// Installs the app's copies, as the guide's Install and Settings' Replace Tools do, and records the pair.
pub fn install_tools(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
) -> Vec<ToolInstallResult> {
    install_with(source_dir, home, bundle, &mut |from, to| {
        fs::rename(from, to)
    })
}

#[doc(hidden)]
pub fn install_with(
    source_dir: &Path,
    home: &Path,
    bundle: Option<&BundleVersion>,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Vec<ToolInstallResult> {
    let bin = bin_dir(home);
    let locked = fs::create_dir_all(&bin)
        .map_err(|error| BoardError::io(&bin, error))
        .and_then(|()| FileLock::acquire(&bin.join(LOCK_FILE)));
    match locked {
        Ok(_lock) => install_locked(source_dir, &bin, bundle, None, rename),
        Err(error) => TOOL_NAMES
            .iter()
            .map(|name| ToolInstallResult {
                file_path: bin.join(name),
                state: None,
                error: Some(error.to_string()),
            })
            .collect(),
    }
}

/// Run at launch: finishes or undoes an interrupted replacement, then replaces the recorded pair if the app is newer.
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
    if !bin.is_dir() {
        return Ok(LaunchUpdate {
            recovered: None,
            updated: false,
            assessment: assess(source_dir, home, bundle)?,
        });
    }
    let _lock = FileLock::acquire(&bin.join(LOCK_FILE))?;
    let recovered = recover(source_dir, &bin, bundle, rename)?;
    let before = assess(source_dir, home, bundle)?;
    let mut updated = false;
    if before.state == ToolsState::Upgradable {
        let from = before.record.as_ref().map(ToolRecord::bundle);
        let results = install_locked(source_dir, &bin, bundle, from, rename);
        if let Some(error) = results.iter().find_map(|result| result.error.clone()) {
            return Err(BoardError::Unavailable(error));
        }
        updated = true;
    }
    Ok(LaunchUpdate {
        recovered,
        updated,
        assessment: if updated {
            assess(source_dir, home, bundle)?
        } else {
            before
        },
    })
}

fn recover(
    source_dir: &Path,
    bin: &Path,
    bundle: Option<&BundleVersion>,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<Option<Recovered>, BoardError> {
    let recovery_path = bin.join(RECOVERY_FILE);
    if fs::symlink_metadata(&recovery_path).is_err() {
        return Ok(None);
    }
    let recovery = read_json::<Recovery>(&recovery_path)?;
    let mut app = BTreeMap::new();
    let mut installed = BTreeMap::new();
    for name in TOOL_NAMES {
        app.insert(
            name.to_string(),
            read_tool(&source_dir.join(name))?.map(|tool| sha256_hex(&tool.bytes)),
        );
        installed.insert(
            name.to_string(),
            read_tool(&bin.join(name))?.map(|tool| sha256_hex(&tool.bytes)),
        );
    }
    let outcome = match recovery {
        Some(recovery)
            if TOOL_NAMES
                .iter()
                .all(|name| app[*name].as_ref() == recovery.sha256.get(*name)) =>
        {
            let updated_from = read_json::<ToolRecord>(&bin.join(RECORD_FILE))?
                .filter(|record| matches_previous(record, &recovery))
                .map(|record| record.bundle());
            let results = install_locked(source_dir, bin, bundle, updated_from, rename);
            if let Some(error) = results.iter().find_map(|result| result.error.clone()) {
                return Err(BoardError::Unavailable(error));
            }
            return Ok(Some(Recovered::Finished));
        }
        Some(recovery) if recovery.previous == installed => Recovered::RolledBack,
        _ => Recovered::Abandoned,
    };
    remove_staged(bin)?;
    remove_if_present(&recovery_path)?;
    Ok(Some(outcome))
}

fn matches_previous(record: &ToolRecord, recovery: &Recovery) -> bool {
    TOOL_NAMES.iter().all(|name| {
        recovery.previous.get(*name).and_then(Option::as_ref) == record.sha256.get(*name)
    })
}

/// Stages every tool that differs, renames them in order, then writes the record. The caller holds the lock.
fn install_locked(
    source_dir: &Path,
    bin: &Path,
    bundle: Option<&BundleVersion>,
    updated_from: Option<BundleVersion>,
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
    let fail_all = |results: &mut Vec<ToolInstallResult>, error: BoardError| {
        for result in results.iter_mut().filter(|result| result.state.is_none()) {
            result.error = Some(error.to_string());
        }
    };

    let mut sources = Vec::new();
    for (index, name) in TOOL_NAMES.iter().enumerate() {
        match read_tool(&source_dir.join(name)) {
            Ok(source) => {
                if source.is_none() {
                    results[index].state = Some(ToolInstallState::MissingSource);
                }
                sources.push(source);
            }
            Err(error) => {
                results[index].error = Some(error.to_string());
                sources.push(None);
            }
        }
    }
    let mut previous = BTreeMap::new();
    let mut pending = Vec::new();
    for (index, name) in TOOL_NAMES.iter().enumerate() {
        let Some(source) = &sources[index] else {
            continue;
        };
        if results[index].error.is_some() {
            continue;
        }
        match read_tool(&results[index].file_path) {
            Ok(Some(existing)) if existing.same_as(source) => {
                results[index].state = Some(ToolInstallState::Same);
            }
            Ok(existing) => {
                previous.insert(
                    name.to_string(),
                    existing.map(|tool| sha256_hex(&tool.bytes)),
                );
                pending.push(index);
            }
            Err(error) => results[index].error = Some(error.to_string()),
        }
    }

    if !pending.is_empty() {
        let recovery = Recovery {
            sha256: TOOL_NAMES
                .iter()
                .zip(&sources)
                .filter_map(|(name, source)| {
                    source
                        .as_ref()
                        .map(|tool| (name.to_string(), sha256_hex(&tool.bytes)))
                })
                .collect(),
            previous,
        };
        let staged = remove_staged(bin)
            .and_then(|()| write_json(&bin.join(RECOVERY_FILE), &recovery))
            .and_then(|()| {
                pending
                    .iter()
                    .map(|&index| {
                        let destination = &results[index].file_path;
                        stage(destination, sources[index].as_ref().unwrap())
                            .map(|staged| (index, staged))
                    })
                    .collect::<Result<Vec<_>, _>>()
            });
        let staged = match staged {
            Ok(staged) => staged,
            Err(error) => {
                let _ = remove_staged(bin);
                fail_all(&mut results, error);
                return results;
            }
        };
        for (index, staged) in staged {
            let destination = results[index].file_path.clone();
            if let Err(error) = rename(&staged, &destination) {
                fail_all(&mut results, BoardError::io(&destination, error));
                return results;
            }
            results[index].state = Some(ToolInstallState::Installed);
        }
    }

    let complete = results.iter().all(|result| {
        matches!(
            result.state,
            Some(ToolInstallState::Installed | ToolInstallState::Same)
        )
    });
    if let (true, Some(bundle)) = (complete, bundle) {
        let record = ToolRecord {
            version: bundle.version.clone(),
            build: bundle.build,
            sha256: TOOL_NAMES
                .iter()
                .zip(&sources)
                .map(|(name, source)| {
                    (
                        name.to_string(),
                        sha256_hex(&source.as_ref().unwrap().bytes),
                    )
                })
                .collect(),
            updated_from,
        };
        if let Err(error) = write_json(&bin.join(RECORD_FILE), &record) {
            for result in &mut results {
                result.error = Some(error.to_string());
            }
            return results;
        }
    }
    if let Err(error) = remove_if_present(&bin.join(RECOVERY_FILE)) {
        for result in &mut results {
            result.error = Some(error.to_string());
        }
    }
    results
}

struct Tool {
    bytes: Vec<u8>,
    executable: bool,
}

impl Tool {
    /// An installed tool matches the app's copy when it has the same bytes and the mode Kanban installs.
    fn same_as(&self, app: &Tool) -> bool {
        self.executable && self.bytes == app.bytes
    }
}

/// A tool's bytes and whether its mode is the one Kanban installs, or `None` when it is missing.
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

fn stage(destination: &Path, tool: &Tool) -> Result<PathBuf, BoardError> {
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
        .map_err(|error| BoardError::io(&path, error))?;
    Ok(path)
}

fn remove_staged(bin: &Path) -> Result<(), BoardError> {
    TOOL_NAMES
        .iter()
        .try_for_each(|name| remove_if_present(&sidecar(&bin.join(name), STAGED_SUFFIX)))
}

fn remove_if_present(path: &Path) -> Result<(), BoardError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

/// `None` when the file is missing or does not parse: an unreadable record proves nothing about the pair.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, BoardError> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(BoardError::io(path, error)),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), BoardError> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("tool records serialize");
    bytes.push(b'\n');
    let staged = sidecar(path, STAGED_SUFFIX);
    let _ = fs::remove_file(&staged);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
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

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
