use kanban_core::schema::{normalize, to_line, EnvInfo, NormalizeOptions};
use kanban_core::{Event, GitInfo, Kanban};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

const BIN: &str = env!("CARGO_BIN_EXE_kan");

#[path = "../../kanban-core/tests/fixtures/mixed_board.rs"]
mod mixed_board;

#[cfg(unix)]
#[path = "../../kanban-core/tests/fixtures/stalled_git.rs"]
mod stalled_git;

/// Every command starts through here. macOS has no `pipe2`, so Rust marks a new pipe close-on-exec only after
/// making it, and a command that another thread starts in between keeps the pipe open. A `git` that the command
/// leaves waiting in a folder that does not answer would then hold the pipe, and its reader would wait for it.
fn captured(command: &mut Command) -> Output {
    static STARTING: Mutex<()> = Mutex::new(());
    let child = {
        let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    child.wait_with_output().unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let st = captured(
        Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "init.defaultBranch=main",
            ])
            // The developer's global config may sign commits; a temp repo must not depend on gpg
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir),
    );
    assert!(
        st.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&st.stderr)
    );
}

struct Env {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
    wt: PathBuf,
    scratch: PathBuf,
}

fn setup() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let home = root.join("kanhome");
    let repo = root.join("app");
    let wt = root.join("app-login");
    let scratch = root.join("scratch");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README"), "x").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "init"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/login",
            wt.to_str().unwrap(),
        ],
    );
    Env {
        _tmp: tmp,
        home,
        repo,
        wt,
        scratch,
    }
}

fn hook(env: &Env, agent: &str, payload: Value, ts: u64) {
    std::fs::create_dir_all(&env.home).unwrap();
    let ev = normalize(
        agent,
        &payload,
        ts,
        EnvInfo::default(),
        &NormalizeOptions::default(),
    )
    .unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(env.home.join("events.jsonl"))
        .unwrap();
    f.write_all(to_line(&ev).as_bytes()).unwrap();
}

fn now() -> u64 {
    kanban_core::now_ms()
}

fn ab(env: &Env, cwd: &Path, args: &[&str], extra: &[(&str, &str)]) -> (i32, String, String) {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(cwd)
        .env("KANBAN_HOME", &env.home)
        .env("CODEX_HOME", env.home.join("codex"))
        .env_remove("KANBAN_NO_TEXT")
        .env_remove("KANBAN_SESSION")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CODEX_SESSION_ID");
    for (k, v) in extra {
        c.env(k, v);
    }
    let o = captured(&mut c);
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn ab_json(env: &Env, cwd: &Path, args: &[&str]) -> Value {
    let mut a = args.to_vec();
    a.push("--json");
    let (code, out, err) = ab(env, cwd, &a, &[]);
    let v: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("not JSON: {out}\n{err}"));
    assert_eq!(code, if v["ok"] == true { 0 } else { 1 });
    v
}

