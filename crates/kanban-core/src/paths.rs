use std::ffi::OsString;
use std::path::PathBuf;

/// A nonempty override takes precedence over platform defaults so tests can isolate their logs.
const HOME_ENV: &str = "KANBAN_HOME";
/// Keeps conversation text out of Kanban: the hook stores none, and a detail reads no recap.
pub const NO_TEXT_ENV: &str = "KANBAN_NO_TEXT";
pub const EVENTS_FILE: &str = "events.jsonl";
pub const EVENTS_ROTATED_FILE: &str = "events.1.jsonl";
pub const EVENTS_ARCHIVE_PREFIX: &str = crate::archive::PREFIX;
pub const TASKS_FILE: &str = "tasks.jsonl";
pub const TASKS_LOCK_FILE: &str = "tasks.lock";
pub const EVENTS_LOCK_FILE: &str = "events.lock";
pub const SEEN_FILE: &str = "seen.json";
pub const PROJECTS_FILE: &str = "projects.json";
pub const PROJECTS_LOCK_FILE: &str = "projects.lock";
pub const ISSUE_SERVERS_FILE: &str = "issue-servers.json";
pub const ISSUE_SERVERS_LOCK_FILE: &str = "issue-servers.lock";
pub const ISSUES_FILE: &str = "issues.json";
pub const ISSUES_LOCK_FILE: &str = "issues.lock";

pub use crate::archive::is_archive_name;

pub fn env_flag(value: Option<OsString>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

/// Resolve the data dir from the environment (does not create it).
pub fn data_dir() -> PathBuf {
    data_dir_from(
        std::env::var_os(HOME_ENV).map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
    )
}

fn data_dir_from(
    kanban_home: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
) -> PathBuf {
    if let Some(p) = kanban_home.filter(|p| !p.as_os_str().is_empty()) {
        return p;
    }
    let home = home.unwrap_or_else(|| PathBuf::from("."));
    default_dir(home, xdg_data_home)
}

#[cfg(target_os = "macos")]
fn default_dir(home: PathBuf, _xdg: Option<PathBuf>) -> PathBuf {
    home.join("Library/Application Support/kanban")
}

#[cfg(not(target_os = "macos"))]
fn default_dir(home: PathBuf, xdg: Option<PathBuf>) -> PathBuf {
    match xdg.filter(|p| p.is_absolute()) {
        Some(x) => x.join("kanban"),
        None => home.join(".local/share/kanban"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_wins() {
        let p = data_dir_from(Some("/tmp/ab".into()), Some("/home/u".into()), None);
        assert_eq!(p, PathBuf::from("/tmp/ab"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn linux_xdg_default() {
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), None),
            PathBuf::from("/home/u/.local/share/kanban")
        );
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), Some("/xdg".into())),
            PathBuf::from("/xdg/kanban")
        );
        // A relative XDG_DATA_HOME must be ignored per the spec
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), Some("rel".into())),
            PathBuf::from("/home/u/.local/share/kanban")
        );
    }
}
