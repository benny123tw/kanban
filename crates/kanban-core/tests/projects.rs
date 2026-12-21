use kanban_core::task::parse_task_ops;
use kanban_core::{
    BoardError, BoardSnapshot, ClaimTarget, GitInfo, GitResolver, Kanban, Project, ProjectCommand,
    Scope, StaticGitResolver, TaskCommand,
};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::Path;

const WEB: &str = "/src/acme/web/.git";
const API: &str = "/src/acme/api/.git";
const DOTFILES: &str = "/src/dotfiles/.git";

struct Fixture {
    _dir: tempfile::TempDir,
    board: Kanban,
    git: StaticGitResolver,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let board = Kanban::open(dir.path());
        let git = StaticGitResolver::default()
            .with("/src/acme/web", WEB, "/src/acme/web", Some("main"))
            .with(
                "/src/acme/web-login",
                WEB,
                "/src/acme/web-login",
                Some("login"),
            )
            .with("/src/acme/api", API, "/src/acme/api", Some("main"))
            .with("/src/dotfiles", DOTFILES, "/src/dotfiles", Some("main"));
        Self {
            _dir: dir,
            board,
            git,
        }
    }

    fn project(&self, name: &str, repos: &[&str]) -> String {
        let id = self.change(ProjectCommand::Create { name }).unwrap().id;
        for repo_id in repos {
            self.change(ProjectCommand::AddRepository { id: &id, repo_id })
                .unwrap();
        }
        id
    }

    fn change(&self, command: ProjectCommand<'_>) -> Result<Project, BoardError> {
        self.board.change_project(command, 1_000)
    }

    fn session(&self, id: &str, cwd: &str) {
        let line = json!({"agent": "codex", "session_id": id, "event": "SessionStart", "cwd": cwd, "ts_ms": 10});
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.board.dir().join("events.jsonl"))
            .unwrap();
        writeln!(log, "{line}").unwrap();
    }

    /// A task that a session claimed in the folder `cwd`.
    fn claimed(&self, title: &str, session: &str, cwd: &str) -> String {
        self.session(session, cwd);
        let git = self.git.resolve(cwd);
        let target = ClaimTarget::New(title.into());
        let key = format!("codex:{session}");
        self.board.claim(&key, target, git.as_ref(), 20).unwrap()
    }

    fn created(&self, title: &str, project: Option<&str>) -> String {
        self.board
            .create_task(title, "user", None, project, 20)
            .unwrap()
    }

    fn snapshot(&self) -> BoardSnapshot {
        self.board
            .snapshot_with(1_000, &self.git, &|_| false)
            .unwrap()
    }

    fn projects_file(&self) -> Value {
        serde_json::from_slice(&fs::read(self.board.project_store().path()).unwrap()).unwrap()
    }
}

fn task_ids(snapshot: &BoardSnapshot) -> Vec<&str> {
    let mut ids: Vec<_> = snapshot.tasks.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    ids
}

fn session_keys(snapshot: &BoardSnapshot) -> Vec<&str> {
    let mut keys: Vec<_> = snapshot
        .unassigned
        .iter()
        .chain(&snapshot.dismissed)
        .map(|s| s.key.as_str())
        .collect();
    keys.sort();
    keys
}

fn project_ids<'a>(snapshot: &'a BoardSnapshot, task: &str) -> Vec<&'a str> {
    let task = snapshot.task(task).unwrap();
    task.project_ids.iter().map(String::as_str).collect()
}

