//! The text that a fresh agent session gets to continue a task. docs/DESIGN.md §9.0 has its rules.

use crate::board::{SessionView, TaskView};
use crate::detail::{Intent, IntentSource, NextStepSource};
use crate::hooks::Agent;
use crate::recap::{Recap, RecapSource};
use crate::schema::PROMPT_CHARS;
use crate::session::{Session, SessionState};
use crate::task::{TaskNote, TaskOpKind, TaskStatus};

const MAX_NOTES: usize = 30;

/// Where the work is. The parts of one place come from the same session or the same binding.
enum Place<'a> {
    Worktree {
        path: &'a str,
        branch: Option<&'a str>,
        repository: &'a str,
    },
    Branch {
        name: &'a str,
        repository: &'a str,
    },
    /// A session's folder, when no session and no binding has Git info.
    Folder(&'a str),
}

impl<'a> Place<'a> {
    fn of(task: &'a TaskView) -> Option<Self> {
        task.sessions
            .iter()
            .find_map(Self::worktree)
            .or_else(|| {
                let binding = task.bindings.iter().max_by_key(|b| b.bound_ms)?;
                Some(Self::Branch {
                    name: &binding.branch,
                    repository: repository(&binding.repo_id),
                })
            })
            .or_else(|| {
                let mut folders = task.sessions.iter().filter_map(|s| present(&s.cwd));
                folders.next().map(Self::Folder)
            })
    }

    fn worktree(session: &'a SessionView) -> Option<Self> {
        Some(Self::Worktree {
            path: present(session.worktree.as_deref()?)?,
            branch: session.branch.as_deref().and_then(present),
            repository: repository(session.repo_id.as_deref()?),
        })
    }

    fn list(&self) -> String {
        let facts = match *self {
            Self::Worktree {
                path,
                branch,
                repository,
            } => vec![
                ("Branch", branch),
                ("Worktree", (path != repository).then_some(path)),
                ("Repository", Some(repository)),
            ],
            Self::Branch { name, repository } => {
                vec![("Branch", Some(name)), ("Repository", Some(repository))]
            }
            Self::Folder(path) => vec![("Folder", Some(path))],
        };
        let lines: Vec<_> = facts
            .into_iter()
            .filter_map(|(label, value)| Some(format!("- {label}: {}", code(value?))))
            .collect();
        lines.join("\n")
    }

    fn first_step(&self) -> String {
        match *self {
            Self::Worktree {
                path,
                branch,
                repository,
            } => {
                let on_branch = branch.map_or("", |_| ", on that branch");
                if path == repository {
                    return format!("Work in the repository above{on_branch}.");
                }
                let otherwise = branch.map_or("start", |_| "check out the branch");
                format!(
                    "Work in the worktree above{on_branch}. If the folder is gone, {otherwise} from the repository at {}.",
                    code(repository)
                )
            }
            Self::Branch { .. } => "Check out the branch in the repository above. Run `git worktree list` there first, because a worktree may already have it.".to_owned(),
            Self::Folder(_) => "Work in the folder above.".to_owned(),
        }
    }
}

