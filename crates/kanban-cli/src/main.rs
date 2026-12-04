//! `kan`: CLI for agents and humans.
//!
//! For agents: claim / note / block / unblock / done / release / whoami
//! For humans: list / show / new / reopen (and note / block / done with `--task`)
//! Every command accepts `--json`. Data dir: `KANBAN_HOME` or the platform default.

mod cli;

use clap::Parser;
use cli::{Cli, Command};
use kanban_core::resolve::{resolve_session, ResolvedSession, SessionEnv};
use kanban_core::{
    now_ms, BoardError, BoardSnapshot, ClaimTarget, CommandGitResolver, GitResolver, Kanban,
    SessionState, SessionView, TaskOpKind, TaskRollup, TaskStatus, TaskView,
};
use serde_json::json;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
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
    json: bool,
    session: Option<String>,
    task: Option<String>,
}

impl Ctx {
    fn snapshot(&self) -> Result<BoardSnapshot, BoardError> {
        self.board.snapshot_with(
            self.now,
            &self.git,
            &kanban_core::session::claude_transcript_shows_interrupt,
        )
    }

    fn resolve<'a>(&self, snap: &'a BoardSnapshot) -> Result<ResolvedSession<'a>, BoardError> {
        resolve_session(
            snap,
            self.session.as_deref(),
            &SessionEnv::from_process(),
            &self.cwd,
            &self.git,
        )
    }

    fn task_id<'a>(&'a self, positional: Option<&'a str>) -> Result<&'a str, BoardError> {
        positional
            .or(self.task.as_deref())
            .ok_or_else(|| BoardError::Invalid("missing task id".into()))
    }
}

fn run(cli: Cli) -> Result<(), BoardError> {
    let command = match (cli.version, cli.command) {
        (true, Some(_)) => {
            return Err(BoardError::Invalid(
                "--version and -V cannot be combined with a subcommand".into(),
            ));
        }
        (true, None) => Command::Version,
        (false, Some(command)) => command,
        (false, None) => Command::List { all: false },
    };
    if cli.all && !matches!(command, Command::List { .. }) {
        return Err(BoardError::Invalid(
            "--all and -a can only be used when listing tasks".into(),
        ));
    }
    let ctx = Ctx {
        board: Kanban::open_default(),
        git: CommandGitResolver::new(),
        cwd: std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        now: now_ms(),
        json: cli.json,
        session: cli.session,
        task: cli.task,
    };
    match command {
        Command::Version => {
            let version = env!("CARGO_PKG_VERSION");
            if ctx.json {
                println!("{}", json!({"ok": true, "version": version}));
            } else {
                println!("kan {version}");
            }
            Ok(())
        }
        Command::List { all } => cmd_list(&ctx, cli.all || all),
        Command::Show { task_id } => cmd_show(&ctx, ctx.task_id(task_id.as_deref())?),
        Command::New { title, here } => cmd_new(&ctx, &required_text(&title, "task title")?, here),
        Command::Claim { task_id, new } => {
            let target = new
                .map(ClaimTarget::New)
                .or_else(|| task_id.map(ClaimTarget::Existing))
                .ok_or_else(|| BoardError::Invalid("missing task id, or --new \"title\"".into()))?;
            cmd_claim(&ctx, target)
        }
        Command::Release => cmd_release(&ctx),
        Command::Note { text } => cmd_task_op(
            &ctx,
            TaskOpKind::Note,
            Some(&required_text(&text, "note text")?),
        ),
        Command::Block { reason } => cmd_task_op(
            &ctx,
            TaskOpKind::Block,
            Some(&required_text(&reason, "block reason")?),
        ),
        Command::Unblock => cmd_task_op(&ctx, TaskOpKind::Unblock, None),
        Command::Done => cmd_task_op(&ctx, TaskOpKind::Done, None),
        Command::Reopen { task_id } => cmd_reopen(&ctx, ctx.task_id(task_id.as_deref())?),
        Command::Whoami => cmd_whoami(&ctx),
    }
}

