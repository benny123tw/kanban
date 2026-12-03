//! `agentboard`: CLI for agents and humans.
//!
//! For agents: claim / note / block / unblock / done / release / whoami
//! For humans: list / show / new / reopen (and note / block / done with `--task`)
//! Every command accepts `--json`. Data dir: `AGENTBOARD_HOME` or the platform default.

use agentboard_core::resolve::{resolve_session, ResolvedSession, ResolvedVia, SESSION_ENV};
use agentboard_core::{
    now_ms, AgentBoard, BoardError, BoardSnapshot, ClaimTarget, CommandGitResolver, GitResolver,
    SessionState, SessionView, TaskOpKind, TaskRollup, TaskStatus, TaskView,
};
use serde_json::json;
use std::process::ExitCode;

const HELP: &str = "\
agentboard — AgentBoard CLI（agent 優先的看板）

用法：
  agentboard list [--all]               列出任務與底下的 session（--all 含已完成與未指派明細）
  agentboard show <任務>                任務詳情與活動紀錄
  agentboard new <標題> [--here]        開新任務（--here：綁定目前 git branch）
  agentboard claim <任務>               目前 session 認領任務
  agentboard claim --new <標題>         開新任務並認領
  agentboard release                    取消目前 session 的認領
  agentboard note <文字>                在目前任務加註記
  agentboard block <理由>               標記任務卡住（會通知）
  agentboard unblock                    解除卡住
  agentboard done                       標記任務完成
  agentboard reopen <任務>              重新打開任務
  agentboard whoami                     顯示解析到的 session 與任務

共通選項：
  --json               輸出 JSON（給 agent 解析）
  --session <agent:id> 指定 session（否則看 AGENTBOARD_SESSION，再看 cwd）
  --task <任務>        note／block／unblock／done 直接指定任務（不用 session）

資料目錄：$AGENTBOARD_HOME，未設時用平台預設。
";

struct Args {
    cmd: String,
    rest: Vec<String>,
    json: bool,
    all: bool,
    here: bool,
    new_title: Option<String>,
    session: Option<String>,
    task: Option<String>,
}

fn parse_args(argv: Vec<String>) -> Result<Args, String> {
    let mut a = Args {
        cmd: String::new(),
        rest: Vec::new(),
        json: false,
        all: false,
        here: false,
        new_title: None,
        session: None,
        task: None,
    };
    let mut it = argv.into_iter();
    let mut literal = false;
    while let Some(x) = it.next() {
        if literal {
            a.rest.push(x);
            continue;
        }
        match x.as_str() {
            "--" => literal = true,
            "--json" => a.json = true,
            "--all" | "-a" => a.all = true,
            "--here" => a.here = true,
            "--new" => a.new_title = Some(it.next().ok_or("--new 需要標題")?),
            "--session" => a.session = Some(it.next().ok_or("--session 需要值")?),
            "--task" => a.task = Some(it.next().ok_or("--task 需要值")?),
            "-h" | "--help" => a.cmd = "help".into(),
            s if s.starts_with("--") => return Err(format!("不認得的選項 {s}")),
            _ if a.cmd.is_empty() => a.cmd = x,
            _ => a.rest.push(x),
        }
    }
    if a.cmd.is_empty() {
        a.cmd = "list".into();
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1).collect()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let json = args.json;
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if json {
                println!("{}", json!({"ok": false, "error": e.to_string()}));
            } else {
                eprintln!("agentboard：{e}");
            }
            ExitCode::from(1)
        }
    }
}

struct Ctx {
    board: AgentBoard,
    git: CommandGitResolver,
    cwd: String,
    now: u64,
}

impl Ctx {
    fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        self.board.snapshot_with(
            self.now,
            &self.git,
            &agentboard_core::session::claude_transcript_shows_interrupt,
        )
    }

    fn resolve(&self, snap: &BoardSnapshot, flag: Option<&str>) -> Result<ResolvedSession, BoardError> {
        let env = std::env::var(SESSION_ENV).ok();
        resolve_session(snap, flag, env.as_deref(), &self.cwd, &self.git)
    }
}