#[test]
fn archive_and_unarchive_keep_a_task_available_in_show_and_its_history() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    mixed_board::write(&env.home);
    let cwd = &env.scratch;
    let rejected = ab_json(&env, cwd, &["archive", "KAN-1"]);
    assert!(rejected["error"]
        .as_str()
        .unwrap()
        .contains("Mark it done first"));

    assert_eq!(ab_json(&env, cwd, &["archive", "kan-2"])["task"], "KAN-2");
    let (_, default, _) = ab(&env, cwd, &["list"], &[]);
    assert!(!default.contains("KAN-2"));
    assert!(!default.contains("done:"));
    let visible = ab_json(&env, cwd, &["list", "--all"]);
    assert_eq!(visible["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(visible["tasks"][0]["id"], "KAN-1");

    let archived = ab_json(&env, cwd, &["list", "--archived"]);
    assert_eq!(archived["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(archived["tasks"][0]["id"], "KAN-2");
    assert!(archived["tasks"][0]["archived_ms"].is_number());
    assert_eq!(archived["unassigned"], json!([]));
    assert_eq!(archived["notifications"], json!([]));
    let (_, listed, _) = ab(&env, cwd, &["list", "--archived"], &[]);
    assert!(listed.contains("KAN-2   ▫ archived"));
    assert!(!listed.contains("KAN-1"));
    let (_, shown, _) = ab(&env, cwd, &["show", "KAN-2"], &[]);
    assert!(shown.contains("[▫ archived]"));
    assert!(shown.contains("  archived"));

    assert_eq!(ab_json(&env, cwd, &["unarchive", "KAN-2"])["task"], "KAN-2");
    let visible = ab_json(&env, cwd, &["list", "--all"]);
    assert!(visible["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|task| task["id"] == "KAN-2"));
    assert_eq!(
        ab_json(&env, cwd, &["list", "--archived"])["tasks"],
        json!([])
    );
    let shown = ab_json(&env, cwd, &["show", "KAN-2"]);
    assert_eq!(shown["task"]["status"], "done");
    let timeline = shown["timeline"].as_array().unwrap();
    assert_eq!(timeline[timeline.len() - 2]["kind"], "archived");
    assert_eq!(timeline.last().unwrap()["kind"], "unarchived");
}

#[test]
fn archive_all_done_prints_the_number_of_newly_archived_tasks() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    mixed_board::write(&env.home);
    let cwd = &env.scratch;
    let (_, text, stderr) = ab(&env, cwd, &["archive", "--all-done"], &[]);
    assert_eq!(text.trim(), "Archived 1 done task.", "{stderr}");
    assert_eq!(
        ab_json(&env, cwd, &["archive", "--all-done"])["archived"],
        0
    );
    ab_json(&env, cwd, &["done", "--task", "KAN-1"]);
    assert_eq!(
        ab_json(&env, cwd, &["archive", "--all-done"])["archived"],
        1
    );
    assert_eq!(ab_json(&env, cwd, &["list", "--all"])["tasks"], json!([]));
    assert_eq!(
        ab_json(&env, cwd, &["list", "--archived"])["tasks"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn archive_done_before_archives_tasks_finished_longer_ago_and_prints_the_count() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    let day = kanban_core::DAY_MS;
    let at = now();
    let tasks = env.home.join("tasks.jsonl");
    std::fs::write(
        &tasks,
        format!(
            r#"{{"ts_ms":1,"op":"create","task":"KAN-1","text":"Finished 8 days ago"}}
{{"ts_ms":{},"op":"done","task":"KAN-1"}}
{{"ts_ms":1,"op":"create","task":"KAN-2","text":"Finished 6 days ago"}}
{{"ts_ms":{},"op":"done","task":"KAN-2"}}
{{"ts_ms":1,"op":"create","task":"KAN-3","text":"Open"}}
{{"ts_ms":1,"op":"create","task":"KAN-4","text":"Finished 8 days ago with a pull request"}}
{{"ts_ms":2,"op":"add_pull","task":"KAN-4","pull":"gitea:acme/web#482","by":"user"}}
{{"ts_ms":{},"op":"done","task":"KAN-4"}}
"#,
            at - 8 * day,
            at - 6 * day,
            at - 8 * day
        ),
    )
    .unwrap();
    let servers = env.home.join("issue-servers.json");
    let gitea = r#"{"version":1,"gitea":{"id":"749b980e0239249fb0125df5d61a1157","address":"https://git.acme.test"}}"#;
    std::fs::write(&servers, gitea).unwrap();
    let cwd = &env.scratch;

    let (code, text, stderr) = ab(&env, cwd, &["archive", "--done-before", "7d"], &[]);
    assert_eq!(
        (code, text.trim()),
        (0, "Archived 1 done task."),
        "{stderr}"
    );
    assert_eq!(
        ab_json(&env, cwd, &["archive", "--done-before", "7d"])["archived"],
        0
    );
    assert_eq!(
        ab_json(&env, cwd, &["archive", "--done-before", "5d"])["archived"],
        1
    );
    let (ops, _) = Kanban::open(&env.home).store().load_ops().unwrap();
    let archived: Vec<_> = ops
        .iter()
        .filter(|op| op.op == kanban_core::TaskOpKind::Archive)
        .map(|op| (op.task.as_deref(), op.by.as_deref(), op.session.as_deref()))
        .collect();
    assert_eq!(
        archived,
        [
            (Some("KAN-1"), Some("user"), None),
            (Some("KAN-2"), Some("user"), None)
        ]
    );

    std::fs::write(&servers, "{").unwrap();
    let (code, _, stderr) = ab(&env, cwd, &["archive", "--done-before", "1d"], &[]);
    assert_ne!(code, 0);
    assert!(
        stderr.contains("can't read the issue servers") && stderr.contains("Nothing was archived"),
        "{stderr}"
    );
    std::fs::write(&servers, gitea).unwrap();
    let events = env.home.join("events.jsonl");
    std::fs::create_dir_all(&events).unwrap();
    let (code, _, stderr) = ab(&env, cwd, &["archive", "--done-before", "1d"], &[]);
    assert_ne!(code, 0);
    assert!(
        stderr.contains("can't read the board") && stderr.contains("Nothing was archived"),
        "{stderr}"
    );
    std::fs::remove_dir(&events).unwrap();
    let (ops, _) = Kanban::open(&env.home).store().load_ops().unwrap();
    let archives = ops
        .iter()
        .filter(|op| op.op == kanban_core::TaskOpKind::Archive);
    assert_eq!(archives.count(), 2, "KAN-4 stays");

    let missing = env.scratch.join("missing");
    let (code, text, _) = ab(
        &env,
        cwd,
        &["archive", "--done-before", "7d"],
        &[("KANBAN_HOME", missing.to_str().unwrap())],
    );
    assert_eq!((code, text.trim()), (0, "Archived 0 done tasks."));
    assert!(!missing.exists());
}

#[test]
fn archive_done_before_rejects_bad_durations_and_other_targets() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    mixed_board::write(&env.home);
    let tasks = env.home.join("tasks.jsonl");
    let before = std::fs::read(&tasks).unwrap();

    for (args, message) in [
        (
            &["archive", "--done-before", "0d"][..],
            "above zero, such as 7d",
        ),
        (&["archive", "--done-before=-7d"], "above zero, such as 7d"),
        (&["archive", "--done-before", "7"], "above zero, such as 7d"),
        (
            &["archive", "--done-before", "soon"],
            "above zero, such as 7d",
        ),
        (
            &["archive", "KAN-2", "--done-before", "7d"],
            "cannot be used with",
        ),
        (
            &["archive", "--all-done", "--done-before", "7d"],
            "cannot be used with",
        ),
    ] {
        let (code, out, err) = ab(&env, &env.scratch, args, &[]);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(err.contains(message), "{args:?}: {err}");
    }
    assert_eq!(std::fs::read(&tasks).unwrap(), before);
}

#[test]
fn bulk_archive_rejects_task_before_or_after_the_subcommand() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    mixed_board::write(&env.home);
    let tasks = env.home.join("tasks.jsonl");
    let before = std::fs::read(&tasks).unwrap();

    for bulk in [&["--all-done"][..], &["--done-before", "1d"]] {
        let task = ["--task", "KAN-2"];
        let task_first = [&task[..], &["archive"], bulk].concat();
        let task_last = [&["archive"][..], bulk, &task].concat();
        for args in [task_first, task_last] {
            let (code, out, err) = ab(&env, &env.scratch, &args, &[]);
            assert_eq!(code, 2, "{args:?}: {out}{err}");
            assert!(err.contains("cannot be used with"), "{args:?}: {err}");
        }
    }
    assert_eq!(std::fs::read(&tasks).unwrap(), before);
}

fn seed(env: &Env) {
    let t = now() - 60_000;
    let wt = env.wt.to_str().unwrap();
    hook(
        env,
        "claude",
        json!({"session_id":"s1","cwd":wt,"hook_event_name":"SessionStart","source":"startup"}),
        t,
    );
    hook(
        env,
        "claude",
        json!({"session_id":"s1","cwd":wt,"hook_event_name":"UserPromptSubmit","prompt":"fix the login redirect"}),
        t + 1000,
    );
    hook(
        env,
        "codex",
        json!({"session_id":"s2","cwd":wt,"hook_event_name":"SessionStart","model":"gpt-5-codex"}),
        t + 2000,
    );
    hook(
        env,
        "claude",
        json!({"session_id":"s3","cwd":env.scratch.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"just a quick question"}),
        t + 3000,
    );
}

fn whoami(env: &Env, cwd: &Path, extra_args: &[&str], vars: &[(&str, &str)]) -> Value {
    let mut args = vec!["whoami", "--json"];
    args.extend_from_slice(extra_args);
    let (_, out, err) = ab(env, cwd, &args, vars);
    serde_json::from_str(&out).unwrap_or_else(|_| panic!("not JSON: {out}\n{err}"))
}

#[test]
fn session_resolution_sources_and_precedence() {
    let env = setup();
    seed(&env);

    let v = whoami(&env, &env.wt, &[], &[]);
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("claude:s1"), Some("cwd"))
    );

    let v = whoami(&env, &env.wt, &[], &[("CODEX_SESSION_ID", "s2")]);
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("codex:s2"), Some("CODEX_SESSION_ID"))
    );
    let v = whoami(&env, &env.scratch, &[], &[("CLAUDE_CODE_SESSION_ID", "s3")]);
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("claude:s3"), Some("CLAUDE_CODE_SESSION_ID"))
    );
    let v = whoami(
        &env,
        &env.wt,
        &[],
        &[("CLAUDE_CODE_SESSION_ID", "brand-new")],
    );
    assert_eq!(
        (v["session"].as_str(), v["in_log"].as_bool()),
        (Some("claude:brand-new"), Some(false))
    );

    let v = whoami(
        &env,
        &env.wt,
        &[],
        &[
            ("KANBAN_SESSION", "claude:s3"),
            ("CLAUDE_CODE_SESSION_ID", "s1"),
            ("CODEX_SESSION_ID", "s2"),
        ],
    );
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("claude:s3"), Some("KANBAN_SESSION"))
    );

    let v = whoami(
        &env,
        &env.wt,
        &["--session", "codex:s2"],
        &[
            ("KANBAN_SESSION", "claude:s3"),
            ("CLAUDE_CODE_SESSION_ID", "s1"),
        ],
    );
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("codex:s2"), Some("--session"))
    );

    let (code, out, _) = ab(&env, &env.wt, &["whoami"], &[("CODEX_SESSION_ID", "s2")]);
    assert_eq!(code, 0);
    assert!(
        out.contains("codex:s2") && out.contains("resolved via CODEX_SESSION_ID"),
        "{out}"
    );
}

#[test]
fn nested_agent_shell_must_name_the_session() {
    // Codex started from a Claude shell inherits CLAUDE_CODE_SESSION_ID, and its first hook is not in the log yet.
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect"]);
    ab(
        &env,
        &env.wt,
        &["claim", "KAN-1"],
        &[("CLAUDE_CODE_SESSION_ID", "s1")],
    );
    let nested = [
        ("CLAUDE_CODE_SESSION_ID", "s1"),
        ("CODEX_SESSION_ID", "child-1"),
    ];

    for args in [
        &["note", "written by the child"][..],
        &["done"],
        &["claim", "KAN-1"],
        &["release"],
    ] {
        let mut a = args.to_vec();
        a.push("--json");
        let (code, out, _) = ab(&env, &env.wt, &a, &nested);
        assert_eq!(code, 1, "{args:?}: {out}");
        let v: Value = serde_json::from_str(&out).unwrap();
        let msg = v["error"].as_str().unwrap();
        assert!(
            msg.contains("--session") && msg.contains("claude:s1") && msg.contains("codex:child-1"),
            "{msg}"
        );
    }
    let v = ab_json(&env, &env.repo, &["show", "KAN-1"]);
    assert_eq!(v["task"]["status"], "open");
    let ops: Vec<&str> = v["task"]["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["op"].as_str().unwrap())
        .collect();
    assert_eq!(ops, vec!["claim"]);
    let v = ab_json(&env, &env.repo, &["list"]);
    let s1 = v["tasks"][0]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "claude:s1")
        .unwrap();
    assert_eq!(
        s1["assignment"], "claimed",
        "the parent's claim was not released"
    );

    let (code, out, _) = ab(
        &env,
        &env.wt,
        &["whoami", "--json", "--session", "codex:child-1"],
        &nested,
    );
    assert_eq!(code, 0, "{out}");
    let mut with_override = nested.to_vec();
    with_override.push(("KANBAN_SESSION", "codex:child-1"));
    let (code, out, _) = ab(&env, &env.wt, &["whoami", "--json"], &with_override);
    assert_eq!(code, 0, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (v["session"].as_str(), v["via"].as_str()),
        (Some("codex:child-1"), Some("KANBAN_SESSION"))
    );
}

