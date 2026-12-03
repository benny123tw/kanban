//! CLI 端到端測試：真的 git repo + worktree（暫存目錄），事件用 core 的 normalize 產生。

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
    let v: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("不是 JSON：{out}\n{err}"));
    assert_eq!(code, if v["ok"] == true { 0 } else { 1 });
    v
}

fn seed(env: &Env) {
    let t = now() - 60_000;
    let wt = env.wt.to_str().unwrap();
    hook(env, "claude", json!({"session_id":"s1","cwd":wt,"hook_event_name":"SessionStart","source":"startup"}), t);
    hook(env, "claude", json!({"session_id":"s1","cwd":wt,"hook_event_name":"UserPromptSubmit","prompt":"修登入 redirect"}), t + 1000);
    hook(env, "codex", json!({"session_id":"s2","cwd":wt,"hook_event_name":"SessionStart","model":"gpt-5-codex"}), t + 2000);
    hook(env, "claude", json!({"session_id":"s3","cwd":env.scratch.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"隨便問問"}), t + 3000);
}

#[test]
fn agent_workflow_claim_note_block_done() {
    let env = setup();
    seed(&env);

    let v = ab_json(&env, &env.repo, &["new", "登入頁 redirect"]);
    assert_eq!(v["task"], "AB-1");

    // agent 在 worktree 裡呼叫，靠 cwd 找到唯一 working 的 s1
    let v = ab_json(&env, &env.wt, &["claim", "AB-1"]);
    assert_eq!(v["session"], "claude:s1");
    assert_eq!(v["branch"], "feature/login");

    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["task"], "AB-1");
    assert_eq!(v["via"], "cwd");
    assert_eq!(v["assignment"], "claimed");

    // 同 branch 的 Codex session 自動歸到 AB-1；scratch 的 session 未指派
    let v = ab_json(&env, &env.repo, &["list"]);
    let t = &v["tasks"][0];
    assert_eq!(t["id"], "AB-1");
    let keys: Vec<&str> = t["sessions"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"claude:s1") && keys.contains(&"codex:s2"), "{keys:?}");
    let s2 = t["sessions"].as_array().unwrap().iter().find(|s| s["key"] == "codex:s2").unwrap();
    assert_eq!(s2["assignment"], "branch");
    assert_eq!(v["unassigned"][0]["key"], "claude:s3");
    assert_eq!(v["notifications"].as_array().unwrap().len(), 0);

    let v = ab_json(&env, &env.wt, &["note", "redirect", "在", "middleware"]);
    assert_eq!(v["op"], "note");
    ab_json(&env, &env.wt, &["block", "需要 staging API key"]);
    let v = ab_json(&env, &env.repo, &["list"]);
    assert_eq!(v["tasks"][0]["status"], "blocked");
    assert_eq!(v["notifications"][0]["kind"], "task_blocked");

    ab_json(&env, &env.wt, &["unblock"]);
    ab_json(&env, &env.wt, &["done"]);
    let v = ab_json(&env, &env.repo, &["show", "ab-1"]);
    assert_eq!(v["task"]["status"], "done");
    let ops: Vec<&str> = v["task"]["activity"].as_array().unwrap().iter().map(|a| a["op"].as_str().unwrap()).collect();
    assert_eq!(ops, vec!["claim", "note", "block", "unblock", "done"]);

    // 完成的任務預設不列出
    let v = ab_json(&env, &env.repo, &["list"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 0);
    let v = ab_json(&env, &env.repo, &["list", "--all"]);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
}

#[test]
fn plain_list_collapses_unassigned() {
    let env = setup();
    seed(&env);
    ab_json(&env, &env.repo, &["new", "登入頁 redirect", "--here"]).get("task").unwrap();
    let (code, out, _) = ab(&env, &env.repo, &["list"], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("AB-1"), "{out}");
    assert!(out.contains("未指派：3 個 session"), "main 上 --here 不綁定，所以全部未指派：{out}");
    assert!(!out.contains("隨便問問"), "未指派預設收合：{out}");
    let (_, out, _) = ab(&env, &env.repo, &["list", "--all"], &[]);
    assert!(out.contains("隨便問問"), "{out}");
}

#[test]
fn claim_new_and_env_session() {
    let env = setup();
    seed(&env);
    // scratch 不是 git；用環境變數指定 session
    let (code, out, err) = ab(&env, &env.scratch, &["claim", "--new", "研究 rate limit", "--json"], &[("AGENTBOARD_SESSION", "claude:s3")]);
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
    // 不存在的任務
    let v = ab_json(&env, &env.wt, &["claim", "AB-42"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("AB-42"));
    // 沒有任務就 note
    let v = ab_json(&env, &env.wt, &["note", "hi"]);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("claim"));
    // 不在任何 session 的目錄
    let v = ab_json(&env, &env.repo, &["whoami"]);
    assert_eq!(v["ok"], false);

    // 同一個 worktree 兩個 working session → 要求 --session
    hook(&env, "codex", json!({"session_id":"s2","cwd":env.wt.to_str().unwrap(),"hook_event_name":"UserPromptSubmit","prompt":"x"}), now());
    let v = ab_json(&env, &env.wt, &["whoami"]);
    assert_eq!(v["ok"], false);
    let msg = v["error"].as_str().unwrap();
    assert!(msg.contains("claude:s1") && msg.contains("codex:s2"), "{msg}");
    let v = ab_json(&env, &env.wt, &["whoami", "--session", "s2"]);
    assert_eq!(v["session"], "codex:s2");

    // 未知指令與選項
    let (code, _, _) = ab(&env, &env.repo, &["frobnicate"], &[]);
    assert_eq!(code, 1);
    let (code, _, _) = ab(&env, &env.repo, &["list", "--bogus"], &[]);
    assert_eq!(code, 2);
}

#[test]
fn user_can_target_task_directly() {
    let env = setup();
    ab_json(&env, &env.repo, &["new", "手動任務"]);
    let v = ab_json(&env, &env.repo, &["note", "--task", "AB-1", "從終端機加的"]);
    assert_eq!(v["ok"], true);
    assert!(v["session"].is_null());
    ab_json(&env, &env.repo, &["done", "--task", "AB-1"]);
    ab_json(&env, &env.repo, &["reopen", "AB-1"]);
    let v = ab_json(&env, &env.repo, &["show", "AB-1"]);
    assert_eq!(v["task"]["status"], "open");
}
