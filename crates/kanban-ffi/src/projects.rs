use kanban_core::{self as core, Scope};

/// Its repositories are those whose `Repository.project_id` is its ID.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub favorite: bool,
}

impl From<core::Project> for Project {
    fn from(project: core::Project) -> Self {
        let core::Project {
            id,
            name,
            favorite,
            repo_ids: _,
            extra: _,
        } = project;
        Self { id, name, favorite }
    }
}

/// A repository that a session ran in, or that a task or a project names.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Repository {
    pub id: String,
    /// The folder's name, or `parent/name` when two known repositories share it
    pub name: String,
    pub folder: String,
    pub project_id: Option<String>,
}

impl From<core::Repository> for Repository {
    fn from(repository: core::Repository) -> Self {
        let core::Repository {
            id,
            name,
            folder,
            project_id,
        } = repository;
        Self {
            id,
            name,
            folder,
            project_id,
        }
    }
}

/// A project or a repository that the board can be narrowed to. All projects shows everything, so it has no scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum BoardScope {
    Project { id: String },
    Repository { id: String },
}

/// What one scope shows, by the rule `kan list --project` and `--repo` follow.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScopeMembers {
    pub scope: BoardScope,
    /// Of `tasks` and `archived_tasks`
    pub task_ids: Vec<String>,
    /// Of `unassigned` and `dismissed`
    pub session_keys: Vec<String>,
}

/// One entry for each project, then one for each repository.
pub(crate) fn scope_members(
    snapshot: &core::BoardSnapshot,
    repositories: &[core::Repository],
) -> Vec<ScopeMembers> {
    let projects = snapshot
        .projects
        .iter()
        .map(|p| BoardScope::Project { id: p.id.clone() });
    let repositories = repositories
        .iter()
        .map(|r| BoardScope::Repository { id: r.id.clone() });
    projects
        .chain(repositories)
        .map(|scope| {
            let core_scope = match &scope {
                BoardScope::Project { id } => Scope::Project(id.clone()),
                BoardScope::Repository { id } => Scope::Repository(id.clone()),
            };
            let tasks = snapshot.tasks.iter().chain(&snapshot.archived_tasks);
            let sessions = snapshot.unassigned.iter().chain(&snapshot.dismissed);
            ScopeMembers {
                task_ids: tasks
                    .filter(|task| snapshot.shows_task(&core_scope, task))
                    .map(|task| task.id.clone())
                    .collect(),
                session_keys: sessions
                    .filter(|session| snapshot.shows_session(&core_scope, session))
                    .map(|session| session.key.clone())
                    .collect(),
                scope,
            }
        })
        .collect()
}
