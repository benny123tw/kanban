use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_kanban-hook");

struct Out {
    code: i32,
    stdout: String,
    elapsed: Duration,
}

fn run(home: &Path, args: &[&str], stdin: &[u8], extra_env: &[(&str, &str)]) -> Out {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .env_clear()
        .env("KANBAN_HOME", home)
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        // The time for git follows the watchdog, and a busy machine can need more than the default.
        .env("KANBAN_HOOK_WATCHDOG_MS", "20000")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let start = Instant::now();
    let mut child = cmd.spawn().unwrap();
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin);
    }
    let o = child.wait_with_output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).to_string(),
        elapsed: start.elapsed(),
    }
}

fn lines(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn assert_valid_json_stdout(o: &Out) {
    assert_eq!(o.code, 0);
    let v: Value = serde_json::from_str(o.stdout.trim()).expect("stdout must be valid JSON");
    assert!(v.is_object());
}

#[test]
fn records_claude_permission_request() {
    let d = tempfile::tempdir().unwrap();
    let payload = br#"{"session_id":"abc123","transcript_path":"/x/t.jsonl","cwd":"/work/app","permission_mode":"default","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"rm -rf node_modules","description":"Remove node_modules directory"}}"#;
    let o = run(
        d.path(),
        &["--agent", "claude"],
        payload,
        &[("TMUX_PANE", "%3")],
    );
    assert_valid_json_stdout(&o);
    let l = lines(d.path());
    assert_eq!(l.len(), 1);
    assert_eq!(l[0]["v"], 1);
    assert_eq!(l[0]["agent"], "claude");
    assert_eq!(l[0]["event"], "PermissionRequest");
    assert_eq!(l[0]["session_id"], "abc123");
    assert_eq!(l[0]["detail"]["tool_name"], "Bash");
    assert_eq!(
        l[0]["detail"]["tool_description"],
        "Remove node_modules directory"
    );
    assert_eq!(l[0]["env"]["tmux_pane"], "%3");
    assert!(!l[0].to_string().contains("rm -rf"));
    assert!(l[0]["ts_ms"].as_u64().unwrap() > 0);
}

#[test]
fn records_codex_stop_and_outputs_json() {
    let d = tempfile::tempdir().unwrap();
    let payload = br#"{"session_id":"thr_1","transcript_path":null,"cwd":"/w","hook_event_name":"Stop","model":"gpt-5-codex","turn_id":"turn_9","stop_hook_active":false,"last_assistant_message":null}"#;
    let o = run(d.path(), &["--agent=codex"], payload, &[]);
    assert_valid_json_stdout(&o);
    let l = lines(d.path());
    assert_eq!(l[0]["agent"], "codex");
    assert_eq!(l[0]["turn_id"], "turn_9");
    assert!(l[0].get("transcript_path").is_none());
}

#[test]
fn garbage_and_empty_stdin_still_exit_0_with_json() {
    let d = tempfile::tempdir().unwrap();
    for input in [&b"not json at all"[..], b"", b"[1,2]", b"\xff\xfe\x00"] {
        let o = run(d.path(), &["--agent", "claude"], input, &[]);
        assert_valid_json_stdout(&o);
    }
    assert!(lines(d.path()).is_empty());
}

#[test]
fn internal_guard_skips_logging() {
    let d = tempfile::tempdir().unwrap();
    let o = run(
        d.path(),
        &["--agent", "claude"],
        br#"{"session_id":"s","hook_event_name":"Stop","cwd":"/w"}"#,
        &[("KANBAN_INTERNAL", "1")],
    );
    assert_valid_json_stdout(&o);
    assert!(!d.path().join("events.jsonl").exists());
}

#[test]
fn truncates_long_text_and_caps_line() {
    let d = tempfile::tempdir().unwrap();
    let long = "€".repeat(50_000);
    let payload = serde_json::json!({
        "session_id":"s","cwd":"/w","hook_event_name":"UserPromptSubmit","prompt": long,
    });
    let o = run(
        d.path(),
        &["--agent", "claude"],
        payload.to_string().as_bytes(),
        &[],
    );
    assert_valid_json_stdout(&o);
    let raw = std::fs::read_to_string(d.path().join("events.jsonl")).unwrap();
    assert!(raw.len() <= 8 * 1024);
    let l = lines(d.path());
    assert_eq!(
        l[0]["detail"]["prompt"].as_str().unwrap().chars().count(),
        200
    );

    let msg = format!("{}\nNEXT: write docs", "€".repeat(5000));
    let p2 = serde_json::json!({"session_id":"s","cwd":"/w","hook_event_name":"Stop","last_assistant_message": msg});
    run(
        d.path(),
        &["--agent", "claude"],
        p2.to_string().as_bytes(),
        &[],
    );
    let l = lines(d.path());
    let lm = l[1]["detail"]["last_message"].as_str().unwrap();
    assert_eq!(lm.chars().count(), 600);
    assert!(
        lm.ends_with("NEXT: write docs"),
        "the tail is preserved so NEXT: can be extracted"
    );
}

#[test]
fn no_text_env_drops_prompt() {
    let d = tempfile::tempdir().unwrap();
    run(
        d.path(),
        &["--agent", "codex"],
        br#"{"session_id":"s","cwd":"/w","hook_event_name":"UserPromptSubmit","prompt":"secret plan"}"#,
        &[("KANBAN_NO_TEXT", "1")],
    );
    let raw = std::fs::read_to_string(d.path().join("events.jsonl")).unwrap();
    assert!(!raw.contains("secret"));
}

#[test]
fn watchdog_exits_0_when_stdin_never_closes() {
    let d = tempfile::tempdir().unwrap();
    let mut child = Command::new(BIN)
        .args(["--agent", "claude"])
        .env("KANBAN_HOME", d.path())
        .env("KANBAN_HOOK_WATCHDOG_MS", "300")
        .stdin(Stdio::piped()) // leave stdin open
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let _keep = child.stdin.take();
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            assert_eq!(st.code(), Some(0));
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "watchdog did not fire"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut out = String::new();
    use std::io::Read;
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(out.trim(), "{}");
}

#[test]
fn unwritable_home_still_exit_0() {
    let o = run(
        Path::new("/proc/kanban-cannot-write"),
        &["--agent", "claude"],
        br#"{"session_id":"s","cwd":"/w","hook_event_name":"Stop"}"#,
        &[],
    );
    assert_valid_json_stdout(&o);
}

#[test]
fn claude_session_start_does_not_touch_the_env_file() {
    // A nested agent would inherit an exported override and target the parent session.
    let d = tempfile::tempdir().unwrap();
    let envf = d.path().join("claude-env.sh");
    let o = run(
        d.path(),
        &["--agent", "claude"],
        br#"{"session_id":"c1111111-aaaa","cwd":"/w","hook_event_name":"SessionStart","source":"startup"}"#,
        &[("CLAUDE_ENV_FILE", envf.to_str().unwrap())],
    );
    assert_valid_json_stdout(&o);
    assert!(!envf.exists());
    assert_eq!(
        lines(d.path()).len(),
        1,
        "the event itself is still recorded"
    );
}

#[test]
fn clear_handoff_survives_removal_of_the_successors_directory() {
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let worktree = repository(&root, "worktree");
    let subdir = worktree.join("src");
    std::fs::create_dir(&subdir).unwrap();
    let inherited = clear_between(&home, &worktree, &subdir);
    assert!(inherited());
    std::fs::remove_dir(&subdir).unwrap();
    assert!(inherited());
}

#[test]
fn clear_handoff_across_directories_needs_no_readable_branch() {
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let worktree = repository(&root, "worktree");
    let subdir = worktree.join("src");
    std::fs::create_dir(&subdir).unwrap();
    break_branch(&worktree);
    assert!(clear_between(&home, &worktree, &subdir)());
    assert!(lines(&home).iter().all(|line| line["event"] != GIT_LINE));
}

/// `/clear` in `from`, in a session that claimed a task, starts a new session in `to`. The result
/// tells whether the new session has the task.
fn clear_between(home: &Path, from: &Path, to: &Path) -> impl Fn() -> bool {
    use kanban_core::{now_ms, Assignment, ClaimTarget, Kanban};

    let kanban = Kanban::open(home);
    let task = kanban
        .create_task("Fix tests", "user", None, None, 1)
        .unwrap();
    kanban
        .claim("claude:old", ClaimTarget::Existing(task.clone()), None, 2)
        .unwrap();
    for (session_id, cwd, event, kind) in [
        ("old", from, "SessionEnd", "reason"),
        ("new", to, "SessionStart", "source"),
    ] {
        let detail = serde_json::json!({"session_id": session_id, (kind): "clear"});
        let (line, _) = record(home, cwd, event, detail, &[]);
        assert_eq!(line["worktree"].as_str(), from.to_str());
    }
    move || {
        let snapshot = kanban.snapshot(now_ms()).unwrap();
        let successor = snapshot
            .all_sessions()
            .find(|s| s.session_id == "new")
            .unwrap();
        successor.task_id.as_deref() == Some(task.as_str())
            && successor.assignment == Assignment::Claimed
    }
}

#[cfg(unix)]
#[test]
fn new_log_file_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    run(
        d.path(),
        &["--agent", "claude"],
        br#"{"session_id":"s","cwd":"/w","hook_event_name":"Stop"}"#,
        &[],
    );
    let mode = std::fs::metadata(d.path().join("events.jsonl"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn is_fast() {
    let d = tempfile::tempdir().unwrap();
    let payload =
        br#"{"session_id":"s","cwd":"/w","hook_event_name":"PostToolUse","tool_name":"Read"}"#;
    run(d.path(), &["--agent", "claude"], payload, &[]); // warmup
    let mut worst = Duration::ZERO;
    for _ in 0..20 {
        worst = worst.max(run(d.path(), &["--agent", "claude"], payload, &[]).elapsed);
    }
    eprintln!("shim slowest run (debug build): {worst:?}");
    assert!(worst < Duration::from_millis(500));
    assert_eq!(lines(d.path()).len(), 21);
}

#[test]
fn concurrent_appends_do_not_interleave() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().to_path_buf();
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let h = home.clone();
            std::thread::spawn(move || {
                let p = serde_json::json!({"session_id": format!("s{i}"), "cwd":"/w",
                    "hook_event_name":"Stop", "last_assistant_message": "x".repeat(500)});
                run(&h, &["--agent", "codex"], p.to_string().as_bytes(), &[]);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(
        lines(&home).len(),
        16,
        "every line parses = no interleaving"
    );
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `root/name` with one commit on `feature/login`.
fn repository(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "feature/login"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "x"]);
    dir
}

/// Makes the branch unreadable for git, without a permission error.
fn break_branch(repo: &Path) {
    let file = repo.join(".git/refs/heads/feature/login");
    std::fs::write(file, "not a commit\n").unwrap();
}

const GIT_LINE: &str = "KanbanGitInfo";

fn payload(cwd: &Path, event: &str, detail: Value) -> Vec<u8> {
    let mut payload = serde_json::json!({
        "session_id": "s", "cwd": cwd, "hook_event_name": event,
    });
    payload
        .as_object_mut()
        .unwrap()
        .extend(detail.as_object().unwrap().clone());
    payload.to_string().into_bytes()
}

/// Runs the hook for one event in `cwd`. Returns the event line and the Git line after it, if any.
fn record(
    home: &Path,
    cwd: &Path,
    event: &str,
    detail: Value,
    env: &[(&str, &str)],
) -> (Value, Option<Value>) {
    let before = lines(home).len();
    let payload = payload(cwd, event, detail);
    let out = run(home, &["--agent", "claude"], &payload, env);
    assert_valid_json_stdout(&out);
    let mut new = lines(home).into_iter().skip(before);
    let line = new.next().expect("the event is recorded");
    assert_eq!(line["event"], event);
    assert!(line.get("repo_id").is_none() && line.get("branch").is_none());
    let git_line = new.next();
    if let Some(git_line) = &git_line {
        assert_eq!(git_line["event"], GIT_LINE);
        assert_eq!(git_line["for_event"], event);
        for field in ["v", "ts_ms", "agent", "session_id", "cwd"] {
            assert_eq!(git_line[field], line[field], "{field}");
        }
    }
    assert_eq!(new.next(), None, "one Git line at most");
    (line, git_line)
}

/// `(repo_id, worktree, branch)` of a Git line, each None when the line has no such field.
fn git_fields(line: &Option<Value>) -> [Option<&str>; 3] {
    let line = line.as_ref().expect("a Git line");
    ["repo_id", "worktree", "branch"].map(|name| line.get(name).map(|v| v.as_str().unwrap()))
}

fn temp_root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

/// A `git` that runs `first` before the real one when its arguments match `pattern`. Returns a `PATH`
/// that finds it.
fn fake_git(root: &Path, pattern: &str, first: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var("PATH").unwrap();
    let dir = tempfile::tempdir_in(root).unwrap().keep();
    let git = dir.join("git");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in {pattern}) {first} ;; esac\nPATH='{path}'\nexec git \"$@\"\n"
    );
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:{path}", dir.display())
}

#[test]
fn session_boundaries_prompts_and_turn_ends_record_the_branch() {
    use kanban_core::{CommandGitResolver, GitInfo, GitResolver};

    let (_dir, root) = temp_root();
    let repo = repository(&root, "app");
    let subdir = repo.join("src");
    std::fs::create_dir(&subdir).unwrap();
    for (event, detail, boundary) in [
        (
            "SessionStart",
            serde_json::json!({"source": "startup"}),
            None,
        ),
        (
            "SessionStart",
            serde_json::json!({"source": "clear"}),
            repo.to_str(),
        ),
        (
            "UserPromptSubmit",
            serde_json::json!({"prompt": "go"}),
            None,
        ),
        ("Stop", serde_json::json!({}), None),
        (
            "StopFailure",
            serde_json::json!({"error": "overloaded"}),
            None,
        ),
        ("Interrupt", serde_json::json!({}), None),
        ("SessionEnd", serde_json::json!({"reason": "logout"}), None),
        (
            "SessionEnd",
            serde_json::json!({"reason": "clear"}),
            repo.to_str(),
        ),
    ] {
        let (line, git_line) = record(&root.join("data"), &subdir, event, detail, &[]);
        assert_eq!(line.get("worktree").and_then(Value::as_str), boundary);
        assert_eq!(
            git_fields(&git_line),
            [
                repo.join(".git").to_str(),
                repo.to_str(),
                Some("feature/login")
            ],
            "{event}"
        );
        // A task binding holds the resolver's values, so a record must repeat them exactly.
        let [repo_id, worktree, branch] = git_fields(&git_line).map(|v| v.map(str::to_owned));
        assert_eq!(
            CommandGitResolver::new().resolve(subdir.to_str().unwrap()),
            Some(GitInfo {
                repo_id: repo_id.unwrap(),
                worktree: worktree.unwrap(),
                branch,
            })
        );
    }
}

#[test]
fn other_events_record_no_git_info() {
    let (_dir, root) = temp_root();
    let repo = repository(&root, "app");
    for (event, detail) in [
        ("PreToolUse", serde_json::json!({"tool_name": "Bash"})),
        ("PostToolUse", serde_json::json!({"tool_name": "Bash"})),
        (
            "PostToolUseFailure",
            serde_json::json!({"tool_name": "Bash"}),
        ),
        (
            "PermissionRequest",
            serde_json::json!({"tool_name": "Bash"}),
        ),
        (
            "Notification",
            serde_json::json!({"notification_type": "permission_prompt"}),
        ),
        ("SubagentStop", serde_json::json!({"agent_id": "a"})),
        ("Stop", serde_json::json!({"session_id": ""})),
    ] {
        let (line, git_line) = record(&root.join("data"), &repo, event, detail, &[]);
        assert_eq!(line.get("worktree"), None, "{event}");
        assert_eq!(git_line, None, "{event}");
    }
}

#[test]
fn the_record_follows_the_kind_of_checkout() {
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, "app");
    let stop = |cwd: &Path| record(&home, cwd, "Stop", serde_json::json!({}), &[]).1;

    let linked = root.join("app-fix");
    let add = ["worktree", "add", "-q", "-b", "fix/crash"];
    git(&repo, &[&add[..], &[linked.to_str().unwrap()]].concat());
    let common = repo.join(".git");
    assert_eq!(
        git_fields(&stop(&linked)),
        [common.to_str(), linked.to_str(), Some("fix/crash")],
        "a linked worktree"
    );

    git(&repo, &["checkout", "-q", "--detach"]);
    assert_eq!(
        git_fields(&stop(&repo)),
        [common.to_str(), repo.to_str(), None],
        "a detached HEAD"
    );

    let unborn = root.join("new");
    std::fs::create_dir(&unborn).unwrap();
    git(&unborn, &["init", "-q", "-b", "feature/first"]);
    assert_eq!(
        git_fields(&stop(&unborn)),
        [
            unborn.join(".git").to_str(),
            unborn.to_str(),
            Some("feature/first")
        ],
        "a branch without commits"
    );

    let plain = root.join("plain");
    std::fs::create_dir(&plain).unwrap();
    for cwd in [&plain, &root.join("deleted")] {
        assert_eq!(stop(cwd), None, "{}", cwd.display());
    }
}

