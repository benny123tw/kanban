//! CLI end-to-end tests: a real git repo + worktree (temp dir). Events are produced with core's normalize().

use agentboard_core::schema::{normalize, to_line, EnvInfo, NormalizeOptions};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_agentboard");

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(st.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&st.stderr));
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
    let home = root.join("abhome");
    let repo = root.join("app");
    let wt = root.join("app-login");
    let scratch = root.join("scratch");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README"), "x").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "init"]);
    git(&repo, &["worktree", "add", "-q", "-b", "feature/login", wt.to_str().unwrap()]);
    Env { _tmp: tmp, home, repo, wt, scratch }
}

fn hook(env: &Env, agent: &str, payload: Value, ts: u64) {
    std::fs::create_dir_all(&env.home).unwrap();
    let ev = normalize(agent, &payload, ts, EnvInfo::default(), &NormalizeOptions::default()).unwrap();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(env.home.join("events.jsonl")).unwrap();
    f.write_all(to_line(&ev).as_bytes()).unwrap();
}

fn now() -> u64 {
    agentboard_core::now_ms()
}

fn ab(env: &Env, cwd: &Path, args: &[&str], extra: &[(&str, &str)]) -> (i32, String, String) {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(cwd).env("AGENTBOARD_HOME", &env.home).env_remove("AGENTBOARD_SESSION");
    for (k, v) in extra {
        c.env(k, v);
    }
    let o = c.output().unwrap();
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

fn seed(env: &Env) {
    let t = now() - 60_000;
    let wt = env.wt.to_str().unwrap();
    hook(env, "claude", json!({"session_id":"s1","cwd":wt,"hook_event_name":"SessionStart","source":"startup"}), t);
    hook(env, "claude", json!({"session_id":"s1","cwd":wt,"hook_event_name":"UserPromptSubmit","prompt":"fix the login redirect"}), t + 1000);
    hook(env, "codex", json!({"session_id":"s2","cwd":wt,"hook_event_name":"SessionStart","model":"gpt-5-codex"}), t + 2000);
    hook(env, "claude", json!({"session_id":"s3","cwd":env.scratch.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"just a quick question"}), t + 3000);
}

#[test]
fn agent_workflow_claim_note_block_done() {
    let env = setup();
    seed(&env);

    let v = ab_json(&env, &env.repo, &["new", "login page redirect"]);
    assert_eq!(v["task"], "AB-1");

    // The agent runs the CLI inside the worktree; cwd finds the only working session s1
    let v = ab_json(&env, &env.wt, &["claim", "AB-1"]);
    assert_eq!(v["session"], "claude:s1");
    assert_eq!(v["branch"], "feature/login");

    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["task"], "AB-1");
    assert_eq!(v["via"], "cwd");
    assert_eq!(v["assignment"], "claimed");

    // A Codex session on the same branch is auto-assigned to AB-1; the scratch session stays unassigned
    let v = ab_json(&env, &env.repo, &["list"]);
    let t = &v["tasks"][0];
    assert_eq!(t["id"], "AB-1");
    let keys: Vec<&str> = t["sessions"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"claude:s1") && keys.contains(&"codex:s2"), "{keys:?}");
    let s2 = t["sessions"].as_array().unwrap().iter().find(|s| s["key"] == "codex:s2").unwrap();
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
    let v = ab_json(&env, &env.repo, &["show", "ab-1"]);
    assert_eq!(v["task"]["status"], "done");
    let ops: Vec<&str> = v["task"]["activity"].as_array().unwrap().iter().map(|a| a["op"].as_str().unwrap()).collect();
    assert_eq!(ops, vec!["claim", "note", "block", "unblock", "done"]);

    // Completed tasks are hidden by default
    let v = ab_json(&env, &env.repo, &["list"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 0);
    let v = ab_json(&env, &env.repo, &["list", "--all"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
}

#[test]
fn plain_list_collapses_unassigned() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "login page redirect", "--here"]).get("task").unwrap();
    let (code, out, _) = ab(&env, &env.repo, &["list"], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("AB-1"), "{out}");
    assert!(out.contains("unassigned: 3 session(s)"), "--here on main does not bind, so everything is unassigned: {out}");
    assert!(!out.contains("just a quick question"), "unassigned is collapsed by default: {out}");
    let (_, out, _) = ab(&env, &env.repo, &["list", "--all"], &[]);
    assert!(out.contains("just a quick question"), "{out}");
}

#[test]
fn claim_new_and_env_session() {
    let env = setup();
    seed(&env);
    // scratch is not a git repo; pin the session with an env var
    let (code, out, err) = ab(&env, &env.scratch, &["claim", "--new", "research rate limits", "--json"], &[("AGENTBOARD_SESSION", "claude:s3")]);
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["task"], "AB-1");
    assert_eq!(v["session"], "claude:s3");
    let v = ab_json(&env, &env.repo, &["show", "AB-1"]);
    assert_eq!(v["task"]["sessions"][0]["key"], "claude:s3");
    assert_eq!(v["task"]["sessions"][0]["assignment"], "claimed");
}

#[test]
fn errors_are_clear() {
    let env = setup();
    seed(&env);
    // Unknown task
    let v = ab_json(&env, &env.wt, &["claim", "AB-42"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("AB-42"));
    // note without a task
    let v = ab_json(&env, &env.wt, &["note", "hi"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("claim"));
    // Directory that belongs to no session
    let v = ab_json(&env, &env.repo, &["whoami"]);
    assert_eq!(v["ok"], false);

    // Two working sessions in one worktree → --session is required
    hook(&env, "codex", json!({"session_id":"s2","cwd":env.wt.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"x"}), now());
    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["ok"], false);
    let msg = v["error"].as_str().unwrap();
    assert!(msg.contains("claude:s1") && msg.contains("codex:s2"), "{msg}");
    let v = ab_json(&env, &env.wt, &["whoami", "--session", "s2"]);
    assert_eq!(v["session"], "codex:s2");

    // Unknown command and option
    let (code, _, _) = ab(&env, &env.repo, &["frobnicate"], &[]);
    assert_eq!(code, 1);
    let (code, _, _) = ab(&env, &env.repo, &["list", "--bogus"], &[]);
    assert_eq!(code, 2);
}

#[test]
fn user_can_target_task_directly() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "manual task"]);
    let v = ab_json(&env, &env.repo, &["note", "--task", "AB-1", "added from the terminal"]);
    assert_eq!(v["ok"], true);
    assert!(v["session"].is_null());
    ab_json(&env, &env.repo, &["done", "--task", "AB-1"]);
    ab_json(&env, &env.repo, &["reopen", "AB-1"]);
    let v = ab_json(&env, &env.repo, &["show", "AB-1"]);
    assert_eq!(v["task"]["status"], "open");
}
