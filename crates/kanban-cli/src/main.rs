mod cli;
mod instructions;
mod issues;
mod picker;
mod pulls;
mod warnings;

use clap::{error::ErrorKind, CommandFactory, Parser};
use cli::{Cli, Command, HookAgent, HooksCommand, ProjectCommand};
use kanban_core::git::resolve_for_claim;
use kanban_core::health::{self, HealthOptions, HealthReport, Level};
use kanban_core::hooks::{self, Agent, HookHome, HookReport};
use kanban_core::login_shell::LoginShell;
use kanban_core::projects::{
    find_by_name, find_repository, project_of, repo_folder, ProjectCommand as Change,
};
use kanban_core::pulls::PullHolds;
use kanban_core::resolve::{find_session, resolve_session, ResolvedSession, SessionEnv};
use kanban_core::{
    ago, now_ms, uncommitted_changes, BoardError, BoardSnapshot, ClaimTarget, CommandGitResolver,
    GitInfo, IntentSource, Kanban, NextStepSource, Project, RecapPolicy, RecapSource, Repository,
    Scope, SessionState, SessionView, TaskCommand, TaskRollup, TaskStatus, TaskView, TimelineEntry,
    TimelineEntryKind, TypedKey, DAY_MS,
};
use kanban_issues::IssueError;
use serde_json::{json, Value};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.all && !matches!(cli.command, None | Some(Command::List { .. })) {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "--all and -a can only be used when listing tasks",
            )
            .exit();
    }
    // A global --task given before the subcommand escapes the subcommand's own conflict checks.
    if let (
        Some(_),
        Some(Command::Archive {
            all_done,
            done_before,
            ..
        }),
    ) = (&cli.task, &cli.command)
    {
        let bulk = if *all_done {
            Some("--all-done")
        } else {
            done_before.map(|_| "--done-before <DURATION>")
        };
        if let Some(bulk) = bulk {
            Cli::command()
                .error(
                    ErrorKind::ArgumentConflict,
                    format!("the argument '--task <TASK>' cannot be used with '{bulk}'"),
                )
                .exit();
        }
    }
    let json = cli.json;
    match run(cli) {
        Ok(code) => code,
        Err(Failure(message)) => {
            if json {
                println!("{}", json!({"ok": false, "error": message}));
            } else {
                let lines: Vec<_> = message.lines().map(terminal_line).collect();
                eprintln!("kan: {}", lines.join("\n"));
            }
            ExitCode::from(1)
        }
    }
}

struct Failure(String);

impl From<BoardError> for Failure {
    fn from(error: BoardError) -> Self {
        Self(error.to_string())
    }
}

impl From<IssueError> for Failure {
    fn from(error: IssueError) -> Self {
        Self(error.to_string())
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

    fn resolve(&self, snap: &BoardSnapshot) -> Result<ResolvedSession, BoardError> {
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

    fn project(&self, name: &str) -> Result<Project, BoardError> {
        let projects = self.board.project_store().load()?;
        find_by_name(&projects, name).cloned()
    }

    fn project_id(&self, name: &str) -> Result<String, BoardError> {
        Ok(self.project(name)?.id)
    }

    fn repository<'a>(
        &self,
        path: &Path,
        known: impl Iterator<Item = &'a str>,
    ) -> Result<String, BoardError> {
        find_repository(&Path::new(&self.cwd).join(path), known)
    }
}

fn run(cli: Cli) -> Result<ExitCode, Failure> {
    let command = cli.command.unwrap_or(Command::List {
        all: false,
        archived: false,
        project: None,
        repo: None,
    });
    match command {
        Command::Hooks { command } => return Ok(cmd_hooks(command, cli.json)?),
        Command::Instructions { command } => {
            let home = hook_home("instructions")?;
            return Ok(instructions::run(&home, command, cli.json)?);
        }
        Command::Doctor { app } => return Ok(cmd_doctor(app, cli.json)?),
        _ => {}
    }
    let ctx = Ctx {
        board: Kanban::open_default()
            .with_recaps(RecapPolicy::from_env(|name| std::env::var_os(name))),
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
            print!("{}", Cli::command().render_version());
            Ok(())
        }
        Command::List {
            all,
            archived,
            project,
            repo,
        } => {
            let snap = ctx.snapshot()?;
            let scope = match (project, repo) {
                (Some(name), _) => Scope::Project(ctx.project_id(&name)?),
                (None, Some(path)) => {
                    let known = snap.repositories();
                    let known = known.iter().map(|repo| repo.id.as_str());
                    Scope::Repository(ctx.repository(&path, known)?)
                }
                (None, None) => Scope::All,
            };
            cmd_list(&ctx, &snap.scoped(&scope), cli.all || all, archived);
            Ok(())
        }
        Command::Show { task_id } => cmd_show(&ctx, ctx.task_id(task_id.as_deref())?),
        Command::Handoff { task_id } => cmd_handoff(&ctx, ctx.task_id(task_id.as_deref())?),
        Command::New {
            title,
            here,
            project,
        } => cmd_new(
            &ctx,
            &required_text(&title, "task title")?,
            here,
            project.as_deref(),
        ),
        Command::Project { command } => cmd_project(&ctx, command.unwrap_or(ProjectCommand::List)),
        Command::Claim { task_id, new } => {
            let typed = task_id.map(|typed| TypedKey::parse(&typed)).transpose()?;
            let target = match (new, typed) {
                (Some(title), _) => ClaimTarget::New(title),
                (None, Some(TypedKey::Task(id))) => ClaimTarget::Existing(id),
                (None, Some(issue)) => {
                    return issues::claim(&ctx, issue).map(|()| ExitCode::SUCCESS)
                }
                (None, None) => {
                    let message = "missing task id, or --new \"title\"";
                    return Err(BoardError::Invalid(message.into()).into());
                }
            };
            cmd_claim(&ctx, target)
        }
        Command::Link { issue } => {
            return issues::link(&ctx, issue.as_deref()).map(|()| ExitCode::SUCCESS)
        }
        Command::Unlink => return issues::unlink(&ctx).map(|()| ExitCode::SUCCESS),
        Command::Release => cmd_release(&ctx),
        Command::Note { text } => {
            cmd_task_op(&ctx, TaskCommand::Note(&required_text(&text, "note text")?))
        }
        Command::Block { reason } => cmd_task_op(
            &ctx,
            TaskCommand::Block(&required_text(&reason, "block reason")?),
        ),
        Command::Unblock => cmd_task_op(&ctx, TaskCommand::Unblock),
        Command::Done => cmd_done(&ctx),
        Command::Reopen { task_id } => {
            cmd_task_op_as_user(&ctx, TaskCommand::Reopen, task_id.as_deref())
        }
        Command::Archive { all_done: true, .. } => cmd_archive_done(&ctx, None),
        Command::Archive {
            done_before: Some(days),
            ..
        } => cmd_archive_done(&ctx, Some(days)),
        Command::Archive { task_id, .. } => {
            cmd_task_op_as_user(&ctx, TaskCommand::Archive, task_id.as_deref())
        }
        Command::Unarchive { task_id } => {
            cmd_task_op_as_user(&ctx, TaskCommand::Unarchive, task_id.as_deref())
        }
        Command::Dismiss { ended: true, .. } => cmd_dismiss_ended(&ctx),
        Command::Dismiss { sessions, .. } => cmd_dismiss(&ctx, &sessions),
        Command::Undismiss { sessions } => cmd_undismiss(&ctx, &sessions),
        Command::Intent { text, clear } => {
            let text = edit_text(&text, clear, "intent text")?;
            cmd_edit(&ctx, "intent", TaskCommand::Intent(&text), text.is_empty())
        }
        Command::Next { text, clear } => {
            let text = edit_text(&text, clear, "next step text")?;
            cmd_edit(
                &ctx,
                "next step",
                TaskCommand::NextStep(&text),
                text.is_empty(),
            )
        }
        Command::Pin { task_id } => {
            cmd_user_only_task_op(&ctx, TaskCommand::Pin, task_id.as_deref())
        }
        Command::Unpin { task_id } => {
            cmd_user_only_task_op(&ctx, TaskCommand::Unpin, task_id.as_deref())
        }
        Command::Snooze {
            task_id,
            duration_ms,
        } => {
            let duration_ms = duration_ms.ok_or_else(|| {
                BoardError::Invalid("missing --for <DURATION>, such as --for 2h".into())
            })?;
            let until_ms = ctx.now.saturating_add(duration_ms);
            cmd_user_only_task_op(&ctx, TaskCommand::Snooze { until_ms }, task_id.as_deref())
        }
        Command::Unsnooze { task_id } => {
            cmd_user_only_task_op(&ctx, TaskCommand::Unsnooze, task_id.as_deref())
        }
        Command::Whoami => cmd_whoami(&ctx),
        Command::Hooks { .. } | Command::Instructions { .. } | Command::Doctor { .. } => {
            unreachable!()
        }
    }
    .map(|()| ExitCode::SUCCESS)
    .map_err(Failure::from)
}

