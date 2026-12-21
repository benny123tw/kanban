//! Named groups of repositories, and the scope that a project or a repository gives the board
//! (docs/DESIGN.md §5.7). Projects are settings, not history, so they live in `projects.json` and not in the logs.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::board::{BoardSnapshot, SessionView, TaskView};
use crate::config_file::{
    invalid_config, read_file, remove_if_present, sidecar, StagedFile, STAGED_SUFFIX,
};
use crate::error::BoardError;
use crate::git::resolve_for_claim;
use crate::lock::FileLock;
use crate::paths::{PROJECTS_FILE, PROJECTS_LOCK_FILE};
use crate::reader::FileFingerprint;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Stays through a rename, so the `create` op of a task can name the project.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub favorite: bool,
    /// `GitInfo::repo_id` of each repository, in the order they were added. A repository is in one project at most.
    #[serde(default)]
    pub repo_ids: Vec<String>,
    /// Fields from a later version, kept so that this version's writes do not drop them
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectsFile {
    version: u64,
    projects: Vec<Project>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// A repository that the board knows of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Repository {
    /// `GitInfo::repo_id`
    pub id: String,
    /// The folder's name, or `parent/name` when another known repository has a folder of the same name
    pub name: String,
    pub folder: String,
    pub project_id: Option<String>,
}

impl Repository {
    /// Named by its folder alone, as the board names it while no other repository it knows has a folder of that name.
    pub fn of(id: &str, projects: &[Project]) -> Self {
        let folder = repo_folder(id);
        Self {
            id: id.to_owned(),
            name: folder_name(&folder),
            folder: folder.to_string_lossy().into_owned(),
            project_id: project_of(projects, id).map(|project| project.id.clone()),
        }
    }
}

/// What the board shows: everything, one project, or one repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    All,
    Project(String),
    Repository(String),
}

#[derive(Debug, Clone, Copy)]
pub enum ProjectCommand<'a> {
    Create {
        name: &'a str,
    },
    Rename {
        id: &'a str,
        name: &'a str,
    },
    Delete {
        id: &'a str,
    },
    SetFavorite {
        id: &'a str,
        favorite: bool,
    },
    /// Moves the repository out of the project that had it.
    AddRepository {
        id: &'a str,
        repo_id: &'a str,
    },
    RemoveRepository {
        id: &'a str,
        repo_id: &'a str,
    },
}

/// Reads and replaces `projects.json`. Writers take `projects.lock`.
#[derive(Debug, Clone)]
pub struct ProjectStore {
    dir: PathBuf,
}

impl ProjectStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(PROJECTS_FILE)
    }

    /// A missing file holds no projects. A file that cannot be read is an error, and so is one from a newer version.
    pub fn load(&self) -> Result<Vec<Project>, BoardError> {
        Ok(self.read()?.projects)
    }

    fn read(&self) -> Result<ProjectsFile, BoardError> {
        #[derive(Deserialize)]
        struct Header {
            version: u64,
        }
        let path = self.path();
        let Some(file) = read_file(&path)? else {
            return Ok(ProjectsFile::default());
        };
        let header: Header =
            serde_json::from_slice(&file.bytes).map_err(|e| invalid_config(&path, e))?;
        if header.version > VERSION {
            return Err(BoardError::Unavailable(format!(
                "{} comes from a newer version of Kanban",
                path.display()
            )));
        }
        serde_json::from_slice(&file.bytes).map_err(|e| invalid_config(&path, e))
    }

    /// Changes whenever the file is replaced or written, so that a reader can tell when to load it again.
    pub fn fingerprint(&self) -> Result<Option<FileFingerprint>, BoardError> {
        FileFingerprint::read(&self.path(), &[])
    }

    /// Under the lock, applies `command` and writes the whole file if anything changed. Returns the project as the
    /// command left it, or as it was before `Delete`. A file that cannot be read stays as it is.
    pub fn change(&self, command: ProjectCommand<'_>, now_ms: u64) -> Result<Project, BoardError> {
        fs::create_dir_all(&self.dir).map_err(|source| BoardError::io(&self.dir, source))?;
        let _lock = FileLock::acquire(&self.dir.join(PROJECTS_LOCK_FILE))?;
        let mut file = self.read()?;
        let before = file.projects.clone();
        let project = apply(&mut file.projects, command, now_ms)?;
        if file.projects != before {
            file.version = VERSION;
            self.write(&file)?;
        }
        Ok(project)
    }

    fn write(&self, file: &ProjectsFile) -> Result<(), BoardError> {
        let path = self.path();
        let staged = sidecar(&path, STAGED_SUFFIX);
        // Only a writer that was killed under the lock leaves a staged file, and staging never replaces one.
        remove_if_present(&staged)?;
        let mut bytes = serde_json::to_vec_pretty(file)
            .map_err(|error| BoardError::Invalid(error.to_string()))?;
        bytes.push(b'\n');
        StagedFile::write(staged, &bytes, None)?.rename(&path)
    }
}

