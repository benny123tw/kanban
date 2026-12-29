use crate::{now_ms, BoardError};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod status;

pub use status::{ChangedFile, FileChange, WorktreeStatus};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitInfo {
    /// Absolute path from `git rev-parse --git-common-dir`: shared by every worktree of the same repo
    pub repo_id: String,
    pub worktree: String,
    /// None when HEAD is detached, and when Git could not read the branch.
    pub branch: Option<String>,
}

impl GitInfo {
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

pub fn is_default_branch(branch: &str) -> bool {
    branch == "main"
}

pub trait GitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo>;

    /// Like `resolve`, for a session with a Git record from `recorded_ms`, if it has one. The record
    /// beats an answer cached before it and an answer whose branch could not be read, so neither counts.
    fn resolve_over(&self, cwd: &str, _recorded_ms: Option<u64>) -> Option<GitInfo> {
        self.resolve(cwd)
    }

    /// What `git status` lists in `worktree`, with its branch. None when the folder did not answer in time, so its
    /// changes are not known.
    fn status(&self, _worktree: &str) -> Option<WorktreeStatus> {
        None
    }

    /// Whether a rebase or a bisect is under way in `worktree`, which detaches HEAD for a while. False when the folder
    /// did not answer in time.
    fn rebasing_or_bisecting(&self, _worktree: &str) -> bool {
        false
    }

    /// Remembers that `worktree` had no changes at `at_ms`, for as long as the resolver's owner keeps the memory.
    fn note_clean(&self, _worktree: &str, _at_ms: u64) {}

    /// The last time that `worktree` had no changes, as far as the memory goes
    fn clean_at(&self, _worktree: &str) -> Option<u64> {
        None
    }
}

/// The worktrees that a check found clean, shared by the resolvers of one app run
#[derive(Debug, Clone, Default)]
pub struct CleanWorktrees(Arc<Mutex<HashMap<String, u64>>>);

impl CleanWorktrees {
    fn note(&self, worktree: &str, at_ms: u64) {
        let mut clean = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let known = clean.entry(worktree.to_owned()).or_default();
        *known = (*known).max(at_ms);
    }

    fn at(&self, worktree: &str) -> Option<u64> {
        let clean = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clean.get(worktree).copied()
    }
}

pub(crate) fn unanswered_error(cwd: &str) -> BoardError {
    BoardError::Unavailable(format!(
        "Git did not answer in {cwd}, so the branch there is not known. Nothing was changed. Try again once the folder answers."
    ))
}

#[derive(Debug, Default, Clone)]
pub struct StaticGitResolver {
    pub map: HashMap<String, GitInfo>,
    pub statuses: HashMap<String, WorktreeStatus>,
    pub rebasing: HashSet<String>,
    pub clean: CleanWorktrees,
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

    pub fn with_status(mut self, worktree: &str, status: WorktreeStatus) -> Self {
        self.statuses.insert(worktree.to_string(), status);
        self
    }

    pub fn rebasing(mut self, worktree: &str) -> Self {
        self.rebasing.insert(worktree.to_string());
        self
    }
}

impl GitResolver for StaticGitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo> {
        self.map.get(cwd).cloned()
    }

    fn status(&self, worktree: &str) -> Option<WorktreeStatus> {
        self.statuses.get(worktree).cloned()
    }

    fn rebasing_or_bisecting(&self, worktree: &str) -> bool {
        self.rebasing.contains(worktree)
    }

    fn note_clean(&self, worktree: &str, at_ms: u64) {
        self.clean.note(worktree, at_ms);
    }

    fn clean_at(&self, worktree: &str) -> Option<u64> {
        self.clean.at(worktree)
    }
}

