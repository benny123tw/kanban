use kanban_core::hooks::{Agent, HookHome};
use kanban_core::instructions::{self, ChangeKind, InstallRequest, InstructionsReport};
use kanban_core::{now_ms, BoardError};
use serde_json::{json, Value};
use std::path::Path;
use std::process::ExitCode;

use crate::cli::InstructionsCommand;
use crate::terminal_line;

pub(crate) fn run(
    home: &HookHome,
    command: InstructionsCommand,
    json: bool,
) -> Result<ExitCode, BoardError> {
    let timestamp_ms = now_ms();
    let preview = matches!(&command, InstructionsCommand::Install { dry_run: true, .. });
    let reports: Vec<InstructionsReport> = match command {
        InstructionsCommand::Status => Agent::ALL
            .into_iter()
            .map(|agent| instructions::status(home, agent))
            .collect(),
        InstructionsCommand::Install {
            agents,
            dry_run,
            adopt,
        } => agents
            .into_iter()
            .map(|agent| {
                let request = InstallRequest {
                    agent: agent.into(),
                    adopt,
                    timestamp_ms,
                };
                let plan = instructions::plan_install(home, request);
                match &plan.token {
                    Some(token) if !dry_run => instructions::install(home, request, token),
                    _ => plan,
                }
            })
            .collect(),
        InstructionsCommand::Uninstall { all: true, .. } => {
            instructions::uninstall_all(home, timestamp_ms)?
        }
        InstructionsCommand::Uninstall { agents, .. } => agents
            .into_iter()
            .map(|agent| instructions::uninstall(home, agent.into(), timestamp_ms))
            .collect(),
    };
    let ok = reports.iter().all(|report| report.error.is_none());
    if json {
        let agents: Vec<_> = reports.iter().map(to_json).collect();
        println!("{}", json!({"ok": ok, "agents": agents}));
    } else if reports.is_empty() {
        println!("Kanban has no record of adding instructions; nothing changed.");
    } else {
        for report in &reports {
            print(report, preview);
        }
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

pub(crate) fn to_json(report: &InstructionsReport) -> Value {
    json!({
        "agent": report.agent,
        "file_path": report.file_path.to_string_lossy(),
        "resolved_path": report.resolved_path.as_deref().map(|path| path.to_string_lossy()),
        "state": report.state,
        "reason": report.reason,
        "adoptable": report.adoptable,
        "warnings": report.warnings.iter().map(|warning| json!({
            "kind": warning.kind,
            "path": warning.path.to_string_lossy(),
            "message": warning.message,
        })).collect::<Vec<_>>(),
        "change": report.change,
        "backup_path": report.backup_path.as_deref().map(|path| path.to_string_lossy()),
        "changed": report.changed,
        "error": report.error,
    })
}

pub(crate) fn print(report: &InstructionsReport, preview: bool) {
    let shown = |path: &Path| terminal_line(&path.display().to_string());
    println!(
        "{} {}  {}",
        report.agent.as_str(),
        report.state.as_str(),
        shown(&report.file_path)
    );
    if let Some(resolved) = &report.resolved_path {
        if *resolved != report.file_path {
            println!("  leads to {}", shown(resolved));
        }
    }
    if let Some(change) = report.change.as_ref().filter(|_| report.error.is_none()) {
        let label = match (change.kind, preview) {
            (ChangeKind::Add, true) => Some("would add, for all your projects"),
            (ChangeKind::Update, true) => Some("would update, for all your projects"),
            (ChangeKind::Adopt, true) => Some("would adopt the text as it is"),
            (ChangeKind::Adopt, false) => Some("adopted the text as it is"),
            (ChangeKind::Add | ChangeKind::Update, false) => None,
        };
        if let Some(label) = label {
            println!("  {label}");
        }
        if preview {
            for line in change.diff.lines() {
                println!("    {}", terminal_line(&line.replace('\t', "    ")));
            }
        }
    }
    if let Some(backup) = &report.backup_path {
        let label = if preview {
            "would back up to"
        } else {
            "backup"
        };
        println!("  {label} {}", shown(backup));
    }
    for warning in &report.warnings {
        println!("  warning {}", terminal_line(&warning.message));
    }
    match (&report.error, &report.reason) {
        (Some(error), _) => println!("  error {}", terminal_line(error)),
        (None, Some(reason)) => println!("  note {}", terminal_line(reason)),
        (None, None) => {}
    }
    if report.adoptable {
        println!(
            "  adopt with `kan instructions install --agent {} --adopt`",
            report.agent.as_str()
        );
    }
}