#[test]
fn a_finished_session_keeps_its_task_after_its_worktree_is_deleted() {
    use kanban_core::{now_ms, CommandGitResolver, GitResolver, Kanban};

    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, "app");
    let linked = root.join("app-fix");
    let linked_path = linked.to_str().unwrap();
    let add = ["worktree", "add", "-q", "-b", "fix/crash", linked_path];
    git(&repo, &add);
    let kanban = Kanban::open(&home);
    let info = CommandGitResolver::new().resolve(linked_path);
    let task = kanban
        .create_task("Fix crash", "user", info.as_ref(), None, 1)
        .unwrap();
    for event in ["UserPromptSubmit", "Stop"] {
        record(&home, &linked, event, serde_json::json!({}), &[]);
    }

    git(&repo, &["worktree", "remove", linked_path]);
    git(&repo, &["branch", "-q", "-D", "fix/crash"]);

    let snapshot = kanban.snapshot(now_ms()).unwrap();
    let session = snapshot.session("claude:s").unwrap();
    assert_eq!(session.task_id, Some(task));
    assert_eq!(session.repo.as_deref(), Some("app"));
    assert_eq!(session.worktree.as_deref(), Some(linked_path));
    assert_eq!(session.branch.as_deref(), Some("fix/crash"));
}