pub struct NoGit;
impl GitResolver for NoGit {
    fn resolve(&self, _cwd: &str) -> Option<GitInfo> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessFailure {
    pub cwd: String,
    /// Links are resolved when it is recorded, so that reporting it opens nothing.
    pub path: PathBuf,
    /// `EPERM`, which macOS returns for a privacy denial, rather than missing Unix permissions.
    pub privacy: bool,
}

/// Every lookup in this process records here, because macOS grants folder access per process, and
/// Health must report what this process's lookups hit.
static ACCESS_FAILURES: Mutex<BTreeMap<String, AccessFailure>> = Mutex::new(BTreeMap::new());

pub fn access_failures() -> Vec<AccessFailure> {
    lock_failures().values().cloned().collect()
}

fn lock_failures() -> std::sync::MutexGuard<'static, BTreeMap<String, AccessFailure>> {
    ACCESS_FAILURES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn forget_access_failures() {
    lock_failures().clear();
}

fn record_access(cwd: &str, failure: Option<AccessFailure>) {
    let mut failures = lock_failures();
    match failure {
        Some(failure) => failures.insert(cwd.to_string(), failure),
        None => failures.remove(cwd),
    };
}

const EPERM: i32 = 1;

/// Git under the C locale ends a diagnostic line with `strerror` text, and quotes the path it names.
fn access_failure_in(cwd: &str, stderr: &str) -> Option<AccessFailure> {
    stderr.lines().find_map(|line| {
        let privacy = line.ends_with(": Operation not permitted");
        if !privacy && !line.ends_with(": Permission denied") {
            return None;
        }
        let quoted = line.split('\'').nth(1).filter(|path| path.starts_with('/'));
        Some(AccessFailure {
            cwd: cwd.to_string(),
            path: resolve_links(Path::new(quoted.unwrap_or(cwd))),
            privacy,
        })
    })
}

fn denial(cwd: &str, path: &Path, error: &io::Error) -> Option<AccessFailure> {
    (error.kind() == io::ErrorKind::PermissionDenied).then(|| AccessFailure {
        cwd: cwd.to_string(),
        path: resolve_links(path),
        privacy: error.raw_os_error() == Some(EPERM),
    })
}

/// Git often reports an unreadable `.git`, `HEAD`, or ref only as a missing repository or ref, so after
/// a failure the metadata it needed is opened here to find the permission error.
fn probe_metadata(cwd: &str, dirs: Option<(&Path, &Path)>) -> Option<AccessFailure> {
    let found;
    let (git_dir, common_dir) = match dirs {
        Some(dirs) => dirs,
        None => {
            found = find_git_dir(cwd)?;
            let found = found.as_ref().map_err(Clone::clone);
            match found {
                Ok(dir) => (dir.as_path(), dir.as_path()),
                Err(failure) => return Some(failure),
            }
        }
    };
    // The folders Git opens while deciding that a directory is a repository.
    for dir in [
        git_dir.to_path_buf(),
        common_dir.join("objects"),
        common_dir.join("refs"),
    ] {
        if let Err(error) = fs::read_dir(&dir) {
            return denial(cwd, &dir, &error);
        }
    }
    let head = git_dir.join("HEAD");
    let text = match read_regular(&head) {
        Ok(text) => text?,
        Err(error) => return denial(cwd, &head, &error),
    };
    let reference = text.trim().strip_prefix("ref:")?.trim();
    let target = common_dir.join(reference);
    match read_regular(&target) {
        Err(error) => denial(cwd, &target, &error),
        Ok(_) => None,
    }
}

/// Opened without blocking, because a FIFO with no writer would stall the board.
fn read_regular(path: &Path) -> io::Result<Option<String>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let mut file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut text = String::new();
    io::Read::read_to_string(&mut file, &mut text)?;
    Ok(Some(text))
}

