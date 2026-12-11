use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitInfo {
    /// Absolute path from `git rev-parse --git-common-dir`: shared by every worktree of the same repo
    pub repo_id: String,
    /// `--show-toplevel`: root of this worktree
    pub worktree: String,
    /// `symbolic-ref --short HEAD`; None when HEAD is detached
    pub branch: Option<String>,
}

impl GitInfo {
    /// Human-readable repo name (last component of the worktree root, or the parent of the common dir).
    pub fn repo_name(&self) -> String {
        let p = Path::new(&self.repo_id);
        let base = if p.file_name().map(|n| n == ".git").unwrap_or(false) {
            p.parent().unwrap_or(p)
        } else {
            p
        };
        base.file_name()
            .map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())
            .unwrap_or_else(|| self.repo_id.clone())
    }
}

/// Default branches are not auto-bound; otherwise every session on main would collapse into one task.
pub fn is_default_branch(branch: &str) -> bool {
    branch == "main"
}

pub trait GitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo>;
}

#[derive(Debug, Default, Clone)]
pub struct StaticGitResolver {
    pub map: HashMap<String, GitInfo>,
}

impl StaticGitResolver {
    pub fn with(mut self, cwd: &str, repo_id: &str, worktree: &str, branch: Option<&str>) -> Self {
        self.map.insert(
            cwd.to_string(),
            GitInfo {
                repo_id: repo_id.into(),
                worktree: worktree.into(),
                branch: branch.map(Into::into),
            },
        );
        self
    }
}

impl GitResolver for StaticGitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo> {
        self.map.get(cwd).cloned()
    }
}

pub struct NoGit;
impl GitResolver for NoGit {
    fn resolve(&self, _cwd: &str) -> Option<GitInfo> {
        None
    }
}

/// A Git lookup that failed because this process may not open a path. Health reports these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessFailure {
    /// The session folder the lookup was for.
    pub cwd: String,
    /// The path that could not be opened: the folder itself, or Git metadata elsewhere.
    pub path: PathBuf,
    /// `EPERM`, which macOS returns for a privacy denial, rather than missing Unix permissions.
    pub privacy: bool,
}

/// Every lookup in this process records here, because macOS grants folder access per process, and
/// Health must report what this process's lookups hit.
static ACCESS_FAILURES: Mutex<BTreeMap<String, AccessFailure>> = Mutex::new(BTreeMap::new());

/// Permission failures from this process's Git lookups, one per session folder, as of each folder's
/// latest lookup.
pub fn access_failures() -> Vec<AccessFailure> {
    lock_failures().values().cloned().collect()
}

fn lock_failures() -> std::sync::MutexGuard<'static, BTreeMap<String, AccessFailure>> {
    ACCESS_FAILURES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn record_access(cwd: &str, failure: Option<AccessFailure>) {
    let mut failures = lock_failures();
    match failure {
        Some(failure) => failures.insert(cwd.to_string(), failure),
        None => failures.remove(cwd),
    };
}

const EPERM: i32 = 1;

/// Git under the C locale reports `strerror` text, the only sign of which path it could not open.
fn access_failure_in(cwd: &str, stderr: &str) -> Option<AccessFailure> {
    let privacy = stderr.contains("Operation not permitted");
    if !privacy && !stderr.contains("Permission denied") {
        return None;
    }
    let quoted = stderr
        .split('\'')
        .nth(1)
        .filter(|path| path.starts_with('/'));
    Some(AccessFailure {
        cwd: cwd.to_string(),
        path: PathBuf::from(quoted.unwrap_or(cwd)),
        privacy,
    })
}

/// Calls real `git` (`GIT_OPTIONAL_LOCKS=0`, no lock grabbing). Cached by cwd within the same instance.
#[derive(Default)]
pub struct CommandGitResolver {
    cache: RefCell<HashMap<String, Option<GitInfo>>>,
}

impl CommandGitResolver {
    pub fn new() -> Self {
        Self::default()
    }
}

fn git(cwd: &str, args: &[&str]) -> Option<String> {
    run_git(cwd, args).ok()
}

/// Ok with stdout, or Err with stderr when git ran and failed.
fn run_git(cwd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn worktree_root(cwd: &str) -> Option<String> {
    if cwd.is_empty() {
        return None;
    }
    git(cwd, &["rev-parse", "--show-toplevel"])
        .map(|out| out.strip_suffix('\n').unwrap_or(&out).to_owned())
}

impl GitResolver for CommandGitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo> {
        if let Some(hit) = self.cache.borrow().get(cwd) {
            return hit.clone();
        }
        let info = (|| {
            if cwd.is_empty() {
                return None;
            }
            match std::fs::metadata(cwd) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return None,
                Err(error) => {
                    if error.kind() == std::io::ErrorKind::PermissionDenied {
                        record_access(
                            cwd,
                            Some(AccessFailure {
                                cwd: cwd.to_string(),
                                path: PathBuf::from(cwd),
                                privacy: error.raw_os_error() == Some(EPERM),
                            }),
                        );
                    }
                    return None;
                }
            }
            let out = match run_git(
                cwd,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-common-dir",
                    "--show-toplevel",
                ],
            ) {
                Ok(out) => {
                    record_access(cwd, None);
                    out
                }
                Err(stderr) => {
                    record_access(cwd, access_failure_in(cwd, &stderr));
                    return None;
                }
            };
            let mut lines = out.lines();
            let common = lines.next()?.trim().to_string();
            let top = lines.next()?.trim().to_string();
            // symbolic-ref works on a branch with no commits yet; fails → None when detached
            let branch = git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"])
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty());
            let repo_id = std::fs::canonicalize(&common)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(common);
            Some(GitInfo {
                repo_id,
                worktree: top,
                branch,
            })
        })();
        self.cache
            .borrow_mut()
            .insert(cwd.to_string(), info.clone());
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_errors_name_the_path_they_could_not_open() {
        let failure = access_failure_in(
            "/work/app",
            "fatal: cannot change to '/Users/x/Documents/app': Operation not permitted\n",
        )
        .unwrap();
        assert_eq!(failure.path, PathBuf::from("/Users/x/Documents/app"));
        assert!(failure.privacy);

        let failure = access_failure_in("/work/app", "error: Permission denied\n").unwrap();
        assert_eq!(failure.path, PathBuf::from("/work/app"));
        assert!(!failure.privacy);

        assert!(access_failure_in("/work/app", "fatal: not a git repository\n").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_lookup_that_hits_a_permission_error_is_recorded_until_it_succeeds() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let closed = root.path().join("closed");
        let cwd = closed.join("app");
        std::fs::create_dir_all(&cwd).unwrap();
        let cwd = cwd.to_str().unwrap().to_owned();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let resolved = CommandGitResolver::new().resolve(&cwd);
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(resolved, None);
        let recorded = access_failures()
            .into_iter()
            .find(|failure| failure.cwd == cwd);
        let recorded = recorded.expect("the denied lookup is recorded");
        assert_eq!(recorded.path, PathBuf::from(&cwd));
        assert!(!recorded.privacy);

        CommandGitResolver::new().resolve(&cwd);
        assert!(
            access_failures().iter().all(|failure| failure.cwd != cwd),
            "not a repo is not a denial"
        );
    }
}
