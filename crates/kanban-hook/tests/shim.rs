//! Black-box tests of the compiled shim. Always point KANBAN_HOME at a temp dir.

use serde_json::Value;
use std::io::Write;
use std::path::Path;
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
    // Do not store tool_input itself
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
    // KANBAN_SESSION is a user-set override only: an exported one would be inherited by an agent started from this
    // shell and shadow that agent's own session variable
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
    use kanban_core::{now_ms, Assignment, ClaimTarget, Kanban};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let worktree = root.join("worktree");
    let subdir = worktree.join("src");
    let home = root.join("data");
    std::fs::create_dir_all(&subdir).unwrap();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .arg(&worktree)
        .status()
        .unwrap()
        .success());

    let kanban = Kanban::open(&home);
    let task = kanban.create_task("Fix tests", "user", None, 1).unwrap();
    kanban
        .claim("claude:old", ClaimTarget::Existing(task.clone()), None, 2)
        .unwrap();
    for (session_id, cwd, event, kind) in [
        ("old", &worktree, "SessionEnd", "reason"),
        ("new", &subdir, "SessionStart", "source"),
    ] {
        let payload = serde_json::json!({
            "session_id": session_id, "cwd": cwd, "hook_event_name": event, (kind): "clear",
        });
        let out = run(
            &home,
            &["--agent", "claude"],
            payload.to_string().as_bytes(),
            &[],
        );
        assert_valid_json_stdout(&out);
    }
    let recorded = lines(&home);
    assert_eq!(recorded.len(), 2);
    for event in &recorded {
        assert_eq!(event["worktree"].as_str(), worktree.to_str());
    }

    let assert_inherited = || {
        let snapshot = kanban.snapshot(now_ms()).unwrap();
        let successor = snapshot
            .all_sessions()
            .find(|s| s.session_id == "new")
            .unwrap();
        assert_eq!(successor.task_id.as_deref(), Some(task.as_str()));
        assert_eq!(successor.assignment, Assignment::Claimed);
    };
    assert_inherited();
    std::fs::remove_dir(&subdir).unwrap();
    assert_inherited();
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