fn hook_home(command: &str) -> Result<HookHome, BoardError> {
    HookHome::from_env(|name| std::env::var_os(name)).ok_or_else(|| {
        BoardError::Invalid(format!("HOME must be an absolute path for kan {command}"))
    })
}

fn cmd_doctor(app: Option<PathBuf>, json: bool) -> Result<ExitCode, BoardError> {
    let home = hook_home("doctor")?;
    let reference = app_tools(app, &home.home)?;
    let board = Kanban::open_default();
    // Resolving the sessions runs their Git lookups, whose permission failures the report shows. A log or transcript
    // that is not a regular file could block the read.
    let logs_are_files = [
        kanban_core::paths::EVENTS_FILE,
        kanban_core::paths::EVENTS_ROTATED_FILE,
        kanban_core::paths::TASKS_FILE,
    ]
    .iter()
    .all(|name| {
        std::fs::metadata(board.dir().join(name)).map_or(true, |metadata| metadata.is_file())
    });
    if logs_are_files {
        let _ = board.snapshot_with(now_ms(), &CommandGitResolver::new(), &|_| false);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let report = health::report(&HealthOptions {
        hook_home: &home,
        data_dir: board.dir(),
        reference_tools: reference.as_deref(),
        path: Some((&path, "this shell")),
        reader: "your terminal",
        git_access: &kanban_core::git::access_failures(),
    });
    let ok = report.warnings() == 0;
    if json {
        let fields = serde_json::to_value(&report).map_err(|error| {
            BoardError::Invalid(format!(
                "the health report could not be written as JSON: {error}"
            ))
        })?;
        let mut result = json!({"ok": ok});
        if let (Some(result), Value::Object(fields)) = (result.as_object_mut(), fields) {
            result.extend(fields);
        }
        println!("{result}");
    } else {
        print_health(&report, now_ms());
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn app_tools(app: Option<PathBuf>, home: &Path) -> Result<Option<PathBuf>, BoardError> {
    if let Some(app) = app {
        let app = std::path::absolute(&app).unwrap_or(app);
        return bundled_tools(&app).map(Some).ok_or_else(|| {
            BoardError::Invalid(format!(
                "{} is not an app bundle with kan in Contents/Helpers",
                app.display()
            ))
        });
    }
    let running_from = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.parent()?.to_path_buf()));
    Ok(running_from
        .into_iter()
        .chain(
            [PathBuf::from("/Applications"), home.join("Applications")]
                .map(|dir| dir.join("Kanban.app")),
        )
        .find_map(|app| bundled_tools(&app)))
}

fn bundled_tools(app: &Path) -> Option<PathBuf> {
    let helpers = app.join("Contents/Helpers");
    (app.extension().is_some_and(|ext| ext == "app")
        && app.join("Contents/Info.plist").is_file()
        && helpers.join("kan").is_file())
    .then_some(helpers)
}

fn print_health(report: &HealthReport, now: u64) {
    let row = |label: &str, value: String| println!("{label:<12} {value}");
    row("Data", report.data_dir.display().to_string());
    if report.data_dir_exists {
        let logs: Vec<String> = report
            .log_files
            .iter()
            .map(|file| match file.bytes {
                Some(bytes) => format!("{} {}", file.name, byte_size(bytes)),
                None => format!("{} none", file.name),
            })
            .collect();
        row("Logs", logs.join(" · "));
        row(
            "Archives",
            format!(
                "{} · {} total",
                report.archive_count,
                byte_size(report.archive_bytes)
            ),
        );
    }
    for agent in &report.agents {
        let name = agent.agent.display_name();
        let last = match agent.last_event_ms {
            Some(ts) => format!("last event {}", ago(now, ts)),
            None => "no events".into(),
        };
        row(
            name,
            format!(
                "{} · {last} · {}",
                agent.hook_state.as_str().replace('_', " "),
                agent.config_path.display()
            ),
        );
    }
    for tool in &report.tools {
        let state = if !tool.present {
            "missing"
        } else if !tool.executable {
            "not executable"
        } else {
            match tool.matches_app {
                Some(true) => "matches the app",
                Some(false) => "differs from the app",
                None => "installed",
            }
        };
        row(tool.name, format!("{state} · {}", tool.path.display()));
    }
    if let Some(app) = &report.reference_tools {
        row("App copy", app.display().to_string());
    }
    if let Some(path) = &report.path {
        let first = path
            .kan
            .as_ref()
            .map(|kan| format!("first kan: {}", kan.display()))
            .unwrap_or_else(|| "no kan on PATH".into());
        let state = if path.bin_on_path {
            "includes ~/.kanban/bin"
        } else {
            "lacks ~/.kanban/bin"
        };
        row("PATH", format!("{state} ({}) · {first}", path.source));
    }
    if !report.findings.is_empty() {
        println!();
    }
    for finding in &report.findings {
        let mark = match finding.level {
            Level::Warning => "!",
            Level::Info => "-",
        };
        println!("{mark} {}", finding.message);
    }
    println!();
    match report.warnings() {
        0 => println!("No problems found."),
        1 => println!("1 problem found."),
        n => println!("{n} problems found."),
    }
}

fn byte_size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn prompt_for_agents(
    home: &HookHome,
    json: bool,
    dry_run: bool,
) -> Result<Option<Vec<Agent>>, BoardError> {
    if json || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(None);
    }
    let choices = picker::offer(Agent::ALL.map(|agent| hooks::status(home, agent)));
    if choices.is_empty() {
        return Ok(None);
    }
    let action = if dry_run { "preview" } else { "install" };
    picker::pick(choices, action, io::stdin().lock(), io::stdout().lock())
        .map(Some)
        .map_err(|source| BoardError::Io {
            path: "terminal".into(),
            source,
        })
}

