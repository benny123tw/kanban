use kanban_core::{ago, ChangedFile, FileChange, TaskWarning, UncommittedWorktree};

use crate::terminal_line;

/// More than an agent needs to see what to commit, and few enough for a terminal
const LISTED_FILES: usize = 20;

/// The card's choice: the newest, and how many others there are
pub(crate) fn print_in_list(warnings: &[TaskWarning]) {
    let Some(first) = warnings.first() else {
        return;
    };
    let others = match warnings.len() - 1 {
        0 => String::new(),
        others => format!(" +{others}"),
    };
    println!("        ⚠ {}{others}", terminal_line(&first.words()));
}

pub(crate) fn print_in_detail(warnings: &[TaskWarning], now: u64) {
    for warning in warnings {
        println!(
            "  warning: {}  ({})",
            terminal_line(&warning.words()),
            ago(now, warning.since_ms())
        );
        if let TaskWarning::Uncommitted {
            files: Some(files), ..
        } = warning
        {
            print_files(files, "           ", &mut |line| println!("{line}"));
        }
    }
}

/// On stderr, so that the agent that ran `kan done` sees what to commit while stdout keeps its shape.
pub(crate) fn print_uncommitted(task_id: &str, found: &[UncommittedWorktree]) {
    for worktree in found {
        let place = terminal_line(&worktree.worktree);
        let branch = terminal_line(&worktree.branch);
        match &worktree.files {
            Some(files) => {
                eprintln!(
                    "kan: {task_id} was marked done with {} in {place} on {branch}:",
                    file_count(files.len())
                );
                print_files(files, "  ", &mut |line| eprintln!("{line}"));
            }
            None => eprintln!(
                "kan: Git did not answer in {place} in time, so its changes on {branch} were not checked."
            ),
        }
    }
}

fn print_files(files: &[ChangedFile], indent: &str, print: &mut dyn FnMut(String)) {
    for file in files.iter().take(LISTED_FILES) {
        print(format!(
            "{indent}{} {}",
            marker(file.change),
            terminal_line(&file.path)
        ));
    }
    if files.len() > LISTED_FILES {
        print(format!("{indent}and {} more", files.len() - LISTED_FILES));
    }
}

fn marker(change: FileChange) -> char {
    match change {
        FileChange::Changed => 'M',
        FileChange::New => '?',
        FileChange::Deleted => 'D',
    }
}

fn file_count(files: usize) -> String {
    match files {
        1 => "1 uncommitted file".to_owned(),
        files => format!("{files} uncommitted files"),
    }
}