fn run(a: Args) -> Result<(), BoardError> {
    let ctx = Ctx {
        board: AgentBoard::open_default(),
        git: CommandGitResolver::new(),
        cwd: std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        now: now_ms(),
    };
    match a.cmd.as_str() {
        "help" => {
            print!("{HELP}");
            Ok(())
        }
        "list" | "ls" => cmd_list(&ctx, &a),
        "show" => cmd_show(&ctx, &a),
        "new" => cmd_new(&ctx, &a),
        "claim" => cmd_claim(&ctx, &a),
        "release" => cmd_release(&ctx, &a),
        "note" => cmd_task_op(&ctx, &a, TaskOpKind::Note),
        "block" => cmd_task_op(&ctx, &a, TaskOpKind::Block),
        "unblock" => cmd_task_op(&ctx, &a, TaskOpKind::Unblock),
        "done" => cmd_task_op(&ctx, &a, TaskOpKind::Done),
        "reopen" => cmd_reopen(&ctx, &a),
        "whoami" => cmd_whoami(&ctx, &a),
        other => Err(BoardError::Invalid(format!("不認得的指令「{other}」，請看 agentboard --help"))),
    }
}

fn text_arg(a: &Args, what: &str) -> Result<String, BoardError> {
    let t = a.rest.join(" ");
    if t.trim().is_empty() {
        Err(BoardError::Invalid(format!("需要{what}")))
    } else {
        Ok(t)
    }
}

// ───────────── list／show ─────────────

fn ago(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then) / 1000;
    match s {
        0..=59 => "剛剛".into(),
        60..=3599 => format!("{} 分鐘前", s / 60),
        3600..=86_399 => format!("{} 小時前", s / 3600),
        _ => format!("{} 天前", s / 86_400),
    }
}

fn rollup_label(r: TaskRollup) -> &'static str {
    match r {
        TaskRollup::NeedsYou => "⏳ 等你",
        TaskRollup::Blocked => "⛔ 卡住",
        TaskRollup::Working => "▶ 進行中",
        TaskRollup::Stale => "💤 沒動靜",
        TaskRollup::Idle => "⏸ 等下一步",
        TaskRollup::Open => "○ 未開始",
        TaskRollup::Done => "✓ 完成",
    }
}

fn state_label(s: SessionState) -> &'static str {
    match s {
        SessionState::Working => "進行中",
        SessionState::NeedsInput => "等你",
        SessionState::Idle => "等下一輪",
        SessionState::Completed => "已結束",
        SessionState::Stale => "沒動靜",
    }
}

fn session_line(now: u64, s: &SessionView) -> String {
    let mut line = format!(
        "{:<6} {:<6} {:<20} {}  · {}",
        s.agent,
        state_label(s.state),
        s.branch.as_deref().unwrap_or("-"),
        s.title,
        ago(now, s.last_event_ms)
    );
    if let Some(r) = &s.blocked_reason {
        line.push_str(&format!("\n           ↳ {r}"));
    }
    if let Some(n) = &s.next_step {
        line.push_str(&format!("\n           ↳ 下一步：{n}"));
    }
    line
}