#[test]
fn a_branch_that_cannot_be_read_is_not_recorded_as_a_detached_head() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, "app");
    let stop = |env: &[(&str, &str)]| record(&home, &repo, "Stop", serde_json::json!({}), env).1;

    let refs = repo.join(".git/refs/heads/feature");
    std::fs::set_permissions(&refs, std::fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = stop(&[]);
    std::fs::set_permissions(&refs, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(unreadable, None);

    break_branch(&repo);
    assert_eq!(stop(&[]), None, "a broken ref");

    let remove = format!("rm -rf '{}'", repo.display());
    let path = fake_git(&root, "*symbolic-ref*", &remove);
    assert_eq!(stop(&[("PATH", &path)]), None, "the folder went away");
    assert!(!repo.exists());
}

#[test]
fn an_agent_started_from_a_git_hook_records_its_own_repository() {
    let (_dir, root) = temp_root();
    let repo = repository(&root, "app");
    let other = repository(&root, "other");
    git(&other, &["switch", "-q", "-c", "other/branch"]);
    let other_git = other.join(".git");
    for (name, value) in [
        ("GIT_DIR", &other_git),
        ("GIT_WORK_TREE", &other),
        ("GIT_COMMON_DIR", &other_git),
        ("GIT_OBJECT_DIRECTORY", &root.join("gone")),
    ] {
        let env = [(name, value.to_str().unwrap())];
        let clear = serde_json::json!({"reason": "clear"});
        let (line, git_line) = record(&root.join("data"), &repo, "SessionEnd", clear, &env);
        assert_eq!(line["worktree"].as_str(), repo.to_str(), "{name}");
        assert_eq!(
            git_fields(&git_line),
            [
                repo.join(".git").to_str(),
                repo.to_str(),
                Some("feature/login")
            ],
            "{name}"
        );
    }
}

#[test]
fn a_git_that_hangs_costs_only_what_it_was_asked_for() {
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, "app");
    let path = fake_git(&root, "*", "exec sleep 3");
    for (event, detail, watchdog) in [
        ("Stop", serde_json::json!({}), "800"),
        ("Stop", serde_json::json!({}), "300"),
        ("SessionEnd", serde_json::json!({"reason": "clear"}), "800"),
    ] {
        let env = [("PATH", &*path), ("KANBAN_HOOK_WATCHDOG_MS", watchdog)];
        let (line, git_line) = record(&home, &repo, event, detail, &env);
        assert_eq!(line.get("worktree"), None);
        assert_eq!(git_line, None);
    }
}