#[cfg(unix)]
#[test]
fn a_folder_where_git_does_not_answer_is_listed_but_not_claimed() {
    let env = setup();
    let folder = env.scratch.as_path();
    let stalled = stalled_git::StalledGit::new(folder);
    for (id, event) in [
        ("open", "UserPromptSubmit"),
        ("over", "UserPromptSubmit"),
        ("over", "SessionEnd"),
    ] {
        let payload = json!({"session_id": id, "cwd": folder, "hook_event_name": event});
        hook(&env, "claude", payload, now());
    }
    ab(&env, &env.repo, &["new", "login page redirect"], &[]);

    let [list, here, open, over] = std::thread::scope(|scope| {
        let run = |cwd: &Path, args: &'static [&'static str], session: &'static str| {
            let (env, cwd) = (&env, cwd.to_owned());
            scope.spawn(move || ab(env, &cwd, args, &[("CLAUDE_CODE_SESSION_ID", session)]))
        };
        [
            run(folder, &["list", "-a"], "open"),
            run(folder, &["new", "second", "--here"], "open"),
            run(&env.wt, &["claim", "KAN-1"], "open"),
            run(&env.wt, &["claim", "KAN-1"], "over"),
        ]
        .map(|command| command.join().unwrap())
    });
    stalled.answer();

    assert_eq!(list.0, 0, "{}", list.2);
    assert!(list.1.contains("claude:open"), "{}", list.1);
    for (code, _, err) in [here, open] {
        assert_ne!(code, 0);
        assert!(err.contains("Git did not answer in"), "{err}");
    }
    assert_eq!(over.0, 0, "{}", over.2);
    let board = ab_json(&env, &env.repo, &["list", "-a"]);
    let tasks = board["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["bindings"], json!([]));
    let sessions = tasks[0]["sessions"].as_array().unwrap();
    let keys: Vec<_> = sessions.iter().map(|session| &session["key"]).collect();
    assert_eq!(keys, ["claude:over"]);
}

#[cfg(unix)]
#[test]
fn a_claim_waits_for_a_folder_that_is_too_slow_for_the_board() {
    use std::os::unix::fs::PermissionsExt;
    let env = setup();
    let real = captured(Command::new("which").arg("git")).stdout;
    let real = String::from_utf8(real).unwrap();
    let slow = env.scratch.join("git");
    std::fs::write(
        &slow,
        format!("#!/bin/sh\nsleep 1.7\nexec {} \"$@\"\n", real.trim()),
    )
    .unwrap();
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let path = format!("{}:{path}", env.scratch.display());
    let prompt = json!({"session_id": "s1", "cwd": env.wt, "hook_event_name": "UserPromptSubmit"});
    hook(&env, "claude", prompt, now());
    ab(&env, &env.repo, &["new", "login page redirect"], &[]);

    let vars = [("CLAUDE_CODE_SESSION_ID", "s1"), ("PATH", path.as_str())];
    let (code, out, err) = ab(&env, &env.repo, &["claim", "KAN-1", "--json"], &vars);
    assert_eq!(code, 0, "{err}");
    let claim: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(claim["branch"], "feature/login");
}

#[test]
fn clear_successor_release_falls_back_to_the_branch_and_reclaim_restores_the_claim() {
    let env = setup();
    let wt = env.wt.to_str().unwrap();
    let t = now() - 60_000;
    hook(
        &env,
        "claude",
        json!({"session_id":"old","cwd":wt,"hook_event_name":"SessionStart","source":"startup"}),
        t,
    );
    hook(
        &env,
        "claude",
        json!({"session_id":"old","cwd":wt,"hook_event_name":"UserPromptSubmit","prompt":"x"}),
        t + 1000,
    );
    let old = [("CLAUDE_CODE_SESSION_ID", "old")];
    ab(&env, &env.repo, &["new", "login page redirect"], &[]);
    let (code, out, err) = ab(&env, &env.wt, &["claim", "KAN-1", "--json"], &old);
    assert_eq!(code, 0, "{out}{err}");
    let c = now();
    hook(
        &env,
        "claude",
        json!({"session_id":"old","cwd":wt,"hook_event_name":"SessionEnd","reason":"clear"}),
        c,
    );
    hook(
        &env,
        "claude",
        json!({"session_id":"new","cwd":wt,"hook_event_name":"SessionStart","source":"clear"}),
        c + 200,
    );
    hook(
        &env,
        "claude",
        json!({"session_id":"new","cwd":wt,"hook_event_name":"UserPromptSubmit","prompt":"y"}),
        c + 400,
    );

    let new = [("CLAUDE_CODE_SESSION_ID", "new")];
    let me = |vars: &[(&str, &str)]| -> (String, String) {
        let v = whoami(&env, &env.wt, &[], vars);
        (
            v["task"].as_str().unwrap_or("-").to_string(),
            v["assignment"].as_str().unwrap_or("-").to_string(),
        )
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        me(&new),
        pair("KAN-1", "claimed"),
        "inherited across /clear"
    );

    ab(&env, &env.wt, &["release", "--session", "claude:old"], &[]);
    assert_eq!(me(&new), pair("KAN-1", "claimed"));

    let (code, _, err) = ab(&env, &env.wt, &["release"], &new);
    assert_eq!(code, 0, "{err}");
    assert_eq!(me(&new), pair("KAN-1", "branch"));
    let (code, _, err) = ab(&env, &env.wt, &["claim", "KAN-1"], &new);
    assert_eq!(code, 0, "{err}");
    assert_eq!(me(&new), pair("KAN-1", "claimed"));
}