fn cmd_list(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    if a.json {
        let tasks: Vec<&TaskView> =
            snap.tasks.iter().filter(|t| a.all || t.status != TaskStatus::Done).collect();
        let v = json!({
            "ok": true,
            "now_ms": snap.now_ms,
            "tasks": tasks,
            "unassigned": snap.unassigned,
            "notifications": snap.notifications(),
            "bad_event_lines": snap.bad_event_lines,
            "bad_task_lines": snap.bad_task_lines,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return Ok(());
    }
    let open: Vec<&TaskView> = snap.tasks.iter().filter(|t| t.status != TaskStatus::Done).collect();
    let done: Vec<&TaskView> = snap.tasks.iter().filter(|t| t.status == TaskStatus::Done).collect();
    if open.is_empty() {
        println!("（沒有進行中的任務。用 agentboard new \"標題\" 開一個）");
    }
    let print_task = |t: &TaskView| {
        println!("{:<7} {:<10} {}  · {}", t.id, rollup_label(t.rollup), t.title, ago(snap.now_ms, t.updated_ms));
        if let Some(r) = &t.blocked_reason {
            println!("        ⛔ {r}");
        }
        for s in &t.sessions {
            println!("        └ {}", session_line(snap.now_ms, s));
        }
    };
    for t in &open {
        print_task(t);
    }
    if a.all {
        for t in &done {
            print_task(t);
        }
    } else if !done.is_empty() {
        println!("已完成：{} 個任務（--all 顯示）", done.len());
    }
    if !snap.unassigned.is_empty() {
        if a.all {
            println!("未指派（{}，不會通知）：", snap.unassigned.len());
            for s in &snap.unassigned {
                println!("        · {}  {}", session_line(snap.now_ms, s), s.key);
            }
        } else {
            let live = snap.unassigned.iter().filter(|s| !s.ended).count();
            println!("▸ 未指派：{} 個 session（{} 個還開著；--all 展開）", snap.unassigned.len(), live);
        }
    }
    if snap.bad_event_lines + snap.bad_task_lines > 0 {
        println!("（略過壞行：events {}、tasks {}）", snap.bad_event_lines, snap.bad_task_lines);
    }
    Ok(())
}

fn cmd_show(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let id = a.rest.first().cloned().or_else(|| a.task.clone()).ok_or_else(|| BoardError::Invalid("需要任務 id".into()))?;
    let snap = ctx.snapshot()?;
    let t = snap.task(&id).ok_or_else(|| BoardError::NotFound(format!("任務 {id}")))?;
    if a.json {
        println!("{}", serde_json::to_string_pretty(&json!({"ok": true, "task": t})).unwrap_or_default());
        return Ok(());
    }
    println!("{}  {}  [{}]", t.id, t.title, rollup_label(t.rollup));
    for b in &t.bindings {
        println!("  綁定 branch：{}（{}）", b.branch, b.repo_id);
    }
    if let Some(r) = &t.blocked_reason {
        println!("  卡住：{r}");
    }
    println!("  session：");
    for s in &t.sessions {
        println!("    {}", session_line(snap.now_ms, s));
        if let Some(c) = &s.resume_command {
            println!("           ↳ {c}");
        }
    }
    println!("  活動：");
    for n in &t.activity {
        let op = serde_json::to_value(n.op).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        println!(
            "    {}  {:<8} {}{}",
            ago(snap.now_ms, n.ts_ms),
            op,
            n.text.as_deref().unwrap_or(""),
            n.session.as_ref().map(|s| format!("  （{s}）")).unwrap_or_default()
        );
    }
    Ok(())
}

// ───────────── write commands ─────────────

fn cmd_new(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let title = text_arg(a, "任務標題")?;
    let g = if a.here { ctx.git.resolve(&ctx.cwd) } else { None };
    if a.here && g.as_ref().and_then(|g| g.branch.as_ref()).is_none() {
        return Err(BoardError::Invalid("--here 需要在 git branch 上執行".into()));
    }
    let id = ctx.board.create_task(&title, "user", g.as_ref(), ctx.now)?;
    if a.json {
        println!("{}", json!({"ok": true, "task": id, "title": title}));
    } else {
        println!("已建立 {id}：{title}");
    }
    Ok(())
}

fn cmd_claim(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let target = match (&a.new_title, a.rest.first()) {
        (Some(t), _) => ClaimTarget::New(t.clone()),
        (None, Some(id)) => ClaimTarget::Existing(id.clone()),
        (None, None) => return Err(BoardError::Invalid("需要任務 id，或 --new \"標題\"".into())),
    };
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap, a.session.as_deref())?;
    // Bind the branch: prefer the session's own worktree, otherwise the CLI cwd
    let git = who
        .view
        .as_ref()
        .and_then(|v| v.worktree.clone())
        .and_then(|w| ctx.git.resolve(&w))
        .or_else(|| ctx.git.resolve(&ctx.cwd));
    let id = ctx.board.claim(&who.key, target, git.as_ref(), ctx.now)?;
    let branch = git.as_ref().and_then(|g| g.branch.clone());
    if a.json {
        println!("{}", json!({"ok": true, "task": id, "session": who.key, "branch": branch}));
    } else {
        println!("{} 已認領 {id}", who.key);
        match branch {
            Some(b) if !agentboard_core::git::is_default_branch(&b) => {
                println!("（branch {b} 上之後的 session 會自動歸到 {id}）")
            }
            Some(b) => println!("（{b} 是預設分支，不自動綁定；其他 session 要各自 claim）"),
            None => {}
        }
    }
    Ok(())
}

fn cmd_release(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap, a.session.as_deref())?;
    ctx.board.release(&who.key, ctx.now)?;
    if a.json {
        println!("{}", json!({"ok": true, "session": who.key}));
    } else {
        println!("{} 已取消認領", who.key);
    }
    Ok(())
}