fn cmd_hooks(command: HooksCommand, json: bool) -> Result<ExitCode, BoardError> {
    let home = hook_home("hooks")?;
    let (command, usage) = match command {
        HooksCommand::Install { agents, dry_run } if agents.is_empty() => {
            match prompt_for_agents(&home, json, dry_run)? {
                None => (
                    HooksCommand::Status,
                    Some("kan hooks install --agent <claude|codex> [--agent <claude|codex>] [--dry-run] [--json]"),
                ),
                Some(agents) if agents.is_empty() => {
                    eprintln!("No agents selected; nothing changed.");
                    return Ok(ExitCode::SUCCESS);
                }
                Some(agents) => (
                    HooksCommand::Install {
                        agents: agents.into_iter().map(HookAgent::from).collect(),
                        dry_run,
                    },
                    None,
                ),
            }
        }
        command => (command, None),
    };
    let timestamp = now_ms();
    let preview = matches!(&command, HooksCommand::Install { dry_run: true, .. });
    let uninstall_all = matches!(&command, HooksCommand::Uninstall { all: true, .. });
    let mut instruction_reports = Vec::new();
    let reports: Vec<HookReport> = match command {
        HooksCommand::Status => Agent::ALL
            .into_iter()
            .map(|agent| hooks::status(&home, agent))
            .collect(),
        HooksCommand::Install { agents, dry_run } => agents
            .into_iter()
            .map(|agent| {
                if dry_run {
                    hooks::plan_install(&home, agent.into(), timestamp)
                } else {
                    hooks::install(&home, agent.into(), timestamp)
                }
            })
            .collect(),
        HooksCommand::Uninstall { all: true, .. } => {
            let login_shell = LoginShell {
                override_path: std::env::var_os("KANBAN_LOGIN_SHELL").map(PathBuf::from),
                timeout: Duration::from_secs(10),
            };
            let removed = hooks::uninstall_all(&home, &login_shell, timestamp)?;
            instruction_reports = removed.instructions;
            removed.hooks
        }
        HooksCommand::Uninstall { agents, .. } => agents
            .into_iter()
            .map(|agent| hooks::uninstall(&home, agent.into(), timestamp))
            .collect(),
    };
    let ok = reports.iter().all(|report| report.error.is_none())
        && instruction_reports
            .iter()
            .all(|report| report.error.is_none());
    let changed = reports.iter().any(|report| report.changed)
        || instruction_reports.iter().any(|report| report.changed);
    let found = !reports.is_empty() || !instruction_reports.is_empty();
    if json {
        let agents: Vec<_> = reports.iter().map(hook_report_json).collect();
        let mut result = json!({"ok": ok, "agents": agents});
        if let Some(usage) = usage {
            result["usage"] = json!(usage);
        }
        if !instruction_reports.is_empty() {
            result["instructions"] = instruction_reports
                .iter()
                .map(instructions::to_json)
                .collect();
        }
        println!("{result}");
    } else {
        for report in &reports {
            print_hook_report(report, preview);
        }
        if let Some(usage) = usage {
            println!("Usage: {usage}");
        }
        for report in &instruction_reports {
            instructions::print(report, false);
        }
        if uninstall_all && !found {
            println!("No Kanban hooks found; nothing changed.");
        } else if uninstall_all && !ok && !changed {
            println!("Nothing changed. Fix the errors above, then run this again.");
        }
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn hook_report_json(report: &HookReport) -> Value {
    json!({
        "agent": report.agent,
        "file_path": report.file_path.to_string_lossy(),
        "state": report.state,
        "events_to_add": report.events_to_add,
        "events_to_fix": report.events_to_fix,
        "kept_count": report.kept_count,
        "backup_path": report.backup_path.as_deref().map(|path| path.to_string_lossy()),
        "json_fragment": report.json_fragment,
        "changed": report.changed,
        "error": report.error,
    })
}

fn print_hook_report(report: &HookReport, preview: bool) {
    println!(
        "{} {}  {}",
        report.agent.as_str(),
        report.state.as_str(),
        report.file_path.display()
    );
    if preview && !report.events_to_add.is_empty() {
        let updates = report
            .events_to_add
            .iter()
            .filter(|event| !report.events_to_fix.contains(event))
            .map(String::as_str)
            .collect::<Vec<_>>();
        if !updates.is_empty() {
            println!("  update {}", updates.join(", "));
        }
    }
    if !report.events_to_fix.is_empty() {
        let label = if report.changed {
            "fixed timing"
        } else {
            "fix timing"
        };
        println!("  {label} {}", report.events_to_fix.join(", "));
    }
    if preview && !report.events_to_add.is_empty() {
        println!("  keep {} existing handler(s)", report.kept_count);
    }
    if let Some(backup) = &report.backup_path {
        let label = if preview {
            "would back up to"
        } else {
            "backup"
        };
        println!("  {label} {}", backup.display());
    }
    if let Some(error) = &report.error {
        println!("  error {error}");
    }
}

fn required<T>(operand: Option<T>, what: &str) -> Result<T, BoardError> {
    operand.ok_or_else(|| BoardError::Invalid(format!("missing {what}")))
}

fn required_text(words: &[String], what: &str) -> Result<String, BoardError> {
    let text = words.join(" ");
    if text.trim().is_empty() {
        Err(BoardError::Invalid(format!("missing {what}")))
    } else {
        Ok(text)
    }
}

fn edit_text(words: &[String], clear: bool, what: &str) -> Result<String, BoardError> {
    if clear || (!words.is_empty() && words.join(" ").trim().is_empty()) {
        Ok(String::new())
    } else {
        required_text(words, what)
    }
}

fn time_left(now: u64, until: u64) -> String {
    let minutes = until.saturating_sub(now).div_ceil(60_000);
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h", (minutes + 30) / 60),
        _ => format!("{}d", (minutes + 720) / 1440),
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

fn timeline_label(entry: &TimelineEntry) -> &'static str {
    match entry.kind {
        TimelineEntryKind::Created => "created",
        TimelineEntryKind::Claimed => "claimed",
        TimelineEntryKind::Released => "released",
        TimelineEntryKind::Note => "note",
        TimelineEntryKind::Blocked => "blocked",
        TimelineEntryKind::Unblocked => "unblocked",
        TimelineEntryKind::Done => "done",
        TimelineEntryKind::Reopened => "reopened",
        TimelineEntryKind::Archived => "archived",
        TimelineEntryKind::Unarchived => "unarchived",
        TimelineEntryKind::IntentEdited if entry.text.is_some() => "intent set",
        TimelineEntryKind::IntentEdited => "intent cleared",
        TimelineEntryKind::NextStepEdited if entry.text.is_some() => "next step set",
        TimelineEntryKind::NextStepEdited => "next step cleared",
        TimelineEntryKind::IssueLinked => "linked",
        TimelineEntryKind::IssueUnlinked => "unlinked",
        TimelineEntryKind::SessionStarted => "session started",
        TimelineEntryKind::SessionWorking => "working",
        TimelineEntryKind::SessionNeedsInput => "needs input",
        TimelineEntryKind::SessionIdle => "idle",
        TimelineEntryKind::SessionEnded => "session ended",
        TimelineEntryKind::LastActivity => "last activity",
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

fn task_status_label(task: &TaskView) -> &'static str {
    if task.archived_ms.is_some() {
        "▫ archived"
    } else {
        rollup_label(task.rollup)
    }
}

fn attention_marks(now: u64, task: &TaskView) -> String {
    let pinned = task.pinned.then(|| " · pinned".to_owned());
    let snoozed = task
        .snoozed_until_ms
        .map(|until| format!(" · snoozed, ends in {}", time_left(now, until)));
    [pinned, snoozed].into_iter().flatten().collect()
}

fn cmd_list(ctx: &Ctx, snap: &BoardSnapshot, all: bool, archived: bool) {
    let task_list = if archived {
        &snap.archived_tasks
    } else {
        &snap.tasks
    };
    if ctx.json {
        let tasks: Vec<&TaskView> = task_list
            .iter()
            .filter(|t| archived || all || t.status != TaskStatus::Done)
            .collect();
        let v = json!({
            "ok": true,
            "now_ms": snap.now_ms,
            "tasks": tasks,
            "unassigned": if archived { &[][..] } else { &snap.unassigned },
            "dismissed": if archived { &[][..] } else { &snap.dismissed },
            "projects": snap.projects,
            "notifications": if archived { Vec::new() } else { snap.notifications() },
            "bad_event_lines": snap.bad_event_lines,
            "bad_task_lines": snap.bad_task_lines,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return;
    }
    let print_task = |t: &TaskView| {
        println!(
            "{:<7} {:<12} {}  · {}{}",
            t.id,
            task_status_label(t),
            t.title,
            ago(snap.now_ms, t.updated_ms),
            attention_marks(snap.now_ms, t)
        );
        if let Some(issue) = &t.issue {
            issues::print_in_list(issue);
        }
        pulls::print_in_list(&t.pulls);
        warnings::print_in_list(&t.warnings);
        if let Some(r) = &t.blocked_reason {
            println!("        ⛔ {r}");
        }
        for s in &t.sessions {
            println!("        └ {}", session_line(snap.now_ms, s));
        }
    };
    if archived {
        if task_list.is_empty() {
            println!("(no archived tasks)");
        }
        for t in task_list {
            print_task(t);
        }
    } else {
        let (done, open): (Vec<_>, Vec<_>) =
            task_list.iter().partition(|t| t.status == TaskStatus::Done);
        if open.is_empty() {
            println!("(no open tasks; create one with kan new \"title\")");
        }
        for t in open {
            print_task(t);
        }
        if all {
            for t in done {
                print_task(t);
            }
        } else if !done.is_empty() {
            println!("done: {} task(s) (--all to show)", done.len());
        }
    }
    if !archived && all {
        if !snap.unassigned.is_empty() {
            println!("unassigned ({}, no notifications):", snap.unassigned.len());
        }
        for s in &snap.unassigned {
            println!("        · {}  {}", session_line(snap.now_ms, s), s.key);
        }
        if !snap.dismissed.is_empty() {
            println!("dismissed ({}):", snap.dismissed.len());
        }
        for s in &snap.dismissed {
            println!("        · {}  {}", session_line(snap.now_ms, s), s.key);
        }
    } else if !archived && snap.unassigned.len() + snap.dismissed.len() > 0 {
        let live = snap.unassigned.iter().filter(|s| !s.ended).count();
        let dismissed = match snap.dismissed.len() {
            0 => String::new(),
            count => format!(" · {count} dismissed"),
        };
        println!(
            "▸ unassigned: {} session(s) ({} still open; --all to expand){dismissed}",
            snap.unassigned.len(),
            live
        );
    }
    if snap.bad_event_lines + snap.bad_task_lines > 0 {
        println!(
            "(skipped bad lines: events {}, tasks {})",
            snap.bad_event_lines, snap.bad_task_lines
        );
    }
}

fn cmd_show(ctx: &Ctx, id: &str) -> Result<(), BoardError> {
    let detail = ctx.board.task_detail(id, ctx.now)?;
    let t = &detail.task;
    if ctx.json {
        let v = json!({
            "ok": true,
            "task": t,
            "resume": detail.resume,
            "timeline": detail.timeline,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return Ok(());
    }
    let now = detail.now_ms;
    println!(
        "{}  {}  [{}]{}",
        t.id,
        t.title,
        task_status_label(t),
        attention_marks(now, t)
    );
    if let Some(issue) = &t.issue {
        issues::print_in_detail(issue, now);
    }
    if !t.pulls.is_empty() {
        // Settings › Issues & Pull Requests says why the file cannot be read.
        let servers = ctx.board.issue_servers().load().unwrap_or_default();
        let copies = ctx.board.pull_copies().load();
        pulls::print_in_detail(&t.pulls, &copies, &servers, now);
    }
    warnings::print_in_detail(&t.warnings, now);
    let resume = &detail.resume;
    if let Some(next) = &resume.next_step {
        let source = match next.source {
            NextStepSource::SessionTurn => {
                format!("{}'s last turn", next.agent.as_deref().unwrap_or("session"))
            }
            NextStepSource::LatestNote => "latest note".to_owned(),
            NextStepSource::Edited => "edited".to_owned(),
        };
        println!(
            "  next: {}  ({source}, {})",
            next.text,
            ago(now, next.ts_ms)
        );
    }
    if let Some(intent) = &resume.intent {
        match intent.source {
            IntentSource::FirstPrompt => println!("  intent: {}", intent.text),
            IntentSource::Edited => println!(
                "  intent: {}  (edited, {})",
                intent.text,
                ago(now, intent.ts_ms)
            ),
        }
    }
    if let Some(recap) = &resume.recap {
        let source = match recap.source {
            RecapSource::ClaudeRecap => "Claude recap",
            RecapSource::CodexThreadTitle => "Codex thread title",
        };
        let age = recap
            .ts_ms
            .map(|ts_ms| format!(", {}", ago(now, ts_ms)))
            .unwrap_or_default();
        println!("  recap: {}  ({source}{age})", terminal_line(&recap.text));
    }
    if let Some(branch) = &resume.branch {
        println!("  branch: {branch}");
    }
    if let Some(worktree) = &resume.worktree {
        println!("  worktree: {worktree}");
    }
    for b in &t.bindings {
        println!("  bound branch: {} ({})", b.branch, b.repo_id);
    }
    if let Some(r) = &t.blocked_reason {
        println!("  blocked: {r}");
    }
    println!("  sessions:");
    for s in &resume.sessions {
        println!("    {}", session_line(now, s));
        if let Some(c) = &s.resume_command {
            println!("           ↳ {c}");
        }
    }
    println!("  timeline:");
    for entry in &detail.timeline {
        let kind = timeline_label(entry);
        let actor = entry
            .agent
            .as_deref()
            .or(entry.session_key.as_deref())
            .map(|name| format!("  ({name})"))
            .unwrap_or_default();
        let text = entry
            .text
            .as_deref()
            .map(|text| format!("  {}", text.replace(['\r', '\n'], " ")))
            .unwrap_or_default();
        println!("    {}  {kind}{text}{actor}", ago(now, entry.ts_ms));
    }
    Ok(())
}

fn cmd_handoff(ctx: &Ctx, id: &str) -> Result<(), BoardError> {
    let detail = ctx.board.task_detail(id, ctx.now)?;
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": detail.task.id, "handoff": detail.handoff})
        );
    } else {
        println!("{}", detail.handoff);
    }
    Ok(())
}

/// A control character in an agent's files could drive the terminal.
fn terminal_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\r' | '\n' => line.push(' '),
            c if c.is_control() => line.extend(c.escape_default()),
            c => line.push(c),
        }
    }
    line
}

fn cmd_new(ctx: &Ctx, title: &str, here: bool, project: Option<&str>) -> Result<(), BoardError> {
    let project = project.map(|name| ctx.project(name)).transpose()?;
    let git = if here {
        let git = resolve_for_claim(&ctx.cwd)?
            .filter(|git| git.branch.is_some())
            .ok_or_else(|| BoardError::Invalid("--here must be run on a git branch".into()))?;
        Some(git)
    } else {
        None
    };
    let project_id = project.as_ref().map(|p| p.id.as_str());
    let id = ctx
        .board
        .create_task(title, "user", git.as_ref(), project_id, ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "task": id, "title": title}));
    } else if let Some(project) = project {
        println!("created {id} in {}: {title}", project.name);
    } else {
        println!("created {id}: {title}");
    }
    Ok(())
}