/// A hook that has written its event line and waits for git to read the branch.
struct Waiting {
    hook: std::process::Child,
    release: PathBuf,
    line: Value,
}

impl Waiting {
    fn start(root: &Path, cwd: &Path, event: &str, detail: Value) -> Self {
        let home = root.join("data");
        let before = lines(&home).len();
        let release = tempfile::tempdir_in(root).unwrap().keep().join("release");
        let wait = format!(
            "while ! [ -e '{}' ]; do sleep 0.01; done",
            release.display()
        );
        let mut hook = Command::new(BIN)
            .args(["--agent", "claude"])
            .env("KANBAN_HOME", &home)
            .env("PATH", fake_git(root, "*symbolic-ref*", &wait))
            .env("KANBAN_HOOK_WATCHDOG_MS", "20000")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = hook.stdin.take().unwrap();
        stdin.write_all(&payload(cwd, event, detail)).unwrap();
        drop(stdin);
        let mut waiting = Waiting {
            hook,
            release,
            line: Value::Null,
        };
        let started = Instant::now();
        while lines(&home).len() == before {
            assert!(started.elapsed() < Duration::from_secs(5), "no event line");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(waiting.hook.try_wait().unwrap(), None, "the hook waits");
        waiting.line = lines(&home).pop().unwrap();
        assert_eq!(waiting.line["event"], event);
        waiting
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.release, "");
        let _ = self.hook.kill();
        let _ = self.hook.wait();
    }
}