#[test]
fn a_missing_file_has_no_projects_and_a_change_writes_the_whole_file() {
    let f = Fixture::new();
    assert_eq!(f.board.project_store().load().unwrap(), []);
    assert_eq!(f.snapshot().projects, []);

    let acme = f.project("  Acme web ", &[WEB]);
    f.change(ProjectCommand::SetFavorite {
        id: &acme,
        favorite: true,
    })
    .unwrap();
    let tools = f.project("Internal tools", &[]);

    assert_eq!(
        f.projects_file(),
        json!({"version": 1, "projects": [
            {"id": acme, "name": "Acme web", "favorite": true, "repo_ids": [WEB]},
            {"id": tools, "name": "Internal tools", "favorite": false, "repo_ids": []},
        ]})
    );
    assert_ne!(acme, tools);
    assert_eq!(
        f.snapshot().projects,
        f.board.project_store().load().unwrap()
    );
    let leftovers: Vec<_> = fs::read_dir(f.board.dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("projects") && name != "projects.json")
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

#[test]
fn names_are_trimmed_and_unique_ignoring_case() {
    let f = Fixture::new();
    let acme = f.project("Acme web", &[]);

    for name in ["", "  \t"] {
        let error = f.change(ProjectCommand::Create { name }).unwrap_err();
        assert!(matches!(error, BoardError::Invalid(_)), "{error}");
    }
    let error = f
        .change(ProjectCommand::Create { name: " ACME WEB" })
        .unwrap_err();
    assert!(matches!(error, BoardError::Invalid(_)), "{error}");

    let tools = f.project("Tools", &[]);
    let error = f
        .change(ProjectCommand::Rename {
            id: &tools,
            name: "acme Web",
        })
        .unwrap_err();
    assert!(matches!(error, BoardError::Invalid(_)), "{error}");

    let renamed = f
        .change(ProjectCommand::Rename {
            id: &acme,
            name: " ACME Web ",
        })
        .unwrap();
    assert_eq!(
        (renamed.id.as_str(), renamed.name.as_str()),
        (acme.as_str(), "ACME Web")
    );
}

#[test]
fn an_unknown_project_is_not_found() {
    let f = Fixture::new();
    let commands = [
        ProjectCommand::Rename {
            id: "p1",
            name: "x",
        },
        ProjectCommand::Delete { id: "p1" },
        ProjectCommand::SetFavorite {
            id: "p1",
            favorite: true,
        },
        ProjectCommand::AddRepository {
            id: "p1",
            repo_id: WEB,
        },
        ProjectCommand::RemoveRepository {
            id: "p1",
            repo_id: WEB,
        },
    ];
    for command in commands {
        let error = f.change(command).unwrap_err();
        assert!(matches!(error, BoardError::NotFound(_)), "{error}");
    }
    let error = f
        .board
        .create_task("Plan", "user", None, Some("p1"), 1)
        .unwrap_err();
    assert!(matches!(error, BoardError::NotFound(_)), "{error}");
    assert!(!f.board.store().path().exists());
}

#[test]
fn adding_a_repository_to_another_project_moves_it() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB, API]);
    let tools = f.project("Tools", &[DOTFILES]);

    let moved = f
        .change(ProjectCommand::AddRepository {
            id: &tools,
            repo_id: API,
        })
        .unwrap();
    assert_eq!(moved.repo_ids, [DOTFILES, API]);
    let projects = f.board.project_store().load().unwrap();
    assert_eq!(projects[0].id, acme);
    assert_eq!(projects[0].repo_ids, [WEB]);

    let again = f
        .change(ProjectCommand::AddRepository {
            id: &tools,
            repo_id: API,
        })
        .unwrap();
    assert_eq!(again.repo_ids, [DOTFILES, API]);
    let removed = f
        .change(ProjectCommand::RemoveRepository {
            id: &tools,
            repo_id: DOTFILES,
        })
        .unwrap();
    assert_eq!(removed.repo_ids, [API]);
}

#[test]
fn a_file_that_cannot_be_read_is_never_overwritten() {
    for contents in [
        &b"{ not json"[..],
        br#"{"version": 2, "projects": []}"#,
        br#"{"version": 1, "projects": [{"name": "no id"}]}"#,
    ] {
        let f = Fixture::new();
        let path = f.board.project_store().path();
        fs::write(&path, contents).unwrap();

        assert!(f.board.project_store().load().is_err());
        assert!(f.change(ProjectCommand::Create { name: "Acme" }).is_err());
        assert_eq!(fs::read(&path).unwrap(), contents);

        f.created("Still works", None);
        let snapshot = f.snapshot();
        assert_eq!(snapshot.projects, []);
        assert_eq!(task_ids(&snapshot), ["KAN-1"]);
    }
}