#[test]
fn agent_workflow_claim_note_block_done() {
    let env = setup();
    seed(&env);

    let v = ab_json(&env, &env.repo, &["new", "login page redirect"]);
    assert_eq!(v["task"], "KAN-1");

    let v = ab_json(&env, &env.wt, &["claim", "KAN-1"]);
    assert_eq!(v["session"], "claude:s1");
    assert_eq!(v["branch"], "feature/login");

    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["task"], "KAN-1");
    assert_eq!(v["via"], "cwd");
    assert_eq!(v["assignment"], "claimed");

    let v = ab_json(&env, &env.repo, &["list"]);
    let t = &v["tasks"][0];
    assert_eq!(t["id"], "KAN-1");
    let keys: Vec<&str> = t["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect();
    assert!(
        keys.contains(&"claude:s1") && keys.contains(&"codex:s2"),
        "{keys:?}"
    );
    let s2 = t["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "codex:s2")
        .unwrap();
    assert_eq!(s2["assignment"], "branch");
    assert_eq!(v["unassigned"][0]["key"], "claude:s3");
    assert_eq!(v["notifications"].as_array().unwrap().len(), 0);

    let v = ab_json(&env, &env.wt, &["note", "redirect", "is in", "middleware"]);
    assert_eq!(v["op"], "note");
    ab_json(&env, &env.wt, &["block", "need the staging API key"]);
    let v = ab_json(&env, &env.repo, &["list"]);
    assert_eq!(v["tasks"][0]["status"], "blocked");
    assert_eq!(v["notifications"][0]["kind"], "task_blocked");

    ab_json(&env, &env.wt, &["unblock"]);
    ab_json(&env, &env.wt, &["done"]);
    let v = ab_json(&env, &env.repo, &["show", "kan-1"]);
    assert_eq!(v["task"]["status"], "done");
    let ops: Vec<&str> = v["task"]["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["op"].as_str().unwrap())
        .collect();
    assert_eq!(ops, vec!["claim", "note", "block", "unblock", "done"]);
    assert_eq!(
        v["timeline"].as_array().unwrap().last().unwrap()["kind"],
        "done"
    );

    let v = ab_json(&env, &env.repo, &["list"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 0);
    let v = ab_json(&env, &env.repo, &["list", "--all"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
}

#[test]
fn list_json_matches_the_core_board_projection() {
    let dir = tempfile::tempdir().unwrap();
    mixed_board::write(dir.path());

    let output = captured(
        Command::new(BIN)
            .args(["list", "--all", "--json"])
            .env("KANBAN_HOME", dir.path()),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    let snapshot = Kanban::open(dir.path())
        .snapshot(actual["now_ms"].as_u64().unwrap())
        .unwrap();
    let mut expected = serde_json::to_value(&snapshot).unwrap();
    expected.as_object_mut().unwrap().remove("archived_tasks");
    expected["ok"] = json!(true);
    expected["notifications"] = json!(snapshot.notifications());
    assert_eq!(actual, expected);
}

#[test]
fn show_renders_resume_context_and_timeline_and_adds_them_to_json() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(kanban_core::paths::TASKS_FILE),
        r#"{"ts_ms":10,"op":"create","task":"KAN-1","text":"Fix login","repo_id":"app","branch":"feature/login"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"codex:work"}
{"ts_ms":30,"op":"note","task":"KAN-1","session":"codex:work","text":"First line\nSecond line"}
{"ts_ms":40,"op":"block","task":"KAN-1","text":"Waiting for staging"}
{"ts_ms":50,"op":"create","task":"KAN-2","text":"Update config"}
{"ts_ms":60,"op":"note","task":"KAN-2","text":"Check the settings"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join(kanban_core::paths::EVENTS_FILE),
        r#"{"ts_ms":25,"agent":"codex","session_id":"work","event":"UserPromptSubmit","detail":{"prompt":"Fix the login redirect"}}
{"ts_ms":35,"agent":"codex","session_id":"work","event":"Stop","detail":{"last_message":"NEXT: Write docs"}}"#,
    )
    .unwrap();
    let show = |id: &str, flags: &[&str]| {
        let output = captured(
            Command::new(BIN)
                .args(["show", id])
                .args(flags)
                .env("KANBAN_HOME", dir.path())
                .env("CODEX_HOME", dir.path().join("codex"))
                .env_remove("KANBAN_NO_TEXT"),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let human = show("KAN-1", &[]);
    let mut lines = human.lines();
    assert_eq!(lines.next(), Some("KAN-1  Fix login  [⛔ blocked]"));
    assert!(lines
        .next()
        .unwrap()
        .starts_with("  next: Write docs  (codex's last turn, "));
    for line in [
        "  intent: Fix the login redirect",
        "  branch: feature/login",
        "  bound branch: feature/login (app)",
        "  blocked: Waiting for staging",
        "  sessions:",
    ] {
        assert_eq!(lines.next(), Some(line), "{human}");
    }
    assert!(lines.any(|line| line.contains("codex resume work")));
    assert_eq!(lines.next(), Some("  timeline:"));
    for row in [
        "session started  Fix the login redirect  (codex)",
        "working  (codex)",
        "note  First line Second line  (codex)",
        "idle  (codex)",
    ] {
        assert!(lines.any(|line| line.ends_with(row)), "{row}\n{human}");
    }
    assert!(!human.contains("  activity:"));
    let fallback = show("KAN-2", &[]);
    assert!(fallback.contains("  next: Check the settings  (latest note, "));

    let actual: Value = serde_json::from_str(&show("kan-1", &["--json"])).unwrap();
    let board = Kanban::open(dir.path());
    let now = now();
    let snap = board
        .snapshot_with(now, &kanban_core::NoGit, &|_| false)
        .unwrap();
    let detail = board
        .task_detail_with("KAN-1", now, &kanban_core::NoGit, &|_| false)
        .unwrap();
    assert_eq!(
        actual,
        json!({
            "ok": true,
            "task": snap.task("KAN-1").unwrap(),
            "resume": detail.resume,
            "timeline": detail.timeline,
        })
    );
}

#[test]
fn show_prints_the_agent_recap_after_the_intent() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("claude/s1.jsonl");
    let codex_home = dir.path().join("codex");
    let rollout = codex_home.join("sessions/2026/12/12/rollout-thr_1.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::create_dir_all(rollout.parent().unwrap()).unwrap();
    std::fs::write(
        &transcript,
        json!({"type": "system", "subtype": "away_summary",
            "content": "Fixed the redirect.\nTests pass.", "timestamp": "2026-01-01T00:00:00Z"})
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        codex_home.join("session_index.jsonl"),
        [
            json!({"id": "thr_1", "thread_name": "Add rate limits"}),
            json!({"id": "thr_2", "thread_name": "Retry uploads"}),
        ]
        .map(|line| line.to_string())
        .join("\n"),
    )
    .unwrap();
    let start = |agent: &str, id: &str, path: Option<&Path>| {
        json!({"ts_ms": 10, "agent": agent, "session_id": id, "event": "SessionStart",
            "transcript_path": path})
        .to_string()
    };
    std::fs::write(
        dir.path().join(kanban_core::paths::EVENTS_FILE),
        [
            start("claude", "s1", Some(&transcript)),
            start("codex", "thr_1", Some(&rollout)),
            start("codex", "thr_2", None),
        ]
        .join("\n"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join(kanban_core::paths::TASKS_FILE),
        r#"{"ts_ms":1,"op":"create","task":"KAN-1","text":"Fix login"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:s1"}
{"ts_ms":3,"op":"intent","task":"KAN-1","text":"Fix the login redirect","by":"user"}
{"ts_ms":4,"op":"create","task":"KAN-2","text":"Rate limits"}
{"ts_ms":5,"op":"claim","task":"KAN-2","session":"codex:thr_1"}
{"ts_ms":6,"op":"create","task":"KAN-3","text":"Uploads"}
{"ts_ms":7,"op":"claim","task":"KAN-3","session":"codex:thr_2"}"#,
    )
    .unwrap();
    let show = |id: &str, flags: &[&str], env: &[(&str, &str)]| {
        let output = captured(
            Command::new(BIN)
                .args(["show", id])
                .args(flags)
                .env("KANBAN_HOME", dir.path())
                .env("CODEX_HOME", &codex_home)
                .env_remove("KANBAN_NO_TEXT")
                .envs(env.iter().copied()),
        );
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };

    let claude = show("KAN-1", &[], &[]);
    let mut lines = claude.lines().skip(1);
    assert!(lines
        .next()
        .unwrap()
        .starts_with("  intent: Fix the login redirect"));
    let recap = lines.next().unwrap();
    assert!(
        recap.starts_with("  recap: Fixed the redirect. Tests pass.  (Claude recap, ")
            && recap.ends_with("d ago)"),
        "{claude}"
    );
    let codex = show("KAN-2", &[], &[]);
    assert!(
        codex.contains("\n  recap: Add rate limits  (Codex thread title)\n"),
        "{codex}"
    );
    let without_rollout = show("KAN-3", &[], &[]);
    assert!(
        without_rollout.contains("\n  recap: Retry uploads  (Codex thread title)\n"),
        "{without_rollout}"
    );

    let json: Value = serde_json::from_str(&show("KAN-1", &["--json"], &[])).unwrap();
    assert_eq!(
        json["resume"]["recap"],
        json!({"text": "Fixed the redirect.\nTests pass.", "source": "claude_recap",
            "ts_ms": 1_767_225_600_000_u64, "session_key": "claude:s1"})
    );

    for id in ["KAN-1", "KAN-2", "KAN-3"] {
        let no_text = [("KANBAN_NO_TEXT", "1")];
        let plain = show(id, &[], &no_text);
        assert!(!plain.contains("recap:"), "{plain}");
        let json: Value = serde_json::from_str(&show(id, &["--json"], &no_text)).unwrap();
        assert_eq!(json["resume"]["recap"], Value::Null, "{id}");
    }
}

#[test]
fn show_escapes_control_characters_in_the_recap_line() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    let content = "Fixed \u{1b}[31mred\u{1b}[0m text,\tthen\u{7} \u{9b}2J\r\ndone.";
    std::fs::write(
        &transcript,
        json!({"type": "system", "subtype": "away_summary", "content": content}).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join(kanban_core::paths::EVENTS_FILE),
        json!({"ts_ms": 10, "agent": "claude", "session_id": "s1", "event": "SessionStart",
            "transcript_path": transcript})
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join(kanban_core::paths::TASKS_FILE),
        r#"{"ts_ms":1,"op":"create","task":"KAN-1","text":"Fix login"}
{"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:s1"}"#,
    )
    .unwrap();
    let show = |flags: &[&str]| {
        let output = captured(
            Command::new(BIN)
                .args(["show", "KAN-1"])
                .args(flags)
                .env("KANBAN_HOME", dir.path())
                .env("CODEX_HOME", dir.path().join("codex"))
                .env_remove("KANBAN_NO_TEXT"),
        );
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };

    let plain = show(&[]);
    assert!(
        plain.contains(
            r"  recap: Fixed \u{1b}[31mred\u{1b}[0m text,\tthen\u{7} \u{9b}2J  done.  (Claude recap)"
        ),
        "{plain}"
    );
    assert!(
        !plain.contains(['\u{1b}', '\u{7}', '\u{9b}', '\t']),
        "{plain:?}"
    );
    let json: Value = serde_json::from_str(&show(&["--json"])).unwrap();
    assert_eq!(json["resume"]["recap"]["text"], content);
}

fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(self::files(&path));
        } else {
            files.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    files
}

#[test]
fn handoff_prints_only_the_text_of_the_core_and_writes_nothing() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.wt, &["new", "Fix login redirect"]);
    ab_json(&env, &env.wt, &["claim", "KAN-1"]);
    ab_json(&env, &env.wt, &["note", "It lives in the middleware"]);
    let before = files(&env.home);

    let (code, text, stderr) = ab(&env, &env.repo, &["handoff", "kan-1"], &[]);
    assert_eq!((code, stderr.as_str()), (0, ""));
    let detail = Kanban::open(&env.home).task_detail("KAN-1", now()).unwrap();
    assert_eq!(text, detail.handoff + "\n");
    for record in [
        "Continue Kanban task KAN-1: Fix login redirect\n",
        "\n- It lives in the middleware\n",
        "\n- Branch: `feature/login`\n",
        &format!("\n- Worktree: `{}`\n", env.wt.display()),
        &format!("\n- Repository: `{}`\n", env.repo.display()),
    ] {
        assert!(text.contains(record), "{record}\n{text}");
    }

    assert_eq!(
        ab_json(&env, &env.repo, &["handoff", "--task", "kan-1"]),
        json!({"ok": true, "task": "KAN-1", "handoff": text.trim_end()})
    );
    assert_eq!(
        ab_json(&env, &env.repo, &["handoff", "KAN-404"]),
        json!({"ok": false, "error": "not found: task KAN-404"})
    );
    assert_eq!(files(&env.home), before);
}

#[test]
fn every_kan_command_in_a_handoff_works_for_the_session_that_reads_it() {
    let env = setup();
    let follow = |id: &str, session: &str| -> Vec<String> {
        let (_, text, _) = ab(&env, &env.scratch, &["handoff", id], &[]);
        let commands: Vec<String> = text
            .split('`')
            .filter(|code| code.starts_with("kan "))
            .map(str::to_owned)
            .collect();
        for command in &commands {
            let args: Vec<_> = command.split(' ').skip(1).collect();
            let vars = [("CLAUDE_CODE_SESSION_ID", session)];
            let (code, out, err) = ab(&env, &env.scratch, &args, &vars);
            assert_eq!(code, 0, "{command}: {out}{err}");
        }
        commands
    };
    let task = |id: &str| ab_json(&env, &env.scratch, &["show", id])["task"].clone();
    let claimed_by = |id: &str, session: &str| {
        whoami(&env, &env.scratch, &["--session", session], &[])["task"] == id
    };
    hook(
        &env,
        "claude",
        json!({"session_id": "next", "cwd": env.scratch, "hook_event_name": "SessionStart"}),
        now(),
    );

    ab_json(&env, &env.scratch, &["new", "blocked"]);
    ab_json(&env, &env.scratch, &["block", "--task", "KAN-1", "a key"]);
    assert_eq!(
        follow("KAN-1", "next"),
        ["kan claim KAN-1", "kan unblock --task KAN-1"]
    );
    assert_eq!(task("KAN-1")["status"], "open");
    assert!(claimed_by("KAN-1", "claude:next"));

    ab_json(&env, &env.scratch, &["new", "finished"]);
    ab_json(&env, &env.scratch, &["done", "--task", "KAN-2"]);
    ab_json(&env, &env.scratch, &["archive", "KAN-2"]);
    let claim = ["claim", "KAN-2", "--session", "claude:next"];
    ab_json(&env, &env.scratch, &claim);
    let finished = task("KAN-2");
    assert_eq!(finished["status"], "done", "a claim alone reopens nothing");
    assert!(finished["archived_ms"].is_u64());
    assert_eq!(
        follow("KAN-2", "next"),
        ["kan reopen KAN-2", "kan claim KAN-2"]
    );
    let reopened = task("KAN-2");
    assert_eq!(reopened["status"], "open");
    assert!(reopened["archived_ms"].is_null());
    assert!(claimed_by("KAN-2", "claude:next"));
}

#[test]
fn plain_list_collapses_unassigned() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect", "--here"])
        .get("task")
        .unwrap();
    let (code, out, _) = ab(&env, &env.repo, &["list"], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("KAN-1"), "{out}");
    assert!(
        out.contains("unassigned: 3 session(s)"),
        "--here on main does not bind, so everything is unassigned: {out}"
    );
    assert!(
        !out.contains("just a quick question"),
        "unassigned is collapsed by default: {out}"
    );
    let (_, out, _) = ab(&env, &env.repo, &["list", "--all"], &[]);
    assert!(out.contains("just a quick question"), "{out}");
}

fn seed_with_ended(env: &Env) {
    seed(env);
    let t = now() - 30_000;
    for id in ["done", "done-2"] {
        for (event, ts) in [("SessionStart", t), ("SessionEnd", t + 1000)] {
            hook(
                env,
                "codex",
                json!({"session_id": id, "cwd": env.scratch.to_str().unwrap(), "hook_event_name": event}),
                ts,
            );
        }
    }
}

fn session_keys(list: &Value, field: &str) -> Vec<String> {
    let mut keys: Vec<String> = list[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["key"].as_str().unwrap().to_owned())
        .collect();
    keys.sort();
    keys
}

#[test]
fn dismiss_hides_named_sessions_and_undismiss_returns_them() {
    let env = setup();
    seed_with_ended(&env);
    let cwd = &env.scratch;

    let (code, out, err) = ab(&env, cwd, &["dismiss", "s3", "codex:s2"], &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "claude:s3 dismissed\ncodex:s2 dismissed\n");
    let list = ab_json(&env, cwd, &["list"]);
    assert_eq!(session_keys(&list, "dismissed"), ["claude:s3", "codex:s2"]);
    assert_eq!(
        session_keys(&list, "unassigned"),
        ["claude:s1", "codex:done", "codex:done-2"]
    );
    let archived = ab_json(&env, cwd, &["list", "--archived"]);
    assert_eq!(archived["dismissed"], json!([]));

    let (_, plain, _) = ab(&env, cwd, &["list"], &[]);
    assert!(
        plain.contains("unassigned: 3 session(s) (1 still open; --all to expand) · 2 dismissed"),
        "{plain}"
    );
    assert!(!plain.contains("claude:s3"), "{plain}");
    let (_, all, _) = ab(&env, cwd, &["list", "--all"], &[]);
    let (unassigned, dismissed) = all.split_once("dismissed (2):").expect(&all);
    assert!(unassigned.contains("codex:done") && !unassigned.contains("claude:s3"));
    assert!(dismissed.contains("claude:s3") && dismissed.contains("codex:s2"));

    ab_json(&env, cwd, &["dismiss", "s1", "done", "codex:done-2"]);
    let (_, plain, _) = ab(&env, cwd, &["list"], &[]);
    assert!(
        plain.contains("unassigned: 0 session(s) (0 still open; --all to expand) · 5 dismissed"),
        "{plain}"
    );
    ab_json(&env, cwd, &["undismiss", "s1", "done", "codex:done-2"]);

    let log = std::fs::read(env.home.join("tasks.jsonl")).unwrap();
    let (code, out, _) = ab(&env, cwd, &["dismiss", "s3"], &[]);
    assert_eq!(
        (code, out.as_str()),
        (0, "claude:s3 was already dismissed\n")
    );
    let (code, out, _) = ab(&env, cwd, &["undismiss", "done-2"], &[]);
    assert_eq!(
        (code, out.as_str()),
        (0, "codex:done-2 was not dismissed\n")
    );
    assert_eq!(std::fs::read(env.home.join("tasks.jsonl")).unwrap(), log);

    let restored = ab_json(&env, cwd, &["undismiss", "s3", "done"]);
    assert_eq!(restored, json!({"ok": true, "undismissed": ["claude:s3"]}));
    let list = ab_json(&env, cwd, &["list"]);
    assert_eq!(session_keys(&list, "dismissed"), ["codex:s2"]);
    assert!(session_keys(&list, "unassigned").contains(&"claude:s3".to_owned()));
}

#[test]
fn dismiss_ended_takes_only_ended_sessions_without_a_task() {
    let env = setup();
    seed_with_ended(&env);
    let cwd = &env.scratch;
    ab_json(
        &env,
        cwd,
        &["claim", "--new", "Keep this", "--session", "codex:done-2"],
    );

    assert_eq!(
        ab_json(&env, cwd, &["dismiss", "--ended"]),
        json!({"ok": true, "dismissed": ["codex:done"]})
    );
    let list = ab_json(&env, cwd, &["list"]);
    assert_eq!(list["tasks"][0]["sessions"][0]["key"], "codex:done-2");
    assert_eq!(
        session_keys(&list, "unassigned"),
        ["claude:s1", "claude:s3", "codex:s2"]
    );

    let log = std::fs::read(env.home.join("tasks.jsonl")).unwrap();
    let (code, out, _) = ab(&env, cwd, &["dismiss", "--ended"], &[]);
    assert_eq!(
        (code, out.as_str()),
        (0, "No ended unassigned sessions to dismiss.\n")
    );
    assert_eq!(std::fs::read(env.home.join("tasks.jsonl")).unwrap(), log);

    ab_json(&env, cwd, &["undismiss", "codex:done"]);
    let (_, out, _) = ab(&env, cwd, &["dismiss", "--ended"], &[]);
    assert_eq!(out, "Dismissed 1 ended session (kan list --all to show).\n");
}

#[test]
fn an_agent_can_claim_from_a_dismissed_session() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.scratch, &["dismiss", "claude:s3"]);

    let claimed = ab_json(&env, &env.scratch, &["claim", "--new", "Follow up"]);
    assert_eq!(claimed["session"], "claude:s3", "found by its folder");
    let list = ab_json(&env, &env.scratch, &["list"]);
    assert_eq!(list["dismissed"], json!([]));
    assert_eq!(list["tasks"][0]["sessions"][0]["key"], "claude:s3");
}

#[test]
fn dismiss_checks_every_session_before_it_writes() {
    let env = setup();
    seed_with_ended(&env);
    let cwd = &env.scratch;
    ab_json(&env, cwd, &["claim", "--new", "Taken", "--session", "s3"]);
    let tasks = env.home.join("tasks.jsonl");
    let before = std::fs::read(&tasks).unwrap();

    for (args, messages) in [
        (
            &["dismiss", "s1", "nope"][..],
            &["'nope' is not in the event log"][..],
        ),
        (
            &["dismiss", "s1", "codex:nope"],
            &["'codex:nope' is not in the event log"],
        ),
        (
            &["dismiss", "s1", "don"],
            &["multiple sessions", "codex:done-2"],
        ),
        (&["dismiss", "s1", "s3"], &["claude:s3 belongs to KAN-1"]),
        (&["dismiss", "s1", ""], &["session must not be empty"]),
        (
            &["dismiss", "--ended", "--session", "s1"],
            &["not with --session"],
        ),
        (&["dismiss", "--session", "s1"], &["not with --session"]),
        (
            &["dismiss", "--ended", "--task", "KAN-1"],
            &["--task cannot be used here"],
        ),
        (
            &["--task", "KAN-1", "dismiss", "s1"],
            &["--task cannot be used here"],
        ),
        (
            &["undismiss", "s1", "--task", "KAN-1"],
            &["--task cannot be used here"],
        ),
        (&["undismiss", "nope"], &["'nope' is not in the event log"]),
    ] {
        let result = ab_json(&env, cwd, args);
        assert_eq!(result["ok"], false, "{args:?}: {result}");
        let error = result["error"].as_str().unwrap();
        for message in messages {
            assert!(error.contains(message), "{args:?}: {error}");
        }
    }
    for vars in [
        &[("CLAUDE_CODE_SESSION_ID", "s1")][..],
        &[("KANBAN_SESSION", "claude:s1")],
    ] {
        let (code, _, err) = ab(&env, &env.wt, &["dismiss"], vars);
        assert_eq!(code, 1);
        assert!(err.contains("missing session, or --ended"), "{err}");
    }
    let (code, _, err) = ab(&env, cwd, &["dismiss", "s1", "--ended"], &[]);
    assert_eq!(code, 2);
    assert!(err.contains("cannot be used with"), "{err}");
    assert_eq!(std::fs::read(&tasks).unwrap(), before);
}

#[test]
fn default_list_and_alias_accept_list_options() {
    let env = setup();
    let task = ab_json(&env, &env.repo, &["new", "manual task"]);
    assert_eq!(
        ab_json(&env, &env.repo, &[])["tasks"][0]["id"],
        task["task"]
    );

    ab_json(&env, &env.repo, &["done", "--task", "KAN-1"]);
    assert_eq!(ab_json(&env, &env.repo, &[])["tasks"], json!([]));
    for args in [&["--all"][..], &["ls", "-a"], &["--all", "list"]] {
        assert_eq!(ab_json(&env, &env.repo, args)["tasks"][0]["id"], "KAN-1");
    }
}

#[test]
fn subcommand_help_shows_its_usage() {
    let env = setup();
    for args in [&["note", "--help"][..], &["help", "note"]] {
        let (code, out, err) = ab(&env, &env.repo, args, &[]);
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("Usage: kan note [OPTIONS] <TEXT>..."), "{out}");
    }
}

