//! `kan`: CLI for agents and humans.
//!
//! For agents: claim / note / block / unblock / done / release / whoami
//! For humans: list / show / new / reopen (and note / block / done with `--task`)
//! Every command accepts `--json`. Data dir: `KANBAN_HOME` or the platform default.

use kanban_core::resolve::{resolve_session, ResolvedSession, SessionEnv};
use kanban_core::{
    now_ms, BoardError, BoardSnapshot, ClaimTarget, CommandGitResolver, GitResolver, Kanban,
    SessionState, SessionView, TaskOpKind, TaskRollup, TaskStatus, TaskView,
};
use serde_json::json;
use std::process::ExitCode;

const HELP: &str = "\
kan — kanban CLI (an agent-first kanban board)

Usage:
  kan list [--all]               List tasks and their sessions (--all includes done tasks and unassigned details)
  kan show <task>                Show task details and activity
  kan new <title> [--here]       Create a task (--here: bind it to the current git branch)
  kan claim <task>               Claim a task for the current session
  kan claim --new <title>        Create a task and claim it
  kan release                    Release the current session's claim
  kan note <text>                Add a note to the current task
  kan block <reason>             Mark the task as blocked (sends a notification)
  kan unblock                    Clear the blocked state
  kan done                       Mark the task as done
  kan reopen <task>              Reopen a task
  kan whoami                     Show the resolved session and task
  kan --version                  Show the CLI version (also -V). Place before any command.

Common options:
  --json               Output JSON (for agents to parse)
  --session <agent:id> Pick the session (otherwise KANBAN_SESSION, then CLAUDE_CODE_SESSION_ID /
                       CODEX_SESSION_ID, then cwd; with both agent variables set, --session is required)
  --task <task>        Target a task directly for note/block/unblock/done (no session needed)

Data dir: $KANBAN_HOME, or the platform default if unset.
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
            "--new" => a.new_title = Some(it.next().ok_or("--new requires a title")?),
            "--session" => a.session = Some(it.next().ok_or("--session requires a value")?),
            "--task" => a.task = Some(it.next().ok_or("--task requires a value")?),
            "-h" | "--help" => a.cmd = "help".into(),
            "-V" | "--version" => {
                if !a.cmd.is_empty() {
                    return Err(format!(
                        "{x} must appear before the command. Use kan --version or kan -V."
                    ));
                }
                a.cmd = "version".into();
            }
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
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
                eprintln!("kan: {e}");
            }
            ExitCode::from(1)
        }
    }
}

struct Ctx {
    board: Kanban,
    git: CommandGitResolver,
    cwd: String,
    now: u64,
}

impl Ctx {
    fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        self.board.snapshot_with(
            self.now,
            &self.git,
            &kanban_core::session::claude_transcript_shows_interrupt,
        )
    }

    fn resolve(
        &self,
        snap: &BoardSnapshot,
        flag: Option<&str>,
    ) -> Result<ResolvedSession, BoardError> {
        resolve_session(
            snap,
            flag,
            &SessionEnv::from_process(),
            &self.cwd,
            &self.git,
        )
    }
}

fn run(a: Args) -> Result<(), BoardError> {
    let ctx = Ctx {
        board: Kanban::open_default(),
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
        "version" => {
            let version = env!("CARGO_PKG_VERSION");
            if a.json {
                println!("{}", json!({"ok": true, "version": version}));
            } else {
                println!("kan {version}");
            }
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
        other => Err(BoardError::Invalid(format!(
            "unknown command '{other}'; see kan --help"
        ))),
    }
}

fn text_arg(a: &Args, what: &str) -> Result<String, BoardError> {
    let t = a.rest.join(" ");
    if t.trim().is_empty() {
        Err(BoardError::Invalid(format!("missing {what}")))
    } else {
        Ok(t)
    }
}

// ───────────── list / show ─────────────

fn ago(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86_399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86_400),
    }
}