#[test]
fn concurrent_changes_lose_no_project() {
    let f = Fixture::new();
    let writers: Vec<_> = (0..8)
        .map(|i| {
            let board = f.board.clone();
            std::thread::spawn(move || {
                let name = format!("Project {i}");
                board
                    .change_project(ProjectCommand::Create { name: &name }, 1)
                    .unwrap()
            })
        })
        .collect();
    let created: Vec<Project> = writers.into_iter().map(|w| w.join().unwrap()).collect();

    let projects = f.board.project_store().load().unwrap();
    assert_eq!(projects.len(), 8);
    for project in created {
        assert!(projects.contains(&project));
    }
}

#[test]
fn a_task_belongs_to_the_projects_of_the_repositories_it_was_claimed_in() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB]);
    let tools = f.project("Tools", &[DOTFILES]);
    let login = f.claimed("Fix login", "login", "/src/acme/web-login");
    let both = f.claimed("Share the config", "config", "/src/acme/web");
    f.board
        .claim(
            "codex:dots",
            ClaimTarget::Existing(both.clone()),
            f.git.resolve("/src/dotfiles").as_ref(),
            30,
        )
        .unwrap();
    let loose = f.claimed("Try the API", "api", "/src/acme/api");

    let snapshot = f.snapshot();
    let login_view = snapshot.task(&login).unwrap();
    assert_eq!(
        login_view.repo_ids,
        [WEB],
        "a worktree counts as its repository"
    );
    assert_eq!(project_ids(&snapshot, &login), [acme.as_str()]);
    assert_eq!(
        project_ids(&snapshot, &both),
        [acme.as_str(), tools.as_str()]
    );
    assert_eq!(project_ids(&snapshot, &loose), Vec::<&str>::new());

    f.change(ProjectCommand::AddRepository {
        id: &tools,
        repo_id: WEB,
    })
    .unwrap();
    let snapshot = f.snapshot();
    assert_eq!(
        project_ids(&snapshot, &login),
        [tools.as_str()],
        "it moves with its repository"
    );
    assert_eq!(project_ids(&snapshot, &both), [tools.as_str()]);
}

#[test]
fn a_task_created_in_a_project_stays_until_a_repository_of_a_project_has_it() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB, API]);
    let guide = f.created("Write the guide", Some(&acme));
    let anywhere = f.created("Plan the quarter", None);

    let snapshot = f.snapshot();
    assert_eq!(project_ids(&snapshot, &guide), [acme.as_str()]);
    assert_eq!(project_ids(&snapshot, &anywhere), Vec::<&str>::new());

    f.session("dots", "/src/dotfiles");
    f.board
        .claim(
            "codex:dots",
            ClaimTarget::Existing(guide.clone()),
            f.git.resolve("/src/dotfiles").as_ref(),
            30,
        )
        .unwrap();
    let snapshot = f.snapshot();
    assert_eq!(snapshot.task(&guide).unwrap().repo_ids, [DOTFILES]);
    assert_eq!(
        project_ids(&snapshot, &guide),
        [acme.as_str()],
        "a repository in no project leaves it where it was created"
    );

    let tools = f.project("Tools", &[DOTFILES]);
    assert_eq!(project_ids(&f.snapshot(), &guide), [tools.as_str()]);
}

#[test]
fn a_task_cannot_be_created_in_one_project_on_a_branch_of_another() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[API]);
    let beta = f.project("Beta", &[WEB]);
    let login = f.git.resolve("/src/acme/web-login").unwrap();
    let dotfiles = f.git.resolve("/src/dotfiles").unwrap();
    let create = |git: &GitInfo, project: &str| {
        f.board
            .create_task("Fix login", "user", Some(git), Some(project), 20)
    };

    let Err(BoardError::Invalid(refused)) = create(&login, &acme) else {
        panic!("a task in Acme on a branch of Beta");
    };
    assert_eq!(
        refused,
        "/src/acme/web is in project Beta, so a task created there cannot be in Acme"
    );
    assert!(!f.board.dir().join("tasks.jsonl").exists());
    let in_beta = create(&login, &beta).unwrap();
    let in_none = create(&dotfiles, &acme).unwrap();

    let snapshot = f.snapshot();
    assert_eq!(project_ids(&snapshot, &in_beta), [beta.as_str()]);
    assert_eq!(project_ids(&snapshot, &in_none), [acme.as_str()]);
}