#[test]
fn help_explains_session_resolution_order() {
    let env = setup();
    for args in [&["--help"][..], &["note", "--help"], &["--json", "--help"]] {
        let (code, out, err) = ab(&env, &env.repo, args, &[]);
        assert_eq!(code, 0, "{err}");
        let help = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            help.contains(
                "KANBAN_SESSION, then CLAUDE_CODE_SESSION_ID or CODEX_SESSION_ID, then the current worktree."
            ),
            "{out}"
        );
        assert!(
            help.contains("If both agent variables are set, pass --session or set KANBAN_SESSION."),
            "{out}"
        );
    }
}

#[test]
fn claim_new_and_env_session() {
    let env = setup();
    seed(&env);
    let (code, out, err) = ab(
        &env,
        &env.scratch,
        &["claim", "--new", "research rate limits", "--json"],
        &[("KANBAN_SESSION", "claude:s3")],
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["task"], "KAN-1");
    assert_eq!(v["session"], "claude:s3");
    let v = ab_json(&env, &env.repo, &["show", "KAN-1"]);
    assert_eq!(v["task"]["sessions"][0]["key"], "claude:s3");
    assert_eq!(v["task"]["sessions"][0]["assignment"], "claimed");
}

#[test]
fn claim_binds_the_branch_of_the_last_turn_or_of_the_open_one() {
    let env = setup();
    std::fs::create_dir_all(&env.home).unwrap();
    let t = now() - 60_000;
    let event = |name: &str, ts_ms: u64| Event {
        v: 1,
        ts_ms,
        agent: "claude".into(),
        event: name.into(),
        session_id: "s1".into(),
        cwd: env.wt.to_str().unwrap().into(),
        ..Event::default()
    };
    let append = |event: &Event| {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(env.home.join("events.jsonl"))
            .unwrap();
        log.write_all(to_line(event).as_bytes()).unwrap();
    };
    let claim = |title: &str| {
        let claim = ["claim", "--new", title, "--session", "claude:s1"];
        ab_json(&env, &env.wt, &claim)["branch"].clone()
    };
    let login = GitInfo {
        repo_id: env.repo.join(".git").to_str().unwrap().into(),
        worktree: env.wt.to_str().unwrap().into(),
        branch: Some("feature/login".into()),
    };
    let stop = event("Stop", t + 1);
    let git_line = stop.git_line(login);
    for line in [event("UserPromptSubmit", t), stop, git_line] {
        append(&line);
    }
    git(&env.wt, &["switch", "-q", "-c", "feature/other"]);
    assert_eq!(claim("After the turn"), "feature/login");

    // The hook writes this line first, and its Git line only when git has answered.
    append(&event("UserPromptSubmit", t + 2));
    assert_eq!(claim("During the turn"), "feature/other");
}