fn cmd_task_op(ctx: &Ctx, a: &Args, kind: TaskOpKind) -> Result<(), BoardError> {
    let text = match kind {
        TaskOpKind::Note => Some(text_arg(a, "註記內容")?),
        TaskOpKind::Block => Some(text_arg(a, "卡住的理由")?),
        _ => None,
    };
    let snap = ctx.snapshot()?;
    let (task_id, session_key, by) = match &a.task {
        Some(t) => {
            // Issued from a human terminal; record the session if one can be resolved
            let who = ctx.resolve(&snap, a.session.as_deref()).ok();
            let by = if who.is_some() { "agent" } else { "user" };
            (t.clone(), who.map(|w| w.key), by)
        }
        None => {
            let who = ctx.resolve(&snap, a.session.as_deref())?;
            let tid = who.view.as_ref().and_then(|v| v.task_id.clone()).ok_or_else(|| {
                BoardError::NotFound(format!(
                    "{} 還沒有任務。先 agentboard claim <任務> 或 claim --new \"標題\"",
                    who.key
                ))
            })?;
            (tid, Some(who.key), "agent")
        }
    };
    let id = ctx.board.task_op(kind, &task_id, text.as_deref(), session_key.as_deref(), by, ctx.now)?;
    let verb = match kind {
        TaskOpKind::Note => "已加註記",
        TaskOpKind::Block => "已標記卡住",
        TaskOpKind::Unblock => "已解除卡住",
        TaskOpKind::Done => "已完成",
        _ => "完成",
    };
    if a.json {
        println!("{}", json!({"ok": true, "task": id, "op": kind, "session": session_key}));
    } else {
        println!("{id} {verb}");
    }
    Ok(())
}

fn cmd_reopen(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let id = a.rest.first().cloned().or_else(|| a.task.clone()).ok_or_else(|| BoardError::Invalid("需要任務 id".into()))?;
    let id = ctx.board.task_op(TaskOpKind::Reopen, &id, None, None, "user", ctx.now)?;
    if a.json {
        println!("{}", json!({"ok": true, "task": id}));
    } else {
        println!("{id} 已重新打開");
    }
    Ok(())
}

fn cmd_whoami(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap, a.session.as_deref())?;
    let via = match who.via {
        ResolvedVia::Flag => "--session",
        ResolvedVia::Env => SESSION_ENV,
        ResolvedVia::Cwd => "cwd",
    };
    let task = who.view.as_ref().and_then(|v| v.task_id.clone());
    if a.json {
        println!(
            "{}",
            json!({"ok": true, "session": who.key, "via": via, "task": task, "in_log": who.view.is_some(),
                   "assignment": who.view.as_ref().map(|v| v.assignment)})
        );
    } else {
        println!("session：{}（由 {via} 判斷）", who.key);
        println!("任務：{}", task.as_deref().unwrap_or("（無，未指派）"));
        if who.view.is_none() {
            println!("注意：事件紀錄裡還沒有這個 session（hook 可能沒裝）");
        }
    }
    Ok(())
}