#[test]
fn fields_from_a_later_version_survive_a_change() {
    let f = Fixture::new();
    let path = f.board.project_store().path();
    fs::write(
        &path,
        r#"{"version":1,"layout":"grid","projects":[{"id":"p1","name":"Acme","color":"teal"}]}"#,
    )
    .unwrap();

    f.change(ProjectCommand::SetFavorite {
        id: "p1",
        favorite: true,
    })
    .unwrap();
    assert_eq!(
        f.projects_file(),
        json!({"version": 1, "layout": "grid", "projects": [
            {"id": "p1", "name": "Acme", "favorite": true, "repo_ids": [], "color": "teal"}
        ]})
    );
}

#[test]
fn a_task_whose_project_was_deleted_shows_everywhere() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB]);
    let tools = f.project("Tools", &[DOTFILES]);
    let guide = f.created("Write the guide", Some(&acme));
    f.change(ProjectCommand::Delete { id: &acme }).unwrap();

    let snapshot = f.snapshot();
    assert_eq!(project_ids(&snapshot, &guide), Vec::<&str>::new());
    let tools_scope = snapshot.scoped(&Scope::Project(tools));
    assert_eq!(task_ids(&tools_scope), [guide.as_str()]);
}

#[test]
fn a_scope_shows_the_tasks_of_its_project_or_repository() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB, API]);
    let tools = f.project("Tools", &[DOTFILES]);
    let web = f.claimed("Fix login", "login", "/src/acme/web-login");
    let api = f.claimed("Rate-limit export", "api", "/src/acme/api");
    let dots = f.claimed("Lint scripts", "dots", "/src/dotfiles");
    let guide = f.created("Write the guide", Some(&acme));
    let anywhere = f.created("Plan the quarter", None);

    let snapshot = f.snapshot();
    let shown = |scope: Scope| -> Vec<String> {
        task_ids(&snapshot.scoped(&scope))
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    let mut all = vec![
        web.clone(),
        api.clone(),
        dots.clone(),
        guide.clone(),
        anywhere.clone(),
    ];
    all.sort();
    assert_eq!(shown(Scope::All), all);

    let mut acme_tasks = vec![web.clone(), api.clone(), guide.clone(), anywhere.clone()];
    acme_tasks.sort();
    assert_eq!(shown(Scope::Project(acme.clone())), acme_tasks);

    let mut tools_tasks = vec![dots.clone(), anywhere.clone()];
    tools_tasks.sort();
    assert_eq!(shown(Scope::Project(tools)), tools_tasks);

    let mut web_tasks = vec![web.clone(), guide.clone(), anywhere.clone()];
    web_tasks.sort();
    assert_eq!(
        shown(Scope::Repository(WEB.into())),
        web_tasks,
        "a task with only a project shows under each repository of the project"
    );

    let mut dots_tasks = vec![dots.clone(), anywhere.clone()];
    dots_tasks.sort();
    assert_eq!(shown(Scope::Repository(DOTFILES.into())), dots_tasks);

    f.change(ProjectCommand::RemoveRepository {
        id: &acme,
        repo_id: API,
    })
    .unwrap();
    let snapshot = f.snapshot();
    let api_scope = snapshot.scoped(&Scope::Repository(API.into()));
    let mut api_tasks = vec![api.as_str(), anywhere.as_str()];
    api_tasks.sort();
    assert_eq!(task_ids(&api_scope), api_tasks);
}

#[test]
fn a_scope_shows_sessions_by_the_repository_they_ran_in() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB, API]);
    f.session("web", "/src/acme/web-login");
    f.session("api", "/src/acme/api");
    f.session("dots", "/src/dotfiles");
    f.session("scratch", "/tmp/scratch");
    f.board
        .dismiss_sessions_with(&["codex:api".into()], "user", 30, &f.git)
        .unwrap();

    let snapshot = f.snapshot();
    assert_eq!(
        session_keys(&snapshot.scoped(&Scope::All)),
        ["codex:api", "codex:dots", "codex:scratch", "codex:web"]
    );
    let acme_scope = snapshot.scoped(&Scope::Project(acme));
    assert_eq!(acme_scope.dismissed.len(), 1);
    assert_eq!(session_keys(&acme_scope), ["codex:api", "codex:web"]);
    assert_eq!(
        session_keys(&snapshot.scoped(&Scope::Repository(DOTFILES.into()))),
        ["codex:dots"]
    );
}