fn rollup_label(r: TaskRollup) -> &'static str {
    match r {
        TaskRollup::NeedsYou => "⏳ needs you",
        TaskRollup::Blocked => "⛔ blocked",
        TaskRollup::Working => "▶ working",
        TaskRollup::Stale => "💤 stale",
        TaskRollup::Idle => "⏸ idle",
        TaskRollup::Open => "○ open",
        TaskRollup::Done => "✓ done",
    }
}

fn state_label(s: SessionState) -> &'static str {
    match s {
        SessionState::Working => "working",
        SessionState::NeedsInput => "needs you",
        SessionState::Idle => "idle",
        SessionState::Completed => "ended",
        SessionState::Stale => "stale",
    }
}

fn session_line(now: u64, s: &SessionView) -> String {
    let mut line = format!(
        "{:<6} {:<10} {:<20} {}  · {}",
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
        line.push_str(&format!("\n           ↳ next: {n}"));
    }
    line
}

fn cmd_list(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    if a.json {
        let tasks: Vec<&TaskView> = snap
            .tasks
            .iter()
            .filter(|t| a.all || t.status != TaskStatus::Done)
            .collect();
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
    let open: Vec<&TaskView> = snap
        .tasks
        .iter()
        .filter(|t| t.status != TaskStatus::Done)
        .collect();
    let done: Vec<&TaskView> = snap
        .tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .collect();
    if open.is_empty() {
        println!("(no open tasks; create one with kan new \"title\")");
    }
    let print_task = |t: &TaskView| {
        println!(
            "{:<7} {:<12} {}  · {}",
            t.id,
            rollup_label(t.rollup),
            t.title,
            ago(snap.now_ms, t.updated_ms)
        );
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
        println!("done: {} task(s) (--all to show)", done.len());
    }
    if !snap.unassigned.is_empty() {
        if a.all {
            println!("unassigned ({}, no notifications):", snap.unassigned.len());
            for s in &snap.unassigned {
                println!("        · {}  {}", session_line(snap.now_ms, s), s.key);
            }
        } else {
            let live = snap.unassigned.iter().filter(|s| !s.ended).count();
            println!(
                "▸ unassigned: {} session(s) ({} still open; --all to expand)",
                snap.unassigned.len(),
                live
            );
        }
    }
    if snap.bad_event_lines + snap.bad_task_lines > 0 {
        println!(
            "(skipped bad lines: events {}, tasks {})",
            snap.bad_event_lines, snap.bad_task_lines
        );
    }
    Ok(())
}

fn cmd_show(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let id = a
        .rest
        .first()
        .cloned()
        .or_else(|| a.task.clone())
        .ok_or_else(|| BoardError::Invalid("missing task id".into()))?;
    let snap = ctx.snapshot()?;
    let t = snap
        .task(&id)
        .ok_or_else(|| BoardError::NotFound(format!("task {id}")))?;
    if a.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"ok": true, "task": t})).unwrap_or_default()
        );
        return Ok(());
    }
    println!("{}  {}  [{}]", t.id, t.title, rollup_label(t.rollup));
    for b in &t.bindings {
        println!("  bound branch: {} ({})", b.branch, b.repo_id);
    }
    if let Some(r) = &t.blocked_reason {
        println!("  blocked: {r}");
    }
    println!("  sessions:");
    for s in &t.sessions {
        println!("    {}", session_line(snap.now_ms, s));
        if let Some(c) = &s.resume_command {
            println!("           ↳ {c}");
        }
    }
    println!("  activity:");
    for n in &t.activity {
        let op = serde_json::to_value(n.op)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        println!(
            "    {}  {:<8} {}{}",
            ago(snap.now_ms, n.ts_ms),
            op,
            n.text.as_deref().unwrap_or(""),
            n.session
                .as_ref()
                .map(|s| format!("  ({s})"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

// ───────────── write commands ─────────────

fn cmd_new(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let title = text_arg(a, "task title")?;
    let g = if a.here {
        ctx.git.resolve(&ctx.cwd)
    } else {
        None
    };
    if a.here && g.as_ref().and_then(|g| g.branch.as_ref()).is_none() {
        return Err(BoardError::Invalid(
            "--here must be run on a git branch".into(),
        ));
    }
    let id = ctx.board.create_task(&title, "user", g.as_ref(), ctx.now)?;
    if a.json {
        println!("{}", json!({"ok": true, "task": id, "title": title}));
    } else {
        println!("created {id}: {title}");
    }
    Ok(())
}

fn cmd_claim(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let target = match (&a.new_title, a.rest.first()) {
        (Some(t), _) => ClaimTarget::New(t.clone()),
        (None, Some(id)) => ClaimTarget::Existing(id.clone()),
        (None, None) => {
            return Err(BoardError::Invalid(
                "missing task id, or --new \"title\"".into(),
            ))
        }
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
        println!(
            "{}",
            json!({"ok": true, "task": id, "session": who.key, "branch": branch})
        );
    } else {
        println!("{} claimed {id}", who.key);
        match branch {
            Some(b) if !kanban_core::git::is_default_branch(&b) => {
                println!("(future sessions on branch {b} will be assigned to {id} automatically)")
            }
            Some(b) => println!("({b} is a default branch and is not bound automatically; other sessions must claim on their own)"),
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
        println!("{} released its claim", who.key);
    }
    Ok(())
}

fn cmd_task_op(ctx: &Ctx, a: &Args, kind: TaskOpKind) -> Result<(), BoardError> {
    let text = match kind {
        TaskOpKind::Note => Some(text_arg(a, "note text")?),
        TaskOpKind::Block => Some(text_arg(a, "block reason")?),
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
            let tid = who
                .view
                .as_ref()
                .and_then(|v| v.task_id.clone())
                .ok_or_else(|| {
                    BoardError::NotFound(format!(
                        "{} has no task yet; run kan claim <task> or claim --new \"title\" first",
                        who.key
                    ))
                })?;
            (tid, Some(who.key), "agent")
        }
    };
    let id = ctx.board.task_op(
        kind,
        &task_id,
        text.as_deref(),
        session_key.as_deref(),
        by,
        ctx.now,
    )?;
    let verb = match kind {
        TaskOpKind::Note => "noted",
        TaskOpKind::Block => "marked blocked",
        TaskOpKind::Unblock => "unblocked",
        TaskOpKind::Done => "marked done",
        _ => "updated",
    };
    if a.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": kind, "session": session_key})
        );
    } else {
        println!("{id} {verb}");
    }
    Ok(())
}

fn cmd_reopen(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let id = a
        .rest
        .first()
        .cloned()
        .or_else(|| a.task.clone())
        .ok_or_else(|| BoardError::Invalid("missing task id".into()))?;
    let id = ctx
        .board
        .task_op(TaskOpKind::Reopen, &id, None, None, "user", ctx.now)?;
    if a.json {
        println!("{}", json!({"ok": true, "task": id}));
    } else {
        println!("{id} reopened");
    }
    Ok(())
}

fn cmd_whoami(ctx: &Ctx, a: &Args) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap, a.session.as_deref())?;
    let via = who.via.label();
    let task = who.view.as_ref().and_then(|v| v.task_id.clone());
    if a.json {
        println!(
            "{}",
            json!({"ok": true, "session": who.key, "via": via, "task": task, "in_log": who.view.is_some(),
                   "assignment": who.view.as_ref().map(|v| v.assignment)})
        );
    } else {
        println!("session: {} (resolved via {via})", who.key);
        println!("task: {}", task.as_deref().unwrap_or("(none, unassigned)"));
        if who.view.is_none() {
            println!(
                "note: this session is not in the event log yet (the hook may not be installed)"
            );
        }
    }
    Ok(())
}