fn find_git_dir(cwd: &str) -> Option<Result<PathBuf, AccessFailure>> {
    for dir in Path::new(cwd).ancestors() {
        let dot_git = dir.join(".git");
        match fs::symlink_metadata(&dot_git) {
            Ok(metadata) if metadata.is_file() => {
                let text = match read_regular(&dot_git) {
                    Ok(text) => text?,
                    Err(error) => return denial(cwd, &dot_git, &error).map(Err),
                };
                let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
                return Some(Ok(dir.join(target)));
            }
            Ok(_) => return Some(Ok(dot_git)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return denial(cwd, &dot_git, &error).map(Err),
        }
    }
    None
}

/// Replaces each link in `path` by its target using only the links themselves, so a link into a folder
/// this process may not open is still named by that folder.
pub(crate) fn resolve_links(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    let mut pending: Vec<OsString> = path
        .components()
        .rev()
        .map(|part| part.as_os_str().to_os_string())
        .collect();
    let mut links = 0;
    while let Some(part) = pending.pop() {
        let next = resolved.join(&part);
        let is_link = fs::symlink_metadata(&next).is_ok_and(|meta| meta.file_type().is_symlink());
        if is_link && links < 40 {
            if let Ok(target) = fs::read_link(&next) {
                links += 1;
                if target.is_absolute() {
                    resolved = PathBuf::new();
                }
                pending.extend(
                    target
                        .components()
                        .rev()
                        .map(|part| part.as_os_str().to_os_string()),
                );
                continue;
            }
        }
        match part.to_str() {
            Some("..") => {
                resolved.pop();
            }
            Some(".") => {}
            _ => resolved = next,
        }
    }
    resolved
}

pub struct CommandGitResolver {
    cache: RefCell<HashMap<String, (u64, Found)>>,
    /// Also when the folder did not answer, so that a folder is asked once in each round.
    statuses: RefCell<HashMap<String, Option<WorktreeStatus>>>,
    rebasing: RefCell<HashMap<String, bool>>,
    clean: CleanWorktrees,
    /// Kept out of `cache`, so that a late answer counts soon.
    unanswered: RefCell<HashSet<String>>,
    /// A lookup that takes longer leaves `MIN_WAIT` for each of the others, because the folders of one volume that does
    /// not answer would otherwise add up.
    patience: Cell<Duration>,
}

/// A lookup takes milliseconds. Only a volume that is slow or does not answer, or a macOS prompt for
/// access to a folder, takes this long.
const BOARD_PATIENCE: Duration = Duration::from_secs(3);

const MIN_WAIT: Duration = Duration::from_millis(300);

/// A claim fails without the answer, so it waits longer, but quitting the app waits at most 10 seconds for it.
const CLAIM_PATIENCE: Duration = Duration::from_secs(8);

const LATE_ANSWER_MAX_AGE_MS: u64 = 60_000;

type Answer = (u64, Found);

struct SlowFolder {
    lookup: mpsc::Receiver<Answer>,
    late: Option<Answer>,
}

impl SlowFolder {
    fn is_waiting(&mut self) -> bool {
        match self.lookup.try_recv() {
            Ok(answer) => self.late = Some(answer),
            Err(error) => return error == mpsc::TryRecvError::Empty,
        }
        false
    }
}

/// A stuck `stat` cannot be ended, so a folder is not asked again while an abandoned lookup waits there.
/// Each time would cost another timeout, thread, and `git`.
static SLOW_FOLDERS: Mutex<BTreeMap<String, SlowFolder>> = Mutex::new(BTreeMap::new());

fn lock_slow_folders() -> std::sync::MutexGuard<'static, BTreeMap<String, SlowFolder>> {
    SLOW_FOLDERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn new_or_late_answer(cwd: &str, timeout: Duration) -> Option<Answer> {
    let mut late = None;
    if let Some(slow) = lock_slow_folders().get_mut(cwd) {
        let waiting = slow.is_waiting();
        late = slow
            .late
            .clone()
            .filter(|(at_ms, _)| now_ms().saturating_sub(*at_ms) <= LATE_ANSWER_MAX_AGE_MS);
        if waiting {
            return late;
        }
    }
    new_answer(cwd, timeout).or(late)
}

fn new_answer(cwd: &str, timeout: Duration) -> Option<Answer> {
    let folder = cwd.to_owned();
    let asked = Instant::now();
    let lookup = in_thread(move || {
        let started = now_ms();
        let found = lookup(&folder);
        record_access(&folder, found.failure.clone());
        (started, found)
    })?;
    let answer = lookup.recv_timeout(timeout).ok();
    let mut slow_folders = lock_slow_folders();
    let slow = slow_folders.remove(cwd);
    if answer.is_none() || asked.elapsed() > MIN_WAIT {
        let late = answer.clone().or(slow.and_then(|slow| slow.late));
        slow_folders.insert(cwd.to_owned(), SlowFolder { lookup, late });
    }
    answer
}

/// For a claim, which is permanent, so it takes neither a cached nor a late answer and fails without one.
pub fn resolve_for_claim(cwd: &str) -> Result<Option<GitInfo>, BoardError> {
    claim_resolver()(cwd, None)
}

/// The second argument is that of [`GitResolver::resolve_over`].
pub(crate) fn claim_resolver(
) -> impl FnMut(&str, Option<u64>) -> Result<Option<GitInfo>, BoardError> {
    let started = Instant::now();
    move |cwd, recorded_ms| {
        let patience = CLAIM_PATIENCE.saturating_sub(started.elapsed());
        let (_, found) =
            new_answer(cwd, patience.max(MIN_WAIT)).ok_or_else(|| unanswered_error(cwd))?;
        Ok(found.over(recorded_ms))
    }
}

impl Default for CommandGitResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandGitResolver {
    pub fn new() -> Self {
        Self::remembering(CleanWorktrees::default())
    }

    /// With the memory of the resolvers before it, so that a done task's worktree that was clean once stays so
    pub fn remembering(clean: CleanWorktrees) -> Self {
        Self {
            cache: RefCell::default(),
            statuses: RefCell::default(),
            rebasing: RefCell::default(),
            clean,
            unanswered: RefCell::default(),
            patience: Cell::new(BOARD_PATIENCE),
        }
    }

    fn waiting<T>(&self, ask: impl FnOnce(Duration) -> T) -> T {
        let patience = self.patience.get();
        let asked = Instant::now();
        let answer = ask(patience);
        if asked.elapsed() >= patience {
            self.patience.set(MIN_WAIT);
        }
        answer
    }

    pub fn is_unanswered(&self, cwd: &str) -> bool {
        self.unanswered.borrow().contains(cwd)
    }
}

/// Variables that make git use another repository than the one `-C` names. Git sets them for its own
/// hooks, and an agent that such a hook starts passes them on.
const REPOSITORY_ENV: [&str; 4] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

pub(crate) struct GitFailure {
    code: Option<i32>,
    stderr: String,
}

pub(crate) fn run_git(cwd: &str, args: &[&str]) -> Result<String, GitFailure> {
    let mut command = Command::new("git");
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    let out = command
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| GitFailure {
            code: None,
            stderr: error.to_string(),
        })?;
    if !out.status.success() {
        return Err(GitFailure {
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// For work that its caller abandons after a time, because git and even a `stat` can hang on a volume
/// that does not answer.
pub(crate) fn in_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<mpsc::Receiver<T>> {
    let (send, receive) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            let _ = send.send(work());
        })
        .ok()?;
    Some(receive)
}

fn within<T: Send + 'static>(
    timeout: Duration,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    in_thread(work)?.recv_timeout(timeout).ok()?
}

pub fn resolve_within(cwd: &str, timeout: Duration) -> Option<GitInfo> {
    let cwd = cwd.to_owned();
    within(timeout, move || lookup(&cwd).complete())
}

pub fn worktree_root_within(cwd: &str, timeout: Duration) -> Option<String> {
    if cwd.is_empty() {
        return None;
    }
    let cwd = cwd.to_owned();
    within(timeout, move || {
        let out = run_git(&cwd, &["rev-parse", "--show-toplevel"]).ok()?;
        Some(out.strip_suffix('\n').unwrap_or(&out).to_owned())
    })
}

#[derive(Clone, Default)]
struct Found {
    info: Option<GitInfo>,
    /// Whether an absent branch in `info` means a detached HEAD. Otherwise git could not read it.
    branch_known: bool,
    failure: Option<AccessFailure>,
}

impl Found {
    fn failed(failure: Option<AccessFailure>) -> Self {
        Found {
            failure,
            ..Found::default()
        }
    }

    fn complete(&self) -> Option<GitInfo> {
        self.info.clone().filter(|_| self.branch_known)
    }

    fn over(&self, recorded_ms: Option<u64>) -> Option<GitInfo> {
        match recorded_ms {
            Some(_) => self.complete(),
            None => self.info.clone(),
        }
    }
}

fn lookup(cwd: &str) -> Found {
    if cwd.is_empty() {
        return Found::default();
    }
    match fs::metadata(cwd) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Found::default(),
        Err(error) => return Found::failed(denial(cwd, Path::new(cwd), &error)),
    }
    let out = match run_git(
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-toplevel",
            "--git-dir",
        ],
    ) {
        Ok(out) => out,
        Err(error) => {
            let failure = access_failure_in(cwd, &error.stderr);
            return Found::failed(failure.or_else(|| probe_metadata(cwd, None)));
        }
    };
    let mut lines = out.lines();
    let (Some(common), Some(top)) = (lines.next(), lines.next()) else {
        return Found::default();
    };
    let common = common.trim().to_string();
    let top = top.trim().to_string();
    let git_dir = lines
        .next()
        .map(|dir| PathBuf::from(dir.trim()))
        .unwrap_or_else(|| PathBuf::from(&common));
    // symbolic-ref works on a branch with no commits yet
    let (branch, detached, failure) = match run_git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"])
    {
        Ok(branch) => (
            Some(branch.trim().to_string()).filter(|b| !b.is_empty()),
            false,
            None,
        ),
        Err(error) => {
            // With `-q`, git exits with 1 and prints nothing for a detached HEAD and for nothing else.
            let detached = error.code == Some(1) && error.stderr.is_empty();
            let failure = access_failure_in(cwd, &error.stderr)
                .or_else(|| probe_metadata(cwd, Some((&git_dir, Path::new(&common)))));
            (None, detached, failure)
        }
    };
    let repo_id = fs::canonicalize(&common)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(common);
    Found {
        branch_known: branch.is_some() || detached,
        info: Some(GitInfo {
            repo_id,
            worktree: top,
            branch,
        }),
        failure,
    }
}

