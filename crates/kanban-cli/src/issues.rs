//! `kan claim <issue>`, `kan link`, and `kan unlink`. Only these commands ask a server.

use kanban_core::{
    ago, now_ms, BoardError, IssueClaim, IssueKey, IssueProblem, IssueValues, LinkedTask,
    TaskCommand, TaskIssue, TypedKey,
};
use kanban_issues::{IssueError, Issues, SecurityTool, ServerError, TokenError};
use serde_json::json;

use crate::{
    git_for_claim, in_agent_shell, op_target, print_branch_rule, terminal_line, Ctx, Failure,
    OpTarget,
};

pub(crate) fn claim(ctx: &Ctx, typed: TypedKey) -> Result<(), Failure> {
    let key = issue_key(ctx, typed)?;
    let snap = ctx.snapshot()?;
    let who = ctx.resolve(&snap)?;
    let git = git_for_claim(ctx, who.view.as_ref())?;
    let claim = |found, now| {
        let git = git.as_ref();
        ctx.board.claim_issue(&who.key, &key, found, git, now)
    };
    let (claimed, values) = match claim(None, ctx.now)? {
        IssueClaim::Unlinked => {
            let values = read(ctx, &key, "Nothing was created.")?;
            (claim(Some(&values), now_ms())?, Some(values))
        }
        claimed => (claimed, None),
    };
    let (id, issue, created) = match claimed {
        IssueClaim::Claimed {
            task_id,
            issue,
            created,
        } => (task_id, issue, created),
        IssueClaim::Shared(tasks) => {
            let message = format!(
                "several open tasks have {}. Claim one of them by its ID:",
                key.shown()
            );
            return Err(listed(message, tasks));
        }
        IssueClaim::Finished(tasks) => {
            let message = format!(
                "only done tasks have {}. Nothing was created. Run kan reopen on the one to continue, then claim it:",
                key.shown()
            );
            return Err(listed(message, tasks));
        }
        IssueClaim::Unlinked => unreachable!("the issue was read"),
    };
    if let Some(values) = &values {
        save_copy(ctx, &issue, values);
    }
    let branch = git.as_ref().and_then(|g| g.branch.as_deref());
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "session": who.key, "branch": branch,
                "issue": issue, "created": created})
        );
        return Ok(());
    }
    match values.filter(|_| created) {
        Some(values) => {
            println!("created {id}: {}", values.title);
            println!("linked {id} to {} ({})", issue.shown(), words(&values));
            println!("{} claimed {id}", who.key);
        }
        None => println!("{} claimed {id} ({})", who.key, issue.shown()),
    }
    print_branch_rule(&id, branch);
    Ok(())
}

pub(crate) fn link(ctx: &Ctx, issue: Option<&str>) -> Result<(), Failure> {
    let typed = issue.ok_or_else(|| BoardError::Invalid("missing issue key or address".into()))?;
    let key = issue_key(ctx, TypedKey::parse(typed)?)?;
    let OpTarget {
        task_id,
        session_key,
        by,
    } = op_target(ctx, &ctx.snapshot()?)?;
    let values = read(ctx, &key, "Nothing was linked.")?;
    let command = TaskCommand::Link(&values.key);
    let id = ctx
        .board
        .task_op(command, &task_id, session_key.as_deref(), by, now_ms())?;
    save_copy(ctx, &values.key, &values);
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": command.kind(), "session": session_key,
                "issue": values.key})
        );
    } else {
        println!("linked {id} to {} ({})", values.key.shown(), words(&values));
    }
    Ok(())
}

pub(crate) fn unlink(ctx: &Ctx) -> Result<(), Failure> {
    let snap = ctx.snapshot()?;
    let OpTarget {
        task_id,
        session_key,
        by,
    } = op_target(ctx, &snap)?;
    let command = TaskCommand::Unlink;
    let id = ctx
        .board
        .task_op(command, &task_id, session_key.as_deref(), by, ctx.now)?;
    let mut tasks = snap.tasks.iter().chain(&snap.archived_tasks);
    let issue = tasks.find(|t| t.id == id).and_then(|t| t.issue.as_ref());
    if ctx.json {
        println!(
            "{}",
            json!({"ok": true, "task": id, "op": command.kind(), "session": session_key,
                "issue": issue.map(|issue| &issue.key)})
        );
    } else if let Some(issue) = issue {
        println!("unlinked {id} from {}", issue.shown_key);
    } else {
        println!("{id} has no issue");
    }
    Ok(())
}

