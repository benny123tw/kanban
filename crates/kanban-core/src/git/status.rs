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
        /// The commit that HEAD names, None before the first commit
        head: Option<String>,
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
        "--porcelain=v2",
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
    let mut head = None;
    let mut files = Vec::new();
    let mut entries = out.split('\0').filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        let (kind, rest) = entry.split_once(' ').unwrap_or((entry, ""));
        let (code, path) = match kind {
            "#" => {
                match rest.split_once(' ') {
                    Some(("branch.head", name)) if name != "(detached)" => {
                        branch = Some(name.to_owned());
                    }
                    Some(("branch.oid", oid)) if oid != "(initial)" => head = Some(oid.to_owned()),
                    _ => {}
                }
                continue;
            }
            "?" => ("??", rest),
            "1" => (rest.get(..2).unwrap_or(".."), field(rest, 7)),
            "u" => (rest.get(..2).unwrap_or(".."), field(rest, 9)),
            "2" => {
                // A rename's old path follows as an entry of its own.
                entries.next();
                (rest.get(..2).unwrap_or(".."), field(rest, 8))
            }
            _ => continue,
        };
        let code = code.as_bytes();
        files.push(ChangedFile {
            change: change_of(code[0], code[1]),
            path: path.to_owned(),
        });
    }
    WorktreeStatus::Listed {
        branch,
        head,
        files,
    }
}

/// The path after `skipped` fields that hold no spaces, so a path keeps its own.
fn field(rest: &str, skipped: usize) -> &str {
    rest.splitn(skipped + 1, ' ').nth(skipped).unwrap_or("")
}

/// The index side `x` and the worktree side `y` of a status entry. A deletion on either side wins, then a file that the
/// last commit does not have.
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

    const OID: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    #[test]
    fn status_entries_become_changed_new_and_deleted_files() {
        let out = format!(
            "# branch.oid {OID}\0# branch.head feat/audit-paging\0# branch.upstream origin/feat/audit-paging\0# branch.ab +1 -0\0\
             1 .M N... 100644 100644 100644 {OID} {OID} src/audit/list.rs\0\
             1 M. N... 100644 100644 100644 {OID} {OID} src/audit/list tests.rs\0\
             1 .D N... 100644 100644 000000 {OID} {OID} old.rs\0\
             1 A. N... 000000 100644 100644 {OID} {OID} added.rs\0\
             1 AM N... 000000 100644 100644 {OID} {OID} added_then_changed.rs\0\
             1 MD N... 100644 100644 000000 {OID} {OID} changed_then_deleted.rs\0\
             u UU N... 100644 100644 100644 100644 {OID} {OID} {OID} conflicted.rs\0\
             2 R. N... 100644 100644 100644 {OID} {OID} R100 moved.rs\0was.rs\0\
             ? docs/audit-paging.md\0"
        );
        assert_eq!(
            parse_porcelain(&out),
            WorktreeStatus::Listed {
                branch: Some("feat/audit-paging".into()),
                head: Some(OID.into()),
                files: vec![
                    file(FileChange::Changed, "src/audit/list.rs"),
                    file(FileChange::Changed, "src/audit/list tests.rs"),
                    file(FileChange::Deleted, "old.rs"),
                    file(FileChange::New, "added.rs"),
                    file(FileChange::New, "added_then_changed.rs"),
                    file(FileChange::Deleted, "changed_then_deleted.rs"),
                    file(FileChange::Changed, "conflicted.rs"),
                    file(FileChange::Changed, "moved.rs"),
                    file(FileChange::New, "docs/audit-paging.md"),
                ],
            }
        );
    }

    #[test]
    fn a_detached_head_and_a_branch_without_commits_have_no_branch_or_no_head() {
        let detached = format!("# branch.oid {OID}\0# branch.head (detached)\0");
        assert_eq!(
            parse_porcelain(&detached),
            WorktreeStatus::Listed {
                branch: None,
                head: Some(OID.into()),
                files: vec![],
            }
        );
        let unborn = "# branch.oid (initial)\0# branch.head main\0? a dir/new\nfile.md\0";
        assert_eq!(
            parse_porcelain(unborn),
            WorktreeStatus::Listed {
                branch: Some("main".into()),
                head: None,
                files: vec![file(FileChange::New, "a dir/new\nfile.md")],
            }
        );
    }
}