fn cmd_project(ctx: &Ctx, command: ProjectCommand) -> Result<(), BoardError> {
    let change = |change| ctx.board.change_project(change, ctx.now);
    let (project, repository, message) = match command {
        ProjectCommand::List => return cmd_project_list(ctx),
        ProjectCommand::Create { name } => {
            let name = required(name, "project name")?;
            let project = change(Change::Create { name: &name })?;
            let message = format!("created project {}", project.name);
            (project, None, message)
        }
        ProjectCommand::Rename { name, new_name } => {
            let name = required(name, "project name")?;
            let new_name = required(new_name, "new project name")?;
            let old = ctx.project(&name)?;
            let project = change(Change::Rename {
                id: &old.id,
                name: &new_name,
            })?;
            let message = format!("renamed {} to {}", old.name, project.name);
            (project, None, message)
        }
        ProjectCommand::Delete { name } => {
            let project = change(Change::Delete {
                id: &ctx.project_id(&required(name, "project name")?)?,
            })?;
            let message = format!("deleted project {}", project.name);
            (project, None, message)
        }
        ProjectCommand::Star { ref name } | ProjectCommand::Unstar { ref name } => {
            let name = required(name.as_deref(), "project name")?;
            let favorite = matches!(command, ProjectCommand::Star { .. });
            let project = change(Change::SetFavorite {
                id: &ctx.project_id(name)?,
                favorite,
            })?;
            let verb = if favorite { "starred" } else { "unstarred" };
            let message = format!("{verb} {}", project.name);
            (project, None, message)
        }
        ProjectCommand::AddRepo { name, path } => {
            let (name, path) = (
                required(name, "project name")?,
                required(path, "folder path")?,
            );
            let projects = ctx.board.project_store().load()?;
            let id = find_by_name(&projects, &name)?.id.clone();
            let repo_id = ctx.repository(&path, std::iter::empty())?;
            let project = change(Change::AddRepository {
                id: &id,
                repo_id: &repo_id,
            })?;
            let folder = repo_folder(&repo_id).display().to_string();
            let message = match project_of(&projects, &repo_id) {
                Some(old) if old.id == id => format!("{folder} is already in {}", project.name),
                Some(old) => format!("moved {folder} from {} to {}", old.name, project.name),
                None => format!("added {folder} to {}", project.name),
            };
            (project, Some(repo_id), message)
        }
        ProjectCommand::RemoveRepo { name, path } => {
            let (name, path) = (
                required(name, "project name")?,
                required(path, "folder path")?,
            );
            let old = ctx.project(&name)?;
            let repo_id = ctx.repository(&path, old.repo_ids.iter().map(String::as_str))?;
            let project = change(Change::RemoveRepository {
                id: &old.id,
                repo_id: &repo_id,
            })?;
            let folder = repo_folder(&repo_id).display().to_string();
            let message = if old.repo_ids.contains(&repo_id) {
                format!("removed {folder} from {}", project.name)
            } else {
                format!("{folder} was not in {}", project.name)
            };
            (project, Some(repo_id), message)
        }
    };
    if ctx.json {
        let mut result = json!({"ok": true, "project": project});
        if let Some(repository) = repository {
            result["repository"] = json!(repository);
        }
        println!("{result}");
    } else {
        println!("{message}");
    }
    Ok(())
}

