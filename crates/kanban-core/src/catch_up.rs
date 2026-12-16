//! What changed since you last looked at each task and session, for the app's Catch Up page
//! (docs/DESIGN.md §9.0).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::iter::once;

use crate::board::{BoardSnapshot, SessionView, TaskRollup, TaskView};
use crate::seen::{Seen, SeenMark, SeenSubject};
use crate::session::{Session, SessionChangeKind, SessionState};
use crate::task::{Task, TaskNote, TaskOpKind, BY_AUTO};
use crate::BoardLogs;

const SHOWN_CHANGES: usize = 3;

/// In the order the page shows them, by the state now rather than at the time of the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatchUpGroup {
    NeedsYou,
    /// The task is done, or its last turn ended
    Finished,
    Working,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CatchUpChangeKind {
    Created,
    /// `text` is the note
    Noted,
    /// `text` is the reason
    Blocked,
    Unblocked,
    Done,
    Reopened,
    SessionWorking,
    /// `text` is what the session waits for
    SessionWaiting,
    TurnEnded,
    /// The turn failed, was interrupted, or was cut off by the end of its session
    TurnStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpChange {
    pub ts_ms: u64,
    pub kind: CatchUpChangeKind,
    pub text: Option<String>,
    /// The agent of the session that made the change ("claude", "codex"), when a session did
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpEntry {
    pub subject: SeenSubject,
    pub group: CatchUpGroup,
    /// The newest change you have not seen
    pub changed_ms: u64,
    /// The newest few, newest first. A session has one, for its latest state.
    pub changes: Vec<CatchUpChange>,
    pub more_changes: u64,
    /// What marks this entry as seen
    pub marks: Vec<SeenMark>,
}

impl BoardLogs {
    /// Every task and unassigned session with a change you have not seen. Within a group, tasks come first, then
    /// the newest change.
    pub fn catch_up(&self, snapshot: &BoardSnapshot, seen: &Seen) -> Vec<CatchUpEntry> {
        let news = News::new(self, seen);
        let mut entries: Vec<_> = snapshot
            .tasks
            .iter()
            .chain(&snapshot.archived_tasks)
            .filter(|task| !news.archived_by_you(task))
            .filter_map(|task| news.task(task))
            .chain(snapshot.unassigned.iter().filter_map(|s| news.session(s)))
            .collect();
        entries.sort_by_key(|entry| {
            let session = matches!(entry.subject, SeenSubject::Session(_));
            (entry.group, session, Reverse(entry.changed_ms))
        });
        entries
    }

    /// What marks `subject` as seen once its page has shown `snapshot`. Empty when it has nothing new. Archived
    /// tasks, dismissed sessions, and the sessions of a task count too, because their pages also open.
    pub fn unseen_marks(
        &self,
        snapshot: &BoardSnapshot,
        seen: &Seen,
        subject: &SeenSubject,
    ) -> Vec<SeenMark> {
        let news = News::new(self, seen);
        let entry = match subject {
            SeenSubject::Task(id) => snapshot.task(id).and_then(|task| news.task(task)),
            SeenSubject::Session(key) => snapshot.session(key).and_then(|s| news.session(s)),
        };
        entry.map(|entry| entry.marks).unwrap_or_default()
    }
}

struct News<'a> {
    seen: &'a Seen,
    tasks: HashMap<&'a str, &'a Task>,
    sessions: HashMap<&'a str, &'a Session>,
}

impl<'a> News<'a> {
    fn new(logs: &'a BoardLogs, seen: &'a Seen) -> Self {
        Self {
            seen,
            tasks: logs
                .ledger
                .tasks
                .iter()
                .map(|task| (task.id.as_str(), task))
                .collect(),
            sessions: logs.sessions.iter().map(|s| (s.key.as_str(), s)).collect(),
        }
    }

    fn archived_by_you(&self, view: &TaskView) -> bool {
        view.archived_ms.is_some()
            && self
                .tasks
                .get(view.id.as_str())
                .is_none_or(|task| task.archived_by.as_deref() != Some(BY_AUTO))
    }

    fn task(&self, view: &TaskView) -> Option<CatchUpEntry> {
        let task = self.tasks.get(view.id.as_str())?;
        let seen_through = self.seen.task_through(&view.id);
        let sessions: Vec<_> = view
            .sessions
            .iter()
            .filter_map(|session| Some((session, self.latest_change(session)?)))
            .collect();
        let mut changes: Vec<_> = once(&task.creation)
            .chain(&task.activity)
            .filter(|op| op.ts_ms > seen_through && op.by.as_deref() != Some("user"))
            .filter_map(task_change)
            .chain(
                sessions
                    .iter()
                    .filter(|(session, change)| self.is_new(session, change))
                    .map(|(_, change)| change.clone()),
            )
            .collect();
        changes.reverse();
        let newest = changes
            .iter()
            .chain(sessions.iter().map(|(_, change)| change))
            .map(|change| change.ts_ms)
            .max()?;
        let marks = once(SeenMark {
            subject: SeenSubject::Task(view.id.clone()),
            through_ms: newest,
        })
        // A session can leave the task, for example when the task is done and only a branch had bound it.
        .chain(sessions.iter().map(|(session, change)| SeenMark {
            subject: SeenSubject::Session(session.key.clone()),
            through_ms: change.ts_ms,
        }))
        .collect();
        entry(
            SeenSubject::Task(view.id.clone()),
            group(view.rollup, &sessions),
            changes,
            marks,
        )
    }

    fn session(&self, view: &SessionView) -> Option<CatchUpEntry> {
        let change = self.latest_change(view)?;
        if !self.is_new(view, &change) {
            return None;
        }
        let state = match view.state {
            SessionState::NeedsInput => TaskRollup::NeedsYou,
            SessionState::Working => TaskRollup::Working,
            SessionState::Stale => TaskRollup::Stale,
            SessionState::Idle | SessionState::Completed => TaskRollup::Idle,
        };
        let subject = SeenSubject::Session(view.key.clone());
        let mark = SeenMark {
            subject: subject.clone(),
            through_ms: change.ts_ms,
        };
        let group = group(state, &[(view, change.clone())]);
        entry(subject, group, vec![change], vec![mark])
    }

    /// Reading a session's page and then filing the session under a task does not bring it back.
    fn is_new(&self, view: &SessionView, change: &CatchUpChange) -> bool {
        let task = view.task_id.as_deref();
        let task_through = task.map_or(0, |id| self.seen.task_through(id));
        change.ts_ms > task_through.max(self.seen.session_through(&view.key))
    }

    fn latest_change(&self, view: &SessionView) -> Option<CatchUpChange> {
        let session = self.sessions.get(view.key.as_str())?;
        let change = session.last_change?;
        let turn_open = matches!(
            view.state,
            SessionState::Working | SessionState::NeedsInput | SessionState::Stale
        );
        let kind = match change.kind {
            SessionChangeKind::TurnEnded => CatchUpChangeKind::TurnEnded,
            SessionChangeKind::TurnStopped if session.ended && session.open_turns_completed => {
                CatchUpChangeKind::TurnEnded
            }
            SessionChangeKind::TurnStopped => CatchUpChangeKind::TurnStopped,
            SessionChangeKind::NeedsInput if turn_open => CatchUpChangeKind::SessionWaiting,
            // Idle here comes from a session start, which says nothing about the turn: Claude also starts a session
            // when it compacts its context in the middle of one. An interrupt that only the transcript shows leaves
            // the raw state alone.
            SessionChangeKind::Working if turn_open || session.raw_state == SessionState::Idle => {
                CatchUpChangeKind::SessionWorking
            }
            SessionChangeKind::NeedsInput | SessionChangeKind::Working => {
                CatchUpChangeKind::TurnStopped
            }
        };
        let reason = session.blocked_reason.as_deref();
        Some(CatchUpChange {
            ts_ms: change.ts_ms,
            kind,
            text: reason
                .filter(|_| kind == CatchUpChangeKind::SessionWaiting)
                .and_then(|reason| reason.split_once(": "))
                .map(|(_event, what)| what.to_owned()),
            agent: agent_of(&view.key),
        })
    }
}

fn entry(
    subject: SeenSubject,
    group: CatchUpGroup,
    mut changes: Vec<CatchUpChange>,
    marks: Vec<SeenMark>,
) -> Option<CatchUpEntry> {
    changes.sort_by_key(|change| Reverse(change.ts_ms));
    let changed_ms = changes.first()?.ts_ms;
    let more_changes = changes.len().saturating_sub(SHOWN_CHANGES) as u64;
    changes.truncate(SHOWN_CHANGES);
    Some(CatchUpEntry {
        subject,
        group,
        changed_ms,
        changes,
        more_changes,
        marks,
    })
}

fn group(rollup: TaskRollup, sessions: &[(&SessionView, CatchUpChange)]) -> CatchUpGroup {
    // The board calls a session stale 10 minutes after it asked, but its question stays open.
    let waiting = || {
        sessions
            .iter()
            .any(|(_, change)| change.kind == CatchUpChangeKind::SessionWaiting)
    };
    let last_turn_ended = || {
        sessions
            .iter()
            .max_by_key(|(_, change)| change.ts_ms)
            .is_some_and(|(_, change)| change.kind == CatchUpChangeKind::TurnEnded)
    };
    match rollup {
        TaskRollup::Done => CatchUpGroup::Finished,
        TaskRollup::NeedsYou | TaskRollup::Blocked => CatchUpGroup::NeedsYou,
        _ if waiting() => CatchUpGroup::NeedsYou,
        TaskRollup::Working => CatchUpGroup::Working,
        TaskRollup::Idle | TaskRollup::Open if last_turn_ended() => CatchUpGroup::Finished,
        TaskRollup::Idle | TaskRollup::Open | TaskRollup::Stale => CatchUpGroup::Other,
    }
}

fn task_change(op: &TaskNote) -> Option<CatchUpChange> {
    let kind = match op.op {
        TaskOpKind::Create => CatchUpChangeKind::Created,
        TaskOpKind::Note => CatchUpChangeKind::Noted,
        TaskOpKind::Block => CatchUpChangeKind::Blocked,
        TaskOpKind::Unblock => CatchUpChangeKind::Unblocked,
        TaskOpKind::Done => CatchUpChangeKind::Done,
        TaskOpKind::Reopen => CatchUpChangeKind::Reopened,
        TaskOpKind::Claim
        | TaskOpKind::Release
        | TaskOpKind::Archive
        | TaskOpKind::Unarchive
        | TaskOpKind::Intent
        | TaskOpKind::NextStep
        | TaskOpKind::Dismiss
        | TaskOpKind::Undismiss => return None,
    };
    Some(CatchUpChange {
        ts_ms: op.ts_ms,
        kind,
        text: match kind {
            CatchUpChangeKind::Noted | CatchUpChangeKind::Blocked => op.text.clone(),
            _ => None,
        },
        agent: op.session.as_deref().and_then(agent_of),
    })
}

fn agent_of(session_key: &str) -> Option<String> {
    let (agent, _) = session_key.split_once(':')?;
    Some(agent.to_owned())
}
