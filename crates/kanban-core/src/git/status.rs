use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{in_thread, run_git};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Changed,
    New,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChangedFile {
    pub change: FileChange,
    /// From the top of the worktree
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeStatus {
    /// The folder is gone, or no longer in a repository.
    Gone,
    Listed {
        /// None for a detached HEAD
        branch: Option<String>,
        files: Vec<ChangedFile>,
    },
}

/// A stuck `stat` cannot be ended, so a folder is not asked again while an abandoned `git status` waits there.
static WAITING: Mutex<BTreeMap<String, mpsc::Receiver<Option<WorktreeStatus>>>> =
    Mutex::new(BTreeMap::new());

fn lock_waiting(
) -> std::sync::MutexGuard<'static, BTreeMap<String, mpsc::Receiver<Option<WorktreeStatus>>>> {
    WAITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// None when the folder did not answer within `timeout`, or Git failed there for another reason than a missing
/// repository.
pub(super) fn status_within(worktree: &str, timeout: Duration) -> Option<WorktreeStatus> {
    {
        let mut waiting = lock_waiting();
        if let Some(lookup) = waiting.get(worktree) {
            if matches!(lookup.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return None;
            }
            waiting.remove(worktree);
        }
    }
    let folder = worktree.to_owned();
    let lookup = in_thread(move || status_in(&folder))?;
    match lookup.recv_timeout(timeout) {
        Ok(answer) => answer,
        Err(_) => {
            lock_waiting().insert(worktree.to_owned(), lookup);
            None
        }
    }
}

fn status_in(worktree: &str) -> Option<WorktreeStatus> {
    match fs::metadata(worktree) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Some(WorktreeStatus::Gone),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(WorktreeStatus::Gone),
        Err(_) => return None,
    }
    // Without renames a moved file is the old path deleted and the new one new, which the three kinds can say.
    let args = [
        "status",
        "--porcelain=v1",
        "--branch",
        "-z",
        "--no-renames",
        "--untracked-files=normal",
    ];
    match run_git(worktree, &args) {
        Ok(out) => Some(parse_porcelain(&out)),
        Err(failure) if failure.stderr.contains("not a git repository") => {
            Some(WorktreeStatus::Gone)
        }
        Err(_) => None,
    }
}

fn parse_porcelain(out: &str) -> WorktreeStatus {
    let mut branch = None;
    let mut files = Vec::new();
    for entry in out.split('\0').filter(|entry| !entry.is_empty()) {
        if let Some(header) = entry.strip_prefix("## ") {
            branch = branch_of(header);
            continue;
        }
        let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        let code = code.as_bytes();
        files.push(ChangedFile {
            change: change_of(code[0], code[1]),
            path: path.to_owned(),
        });
    }
    WorktreeStatus::Listed { branch, files }
}

/// Git refuses `..` and spaces in a branch name, so the name ends at `...` before the upstream or at a space.
fn branch_of(header: &str) -> Option<String> {
    let unborn = ["No commits yet on ", "Initial commit on "];
    if let Some(name) = unborn.iter().find_map(|lead| header.strip_prefix(lead)) {
        return Some(name.to_owned());
    }
    if header.starts_with("HEAD (no branch)") {
        return None;
    }
    let end = header
        .find("...")
        .or_else(|| header.find(' '))
        .unwrap_or(header.len());
    Some(header[..end].to_owned())
}

/// The index side `x` and the worktree side `y` of a porcelain line. A deletion on either side wins, then a file
/// that the last commit does not have.
fn change_of(x: u8, y: u8) -> FileChange {
    match (x, y) {
        (b'?', b'?') => FileChange::New,
        _ if x == b'D' || y == b'D' => FileChange::Deleted,
        (b'A', _) | (_, b'A') => FileChange::New,
        _ => FileChange::Changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(change: FileChange, path: &str) -> ChangedFile {
        ChangedFile {
            change,
            path: path.into(),
        }
    }

    #[test]
    fn porcelain_lines_become_changed_new_and_deleted_files() {
        let out = "## feat/audit-paging...origin/feat/audit-paging [ahead 1]\0 M src/audit/list.rs\0M  src/audit/list_tests.rs\0?? docs/audit-paging.md\0 D old.rs\0A  added.rs\0AM added_then_changed.rs\0MD changed_then_deleted.rs\0UU conflicted.rs\0";
        assert_eq!(
            parse_porcelain(out),
            WorktreeStatus::Listed {
                branch: Some("feat/audit-paging".into()),
                files: vec![
                    file(FileChange::Changed, "src/audit/list.rs"),
                    file(FileChange::Changed, "src/audit/list_tests.rs"),
                    file(FileChange::New, "docs/audit-paging.md"),
                    file(FileChange::Deleted, "old.rs"),
                    file(FileChange::New, "added.rs"),
                    file(FileChange::New, "added_then_changed.rs"),
                    file(FileChange::Deleted, "changed_then_deleted.rs"),
                    file(FileChange::Changed, "conflicted.rs"),
                ],
            }
        );
    }

    #[test]
    fn the_branch_header_names_the_branch_in_every_form() {
        for (header, branch) in [
            ("fix/webhook-retry", Some("fix/webhook-retry")),
            (
                "fix/webhook-retry...origin/fix/webhook-retry",
                Some("fix/webhook-retry"),
            ),
            ("main...origin/main [behind 2]", Some("main")),
            ("No commits yet on main", Some("main")),
            ("Initial commit on main", Some("main")),
            ("HEAD (no branch)", None),
        ] {
            assert_eq!(branch_of(header).as_deref(), branch, "{header}");
        }
    }

    #[test]
    fn a_path_with_spaces_and_newlines_is_kept_whole() {
        let out = "## main\0?? a dir/new\nfile.md\0";
        assert_eq!(
            parse_porcelain(out),
            WorktreeStatus::Listed {
                branch: Some("main".into()),
                files: vec![file(FileChange::New, "a dir/new\nfile.md")],
            }
        );
    }
}