fn cmd_project_list(ctx: &Ctx) -> Result<(), BoardError> {
    // The board reads a projects file it cannot read as empty, so read it here to report the problem.
    ctx.board.project_store().load()?;
    let snap = ctx.snapshot()?;
    let repositories = snap.repositories();
    if ctx.json {
        let result = json!({"ok": true, "projects": snap.projects, "repositories": repositories});
        println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_default()
        );
        return Ok(());
    }
    if snap.projects.is_empty() && repositories.is_empty() {
        println!("(no projects; create one with kan project create NAME)");
        return Ok(());
    }
    let width = repositories
        .iter()
        .map(|r| r.name.chars().count())
        .max()
        .unwrap_or(0);
    let print_repos = |listed: Vec<&Repository>| {
        if listed.is_empty() {
            println!("    (no repositories)");
        }
        for repo in listed {
            println!("    {:<width$}  {}", repo.name, repo.folder);
        }
    };
    let repository = |id: &String| repositories.iter().find(|r| &r.id == id);
    for project in &snap.projects {
        let star = if project.favorite { "★" } else { " " };
        println!("{star} {}", project.name);
        print_repos(project.repo_ids.iter().filter_map(repository).collect());
    }
    let loose: Vec<_> = repositories
        .iter()
        .filter(|r| r.project_id.is_none())
        .collect();
    if !loose.is_empty() {
        println!("Not in a project");
        print_repos(loose);
    }
    Ok(())
}

