//! Git resolution for board views and event-time `/clear` worktree roots.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};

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

/// For tests: a fixed lookup table.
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

/// Do not resolve git (always returns None).
pub struct NoGit;
impl GitResolver for NoGit {
    fn resolve(&self, _cwd: &str) -> Option<GitInfo> {
        None
    }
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
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Resolve only the worktree root for a hook's recorded working directory.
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
            if cwd.is_empty() || !Path::new(cwd).is_dir() {
                return None;
            }
            let out = git(
                cwd,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-common-dir",
                    "--show-toplevel",
                ],
            )?;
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