#[test]
fn an_agent_that_kills_the_hook_during_the_lookup_loses_only_the_git_line() {
    use std::os::unix::process::ExitStatusExt;
    let (_dir, root) = temp_root();
    let repo = repository(&root, "app");
    let clear = serde_json::json!({"reason": "clear"});
    for (event, detail, worktree) in [
        ("Stop", serde_json::json!({}), None),
        ("SessionEnd", clear, repo.to_str()),
    ] {
        let before = lines(&root.join("data")).len();
        let mut waiting = Waiting::start(&root, &repo, event, detail);
        waiting.hook.kill().unwrap();
        assert_eq!(waiting.hook.wait().unwrap().signal(), Some(9));
        assert_eq!(
            waiting.line.get("worktree").and_then(Value::as_str),
            worktree
        );
        assert_eq!(lines(&root.join("data")).len(), before + 1);
    }
}

#[test]
fn a_session_is_on_the_current_branch_while_its_prompt_waits_for_git() {
    use kanban_core::{now_ms, Kanban};

    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, "app");
    record(&home, &repo, "Stop", serde_json::json!({}), &[]);
    git(&repo, &["switch", "-q", "-c", "feature/next"]);
    let kanban = Kanban::open(&home);
    let branch = || {
        let snapshot = kanban.snapshot(now_ms()).unwrap();
        let session = snapshot.session("claude:s").unwrap();
        // `kan claim` binds this.
        session.git_info().unwrap().branch
    };
    assert_eq!(branch().as_deref(), Some("feature/login"));
    let _waiting = Waiting::start(&root, &repo, "UserPromptSubmit", serde_json::json!({}));
    assert_eq!(branch().as_deref(), Some("feature/next"));
}

#[test]
fn git_info_takes_nothing_from_an_event_near_the_line_cap() {
    let (_dir, root) = temp_root();
    let home = root.join("data");
    let repo = repository(&root, &"long".repeat(50));
    let cwd = repo.to_str().unwrap();
    let transcript = "/t".repeat((7_750 - cwd.len()) / 2);
    let detail = serde_json::json!({"transcript_path": transcript});
    let (line, git_line) = record(&home, &repo, "Stop", detail, &[]);
    assert!(line.to_string().len() + 2 * cwd.len() > 8 * 1024);
    assert_eq!(line["cwd"], cwd);
    assert_eq!(line["transcript_path"], transcript);
    assert_eq!(git_fields(&git_line)[2], Some("feature/login"));

    // The Git line repeats the session ID, so a long one leaves no room for three paths.
    let detail = serde_json::json!({"session_id": "s".repeat(7_600)});
    let (_, git_line) = record(&home, &repo, "Stop", detail, &[]);
    assert_eq!(git_line, None);
}