fn git_for_claim(ctx: &Ctx, view: Option<&SessionView>) -> Result<Option<GitInfo>, BoardError> {
    if let Some(view) = view {
        if let Some(git) = view.git_info() {
            return Ok(Some(git));
        }
        // The board gives such a session no branch, whatever Git says.
        let has_no_branch = view.ended || view.state == SessionState::Stale;
        if has_no_branch && ctx.git.is_unanswered(&view.cwd) {
            return Ok(None);
        }
        if let Some(mut git) = resolve_for_claim(&view.cwd)? {
            git.branch.take_if(|_| has_no_branch);
            return Ok(Some(git));
        }
    }
    resolve_for_claim(&ctx.cwd)
}

fn cmd_claim(ctx: &Ctx, target: ClaimTarget) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap)?;
    let git = git_for_claim(ctx, who.view.as_ref())?;
    let id = ctx.board.claim(&who.key, target, git.as_ref(), ctx.now)?;
    let branch = git.as_ref().and_then(|g| g.branch.as_deref());
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "session": who.key, "branch": branch})
        );
    } else {
        println!("{} claimed {id}", who.key);
        print_branch_rule(&id, branch);
    }
    Ok(())
}

fn print_branch_rule(id: &str, branch: Option<&str>) {
    match branch {
        Some(b) if !kanban_core::git::is_default_branch(b) => {
            println!("(future sessions on branch {b} will be assigned to {id} automatically)")
        }
        Some(b) => println!("({b} is a default branch and is not bound automatically; other sessions must claim on their own)"),
        None => {}
    }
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

struct OpTarget {
    task_id: String,
    session_key: Option<String>,
    by: &'static str,
}

fn op_target(ctx: &Ctx, snap: &BoardSnapshot) -> Result<OpTarget, BoardError> {
    Ok(match &ctx.task {
        Some(task_id) => {
            let session_key = ctx.resolve(snap).ok().map(|who| who.key);
            let by = if session_key.is_some() {
                "agent"
            } else {
                "user"
            };
            OpTarget {
                task_id: task_id.clone(),
                session_key,
                by,
            }
        }
        None => {
            let who = ctx.resolve(snap)?;
            let task_id = who.view.and_then(|v| v.task_id).ok_or_else(|| {
                BoardError::NotFound(format!(
                    "{} has no task yet; run kan claim <task> or claim --new \"title\" first",
                    who.key
                ))
            })?;
            OpTarget {
                task_id,
                session_key: Some(who.key),
                by: "agent",
            }
        }
    })
}

fn cmd_task_op(ctx: &Ctx, command: TaskCommand<'_>) -> Result<(), BoardError> {
    let OpTarget {
        task_id,
        session_key,
        by,
    } = op_target(ctx, &ctx.snapshot()?)?;
    let id = ctx
        .board
        .task_op(command, &task_id, session_key.as_deref(), by, ctx.now)?;
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": command.kind(), "session": session_key})
        );
    } else {
        println!("{id} {}", task_op_verb(command));
    }
    Ok(())
}

