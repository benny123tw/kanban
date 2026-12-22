use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_kan");

struct Env {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
}

impl Env {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let home = root.join("kanhome");
        std::fs::create_dir_all(&home).unwrap();
        Self {
            _tmp: tmp,
            home,
            root,
        }
    }

    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.root.join(name);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q"]);
        std::fs::write(repo.join("src/README"), "x").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "init"]);
        repo
    }

    fn session(&self, id: &str, cwd: &Path) {
        let line = json!({"v": 1, "ts_ms": kanban_core::now_ms(), "agent": "codex", "session_id": id,
                          "event": "SessionStart", "cwd": cwd});
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join("events.jsonl"))
            .unwrap();
        writeln!(log, "{line}").unwrap();
    }

    fn claimed(&self, id: &str, cwd: &Path, title: &str) -> String {
        self.session(id, cwd);
        let session = format!("codex:{id}");
        let claimed = self.json(cwd, &["claim", "--new", title, "--session", &session]);
        claimed["task"].as_str().unwrap().to_owned()
    }

    fn kan(&self, cwd: &Path, args: &[&str]) -> (i32, String, String) {
        let output = Command::new(BIN)
            .args(args)
            .current_dir(cwd)
            .env("KANBAN_HOME", &self.home)
            .env_remove("KANBAN_SESSION")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_SESSION_ID")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    fn json(&self, cwd: &Path, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        let (code, out, err) = self.kan(cwd, &args);
        let value: Value =
            serde_json::from_str(&out).unwrap_or_else(|_| panic!("not JSON: {out}\n{err}"));
        assert_eq!(code, if value["ok"] == true { 0 } else { 1 }, "{value}");
        value
    }

    fn git_dir(&self, repo: &Path) -> String {
        repo.join(".git").to_string_lossy().into_owned()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn ids(list: &Value, field: &str, key: &str) -> Vec<String> {
    let mut ids: Vec<String> = list[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[key].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn task_ids(list: &Value) -> Vec<String> {
    ids(list, "tasks", "id")
}

#[test]
fn kan_project_creates_stars_fills_renames_and_deletes_a_project() {
    let env = Env::new();
    let web = env.repo("acme/web");
    let api = env.repo("acme/api");
    let dotfiles = env.repo("dotfiles");
    env.session("dots", &dotfiles);
    let cwd = &env.root;

    let created = env.json(cwd, &["project", "create", " Acme web "]);
    let id = created["project"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["project"],
        json!({"id": id, "name": "Acme web", "favorite": false, "repo_ids": []})
    );
    let duplicate = env.json(cwd, &["project", "create", "ACME WEB"]);
    assert!(duplicate["error"]
        .as_str()
        .unwrap()
        .contains("already exists"));
    env.json(cwd, &["project", "create", "Tools"]);

    assert_eq!(
        env.json(cwd, &["project", "star", "acme web"])["project"]["favorite"],
        true
    );
    let worktree = env.root.join("acme/web-login");
    git(
        &web,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "login",
            worktree.to_str().unwrap(),
        ],
    );
    let added = env.json(
        cwd,
        &[
            "project",
            "add-repo",
            "Tools",
            worktree.join("src").to_str().unwrap(),
        ],
    );
    assert_eq!(
        added["repository"],
        env.git_dir(&web),
        "a worktree folder names its repository"
    );
    let (code, text, _) = env.kan(cwd, &["project", "add-repo", "Acme web", "acme/web"]);
    let moved = format!("moved {} from Tools to Acme web", web.display());
    assert_eq!((code, text.trim()), (0, moved.as_str()));
    let moved = env.json(cwd, &["project", "add-repo", "Acme web", "acme/web/.git"]);
    assert_eq!(moved["project"]["repo_ids"], json!([env.git_dir(&web)]));
    let (code, text, _) = env.kan(&api, &["project", "add-repo", "Acme web", "."]);
    assert_eq!(
        (code, text.trim()),
        (0, format!("added {} to Acme web", api.display()).as_str())
    );
    let (code, text, _) = env.kan(&api, &["project", "add-repo", "acme web", "src/README"]);
    let already = format!("{} is already in Acme web", api.display());
    assert_eq!((code, text.trim()), (0, already.as_str()));

    let listed = env.json(cwd, &["project", "list"]);
    let names: Vec<_> = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].clone(),
                p["favorite"].clone(),
                p["repo_ids"].clone(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            (
                json!("Acme web"),
                json!(true),
                json!([env.git_dir(&web), env.git_dir(&api)])
            ),
            (json!("Tools"), json!(false), json!([])),
        ]
    );
    assert_eq!(
        listed["repositories"],
        json!([
            {"id": env.git_dir(&api), "name": "api", "folder": api, "project_id": id},
            {"id": env.git_dir(&dotfiles), "name": "dotfiles", "folder": dotfiles, "project_id": null},
            {"id": env.git_dir(&web), "name": "web", "folder": web, "project_id": id},
        ])
    );
    let (_, text, _) = env.kan(cwd, &["project"]);
    let expected = format!(
        "★ Acme web\n    web       {}\n    api       {}\n  Tools\n    (no repositories)\nNot in a project\n    dotfiles  {}\n",
        web.display(),
        api.display(),
        dotfiles.display()
    );
    assert_eq!(text, expected);

    let renamed = env.json(cwd, &["project", "rename", "acme web", "Acme site"]);
    assert_eq!(
        (
            renamed["project"]["id"].as_str(),
            renamed["project"]["name"].as_str()
        ),
        (Some(id.as_str()), Some("Acme site"))
    );
    let removed = env.json(
        cwd,
        &["project", "remove-repo", "Acme site", api.to_str().unwrap()],
    );
    assert_eq!(removed["project"]["repo_ids"], json!([env.git_dir(&web)]));
    let (code, text, _) = env.kan(cwd, &["project", "unstar", "Acme site"]);
    assert_eq!((code, text.trim()), (0, "unstarred Acme site"));
    let (code, text, _) = env.kan(cwd, &["project", "delete", "Acme site"]);
    assert_eq!((code, text.trim()), (0, "deleted project Acme site"));
    let missing = env.json(cwd, &["project", "delete", "Acme site"]);
    assert!(missing["error"]
        .as_str()
        .unwrap()
        .contains("project Acme site"));
    let not_a_repo = env.json(
        cwd,
        &["project", "add-repo", "Tools", env.home.to_str().unwrap()],
    );
    assert!(not_a_repo["error"]
        .as_str()
        .unwrap()
        .contains("not in a Git repository"));
}