#[test]
fn version_uses_the_cargo_package_version() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = temp.path().join("kanhome");
    let run = |args: &[&str]| {
        let output = captured(
            Command::new(BIN)
                .args(args)
                .current_dir(temp.path())
                .env("KANBAN_HOME", &data_dir),
        );
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        output.stdout
    };

    let version = env!("CARGO_PKG_VERSION");
    let expected = format!("kan {version}\n");
    for args in [
        &["--version"][..],
        &["-V"],
        &["version"],
        &["--version", "--json"],
        &["--json", "-V"],
        &["version", "--json"],
    ] {
        assert_eq!(run(args), expected.as_bytes());
    }
    assert!(!data_dir.exists());
}

#[test]
fn version_flags_do_not_dispatch_subcommands() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "manual task"]);
    let task_log = env.home.join("tasks.jsonl");
    let before = std::fs::read(&task_log).unwrap();
    let expected = format!("kan {}\n", env!("CARGO_PKG_VERSION"));

    for flag in ["--version", "-V"] {
        let args = [flag, "done", "--task", "KAN-1"];
        let (code, out, err) = ab(&env, &env.repo, &args, &[]);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        assert_eq!(out, expected, "{args:?}");
        assert!(err.is_empty(), "{err}");

        for args in [
            &["list", flag][..],
            &["show", "KAN-1", flag],
            &["new", flag],
            &["note", "--task", "KAN-1", flag],
        ] {
            let (code, out, err) = ab(&env, &env.repo, args, &[]);
            assert_eq!(code, 2, "{args:?}: {out}{err}");
            assert!(
                err.contains("unexpected argument") && err.contains(flag),
                "{err}"
            );
        }
    }
    assert_eq!(std::fs::read(&task_log).unwrap(), before);

    let (code, _, err) = ab(
        &env,
        &env.repo,
        &["note", "--task", "KAN-1", "--", "-V"],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    let task = ab_json(&env, &env.repo, &["show", "KAN-1"]);
    assert_eq!(task["task"]["activity"][0]["text"], "-V");
}