/// Done at once, also with changes that are not committed, which the op records and stderr lists.
fn cmd_done(ctx: &Ctx) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let OpTarget {
        task_id,
        session_key,
        by,
    } = op_target(ctx, &snap)?;
    let found = snap
        .task(&task_id)
        .map(|task| uncommitted_changes(task, &ctx.git))
        .unwrap_or_default();
    let command = TaskCommand::Done(&found);
    let id = ctx
        .board
        .task_op(command, &task_id, session_key.as_deref(), by, ctx.now)?;
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": command.kind(), "session": session_key, "uncommitted": found})
        );
    } else {
        println!("{id} {}", task_op_verb(command));
    }
    warnings::print_uncommitted(&id, &found);
    Ok(())
}

fn task_op_verb(command: TaskCommand<'_>) -> &'static str {
    match command {
        TaskCommand::Note(_) => "noted",
        TaskCommand::Block(_) => "marked blocked",
        TaskCommand::Unblock => "unblocked",
        TaskCommand::Done(_) => "marked done",
        TaskCommand::Reopen => "reopened",
        TaskCommand::Archive => "archived",
        TaskCommand::Unarchive => "unarchived",
        TaskCommand::Intent(_) => "intent edited",
        TaskCommand::NextStep(_) => "next step edited",
        TaskCommand::Pin => "pinned",
        TaskCommand::Unpin => "unpinned",
        TaskCommand::Snooze { .. } => "snoozed",
        TaskCommand::Unsnooze => "no longer snoozed",
        TaskCommand::Link(_) | TaskCommand::LinkSuggested(_) => "linked",
        TaskCommand::Unlink => "unlinked",
        TaskCommand::Decline(_) => "no longer asked about the issue",
        TaskCommand::AddPull(_) => "has the pull request",
        TaskCommand::DeclinePull(_) => "no longer shows the pull request",
    }
}

fn in_agent_shell() -> bool {
    let env = SessionEnv::from_process();
    env.claude_session_id.is_some() || env.codex_session_id.is_some()
}

fn cmd_edit(
    ctx: &Ctx,
    field: &str,
    command: TaskCommand<'_>,
    cleared: bool,
) -> Result<(), BoardError> {
    if in_agent_shell() {
        return Err(BoardError::Invalid(
            "intent and next step are yours to edit; run kan from your own terminal. Agents write NEXT: lines or kan note".into(),
        ));
    }
    let task_id = ctx.task.as_deref().ok_or_else(|| {
        BoardError::Invalid(
            "missing --task <TASK>; intent and next step edits name the task".into(),
        )
    })?;
    let id = ctx.board.task_op(command, task_id, None, "user", ctx.now)?;
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": command.kind(), "cleared": cleared})
        );
    } else if cleared {
        println!("{id} {field} cleared");
    } else {
        println!("{id} {field} set");
    }
    Ok(())
}

fn cmd_user_only_task_op(
    ctx: &Ctx,
    command: TaskCommand<'_>,
    task_id: Option<&str>,
) -> Result<(), BoardError> {
    if in_agent_shell() {
        return Err(BoardError::Invalid(
            "pins and snoozes are yours to set; run kan from your own terminal".into(),
        ));
    }
    cmd_task_op_as_user(ctx, command, task_id)
}