#[test]
fn a_missing_project_operand_is_a_command_error() {
    let env = Env::new();
    let cwd = &env.root;
    env.json(cwd, &["project", "create", "Acme"]);
    let name = "missing project name";
    for (operands, message) in [
        (vec!["create"], name),
        (vec!["rename"], name),
        (vec!["rename", "Acme"], "missing new project name"),
        (vec!["delete"], name),
        (vec!["star"], name),
        (vec!["unstar"], name),
        (vec!["add-repo"], name),
        (vec!["add-repo", "Acme"], "missing folder path"),
        (vec!["remove-repo"], name),
        (vec!["remove-repo", "Acme"], "missing folder path"),
    ] {
        let message = format!("invalid input: {message}");
        let mut args = vec!["project"];
        args.extend(operands);
        let (code, out, err) = env.kan(cwd, &args);
        assert_eq!((code, out.as_str()), (1, ""), "{args:?}: {err}");
        assert_eq!(err.trim(), format!("kan: {message}"), "{args:?}");

        args.push("--json");
        let (code, out, err) = env.kan(cwd, &args);
        assert_eq!((code, err.as_str()), (1, ""), "{args:?}: {out}");
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap(),
            json!({"ok": false, "error": message}),
            "{args:?}"
        );
    }
    let projects = env.json(cwd, &["project"]);
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
}