fn apply(
    projects: &mut Vec<Project>,
    command: ProjectCommand<'_>,
    now_ms: u64,
) -> Result<Project, BoardError> {
    let index = match command {
        ProjectCommand::Create { name } => {
            let name = project_name(projects, name, None)?.to_owned();
            let id = (now_ms..)
                .map(|n| format!("p{n:x}"))
                .find(|id| projects.iter().all(|p| &p.id != id))
                .unwrap();
            projects.push(Project {
                id,
                name,
                favorite: false,
                repo_ids: Vec::new(),
                extra: Map::new(),
            });
            projects.len() - 1
        }
        ProjectCommand::Rename { id, name } => {
            let index = position(projects, id)?;
            projects[index].name = project_name(projects, name, Some(id))?.to_owned();
            index
        }
        ProjectCommand::Delete { id } => {
            let index = position(projects, id)?;
            return Ok(projects.remove(index));
        }
        ProjectCommand::SetFavorite { id, favorite } => {
            let index = position(projects, id)?;
            projects[index].favorite = favorite;
            index
        }
        ProjectCommand::AddRepository { id, repo_id } => {
            let index = position(projects, id)?;
            if repo_id.is_empty() {
                return Err(BoardError::Invalid("repository must not be empty".into()));
            }
            for (i, project) in projects.iter_mut().enumerate() {
                if i != index {
                    project.repo_ids.retain(|repo| repo != repo_id);
                }
            }
            let repo_ids = &mut projects[index].repo_ids;
            if !repo_ids.iter().any(|repo| repo == repo_id) {
                repo_ids.push(repo_id.to_owned());
            }
            index
        }
        ProjectCommand::RemoveRepository { id, repo_id } => {
            let index = position(projects, id)?;
            projects[index].repo_ids.retain(|repo| repo != repo_id);
            index
        }
    };
    Ok(projects[index].clone())
}

fn position(projects: &[Project], id: &str) -> Result<usize, BoardError> {
    projects
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| BoardError::NotFound(format!("project {id}")))
}

fn project_name<'a>(
    projects: &[Project],
    name: &'a str,
    renamed: Option<&str>,
) -> Result<&'a str, BoardError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(BoardError::Invalid("project name must not be empty".into()));
    }
    let folded = name.to_lowercase();
    if let Some(other) = projects
        .iter()
        .find(|p| Some(p.id.as_str()) != renamed && p.name.to_lowercase() == folded)
    {
        return Err(BoardError::Invalid(format!(
            "a project named {} already exists",
            other.name
        )));
    }
    Ok(name)
}

/// The project named `name`, ignoring case.
pub fn find_by_name<'a>(projects: &'a [Project], name: &str) -> Result<&'a Project, BoardError> {
    let folded = name.trim().to_lowercase();
    projects
        .iter()
        .find(|p| p.name.to_lowercase() == folded)
        .ok_or_else(|| BoardError::NotFound(format!("project {}", name.trim())))
}

/// The project that has the repository.
pub fn project_of<'a>(projects: &'a [Project], repo_id: &str) -> Option<&'a Project> {
    projects
        .iter()
        .find(|project| project.repo_ids.iter().any(|repo| repo == repo_id))
}

/// The projects a task belongs to: those of the repositories where it was created or claimed, or, when none of them
/// is in a project, the project it was created in.
pub(crate) fn task_project_ids(
    projects: &[Project],
    repo_ids: &[String],
    created_in: Option<&str>,
) -> Vec<String> {
    let of_repos = projects
        .iter()
        .filter(|project| project.repo_ids.iter().any(|repo| repo_ids.contains(repo)));
    let mut ids: Vec<String> = of_repos.map(|project| project.id.clone()).collect();
    if ids.is_empty() {
        let created = projects.iter().find(|p| Some(p.id.as_str()) == created_in);
        ids.extend(created.map(|project| project.id.clone()));
    }
    ids
}