fn cmd_task_op_as_user(
    ctx: &Ctx,
    command: TaskCommand<'_>,
    task_id: Option<&str>,
) -> Result<(), BoardError> {
    let id = ctx
        .board
        .task_op(command, ctx.task_id(task_id)?, None, "user", ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "task": id}));
    } else {
        println!("{id} {}", task_op_verb(command));
    }
    Ok(())
}

fn cmd_archive_done(ctx: &Ctx, older_than_days: Option<u64>) -> Result<(), BoardError> {
    let count = match older_than_days {
        None => ctx.board.archive_all_done(ctx.now, None, None)?,
        Some(days) => {
            let cutoff = ctx.now.saturating_sub(days.saturating_mul(DAY_MS));
            let pulls = pull_holds(ctx)?;
            ctx.board
                .archive_done_before(|| Some(cutoff), &pulls, "user", ctx.now)?
        }
    };
    if ctx.json {
        println!("{}", json!({"ok": true, "archived": count}));
    } else {
        let unit = if count == 1 { "task" } else { "tasks" };
        println!("Archived {count} done {unit}.");
    }
    Ok(())
}

/// The app reads the same settings and board for its automatic archive. Without either, `kan` could archive a task
/// that the app keeps.
fn pull_holds(ctx: &Ctx) -> Result<PullHolds, BoardError> {
    let refuse = |what: &str, err: BoardError| {
        BoardError::Unavailable(format!(
            "can't read {what}, so kan can't tell which done tasks an open pull request keeps. Nothing was archived. {err}"
        ))
    };
    let servers = ctx.board.issue_servers().load();
    let servers = servers.map_err(|err| refuse("the issue servers", err))?;
    let snapshot = ctx.snapshot().map_err(|err| refuse("the board", err))?;
    Ok(PullHolds::of(&snapshot, &servers, ctx.now))
}

fn named_sessions(
    ctx: &Ctx,
    snap: &BoardSnapshot,
    names: &[String],
    missing: &str,
) -> Result<Vec<SessionView>, BoardError> {
    reject_target_flags(ctx)?;
    if names.is_empty() {
        return Err(BoardError::Invalid(missing.into()));
    }
    names.iter().map(|name| find_session(snap, name)).collect()
}

fn reject_target_flags(ctx: &Ctx) -> Result<(), BoardError> {
    if ctx.session.is_some() {
        return Err(BoardError::Invalid(
            "name the session as an argument, not with --session".into(),
        ));
    }
    if ctx.task.is_some() {
        return Err(BoardError::Invalid(
            "--task cannot be used here; these commands take sessions without a task".into(),
        ));
    }
    Ok(())
}

fn cmd_dismiss(ctx: &Ctx, names: &[String]) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let sessions = named_sessions(ctx, &snap, names, "missing session, or --ended")?;
    for session in &sessions {
        if let Some(task_id) = &session.task_id {
            return Err(BoardError::Conflict {
                message: format!(
                    "session {} belongs to {task_id}; only an unassigned session can be dismissed",
                    session.key
                ),
                task_id: task_id.clone(),
            });
        }
    }
    let keys: Vec<String> = sessions.into_iter().map(|session| session.key).collect();
    let dismissed = ctx
        .board
        .dismiss_sessions_with(&keys, "user", ctx.now, &ctx.git)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "dismissed": dismissed}));
        return Ok(());
    }
    for key in &keys {
        if dismissed.contains(key) {
            println!("{key} dismissed");
        } else if snap.dismissed.iter().any(|session| &session.key == key) {
            println!("{key} was already dismissed");
        } else {
            println!("{key} changed while it was being dismissed; check kan list");
        }
    }
    Ok(())
}

fn cmd_dismiss_ended(ctx: &Ctx) -> Result<(), BoardError> {
    reject_target_flags(ctx)?;
    let keys: Vec<String> = ctx
        .snapshot()?
        .unassigned
        .into_iter()
        .filter(|session| session.ended)
        .map(|session| session.key)
        .collect();
    let dismissed = ctx
        .board
        .dismiss_ended_sessions_with(&keys, "user", ctx.now, &ctx.git)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "dismissed": dismissed}));
        return Ok(());
    }
    match dismissed.len() {
        0 => println!("No ended unassigned sessions to dismiss."),
        1 => println!("Dismissed 1 ended session (kan list --all to show)."),
        count => println!("Dismissed {count} ended sessions (kan list --all to show)."),
    }
    Ok(())
}

fn cmd_undismiss(ctx: &Ctx, names: &[String]) -> Result<(), BoardError> {
    let snap = ctx.snapshot()?;
    let keys: Vec<String> = named_sessions(ctx, &snap, names, "missing session")?
        .into_iter()
        .map(|session| session.key)
        .collect();
    let undismissed = ctx.board.undismiss_sessions(&keys, "user", ctx.now)?;
    if ctx.json {
        println!("{}", json!({"ok": true, "undismissed": undismissed}));
        return Ok(());
    }
    for key in &keys {
        if undismissed.contains(key) {
            println!("{key} undismissed");
        } else {
            println!("{key} was not dismissed");
        }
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

#[cfg(test)]
mod tests {
    use super::time_left;

    #[test]
    fn time_left_names_the_nearest_unit_and_is_never_zero_before_the_end() {
        const MIN: u64 = 60_000;
        for (left, text) in [
            (1, "1m"),
            (30 * MIN - 1, "30m"),
            (59 * MIN, "59m"),
            (2 * 60 * MIN - 1, "2h"),
            (89 * MIN, "1h"),
            (90 * MIN, "2h"),
            (3 * 24 * 60 * MIN - 1, "3d"),
        ] {
            assert_eq!(time_left(1_000, 1_000 + left), text, "{left}");
        }
    }
}