#[test]
fn project_help_shows_the_operands_as_required() {
    let env = Env::new();
    for usage in [
        "create [OPTIONS] <NAME>",
        "rename [OPTIONS] <NAME> <NEW_NAME>",
        "delete [OPTIONS] <NAME>",
        "star [OPTIONS] <NAME>",
        "unstar [OPTIONS] <NAME>",
        "add-repo [OPTIONS] <NAME> <PATH>",
        "remove-repo [OPTIONS] <NAME> <PATH>",
    ] {
        let command = usage.split(' ').next().unwrap();
        let (code, out, err) = env.kan(&env.root, &["project", command, "--help"]);
        assert_eq!(code, 0, "{err}");
        assert!(
            out.contains(&format!("Usage: kan project {usage}\n")),
            "{out}"
        );
    }
}

#[test]
fn kan_list_shows_what_the_app_shows_for_a_project_or_a_repository() {
    let env = Env::new();
    let web = env.repo("acme/web");
    let api = env.repo("acme/api");
    let dotfiles = env.repo("dotfiles");
    let cwd = &env.root;
    env.json(cwd, &["project", "create", "Acme"]);
    env.json(cwd, &["project", "add-repo", "Acme", web.to_str().unwrap()]);
    env.json(cwd, &["project", "add-repo", "Acme", api.to_str().unwrap()]);

    let on_web = env.claimed("web", &web.join("src"), "Fix login");
    let on_api = env.claimed("api", &api, "Rate-limit export");
    let on_dots = env.claimed("dots", &dotfiles, "Lint scripts");
    let guide = env.json(cwd, &["new", "Write the guide", "--project", "acme"])["task"]
        .as_str()
        .unwrap()
        .to_owned();
    let anywhere = env.json(cwd, &["new", "Plan the quarter"])["task"]
        .as_str()
        .unwrap()
        .to_owned();
    env.session("loose", &web);

    let mut acme = vec![
        on_web.clone(),
        on_api.clone(),
        guide.clone(),
        anywhere.clone(),
    ];
    acme.sort();
    let project = env.json(cwd, &["list", "--all", "--project", "ACME"]);
    assert_eq!(task_ids(&project), acme);
    assert_eq!(ids(&project, "unassigned", "key"), ["codex:loose"]);

    let mut on_repo = vec![on_web.clone(), guide.clone(), anywhere.clone()];
    on_repo.sort();
    let repo = env.json(&web, &["list", "--all", "--repo", "src"]);
    assert_eq!(task_ids(&repo), on_repo);
    let mut dots = vec![on_dots.clone(), anywhere.clone()];
    dots.sort();
    assert_eq!(
        task_ids(&env.json(cwd, &["list", "--repo", "dotfiles"])),
        dots
    );
    assert_eq!(
        ids(
            &env.json(cwd, &["list", "--all", "--repo", "dotfiles"]),
            "unassigned",
            "key"
        ),
        Vec::<String>::new()
    );

    let unknown = env.json(cwd, &["list", "--project", "Nope"]);
    assert!(unknown["error"].as_str().unwrap().contains("project Nope"));
    let (code, _, err) = env.kan(cwd, &["list", "--project", "Acme", "--repo", "dotfiles"]);
    assert_eq!(code, 2, "{err}");

    let (code, text, _) = env.kan(cwd, &["new", "Draft notes", "--project", "Acme"]);
    assert_eq!(
        (code, text.trim()),
        (0, "created KAN-6 in Acme: Draft notes")
    );
    let tasks_before = std::fs::read(env.home.join("tasks.jsonl")).unwrap();
    let rejected = env.json(cwd, &["new", "Lost", "--project", "Nope"]);
    assert!(rejected["error"].as_str().unwrap().contains("project Nope"));
    assert_eq!(
        std::fs::read(env.home.join("tasks.jsonl")).unwrap(),
        tasks_before
    );
}

