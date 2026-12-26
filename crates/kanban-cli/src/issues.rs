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
    let key = issues(ctx).key(typed)?;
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
    let key = issues(ctx).key(TypedKey::parse(typed)?)?;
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

fn issues(ctx: &Ctx) -> Issues<SecurityTool> {
    Issues::new(ctx.board.issue_servers(), SecurityTool::new())
}

fn read(ctx: &Ctx, key: &IssueKey, nothing: &str) -> Result<IssueValues, Failure> {
    let connection = issues(ctx).open(key.system());
    let values = connection.and_then(|connection| Ok(connection.read(key)?));
    values.map_err(|error| Failure(format!("{error} {nothing}{}", sandbox_hint(&error))))
}

/// In a sandbox a server looks as if it were down, and a certificate as if it were not trusted or had changed.
fn sandbox_hint(error: &IssueError) -> &'static str {
    let can_be_blocked = matches!(
        error,
        IssueError::Token(TokenError::Unreachable)
            | IssueError::Server(ServerError {
                problem: IssueProblem::NoAnswer
                    | IssueProblem::UntrustedCertificate
                    | IssueProblem::CertificateChanged,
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
        let what = last_try_words(problem, "an issue");
        println!("         last try {}: {what}", ago(now, last.ts_ms));
    }
}

/// `thing` is what was asked for, as in "an issue".
pub(crate) fn last_try_words(problem: IssueProblem, thing: &str) -> String {
    let what = match problem {
        IssueProblem::NoAnswer => "the server didn’t answer",
        IssueProblem::Unavailable => "the server reported an error or was busy",
        IssueProblem::UntrustedCertificate => "your Mac doesn’t trust the server’s certificate",
        IssueProblem::CertificateChanged => "the server’s certificate changed",
        IssueProblem::TokenRefused => "the server refused the token",
        IssueProblem::NoPermission => "the token can’t read it",
        IssueProblem::NotFound => "deleted, or your token can’t see it",
        IssueProblem::PullRequest => "it is a pull request now",
        IssueProblem::UnexpectedAnswer => return format!("the answer wasn’t {thing}"),
        IssueProblem::NoToken => "the keychain gave no token",
    };
    what.to_owned()
}