impl BoardSnapshot {
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// Whether Board, Working, Waiting for next, Done, and Catch Up show the task in `scope`. A task that has neither
    /// a repository nor a project shows everywhere, and one that has only a project shows under each of its
    /// repositories.
    pub fn shows_task(&self, scope: &Scope, task: &TaskView) -> bool {
        let placed = !task.repo_ids.is_empty() || !task.project_ids.is_empty();
        match scope {
            Scope::All => true,
            _ if !placed => true,
            Scope::Project(id) => task.project_ids.contains(id),
            Scope::Repository(repo) if task.repo_ids.is_empty() => {
                task.project_ids.iter().any(|id| self.project_has(id, repo))
            }
            Scope::Repository(repo) => task.repo_ids.contains(repo),
        }
    }

    /// Whether Unassigned, Dismissed, and Catch Up show the session in `scope`, by the repository it ran in. A session
    /// outside any repository shows only under `All`.
    pub fn shows_session(&self, scope: &Scope, session: &SessionView) -> bool {
        match (scope, &session.repo_id) {
            (Scope::All, _) => true,
            (_, None) => false,
            (Scope::Project(id), Some(repo)) => self.project_has(id, repo),
            (Scope::Repository(scope_repo), Some(repo)) => scope_repo == repo,
        }
    }

    fn project_has(&self, id: &str, repo: &str) -> bool {
        self.project(id)
            .is_some_and(|project| project.repo_ids.iter().any(|r| r == repo))
    }

    /// The board as `scope` shows it. Notifications of the result are those of its tasks.
    pub fn scoped(&self, scope: &Scope) -> BoardSnapshot {
        let tasks = |tasks: &[TaskView]| -> Vec<TaskView> {
            let shown = tasks.iter().filter(|task| self.shows_task(scope, task));
            shown.cloned().collect()
        };
        let sessions = |sessions: &[SessionView]| -> Vec<SessionView> {
            let shown = sessions.iter().filter(|s| self.shows_session(scope, s));
            shown.cloned().collect()
        };
        BoardSnapshot {
            now_ms: self.now_ms,
            tasks: tasks(&self.tasks),
            archived_tasks: tasks(&self.archived_tasks),
            unassigned: sessions(&self.unassigned),
            dismissed: sessions(&self.dismissed),
            projects: self.projects.clone(),
            bad_event_lines: self.bad_event_lines,
            bad_task_lines: self.bad_task_lines,
        }
    }

    /// Every repository that a session ran in, or that a task or a project names, by name.
    pub fn repositories(&self) -> Vec<Repository> {
        let session_repos = self.all_sessions().filter_map(|s| s.repo_id.as_deref());
        let task_repos = self.tasks.iter().chain(&self.archived_tasks);
        let task_repos = task_repos.flat_map(|t| t.repo_ids.iter().map(String::as_str));
        let project_repos = self.projects.iter().flat_map(|p| &p.repo_ids);
        let ids: BTreeSet<&str> = session_repos
            .chain(task_repos)
            .chain(project_repos.map(String::as_str))
            .collect();

        let folders: Vec<(&str, Cow<'_, Path>)> =
            ids.into_iter().map(|id| (id, repo_folder(id))).collect();
        let mut same_name: HashMap<String, usize> = HashMap::new();
        for (_, folder) in &folders {
            *same_name
                .entry(folder_name(folder).to_lowercase())
                .or_default() += 1;
        }
        let mut repositories: Vec<Repository> = folders
            .into_iter()
            .map(|(id, folder)| {
                let base = folder_name(&folder);
                let parent = folder.parent().and_then(Path::file_name);
                let name = match parent {
                    Some(parent) if same_name[&base.to_lowercase()] > 1 => {
                        format!("{}/{base}", parent.to_string_lossy())
                    }
                    _ => base,
                };
                let project = self
                    .projects
                    .iter()
                    .find(|p| p.repo_ids.iter().any(|r| r == id));
                Repository {
                    id: id.to_owned(),
                    name,
                    folder: folder.to_string_lossy().into_owned(),
                    project_id: project.map(|p| p.id.clone()),
                }
            })
            .collect();
        repositories.sort_by_cached_key(|repo| (repo.name.to_lowercase(), repo.folder.clone()));
        repositories
    }
}

/// The folder a repository's sessions work in: the one that holds its `.git`, the working folder that a submodule's
/// `core.worktree` names, or a bare repository itself.
pub fn repo_folder(repo_id: &str) -> Cow<'_, Path> {
    let path = Path::new(repo_id);
    match (path.file_name(), path.parent()) {
        (Some(name), Some(parent)) if name == ".git" => Cow::Borrowed(parent),
        _ if is_submodule(path) => {
            configured_worktree(path).map_or(Cow::Borrowed(path), Cow::Owned)
        }
        _ => Cow::Borrowed(path),
    }
}