#[test]
fn a_projects_file_that_cannot_be_read_stops_project_commands_but_not_the_board() {
    let env = Env::new();
    let cwd = &env.root;
    let path = env.home.join("projects.json");
    std::fs::write(&path, "{ not json").unwrap();

    for args in [
        &["project", "list"][..],
        &["project", "create", "Acme"],
        &["list", "--project", "Acme"],
        &["new", "Plan", "--project", "Acme"],
    ] {
        let failed = env.json(cwd, args);
        assert!(
            failed["error"].as_str().unwrap().contains("projects.json"),
            "{args:?}: {failed}"
        );
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    env.json(cwd, &["new", "Plan"]);
    assert_eq!(task_ids(&env.json(cwd, &["list"])), ["KAN-1"]);
}

#[test]
fn a_deleted_repository_is_still_found_by_its_folder() {
    let env = Env::new();
    let cwd = &env.root;
    let old = env.repo("old");
    let web = env.repo("web");
    let on_old = env.claimed("old", &old, "Finish the migration");
    env.json(cwd, &["project", "create", "Acme"]);
    env.json(cwd, &["project", "add-repo", "Acme", "old"]);
    std::fs::remove_dir_all(&old).unwrap();

    let alias = env.root.join("alias");
    std::os::unix::fs::symlink(&env.root, &alias).unwrap();
    for path in ["old", "gone/../old/", "alias/old", "old/.git"] {
        let listed = env.json(cwd, &["list", "--all", "--repo", path]);
        assert_eq!(task_ids(&listed), [on_old.as_str()], "{path}");
    }
    let (code, text, _) = env.kan(cwd, &["project", "remove-repo", "Acme", "web"]);
    assert_eq!(
        (code, text.trim()),
        (0, format!("{} was not in Acme", web.display()).as_str())
    );
    let (code, text, _) = env.kan(cwd, &["project", "remove-repo", "Acme", "old"]);
    assert_eq!(
        (code, text.trim()),
        (0, format!("removed {} from Acme", old.display()).as_str())
    );
    let gone = env.json(cwd, &["list", "--repo", "nowhere"]);
    assert!(gone["error"]
        .as_str()
        .unwrap()
        .contains("not in a Git repository"));
}

#[test]
fn kan_new_here_takes_a_project_only_where_the_branch_is_in_it_or_in_none() {
    let env = Env::new();
    let cwd = &env.root;
    let web = env.repo("web");
    let notes = env.repo("notes");
    let worktree = env.root.join("web-login");
    git(
        &web,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "login",
            worktree.to_str().unwrap(),
        ],
    );
    git(&notes, &["checkout", "-q", "-b", "draft"]);
    env.json(cwd, &["project", "create", "Acme"]);
    env.json(cwd, &["project", "create", "Beta"]);
    env.json(cwd, &["project", "add-repo", "Beta", "web"]);

    let refused = env.json(
        &worktree,
        &["new", "Fix login", "--here", "--project", "Acme"],
    );
    let expected = format!(
        "{} is in project Beta, so a task created there cannot be in Acme",
        web.display()
    );
    assert!(
        refused["error"].as_str().unwrap().ends_with(&expected),
        "{refused}"
    );
    assert!(!env.home.join("tasks.jsonl").exists());

    let (code, text, _) = env.kan(
        &worktree,
        &["new", "Fix login", "--here", "--project", "Beta"],
    );
    assert_eq!((code, text.trim()), (0, "created KAN-1 in Beta: Fix login"));
    env.json(&notes, &["new", "Outline", "--here", "--project", "Acme"]);
    let acme = env.json(cwd, &["list", "--project", "Acme"]);
    assert_eq!(task_ids(&acme), ["KAN-2"]);
    let beta = env.json(cwd, &["list", "--project", "Beta"]);
    assert_eq!(task_ids(&beta), ["KAN-1"]);
}