#[test]
fn list_flags_report_usage_errors_for_other_commands() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "manual task"]);
    let task_log = env.home.join("tasks.jsonl");
    let before = std::fs::read(&task_log).unwrap();

    for flag in ["-a", "--all"] {
        for args in [
            &[flag, "whoami"][..],
            &[flag, "whoami", "--json"],
            &["whoami", flag],
            &["whoami", flag, "--json"],
            &[flag, "done", "--task", "KAN-1", "--json"],
        ] {
            let (code, out, err) = ab(&env, &env.repo, args, &[]);
            assert_eq!(code, 2, "{args:?}: {out}{err}");
            assert!(out.is_empty(), "{out}");
            assert!(err.contains(flag) && err.contains("Usage:"), "{err}");
        }
    }
    assert_eq!(std::fs::read(&task_log).unwrap(), before);
}

#[test]
fn missing_operands_keep_the_existing_json_errors() {
    let env = setup();
    for (command, message) in [
        ("new", "missing task title"),
        ("note", "missing note text"),
        ("block", "missing block reason"),
        ("claim", "missing task id, or --new \"title\""),
        ("dismiss", "missing session, or --ended"),
        ("undismiss", "missing session"),
    ] {
        for args in [[command, "--json"], ["--json", command]] {
            let (code, out, err) = ab(&env, &env.repo, &args, &[]);
            assert_eq!(code, 1, "{args:?}: {out}{err}");
            assert!(err.is_empty(), "{err}");
            assert_eq!(
                serde_json::from_str::<Value>(&out).unwrap(),
                json!({"ok": false, "error": format!("invalid input: {message}")})
            );
        }
    }
    assert!(!env.home.join("tasks.jsonl").exists());
}

#[test]
fn repeated_common_options_allow_explicit_overrides() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "first task"]);
    ab_json(&env, &env.repo, &["new", "second task"]);

    let note = ab_json(
        &env,
        &env.repo,
        &[
            "note",
            "--json",
            "--task",
            "KAN-2",
            "--task",
            "KAN-1",
            "record progress",
        ],
    );
    assert_eq!(note["task"], "KAN-1");

    let who = ab_json(
        &env,
        &env.repo,
        &["whoami", "--session", "claude:s1", "--session", "codex:s2"],
    );
    assert_eq!(who["session"], "codex:s2");
}

#[test]
fn errors_are_clear() {
    let env = setup();
    seed(&env);
    let v = ab_json(&env, &env.wt, &["claim", "KAN-42"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("KAN-42"));
    let v = ab_json(&env, &env.wt, &["note", "hi"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("claim"));
    let v = ab_json(&env, &env.repo, &["whoami"]);
    assert_eq!(v["ok"], false);

    hook(
        &env,
        "codex",
        json!({"session_id":"s2","cwd":env.wt.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"x"}),
        now(),
    );
    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["ok"], false);
    let msg = v["error"].as_str().unwrap();
    assert!(
        msg.contains("claude:s1") && msg.contains("codex:s2"),
        "{msg}"
    );
    let v = ab_json(&env, &env.wt, &["whoami", "--session", "s2"]);
    assert_eq!(v["session"], "codex:s2");

    for (args, message) in [
        (&["frobnicate"][..], "unrecognized subcommand"),
        (&["list", "--bogus"], "unexpected argument"),
        (
            &["claim", "KAN-1", "--new", "new task"],
            "cannot be used with",
        ),
    ] {
        let (code, out, err) = ab(&env, &env.repo, args, &[]);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(err.contains(message), "{err}");
    }
}

#[test]
fn new_reports_the_data_dir_on_io_failure() {
    let env = setup();
    std::fs::write(&env.home, "a file where the data directory belongs").unwrap();

    let (code, stdout, stderr) = ab(&env, &env.repo, &["new", "test task", "--json"], &[]);
    let output: Value = serde_json::from_str(&stdout).unwrap();
    let error = output["error"].as_str().unwrap();

    assert_eq!(code, 1);
    assert!(stderr.is_empty());
    assert_eq!(output["ok"], false);
    assert!(error.starts_with("I/O error:"));
    assert!(error.contains(&*env.home.to_string_lossy()));
}

#[test]
fn user_can_target_task_directly() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "manual task"]);
    let v = ab_json(
        &env,
        &env.repo,
        &["note", "--task", "KAN-1", "added from the terminal"],
    );
    assert_eq!(v["ok"], true);
    assert!(v["session"].is_null());
    ab_json(&env, &env.repo, &["done", "--task", "KAN-1"]);
    ab_json(&env, &env.repo, &["--task", "KAN-1", "reopen"]);
    let v = ab_json(&env, &env.repo, &["show", "--task", "KAN-1"]);
    assert_eq!(v["task"]["status"], "open");
}

#[test]
fn intent_and_next_edits_need_the_task_and_your_own_terminal() {
    let env = setup();
    assert_eq!(
        ab_json(&env, &env.repo, &["new", "Fix login"])["task"],
        "KAN-1"
    );
    for (args, vars, message) in [
        (
            vec!["--task", "KAN-1", "next", "Ship it"],
            vec![("CODEX_SESSION_ID", "s2")],
            "intent and next step are yours to edit; run kan from your own terminal. Agents write NEXT: lines or kan note",
        ),
        (
            vec!["intent", "Edited"],
            vec![],
            "missing --task <TASK>; intent and next step edits name the task",
        ),
        (vec!["--task", "KAN-1", "intent"], vec![], "missing intent text"),
        (vec!["--task", "KAN-1", "next"], vec![], "missing next step text"),
    ] {
        let (code, out, _) = ab(
            &env,
            &env.repo,
            &[args.as_slice(), &["--json"]].concat(),
            &vars,
        );
        assert_eq!(code, 1, "{args:?}: {out}");
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap(),
            json!({"ok": false, "error": format!("invalid input: {message}")})
        );
    }

    for (args, printed) in [
        (
            vec!["intent", "--task", "KAN-1", "Edited", "intent"],
            "KAN-1 intent set\n",
        ),
        (
            vec!["--task", "kan-1", "next", "Do the thing"],
            "KAN-1 next step set\n",
        ),
    ] {
        let (code, out, err) = ab(&env, &env.repo, &args, &[]);
        assert_eq!((code, out.as_str()), (0, printed), "{err}");
    }
    let (_, show, _) = ab(&env, &env.repo, &["show", "KAN-1"], &[]);
    assert!(show.contains("  next: Do the thing  (edited, "), "{show}");
    assert!(
        show.contains("  intent: Edited intent  (edited, "),
        "{show}"
    );
    assert!(show.contains("  intent set  Edited intent\n"), "{show}");
    assert!(show.contains("  next step set  Do the thing\n"), "{show}");

    let cleared = ab_json(&env, &env.repo, &["--task", "KAN-1", "next", "--clear"]);
    assert_eq!(
        cleared,
        json!({"ok": true, "task": "KAN-1", "op": "next_step", "cleared": true})
    );
    let (code, out, _) = ab(&env, &env.repo, &["--task", "KAN-1", "intent", "  "], &[]);
    assert_eq!((code, out.as_str()), (0, "KAN-1 intent cleared\n"));
    let (_, show, _) = ab(&env, &env.repo, &["show", "KAN-1"], &[]);
    assert!(
        !show.contains("  next:") && !show.contains("  intent:"),
        "{show}"
    );
    assert!(
        show.contains("  intent cleared\n") && show.contains("  next step cleared\n"),
        "{show}"
    );

    let log = std::fs::read_to_string(env.home.join("tasks.jsonl")).unwrap();
    let edits: Vec<Value> = log
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str(line).unwrap())
        .map(|mut op: Value| {
            op.as_object_mut().unwrap().remove("ts_ms");
            op
        })
        .collect();
    assert_eq!(
        edits,
        [
            json!({"v": 1, "op": "intent", "task": "KAN-1", "text": "Edited intent", "by": "user"}),
            json!({"v": 1, "op": "next_step", "task": "KAN-1", "text": "Do the thing", "by": "user"}),
            json!({"v": 1, "op": "next_step", "task": "KAN-1", "by": "user"}),
            json!({"v": 1, "op": "intent", "task": "KAN-1", "by": "user"}),
        ]
    );
}

