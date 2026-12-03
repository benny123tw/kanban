//! git 解析：cwd → (repo, worktree, branch)。shim 不做，核心或 CLI 做（DESIGN §5.3）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitInfo {
    /// `git rev-parse --git-common-dir` 的絕對路徑：同一 repo 的所有 worktree 相同
    pub repo_id: String,
    /// `--show-toplevel`：這個 worktree 的根目錄
    pub worktree: String,
    /// `symbolic-ref --short HEAD`；detached HEAD 為 None
    pub branch: Option<String>,
}

impl GitInfo {
    /// 給人看的 repo 名稱（worktree 根目錄的最後一段，或 common dir 的上層）。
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

/// 預設分支不自動綁任務，否則所有在 main 上的 session 都會被併進同一個任務。
pub fn is_default_branch(branch: &str) -> bool {
    branch == "main"
}

pub trait GitResolver {
    fn resolve(&self, cwd: &str) -> Option<GitInfo>;
}

/// 測試用：固定對照表。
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

/// 不解析 git（全部回 None）。
pub struct NoGit;
impl GitResolver for NoGit {
    fn resolve(&self, _cwd: &str) -> Option<GitInfo> {
        None
    }
}

/// 真的呼叫 `git`（`GIT_OPTIONAL_LOCKS=0`，不搶鎖）。同一個實例內以 cwd 快取。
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
                &["rev-parse", "--path-format=absolute", "--git-common-dir", "--show-toplevel"],
            )?;
            let mut lines = out.lines();
            let common = lines.next()?.trim().to_string();
            let top = lines.next()?.trim().to_string();
            // symbolic-ref 在還沒有 commit 的分支也能用；detached 時失敗 → None
            let branch = git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"])
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty());
            let repo_id = std::fs::canonicalize(&common)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(common);
            Some(GitInfo { repo_id, worktree: top, branch })
        })();
        self.cache.borrow_mut().insert(cwd.to_string(), info.clone());
        info
    }
}