/// Git keeps a submodule's repository in `.git/modules/` of the repository that contains it.
fn is_submodule(path: &Path) -> bool {
    let names: Vec<_> = path.components().map(Component::as_os_str).collect();
    names
        .windows(2)
        .any(|pair| pair[0] == ".git" && pair[1] == "modules")
}

fn configured_worktree(git_dir: &Path) -> Option<PathBuf> {
    core_setting(git_dir, "worktree").map(|value| lexically_normal(&git_dir.join(value)))
}

/// A setting in the `[core]` section of a repository's own `config`.
fn core_setting(git_dir: &Path, name: &str) -> Option<String> {
    let config = fs::read_to_string(git_dir.join("config")).ok()?;
    let mut in_core = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_core = line.eq_ignore_ascii_case("[core]");
        } else if let (true, Some((key, value))) = (in_core, line.split_once('=')) {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(value.trim().trim_matches('"').to_owned());
            }
        }
    }
    None
}

/// The repository that `path` is in, by the ID that every worktree of it shares (§5.5). `path` can be any folder or
/// file in a worktree or in its `.git`, also of a repository that no session has run in. Without one there, it is the
/// repository of `known` whose folder `path` is, such as one that was deleted.
pub fn find_repository<'a>(
    path: &Path,
    mut known: impl Iterator<Item = &'a str>,
) -> Result<String, BoardError> {
    let folder = repository_folder(path);
    if let Some(git) = resolve_for_claim(&folder.to_string_lossy())? {
        return Ok(git.repo_id);
    }
    known
        .find(|id| repo_folder(id) == folder || Path::new(id) == folder)
        .map(str::to_owned)
        .ok_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(|home| fs::canonicalize(&home).unwrap_or_else(|_| home.into()));
            let shown = |folder: &Path| with_home_as_tilde(folder, home.as_deref());
            BoardError::Invalid(match folder.ancestors().find(|dir| is_bare(dir)) {
                Some(bare) => format!(
                    "{} is a bare Git repository. Choose a folder in one of its worktrees.",
                    shown(bare)
                ),
                None => format!("{} is not in a Git repository.", shown(&folder)),
            })
        })
}

fn is_bare(dir: &Path) -> bool {
    dir.join("HEAD").is_file()
        && core_setting(dir, "bare").is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

/// The folder to ask Git about for `path`: the folder that holds a `.git` that `path` is in, or the folder of a file.
/// Git answers neither inside `.git` nor for a file.
fn repository_folder(path: &Path) -> PathBuf {
    let path = canonical_as_far_as_it_exists(&lexically_normal(path));
    let names: Vec<_> = path.components().collect();
    if let Some(git) = names.iter().position(|name| name.as_os_str() == ".git") {
        return names[..git].iter().collect();
    }
    match path.parent() {
        Some(parent) if path.is_file() => parent.to_path_buf(),
        _ => path,
    }
}

/// Repository IDs are canonical, so a folder that is gone must still resolve links such as `/tmp` above it.
fn canonical_as_far_as_it_exists(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(found) = fs::canonicalize(existing) {
            return missing
                .iter()
                .rev()
                .fold(found, |path, name| path.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The folder as the app shows it, with the home folder as `~`.
fn with_home_as_tilde(folder: &Path, home: Option<&Path>) -> String {
    let below_home = home
        .filter(|home| home.parent().is_some())
        .and_then(|home| folder.strip_prefix(home).ok());
    match below_home {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// `path` without `.` and with each `..` taking away the name before it, without asking the file system.
pub fn lexically_normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if normal.file_name().is_some() => {
                normal.pop();
            }
            Component::ParentDir if normal.has_root() => {}
            other => normal.push(other),
        }
    }
    normal
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.to_string_lossy().into_owned(),
        |name| {
            let name = name.to_string_lossy();
            name.strip_suffix(".git").unwrap_or(&name).to_owned()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_in_the_home_folder_starts_with_a_tilde() {
        let home = Some(Path::new("/Users/me"));
        let shown = |folder: &str, home: Option<&Path>| with_home_as_tilde(Path::new(folder), home);
        assert_eq!(shown("/Users/me/Downloads", home), "~/Downloads");
        assert_eq!(shown("/Users/me", home), "~");
        assert_eq!(shown("/Users/meadow/src", home), "/Users/meadow/src");
        assert_eq!(shown("/tmp/x", home), "/tmp/x");
        assert_eq!(shown("/tmp/x", Some(Path::new("/"))), "/tmp/x");
        assert_eq!(shown("/tmp/x", None), "/tmp/x");
    }
}