#[test]
fn a_scope_keeps_only_the_notifications_of_its_tasks() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB]);
    f.claimed("Fix login", "login", "/src/acme/web-login");
    let dots = f.claimed("Lint scripts", "dots", "/src/dotfiles");
    f.board
        .task_op(
            TaskCommand::Block("needs a label"),
            &dots,
            None,
            "agent",
            40,
        )
        .unwrap();

    let snapshot = f.snapshot();
    assert_eq!(snapshot.notifications().len(), 1);
    assert_eq!(snapshot.scoped(&Scope::Project(acme)).notifications(), []);
}

#[test]
fn known_repositories_are_named_by_folder_and_by_parent_when_names_clash() {
    let f = Fixture::new();
    let git = f
        .git
        .clone()
        .with("/work/web", "/work/web/.git", "/work/web", Some("main"))
        .with("/srv/bare.git", "/srv/bare.git", "/srv/bare.git", None);
    let acme = f.project("Acme", &[API, "/gone/old/.git", "/srv/mirror.git.git"]);
    for (id, cwd) in [
        ("a", "/src/acme/web"),
        ("b", "/src/acme/web-login"),
        ("c", "/work/web"),
        ("d", "/srv/bare.git"),
        ("e", "/tmp/scratch"),
    ] {
        f.session(id, cwd);
    }

    let snapshot = f.board.snapshot_with(1_000, &git, &|_| false).unwrap();
    let repositories: Vec<_> = snapshot
        .repositories()
        .into_iter()
        .map(|r| (r.name, r.folder, r.id, r.project_id))
        .collect();
    assert_eq!(
        repositories,
        [
            ("acme/web".into(), "/src/acme/web".into(), WEB.into(), None),
            (
                "api".into(),
                "/src/acme/api".into(),
                API.into(),
                Some(acme.clone())
            ),
            (
                "bare".into(),
                "/srv/bare.git".into(),
                "/srv/bare.git".into(),
                None
            ),
            (
                "mirror.git".into(),
                "/srv/mirror.git.git".into(),
                "/srv/mirror.git.git".into(),
                Some(acme.clone())
            ),
            (
                "old".into(),
                "/gone/old".into(),
                "/gone/old/.git".into(),
                Some(acme)
            ),
            (
                "work/web".into(),
                "/work/web".into(),
                "/work/web/.git".into(),
                None
            ),
        ]
    );
}

#[test]
fn the_create_op_records_the_project_and_logs_without_it_still_parse() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[]);
    f.created("Write the guide", Some(&acme));
    let log = fs::read_to_string(f.board.store().path()).unwrap();
    let line: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(
        line,
        json!({"v": 1, "ts_ms": 20, "op": "create", "task": "KAN-1", "text": "Write the guide",
               "by": "user", "project": acme})
    );

    let (ops, bad) = parse_task_ops(
        r#"{"v":1,"ts_ms":1,"op":"create","task":"KAN-1","text":"old"}
{"v":1,"ts_ms":2,"op":"create","task":"KAN-2","text":"newer","project":"p1","later":{"x":1}}"#,
    );
    assert_eq!(bad, 0);
    assert_eq!(ops[0].project, None);
    assert_eq!(ops[1].project.as_deref(), Some("p1"));
}

#[test]
fn a_task_from_kan_new_here_belongs_to_its_repository() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB]);
    let info = GitInfo {
        repo_id: WEB.into(),
        worktree: "/src/acme/web".into(),
        branch: Some("main".into()),
    };
    let id = f
        .board
        .create_task("On main", "user", Some(&info), None, 20)
        .unwrap();
    let snapshot = f.snapshot();
    let task = snapshot.task(&id).unwrap();
    assert_eq!(task.bindings, [], "main is never bound");
    assert_eq!(task.repo_ids, [WEB]);
    assert_eq!(project_ids(&snapshot, &id), [acme.as_str()]);
}