impl GitResolver for CommandGitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo> {
        self.resolve_over(cwd, None)
    }

    fn resolve_over(&self, cwd: &str, recorded_ms: Option<u64>) -> Option<GitInfo> {
        let is_current = |at_ms: u64| recorded_ms.is_none_or(|recorded_ms| at_ms >= recorded_ms);
        if let Some((at_ms, found)) = self.cache.borrow().get(cwd) {
            if is_current(*at_ms) {
                return found.over(recorded_ms);
            }
        }
        let patience = self.patience.get();
        let asked = Instant::now();
        let known = new_or_late_answer(cwd, patience).filter(|(at_ms, _)| is_current(*at_ms));
        if asked.elapsed() >= patience {
            self.patience.set(MIN_WAIT);
        }
        let Some((at_ms, found)) = known else {
            self.unanswered.borrow_mut().insert(cwd.to_string());
            return None;
        };
        let info = found.over(recorded_ms);
        self.unanswered.borrow_mut().remove(cwd);
        self.cache
            .borrow_mut()
            .insert(cwd.to_string(), (at_ms, found));
        info
    }

    fn status(&self, worktree: &str) -> Option<WorktreeStatus> {
        if let Some(known) = self.statuses.borrow().get(worktree) {
            return known.clone();
        }
        let answer = self.waiting(|patience| status::status_within(worktree, patience));
        self.statuses
            .borrow_mut()
            .insert(worktree.to_string(), answer.clone());
        answer
    }

    fn rebasing_or_bisecting(&self, worktree: &str) -> bool {
        if let Some(known) = self.rebasing.borrow().get(worktree) {
            return *known;
        }
        let folder = worktree.to_owned();
        let answer = self
            .waiting(|patience| within(patience, move || Some(rebasing_or_bisecting_in(&folder))))
            .unwrap_or(false);
        self.rebasing
            .borrow_mut()
            .insert(worktree.to_string(), answer);
        answer
    }

    fn note_clean(&self, worktree: &str, at_ms: u64) {
        self.clean.note(worktree, at_ms);
    }

    fn clean_at(&self, worktree: &str) -> Option<u64> {
        self.clean.at(worktree)
    }
}