fn required_text(words: &[String], what: &str) -> Result<String, BoardError> {
    let text = words.join(" ");
    if text.trim().is_empty() {
        Err(BoardError::Invalid(format!("missing {what}")))
    } else {
        Ok(text)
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

fn cmd_list(ctx: &Ctx, all: bool) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    if ctx.json {
        let tasks: Vec<&TaskView> = snap
            .tasks
            .iter()
            .filter(|t| all || t.status != TaskStatus::Done)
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
    let (done, open): (Vec<_>, Vec<_>) = snap
        .tasks
        .iter()
        .partition(|t| t.status == TaskStatus::Done);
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
    if all {
        for t in &done {
            print_task(t);
        }
    } else if !done.is_empty() {
        println!("done: {} task(s) (--all to show)", done.len());
    }
    if !snap.unassigned.is_empty() {
        if all {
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

fn cmd_show(ctx: &Ctx, id: &str) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let t = snap
        .task(id)
        .ok_or_else(|| BoardError::NotFound(format!("task {id}")))?;
    if ctx.json {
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

fn cmd_new(ctx: &Ctx, title: &str, here: bool) -> Result<(), BoardError> {
    let git = if here {
        let git = ctx
            .git
            .resolve(&ctx.cwd)
            .filter(|git| git.branch.is_some())
            .ok_or_else(|| BoardError::Invalid("--here must be run on a git branch".into()))?;
        Some(git)
    } else {
        None
    };
    let id = ctx
        .board
        .create_task(title, "user", git.as_ref(), ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "task": id, "title": title}));
    } else {
        println!("created {id}: {title}");
    }
    Ok(())
}

fn cmd_claim(ctx: &Ctx, target: ClaimTarget) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap)?;
    // Bind the branch: prefer the session's own worktree, otherwise the CLI cwd
    let git = who
        .view
        .and_then(|v| v.worktree.as_deref())
        .and_then(|w| ctx.git.resolve(w))
        .or_else(|| ctx.git.resolve(&ctx.cwd));
    let id = ctx.board.claim(&who.key, target, git.as_ref(), ctx.now)?;
    let branch = git.as_ref().and_then(|g| g.branch.as_deref());
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "session": who.key, "branch": branch})
        );
    } else {
        println!("{} claimed {id}", who.key);
        match branch {
            Some(b) if !kanban_core::git::is_default_branch(b) => {
                println!("(future sessions on branch {b} will be assigned to {id} automatically)")
            }
            Some(b) => println!("({b} is a default branch and is not bound automatically; other sessions must claim on their own)"),
            None => {}
        }
    }
    Ok(())
}

fn cmd_release(ctx: &Ctx) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap)?;
    ctx.board.release(&who.key, ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "session": who.key}));
    } else {
        println!("{} released its claim", who.key);
    }
    Ok(())
}

fn cmd_task_op(ctx: &Ctx, kind: TaskOpKind, text: Option<&str>) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let (task_id, session_key, by) = match ctx.task.as_deref() {
        Some(task_id) => {
            // Issued from a human terminal; record the session if one can be resolved
            let session_key = ctx.resolve(&snap).ok().map(|who| who.key);
            let by = if session_key.is_some() {
                "agent"
            } else {
                "user"
            };
            (task_id, session_key, by)
        }
        None => {
            let who = ctx.resolve(&snap)?;
            let task_id = who.view.and_then(|v| v.task_id.as_deref()).ok_or_else(|| {
                BoardError::NotFound(format!(
                    "{} has no task yet; run kan claim <task> or claim --new \"title\" first",
                    who.key
                ))
            })?;
            (task_id, Some(who.key), "agent")
        }
    };
    let id = ctx
        .board
        .task_op(kind, task_id, text, session_key.as_deref(), by, ctx.now)?;
    let verb = match kind {
        TaskOpKind::Note => "noted",
        TaskOpKind::Block => "marked blocked",
        TaskOpKind::Unblock => "unblocked",
        TaskOpKind::Done => "marked done",
        _ => "updated",
    };
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": kind, "session": session_key})
        );
    } else {
        println!("{id} {verb}");
    }
    Ok(())
}

fn cmd_reopen(ctx: &Ctx, task_id: &str) -> Result<(), BoardError> {
    let id = ctx
        .board
        .task_op(TaskOpKind::Reopen, task_id, None, None, "user", ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "task": id}));
    } else {
        println!("{id} reopened");
    }
    Ok(())
}

fn cmd_whoami(ctx: &Ctx) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap)?;
    let via = who.via.label();
    let task = who.view.as_ref().and_then(|v| v.task_id.clone());
    if ctx.json {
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