fn issue_key(ctx: &Ctx, typed: TypedKey) -> Result<IssueKey, Failure> {
    match typed {
        TypedKey::Issue(key) => Ok(key),
        TypedKey::Address(address) => {
            let servers = ctx.board.issue_servers().load()?;
            let key = servers.key_at(&address);
            Ok(key.ok_or(IssueError::UnknownAddress(address))?)
        }
        TypedKey::Task(id) => Err(Failure(format!(
            "{id} is a task, not an issue. Name an issue such as AUTH-123 or acme/web#45, and write jira:{id} for an issue of a Jira project named KAN."
        ))),
    }
}

/// `nothing` says what the command did not do.
fn read(ctx: &Ctx, key: &IssueKey, nothing: &str) -> Result<IssueValues, Failure> {
    let issues = Issues::new(ctx.board.issue_servers(), SecurityTool::new());
    let connection = issues.open(key.system());
    let values = connection.and_then(|connection| Ok(connection.read(key)?));
    values.map_err(|error| Failure(format!("{error} {nothing}{}", sandbox_hint(&error))))
}

/// In a sandbox a server looks as if it were down, and a certificate as if it were not trusted.
fn sandbox_hint(error: &IssueError) -> &'static str {
    let can_be_blocked = matches!(
        error,
        IssueError::Token(TokenError::Unreachable)
            | IssueError::Server(ServerError {
                problem: IssueProblem::NoAnswer | IssueProblem::UntrustedCertificate,
                ..
            })
    );
    if can_be_blocked && in_agent_shell() {
        " A sandbox can block the network and the keychain. If this command ran in one, ask the user to allow it."
    } else {
        ""
    }
}

/// The app reads the issue again anyway, so a copy that cannot be saved does not undo the link.
fn save_copy(ctx: &Ctx, key: &IssueKey, values: &IssueValues) {
    let result = [(key.clone(), Ok(values.clone()))];
    if let Err(error) = ctx.board.issue_copies().record(&result) {
        eprintln!("kan: the title and status of the issue were not saved: {error}");
    }
}

fn listed(message: String, tasks: Vec<LinkedTask>) -> Failure {
    let candidates = tasks.into_iter();
    let candidates = candidates.map(|task| format!("{}  {}", task.id, task.title));
    let error = BoardError::Ambiguous {
        message,
        candidates: candidates.collect(),
    };
    error.into()
}

/// `In Progress, Dana Reyes`
fn words(values: &IssueValues) -> String {
    match &values.assignee {
        Some(assignee) => format!("{}, {assignee}", values.status),
        None => values.status.clone(),
    }
}

pub(crate) fn print_in_list(issue: &TaskIssue) {
    let status = issue.values.as_ref().map(|values| &values.status);
    let status = status.map(|status| format!(" ({})", terminal_line(status)));
    println!(
        "        issue: {}{}",
        issue.shown_key,
        status.unwrap_or_default()
    );
}

pub(crate) fn print_in_detail(issue: &TaskIssue, now: u64) {
    match &issue.values {
        Some(values) => {
            println!(
                "  issue: {}  {}  ({}, read {})",
                issue.shown_key,
                terminal_line(&values.title),
                terminal_line(&words(values)),
                ago(now, values.read_ms)
            );
            println!("         {}", terminal_line(&values.url));
        }
        None => println!("  issue: {}  (not read yet)", issue.shown_key),
    }
    let failed = issue.last_try.and_then(|last| Some((last, last.problem?)));
    if let Some((last, problem)) = failed {
        let what = match problem {
            IssueProblem::NoAnswer => "the server didn’t answer",
            IssueProblem::Unavailable => "the server reported an error or was busy",
            IssueProblem::UntrustedCertificate => "your Mac doesn’t trust the server’s certificate",
            IssueProblem::TokenRefused => "the server refused the token",
            IssueProblem::NoPermission => "the token can’t read issues",
            IssueProblem::NotFound => "deleted, or your token can’t see it",
            IssueProblem::PullRequest => "it is a pull request now",
            IssueProblem::UnexpectedAnswer => "the answer wasn’t an issue",
        };
        println!("         last try {}: {what}", ago(now, last.ts_ms));
    }
}