/// Git keeps these in the worktree's own Git folder while the operation lasts.
fn rebasing_or_bisecting_in(worktree: &str) -> bool {
    let Some(Ok(git_dir)) = find_git_dir(worktree) else {
        return false;
    };
    ["rebase-merge", "rebase-apply", "BISECT_LOG"]
        .iter()
        .any(|marker| fs::symlink_metadata(git_dir.join(marker)).is_ok())
}

#[cfg(all(test, unix))]
#[path = "../tests/fixtures/stalled_git.rs"]
mod stalled_git;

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
        assert!(access_failure_in(
            "/work/app",
            "fatal: not a git repository: '/nonexistent/Permission denied'\n"
        )
        .is_none());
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
        assert_eq!(recorded.path, resolve_links(Path::new(&cwd)));
        assert!(!recorded.privacy);

        CommandGitResolver::new().resolve(&cwd);
        assert!(
            access_failures().iter().all(|failure| failure.cwd != cwd),
            "not a repo is not a denial"
        );
    }

    #[cfg(unix)]
    fn git_in(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("LC_ALL", "C")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_branch_ref_that_cannot_be_opened_is_recorded() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        git_in(&repo, &["init", "-q", "-b", "private/topic"]);
        git_in(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        );
        let private = repo.join(".git/refs/heads/private");
        let cwd = repo.to_str().unwrap().to_owned();
        fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).unwrap();
        let resolved = CommandGitResolver::new().resolve(&cwd);
        fs::set_permissions(&private, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(resolved.and_then(|info| info.branch), None);
        let recorded = access_failures()
            .into_iter()
            .find(|failure| failure.cwd == cwd)
            .expect("the unreadable ref is recorded");
        assert!(
            recorded.path.ends_with("refs/heads/private/topic"),
            "{recorded:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_worktree_whose_metadata_cannot_be_opened_is_recorded() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let metadata = root.path().join("elsewhere/gitdir");
        let worktree = root.path().join("wt");
        fs::create_dir_all(&metadata).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", metadata.display()),
        )
        .unwrap();
        let cwd = worktree.to_str().unwrap().to_owned();
        fs::set_permissions(&metadata, fs::Permissions::from_mode(0o000)).unwrap();
        CommandGitResolver::new().resolve(&cwd);
        fs::set_permissions(&metadata, fs::Permissions::from_mode(0o755)).unwrap();

        let recorded = access_failures()
            .into_iter()
            .find(|failure| failure.cwd == cwd)
            .expect("the unreadable metadata is recorded");
        assert_eq!(recorded.path, resolve_links(&metadata));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_objects_or_loose_refs_are_recorded() {
        use std::os::unix::fs::PermissionsExt;
        for (branch, closed) in [("topic", "objects"), ("topic", "refs/heads/topic")] {
            let root = tempfile::tempdir().unwrap();
            let repo = root.path().join("repo");
            fs::create_dir_all(&repo).unwrap();
            git_in(&repo, &["init", "-q", "-b", branch]);
            git_in(
                &repo,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "x",
                ],
            );
            let closed_path = repo.join(".git").join(closed);
            let cwd = repo.to_str().unwrap().to_owned();
            fs::set_permissions(&closed_path, fs::Permissions::from_mode(0o000)).unwrap();
            CommandGitResolver::new().resolve(&cwd);
            let mode = if closed == "objects" { 0o755 } else { 0o644 };
            fs::set_permissions(&closed_path, fs::Permissions::from_mode(mode)).unwrap();

            let recorded = access_failures()
                .into_iter()
                .find(|failure| failure.cwd == cwd)
                .unwrap_or_else(|| panic!("{closed} is recorded"));
            assert!(recorded.path.ends_with(closed), "{recorded:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_in_place_of_head_does_not_block() {
        let root = tempfile::tempdir().unwrap();
        let fifo = root.path().join("fifo");
        let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(status.success());
        assert_eq!(read_regular(&fifo).unwrap(), None);
    }

    #[cfg(unix)]
    struct SlowRepository {
        git: stalled_git::StalledGit,
        root: tempfile::TempDir,
    }

    #[cfg(unix)]
    impl SlowRepository {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let git = stalled_git::StalledGit::new(root.path());
            Self { git, root }
        }

        fn cwd(&self) -> &str {
            self.root.path().to_str().unwrap()
        }

        fn answer(&self) {
            let deadline = Instant::now() + Duration::from_secs(60);
            self.git.answer_until(|| {
                assert!(Instant::now() < deadline, "the lookup never ended");
                !self.is_waiting()
            });
        }

        fn is_waiting(&self) -> bool {
            lock_slow_folders()
                .get_mut(self.cwd())
                .is_some_and(SlowFolder::is_waiting)
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_not_asked_again_while_a_lookup_waits_there() {
        let repository = SlowRepository::new();
        let git = CommandGitResolver::new();
        assert_eq!(git.resolve(repository.cwd()), None);
        assert!(git.is_unanswered(repository.cwd()));
        assert!(repository.is_waiting());

        let asked = Instant::now();
        let git = CommandGitResolver::new();
        assert_eq!(git.resolve(repository.cwd()), None);
        assert!(git.is_unanswered(repository.cwd()));
        assert!(asked.elapsed() < BOARD_PATIENCE, "it waited again");

        repository.answer();
        let info = CommandGitResolver::new().resolve(repository.cwd()).unwrap();
        assert_eq!(info.branch.as_deref(), Some("feature/slow"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_always_answers_late_is_known_by_its_last_answer() {
        let repository = SlowRepository::new();
        let before = now_ms();
        assert_eq!(CommandGitResolver::new().resolve(repository.cwd()), None);
        repository.answer();
        repository.git.stall();

        let git = CommandGitResolver::new();
        let info = git.resolve(repository.cwd()).expect("the late answer");
        assert_eq!(info.branch.as_deref(), Some("feature/slow"));
        assert!(!git.is_unanswered(repository.cwd()));

        let git = CommandGitResolver::new();
        assert!(git.resolve_over(repository.cwd(), Some(before)).is_some());
        let newer_record = Some(now_ms() + 1);
        assert_eq!(git.resolve_over(repository.cwd(), newer_record), None);
        assert!(git.is_unanswered(repository.cwd()));
        let other_session = git.resolve(repository.cwd());
        assert!(other_session.is_some(), "the cached answer is gone");

        let mut claim = claim_resolver();
        assert!(claim(repository.cwd(), None).is_err());
        let asked = Instant::now();
        assert!(claim(repository.cwd(), None).is_err());
        assert!(
            asked.elapsed() < CLAIM_PATIENCE,
            "the second lookup got its own time"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_late_answer_counts_without_a_new_resolver() {
        let repository = SlowRepository::new();
        let git = CommandGitResolver::new();
        assert_eq!(git.resolve(repository.cwd()), None);
        repository.answer();
        assert!(git.resolve(repository.cwd()).is_some());
        assert!(!git.is_unanswered(repository.cwd()));
    }

    #[cfg(unix)]
    #[test]
    fn several_folders_that_do_not_answer_cost_little_more_than_one() {
        let repositories: Vec<_> = (0..6).map(|_| SlowRepository::new()).collect();
        let git = CommandGitResolver::new();
        let asked = Instant::now();
        for repository in &repositories {
            assert_eq!(git.resolve(repository.cwd()), None);
        }
        assert!(asked.elapsed() < 4 * BOARD_PATIENCE);
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_that_waited_leaves_its_answer_to_the_board() {
        let repository = SlowRepository::new();
        let answered = std::thread::scope(|scope| {
            let claim = scope.spawn(|| new_answer(repository.cwd(), Duration::from_secs(60)));
            std::thread::sleep(2 * MIN_WAIT);
            repository.git.answer_until(|| claim.is_finished());
            claim.join().unwrap()
        });
        assert!(answered.is_some());
        repository.git.stall();

        let info = CommandGitResolver::new().resolve(repository.cwd());
        assert_eq!(info.unwrap().branch.as_deref(), Some("feature/slow"));
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_another_session_does_not_hold_up_a_claim() {
        let gone = SlowRepository::new();
        let repository = tempfile::tempdir().unwrap();
        git_in(repository.path(), &["init", "-q", "-b", "feature/login"]);
        let home = tempfile::tempdir().unwrap();
        let events: String = [("work", repository.path()), ("other", gone.root.path())]
            .map(|(id, cwd)| {
                let event = serde_json::json!({
                    "agent": "claude", "session_id": id, "event": "UserPromptSubmit",
                    "cwd": cwd, "ts_ms": now_ms(),
                });
                format!("{event}\n")
            })
            .concat();
        fs::write(home.path().join(crate::paths::EVENTS_FILE), events).unwrap();
        let board = crate::Kanban::open(home.path());
        board.snapshot(now_ms()).unwrap();

        let asked = Instant::now();
        let choice = crate::BranchChoice::Undecided;
        let filing = board.create_task_from_session("claude:work", "Fix login", &choice);
        assert!(
            matches!(filing, Ok(crate::Filing::Filed { .. })),
            "{filing:?}"
        );
        assert!(asked.elapsed() < BOARD_PATIENCE, "it waited again");
    }

    #[test]
    fn status_lists_the_changes_and_the_branch_of_a_worktree() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("api");
        fs::create_dir(&repository).unwrap();
        git_in(&repository, &["init", "-q", "-b", "feat/audit-paging"]);
        fs::write(repository.join("list.rs"), "fn list() {}\n").unwrap();
        fs::write(repository.join("old.rs"), "\n").unwrap();
        git_in(&repository, &["add", "."]);
        git_in(
            &repository,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "first",
            ],
        );
        fs::write(repository.join("list.rs"), "fn list(page: u32) {}\n").unwrap();
        fs::remove_file(repository.join("old.rs")).unwrap();
        fs::create_dir(repository.join("docs")).unwrap();
        fs::write(repository.join("docs/audit-paging.md"), "# Paging\n").unwrap();
        let worktree = repository.to_str().unwrap();

        let status = CommandGitResolver::new().status(worktree);

        let file = |change, path: &str| ChangedFile {
            change,
            path: path.into(),
        };
        let head = run_git(worktree, &["rev-parse", "HEAD"]).ok().unwrap();
        assert_eq!(
            status,
            Some(WorktreeStatus::Listed {
                branch: Some("feat/audit-paging".into()),
                head: Some(head.trim().to_owned()),
                files: vec![
                    file(FileChange::Changed, "list.rs"),
                    file(FileChange::Deleted, "old.rs"),
                    file(FileChange::New, "docs/"),
                ],
            })
        );
        let gone = root.path().join("removed");
        assert_eq!(
            CommandGitResolver::new().status(gone.to_str().unwrap()),
            Some(WorktreeStatus::Gone)
        );
        let outside = root.path().join("plain");
        fs::create_dir(&outside).unwrap();
        assert_eq!(
            CommandGitResolver::new().status(outside.to_str().unwrap()),
            Some(WorktreeStatus::Gone)
        );
    }

    #[test]
    fn a_rebase_or_a_bisect_shows_in_the_git_folder_of_its_worktree() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("web");
        fs::create_dir(&repository).unwrap();
        git_in(&repository, &["init", "-q", "-b", "fix/webhook-retry"]);
        fs::write(repository.join("README"), "x\n").unwrap();
        git_in(&repository, &["add", "."]);
        git_in(
            &repository,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "first",
            ],
        );
        let linked = root.path().join("web-2");
        git_in(
            &repository,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                linked.to_str().unwrap(),
            ],
        );
        let worktree = repository.to_str().unwrap();
        let other = linked.to_str().unwrap();
        assert!(!CommandGitResolver::new().rebasing_or_bisecting(worktree));

        fs::create_dir(repository.join(".git/rebase-merge")).unwrap();
        assert!(CommandGitResolver::new().rebasing_or_bisecting(worktree));
        assert!(
            !CommandGitResolver::new().rebasing_or_bisecting(other),
            "a rebase belongs to its own worktree"
        );
        fs::write(repository.join(".git/worktrees/web-2/BISECT_LOG"), "").unwrap();
        assert!(CommandGitResolver::new().rebasing_or_bisecting(other));
    }

    #[test]
    fn resolvers_that_share_a_memory_know_which_worktree_was_clean() {
        let clean = CleanWorktrees::default();
        CommandGitResolver::remembering(clean.clone()).note_clean("/src/acme/api", 20);
        CommandGitResolver::remembering(clean.clone()).note_clean("/src/acme/api", 10);
        let later = CommandGitResolver::remembering(clean);
        assert_eq!(later.clean_at("/src/acme/api"), Some(20));
        assert_eq!(later.clean_at("/src/acme/web"), None);
        assert_eq!(CommandGitResolver::new().clean_at("/src/acme/api"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_status_that_does_not_answer_is_unknown_and_shortens_the_wait_for_the_next() {
        let slow = SlowRepository::new();
        let also_slow = SlowRepository::new();
        let git = CommandGitResolver::new();

        let asked = Instant::now();
        assert_eq!(git.status(slow.cwd()), None);
        assert!(asked.elapsed() >= BOARD_PATIENCE);
        let asked = Instant::now();
        assert_eq!(git.status(also_slow.cwd()), None);
        assert!(
            asked.elapsed() < BOARD_PATIENCE,
            "the second folder waited as long"
        );
        let asked = Instant::now();
        assert_eq!(git.status(slow.cwd()), None);
        assert!(
            asked.elapsed() < MIN_WAIT,
            "the same round asked the folder again"
        );
    }
}