#[test]
fn a_scope_also_filters_archived_tasks() {
    let f = Fixture::new();
    let acme = f.project("Acme", &[WEB]);
    let web = f.claimed("Fix login", "login", "/src/acme/web-login");
    let dots = f.claimed("Lint scripts", "dots", "/src/dotfiles");
    for id in [&web, &dots] {
        for command in [TaskCommand::Done, TaskCommand::Archive] {
            f.board.task_op(command, id, None, "user", 40).unwrap();
        }
    }

    let snapshot = f.snapshot();
    assert_eq!(snapshot.archived_tasks.len(), 2);
    let archived: Vec<_> = snapshot
        .scoped(&Scope::Project(acme))
        .archived_tasks
        .into_iter()
        .map(|task| task.id)
        .collect();
    assert_eq!(archived, [web]);
}

#[test]
fn a_submodule_works_in_the_folder_that_its_config_names() {
    let f = Fixture::new();
    let root = f.board.dir().join("super");
    let git_dir = root.join(".git/modules/libs/ui");
    fs::create_dir_all(&git_dir).unwrap();
    fs::write(
        git_dir.join("config"),
        "[core]\n\tbare = false\n\tworktree = ../../../../libs/ui\n",
    )
    .unwrap();
    let id = git_dir.to_str().unwrap();
    f.project("Acme", &[id]);

    let repositories = f.snapshot().repositories();
    let folder = root.join("libs/ui");
    assert_eq!(
        (
            repositories[0].name.as_str(),
            repositories[0].folder.as_str()
        ),
        ("ui", folder.to_str().unwrap())
    );
    assert_eq!(
        kanban_core::projects::repo_folder("/gone/.git/modules/x"),
        Path::new("/gone/.git/modules/x"),
        "without its config, a submodule's repository is its own folder"
    );
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .env("LC_ALL", "C")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn a_folder_anywhere_in_a_repository_finds_it_and_one_outside_git_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let web = root.join("web");
    fs::create_dir_all(web.join("src")).unwrap();
    git(&web, &["init", "-q", "-b", "main"]);
    fs::write(web.join("src/README"), "x").unwrap();
    git(&web, &["add", "."]);
    git(&web, &["commit", "-qm", "init"]);
    git(
        &web,
        &["worktree", "add", "-q", "-b", "login", "../web-login"],
    );
    let notes = root.join("notes");
    fs::create_dir_all(&notes).unwrap();
    let find = |path: &Path| kanban_core::projects::find_repository(path, std::iter::empty());

    let id = web.join(".git").to_string_lossy().into_owned();
    for path in [
        web.clone(),
        web.join("src"),
        web.join("src/README"),
        web.join(".git"),
        root.join("web-login"),
        root.join("web-login/src"),
    ] {
        assert_eq!(find(&path).unwrap(), id, "{}", path.display());
    }

    let Err(BoardError::Invalid(message)) = find(&notes) else {
        panic!("a folder outside Git has no repository");
    };
    assert!(
        message.ends_with("/notes is not in a Git repository."),
        "{message}"
    );
}

/// Git gives a bare repository no folder to work in, so only one of its worktrees names it.
#[test]
fn a_bare_repository_is_found_from_a_worktree_and_named_for_what_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let web = root.join("web");
    fs::create_dir_all(&web).unwrap();
    git(&web, &["init", "-q", "-b", "main"]);
    git(&web, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&root, &["clone", "-q", "--bare", "web", "site.git"]);
    let bare = root.join("site.git");
    git(&bare, &["worktree", "add", "-q", "../site", "main"]);
    let find = |path: &Path| kanban_core::projects::find_repository(path, std::iter::empty());

    assert_eq!(find(&root.join("site")).unwrap(), bare.to_str().unwrap());
    for path in [bare.clone(), bare.join("hooks")] {
        let Err(BoardError::Invalid(message)) = find(&path) else {
            panic!("{} has no worktree", path.display());
        };
        assert!(
            message.ends_with(
                "/site.git is a bare Git repository. Choose a folder in one of its worktrees."
            ),
            "{message}"
        );
    }
}