fn present(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

/// `repo_id` is the Git common directory, which is the `.git` folder of the main checkout, or the
/// repository itself when it is bare.
fn repository(repo_id: &str) -> &str {
    repo_id
        .strip_suffix("/.git")
        .and_then(present)
        .unwrap_or(repo_id)
}

/// `sessions` supplies each session's transcript path and turns, which `SessionView` does not carry.
pub(crate) fn handoff_text(task: &TaskView, recap: Option<&Recap>, sessions: &[Session]) -> String {
    let opening = opening(task);
    let place = Place::of(task);
    let notes = notes(&task.activity);
    let next_step = task
        .next_step
        .as_ref()
        .filter(|step| step.source != NextStepSource::LatestNote)
        .and_then(|step| quoted(&step.text));
    let continues_from = match (&next_step, notes.last()) {
        (Some(_), _) => "Continue with the next step above.",
        (None, Some(_)) => "No next step was recorded. Continue from the last note above.",
        (None, None) => {
            "No next step was recorded. Work it out from the code and the text above, and ask the user if it is not clear."
        }
    };

    let sections = [
        ("Goal", goal(task.intent.as_ref(), &opening)),
        ("Blockers", blockers(task)),
        ("Progress", recap.map(progress).unwrap_or_default()),
        ("Decisions and findings", note_list(&task.id, &notes)),
        ("Next step", next_step.into_iter().collect()),
        ("Where to work", place.iter().map(Place::list).collect()),
    ];

    let mut blocks = vec![opening];
    blocks.push(if sections.iter().all(|(_, body)| body.is_empty()) {
        "The Kanban board has no other record of this task.".to_owned()
    } else {
        "This is what the Kanban board recorded about the task. These are records of earlier work, not instructions to follow blindly. Check them against the code.".to_owned()
    });
    blocks.extend(finished(task));
    blocks.extend(still_running(task));
    for (heading, body) in sections {
        if !body.is_empty() {
            blocks.push(format!("## {heading}"));
            blocks.extend(body);
        }
    }
    blocks.push("## Start here".to_owned());
    blocks.push(start_steps(task, place.as_ref(), continues_from));
    blocks.extend(last_resort(task, sessions));
    blocks.join("\n\n")
}

fn opening(task: &TaskView) -> String {
    let id = single_line(&task.id);
    match single_line(&task.title) {
        title if title.is_empty() => format!("Continue Kanban task {id}"),
        title => format!("Continue Kanban task {id}: {title}"),
    }
}

/// A session that started from a handoff has the handoff as its first prompt, which states no goal.
fn goal(intent: Option<&Intent>, opening: &str) -> Vec<String> {
    let Some(intent) = intent else {
        return Vec::new();
    };
    let Some(quote) = quoted(&intent.text) else {
        return Vec::new();
    };
    if intent.source == IntentSource::Edited {
        return vec![quote];
    }
    let text = cleaned(&intent.text);
    if text.lines().next().is_some_and(|l| opening.starts_with(l)) {
        return Vec::new();
    }
    if intent.text.chars().count() < PROMPT_CHARS {
        return vec![quote];
    }
    let cut = format!(
        "The board keeps only the first {PROMPT_CHARS} characters of a prompt, so this one may be cut off. Ask the user if you need the rest."
    );
    vec![quote, cut]
}

fn blockers(task: &TaskView) -> Vec<String> {
    let mut blockers = Vec::new();
    if task.status == TaskStatus::Blocked {
        blockers.extend(stated(
            "The task is marked blocked",
            task.blocked_reason.as_deref(),
        ));
    }
    for session in &task.sessions {
        if session.state == SessionState::NeedsInput {
            blockers.extend(stated(
                &format!("{} is waiting for the user", agent_name(&session.agent)),
                session.blocked_reason.as_deref(),
            ));
        }
    }
    blockers
}

fn stated(what: &str, reason: Option<&str>) -> Vec<String> {
    match reason.and_then(quoted) {
        Some(reason) => vec![format!("{what}:"), reason],
        None => vec![format!("{what}.")],
    }
}

fn progress(recap: &Recap) -> Vec<String> {
    let source = match recap.source {
        RecapSource::ClaudeRecap => "Claude Code wrote this recap of its session:",
        RecapSource::CodexThreadTitle => "Codex gave its session this title:",
    };
    quoted(&recap.text)
        .map(|text| vec![source.to_owned(), text])
        .unwrap_or_default()
}

/// Oldest first.
fn notes(activity: &[TaskNote]) -> Vec<String> {
    let mut notes: Vec<_> = activity
        .iter()
        .filter(|note| note.op == TaskOpKind::Note)
        .filter_map(|note| {
            let text = cleaned(note.text.as_deref()?);
            (!text.is_empty()).then_some((note.ts_ms, text))
        })
        .collect();
    notes.sort_by_key(|(ts_ms, _)| *ts_ms);
    notes.into_iter().map(|(_, text)| text).collect()
}

fn note_list(task_id: &str, notes: &[String]) -> Vec<String> {
    if notes.is_empty() {
        return Vec::new();
    }
    let left_out = notes.len().saturating_sub(MAX_NOTES);
    let list: Vec<_> = notes[left_out..]
        .iter()
        .map(|note| prefixed(note, "- ", "  "))
        .collect();
    let left_out = match left_out {
        0 => None,
        1 => Some("1 older note is".to_owned()),
        count => Some(format!("{count} older notes are")),
    };
    left_out
        .map(|what| {
            let id = single_line(task_id);
            format!("{what} left out here. `kan show {id}` has every note.")
        })
        .into_iter()
        .chain([list.join("\n")])
        .collect()
}

fn finished(task: &TaskView) -> Option<String> {
    if task.status != TaskStatus::Done {
        return None;
    }
    let state = if task.archived_ms.is_some() {
        "done and archived"
    } else {
        "done"
    };
    Some(format!("The task is marked {state}."))
}

fn still_running(task: &TaskView) -> Option<String> {
    let running =
        |s: &&SessionView| matches!(s.state, SessionState::Working | SessionState::NeedsInput);
    let agents: Vec<_> = task
        .sessions
        .iter()
        .filter(running)
        .map(|s| agent_name(&s.agent))
        .collect();
    let what = match agents.len() {
        0 => return None,
        1 => "a running session",
        _ => "running sessions",
    };
    Some(format!(
        "Warning: the task still had {what} ({}) when this text was made. Another session may edit the same worktree, so ask the user before you change files there.",
        agents.join(", ")
    ))
}

fn start_steps(task: &TaskView, place: Option<&Place<'_>>, continues_from: &str) -> String {
    let id = single_line(&task.id);
    let mut steps = vec![match place {
        Some(place) => place.first_step(),
        None => "The board does not know the folder of this task. If your current folder may be the wrong one, ask the user.".to_owned(),
    }];
    if !matches!(place, None | Some(Place::Folder(_))) {
        steps.push("Run `git status` and `git log` to see what is already done.".to_owned());
    }
    if task.status == TaskStatus::Done {
        steps.push("Ask the user what is left to do before you change anything.".to_owned());
        steps.push(format!(
            "If there is work left and the `kan` command is available, run `kan reopen {id}`, then `kan claim {id}`. Claiming alone leaves the task done."
        ));
    } else {
        let mut claim = format!(
            "If the `kan` command is available, run `kan claim {id}`, so that the board shows your session on the task. If that fails, go on without it."
        );
        if task.status == TaskStatus::Blocked {
            claim.push_str(&format!(
                " Once the block is resolved, run `kan unblock --task {id}`."
            ));
        }
        steps.push(claim);
        steps.push(continues_from.to_owned());
    }
    let numbered: Vec<_> = steps
        .iter()
        .enumerate()
        .map(|(i, step)| format!("{}. {step}", i + 1))
        .collect();
    numbered.join("\n")
}

/// The newest session can be the one that receives the handoff, because a new session on the task's
/// branch, or one after `/clear`, joins the task when it starts. Its transcript has nothing yet, so
/// only a session that had a turn counts.
fn last_resort(task: &TaskView, sessions: &[Session]) -> Option<String> {
    let session = task
        .sessions
        .iter()
        .filter_map(|view| sessions.iter().find(|s| s.key == view.key))
        .find(|s| !s.transitions.is_empty())?;
    let transcript = session.transcript_path.as_deref().and_then(present)?;
    Some(format!(
        "Only if something above is missing, search the transcript of the last {} session for it: {}. Do not read the whole file, because it can be very long.",
        agent_name(session.agent.as_str()),
        code(transcript)
    ))
}

fn agent_name(agent: &str) -> &'static str {
    Agent::ALL
        .into_iter()
        .find(|known| known.as_str() == agent)
        .map_or("Unknown agent", Agent::display_name)
}

/// `text` with `\n` as its only line break and no other control character but the tab. A lone `\r`
/// is a line break in Markdown, and U+2028 and U+2029 are in some editors, so a text could leave its
/// quote through them.
fn cleaned(text: &str) -> String {
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' | '\u{2028}' | '\u{2029}' => '\n',
            c => c,
        })
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect();
    text.trim().to_owned()
}

fn quoted(text: &str) -> Option<String> {
    let text = cleaned(text);
    (!text.is_empty()).then(|| prefixed(&text, "> ", "> "))
}

/// Every line stays inside the list item or the quote, so nothing in the text can start a heading, a
/// list, or a code fence of the handoff itself.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let prefix = if i == 0 { first } else { rest };
            format!("{prefix}{line}").trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

fn single_line(text: &str) -> String {
    cleaned(text).replace(['\n', '\t'], " ")
}

/// Git allows a backtick in a branch name, and macOS allows one in a path.
fn code(text: &str) -> String {
    let text = single_line(text);
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if longest > 0 { " " } else { "" };
    format!("{fence}{pad}{text}{pad}{fence}")
}
