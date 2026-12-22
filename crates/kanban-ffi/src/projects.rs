use kanban_core::{self as core, Scope};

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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Repository {
    pub id: String,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum BoardScope {
    Project { id: String },
    Repository { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScopeMembers {
    pub scope: BoardScope,
    pub task_ids: Vec<String>,
    pub session_keys: Vec<String>,
}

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