#[test]
fn pins_and_snoozes_mark_the_task_in_list_show_and_json() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "Waiting task"]);
    ab_json(&env, &env.repo, &["new", "Newer task"]);
    let run = |args: &[&str]| {
        let (code, out, err) = ab(&env, &env.repo, args, &[]);
        assert_eq!(code, 0, "{args:?}: {err}");
        out
    };
    assert_eq!(run(&["pin", "kan-1"]), "KAN-1 pinned\n");
    let before = now();
    assert_eq!(run(&["snooze", "KAN-1", "--for", "2h"]), "KAN-1 snoozed\n");
    let after = now();

    let marks = " · pinned · snoozed, ends in 2h\n";
    let list = run(&["list"]);
    let first = list.split_inclusive('\n').next().unwrap();
    assert!(
        first.starts_with("KAN-1 ") && first.ends_with(marks),
        "{list}"
    );
    assert!(run(&["show", "KAN-1"]).starts_with(&format!("KAN-1  Waiting task  [○ open]{marks}")));
    let shown = ab_json(&env, &env.repo, &["show", "KAN-1"])["task"].clone();
    let listed = ab_json(&env, &env.repo, &["list"])["tasks"][0].clone();
    for task in [shown, listed] {
        assert_eq!(task["pinned"], true);
        let until = task["snoozed_until_ms"].as_u64().unwrap();
        let hours = 2 * 3_600_000;
        assert!((before + hours..=after + hours).contains(&until));
    }

    assert_eq!(run(&["unpin", "KAN-1"]), "KAN-1 unpinned\n");
    assert_eq!(run(&["unsnooze", "KAN-1"]), "KAN-1 no longer snoozed\n");
    let list = run(&["list"]);
    assert!(
        !list.contains("pinned") && !list.contains("snoozed"),
        "{list}"
    );
    let task = ab_json(&env, &env.repo, &["show", "KAN-1"])["task"].clone();
    assert_eq!(
        (&task["pinned"], &task["snoozed_until_ms"]),
        (&json!(false), &Value::Null)
    );
}

#[test]
fn an_agent_shell_can_neither_pin_nor_snooze() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "Task"]);
    let tasks = env.home.join("tasks.jsonl");
    let before = std::fs::read(&tasks).unwrap();
    for args in [
        &["pin", "KAN-1"][..],
        &["unpin", "KAN-1"],
        &["snooze", "KAN-1", "--for", "1h"],
        &["unsnooze", "KAN-1"],
    ] {
        for variable in ["CLAUDE_CODE_SESSION_ID", "CODEX_SESSION_ID"] {
            let (code, _, err) = ab(&env, &env.repo, args, &[(variable, "s1")]);
            assert_eq!(code, 1, "{args:?} {variable}");
            assert!(err.contains("pins and snoozes are yours to set"), "{err}");
        }
    }
    assert_eq!(std::fs::read(&tasks).unwrap(), before);
}

#[test]
fn snooze_explains_a_missing_or_bad_duration_and_a_done_task() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "Task"]);
    let tasks = env.home.join("tasks.jsonl");
    let before = std::fs::read(&tasks).unwrap();
    for duration in ["0m", "-1h", "2", "h", "1.5h", "2w", "300000000000000d"] {
        let duration = format!("--for={duration}");
        let args = ["snooze", "KAN-1", &duration];
        let (code, _, err) = ab(&env, &env.repo, &args, &[]);
        assert_eq!(code, 2, "{duration}");
        assert!(err.contains("with m, h or d, such as 2h"), "{err}");
    }
    let missing = ab_json(&env, &env.repo, &["snooze", "KAN-1"]);
    assert_eq!(
        missing["error"],
        "invalid input: missing --for <DURATION>, such as --for 2h"
    );
    assert_eq!(std::fs::read(&tasks).unwrap(), before);

    ab_json(&env, &env.repo, &["--task", "KAN-1", "done"]);
    for args in [&["pin", "KAN-1"][..], &["snooze", "KAN-1", "--for", "1h"]] {
        let refused = ab_json(&env, &env.repo, args);
        assert_eq!(
            refused["error"],
            "invalid input: KAN-1 is done. Only an unfinished task can be pinned or snoozed."
        );
    }
}

#[test]
fn done_lists_uncommitted_files_on_stderr_and_the_task_keeps_a_warning_until_they_are_committed() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect"]);
    ab_json(&env, &env.wt, &["claim", "KAN-1"]);
    std::fs::write(env.wt.join("README"), "changed").unwrap();
    std::fs::write(env.wt.join("notes.md"), "todo").unwrap();
    let wt = env.wt.to_str().unwrap();

    let (code, out, err) = ab(&env, &env.wt, &["done"], &[]);
    assert_eq!((code, out.as_str()), (0, "KAN-1 marked done\n"), "{err}");
    assert_eq!(
        err,
        format!(
            "kan: KAN-1 was marked done with 2 uncommitted files in {wt} on feature/login:\n  M README\n  ? notes.md\n"
        )
    );
    let ledger = std::fs::read_to_string(env.home.join("tasks.jsonl")).unwrap();
    let done: Value = serde_json::from_str(ledger.lines().last().unwrap()).unwrap();
    let head = captured(Command::new("git").args(["-C", wt, "rev-parse", "HEAD"]));
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    assert_eq!(
        done["uncommitted"],
        json!([{"worktree": wt, "branch": "feature/login", "files": 2, "head": head}])
    );

    let listed = ab_json(&env, &env.repo, &["list", "--all"]);
    let warning = &listed["tasks"][0]["warnings"][0];
    assert_eq!(warning["kind"], "uncommitted");
    assert_eq!(
        warning["files"][1],
        json!({"change": "new", "path": "notes.md"})
    );
    let words = format!("2 uncommitted files in {wt} on feature/login");
    let (_, text, _) = ab(&env, &env.repo, &["list", "--all"], &[]);
    assert!(text.contains(&format!("        ⚠ {words}\n")), "{text}");
    let (_, shown, _) = ab(&env, &env.repo, &["show", "KAN-1"], &[]);
    assert!(
        shown.contains(&format!("  warning: {words}  ("))
            && shown.contains("           ? notes.md\n"),
        "{shown}"
    );
    let (_, handoff, _) = ab(&env, &env.repo, &["handoff", "KAN-1"], &[]);
    assert!(handoff.contains(&format!("Warning: {words}.")), "{handoff}");

    git(&env.wt, &["add", "."]);
    git(&env.wt, &["commit", "-qm", "notes"]);
    let listed = ab_json(&env, &env.repo, &["list", "--all"]);
    assert_eq!(listed["tasks"][0]["warnings"], json!([]));
}

#[test]
fn done_in_a_clean_worktree_records_nothing_and_prints_nothing_on_stderr() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect"]);
    ab_json(&env, &env.wt, &["claim", "KAN-1"]);

    let done = ab_json(&env, &env.wt, &["done"]);
    assert_eq!(done["uncommitted"], json!([]));
    let (code, _, err) = ab(&env, &env.wt, &["done"], &[]);
    assert_eq!((code, err.as_str()), (0, ""));
    let ledger = std::fs::read_to_string(env.home.join("tasks.jsonl")).unwrap();
    assert!(!ledger.contains("uncommitted"), "{ledger}");
}

#[test]
fn two_open_turns_in_one_worktree_show_in_list_show_and_the_handoff() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect"]);
    ab_json(&env, &env.wt, &["claim", "KAN-1"]);
    std::fs::create_dir(env.wt.join("src")).unwrap();
    hook(
        &env,
        "codex",
        json!({"session_id":"s4","cwd":env.wt.join("src").to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"tidy the docs"}),
        now() - 30_000,
    );
    ab_json(&env, &env.repo, &["new", "tidy the docs"]);
    let (code, _, err) = ab(
        &env,
        &env.repo,
        &["claim", "KAN-2", "--session", "codex:s4"],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    let wt = env.wt.to_str().unwrap();

    let listed = ab_json(&env, &env.repo, &["list"]);
    let task = |id: &str| {
        listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["id"] == id)
            .unwrap()
            .clone()
    };
    let warning = &task("KAN-1")["warnings"][0];
    assert_eq!(warning["kind"], "shared_worktree");
    assert_eq!(warning["worktree"], wt);
    assert_eq!(warning["others"][0]["task_id"], "KAN-2");
    let words = format!("Codex on KAN-2 is also working in {wt}");
    let (_, text, _) = ab(&env, &env.repo, &["list"], &[]);
    assert!(text.contains(&format!("        ⚠ {words}\n")), "{text}");
    let (_, handoff, _) = ab(&env, &env.repo, &["handoff", "KAN-1"], &[]);
    assert!(handoff.contains(&format!("Warning: {words}.")), "{handoff}");
    let (_, shown, _) = ab(&env, &env.repo, &["show", "KAN-2"], &[]);
    assert!(
        shown.contains(&format!(
            "  warning: Claude on KAN-1 is also working in {wt}  ("
        )),
        "{shown}"
    );
}
