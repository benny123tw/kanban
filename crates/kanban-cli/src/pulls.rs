use kanban_core::issues::is_web_address;
use kanban_core::pulls::{CheckState, PullCopies, Verdict};
use kanban_core::{
    ago, IssueProblem, IssueServers, PullHost, PullState, PullStatus, PullValues, TaskPull,
};

use crate::issues::last_try_words;
use crate::terminal_line;

const INDENT: &str = "                ";

/// The card's choice: the one that most needs you, and how many others there are
pub(crate) fn print_in_list(pulls: &[TaskPull]) {
    let Some(first) = pulls.first() else {
        return;
    };
    let others = match pulls.len() - 1 {
        0 => String::new(),
        others => format!(" +{others}"),
    };
    let status = match (&first.values, first.status()) {
        (Some(values), Some(status)) => status_words(values, status),
        _ => "not read yet".to_owned(),
    };
    println!(
        "        pull request: {} ({status}){others}",
        first.shown_key
    );
}

pub(crate) fn print_in_detail(
    pulls: &[TaskPull],
    copies: &PullCopies,
    servers: &IssueServers,
    now: u64,
) {
    for pull in pulls {
        print_one(pull, now);
    }
    for host in PullHost::ALL {
        let tried = copies.server_try(servers, host);
        let refused =
            tried.and_then(|tried| tried.last_try.problem) == Some(IssueProblem::NoPermission);
        if refused && pulls.iter().any(|pull| pull.key.host() == host) {
            println!("  {}", no_permission_advice(host));
        }
    }
}

fn no_permission_advice(host: PullHost) -> &'static str {
    match host {
        PullHost::Gitea => {
            "This token can’t read pull requests. Give a new token repository: Read as well as issue: Read."
        }
        PullHost::GitHub => {
            "The GitHub token can’t read some pull requests or their checks. Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it."
        }
    }
}

fn print_one(pull: &TaskPull, now: u64) {
    let Some(values) = &pull.values else {
        println!("  pull request: {}  (not read yet)", pull.shown_key);
        print_last_try(pull, now);
        return;
    };
    let statuses: Vec<String> = pull
        .statuses
        .iter()
        .map(|s| status_words(values, *s))
        .collect();
    println!(
        "  pull request: {}  {}  ({}, read {})",
        pull.shown_key,
        terminal_line(&values.title),
        statuses.join(", "),
        ago(now, values.read_ms)
    );
    println!("{INDENT}{}", terminal_line(&values.url));
    println!("{INDENT}{}", state_line(values));
    if let Some(checks) = checks_line(values) {
        println!("{INDENT}checks: {checks}");
    }
    for check in values.failed_checks() {
        let url = check.url.as_deref().filter(|url| is_web_address(url));
        let url = url.map(terminal_line);
        let at = url.map(|url| format!("  {url}")).unwrap_or_default();
        println!("{INDENT}  failed: {}{at}", terminal_line(&check.name));
    }
    let reviews: Vec<String> = values
        .reviewers
        .iter()
        .map(|reviewer| {
            let name = terminal_line(&reviewer.name);
            match reviewer.verdict {
                Verdict::Approved => format!("{name} approved"),
                Verdict::ChangesRequested => format!("{name} asked for changes"),
                Verdict::Waiting => format!("{name} hasn’t reviewed"),
            }
        })
        .collect();
    if !reviews.is_empty() {
        println!("{INDENT}review: {}", reviews.join("; "));
    }
    if pull.statuses.contains(&PullStatus::Conflicts) {
        println!(
            "{INDENT}merge: conflicts with {}",
            terminal_line(&values.target_branch)
        );
    }
    print_last_try(pull, now);
}

fn print_last_try(pull: &TaskPull, now: u64) {
    let failed = pull.last_try.and_then(|last| Some((last, last.problem?)));
    if let Some((last, problem)) = failed {
        let what = last_try_words(problem, "a pull request");
        println!("{INDENT}last try {}: {what}", ago(now, last.ts_ms));
    }
}

fn status_words(values: &PullValues, status: PullStatus) -> String {
    match status {
        PullStatus::ChecksFailed => match values.failed_checks().count() {
            1 => "1 check failed".to_owned(),
            failed => format!("{failed} checks failed"),
        },
        status => status.words().to_owned(),
    }
}

fn state_line(values: &PullValues) -> String {
    let state = match values.state {
        PullState::Open if values.draft => "open as a draft",
        PullState::Open => "open",
        PullState::Merged => "merged",
        PullState::Closed => "closed",
    };
    let fork = if values.from_fork { " of a fork" } else { "" };
    format!(
        "{state}, {}{fork} into {}",
        terminal_line(&values.source_branch),
        terminal_line(&values.target_branch)
    )
}

fn checks_line(values: &PullValues) -> Option<String> {
    let total = values.checks.len();
    let count = |state| {
        values
            .checks
            .iter()
            .filter(|check| check.state == state)
            .count()
    };
    let (failed, running) = (count(CheckState::Failed), count(CheckState::Running));
    let skipped = count(CheckState::Skipped);
    if total == 0 {
        None
    } else if failed > 0 {
        Some(format!("{failed} of {total} failed"))
    } else if running > 0 {
        Some(format!("{running} of {total} running"))
    } else if skipped > 0 {
        Some(format!("{} passed, {skipped} skipped", total - skipped))
    } else {
        Some(format!("all {total} passed"))
    }
}
