//! What changed since you last looked at each task and session, for the app's Catch Up page
//! (docs/DESIGN.md §9.0).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::iter::once;

use crate::board::{BoardSnapshot, SessionView, TaskRollup, TaskView};
use crate::seen::{Seen, SeenMark, SeenSource, SeenSubject};
use crate::session::{Session, SessionChangeKind, SessionState};
use crate::task::{Task, TaskNote, TaskOpKind, BY_AUTO};
use crate::BoardLogs;

/// One change more is shown too, because a count of one takes as much room as the change.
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
    /// At the time you chose, not one you cleared
    SnoozeEnded,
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
            .collect();
        let mut marks: Vec<_> = changes
            .iter()
            .map(|change| change.ts_ms)
            .max()
            .map(|through_ms| SeenMark {
                source: SeenSource::Task(view.id.clone()),
                through_ms,
            })
            .into_iter()
            .collect();
        let snooze_end = view
            .snooze_ended_ms
            .filter(|end| *end > self.seen.snooze_through(&view.id));
        if let Some(end) = snooze_end {
            marks.push(SeenMark {
                source: SeenSource::Snooze(view.id.clone()),
                through_ms: end,
            });
            changes.push(CatchUpChange {
                ts_ms: end,
                kind: CatchUpChangeKind::SnoozeEnded,
                text: None,
                agent: None,
            });
        }
        for (session, change) in &sessions {
            if self.is_new(session, change) {
                marks.push(session_mark(session, change));
                changes.push(change.clone());
            }
        }
        changes.reverse();
        let group = match group(view.rollup, &sessions) {
            _ if snooze_end.is_some() => CatchUpGroup::NeedsYou,
            CatchUpGroup::NeedsYou if view.snoozed_until_ms.is_some() => CatchUpGroup::Other,
            group => group,
        };
        entry(SeenSubject::Task(view.id.clone()), group, changes, marks)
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
        let mark = session_mark(view, &change);
        let group = group(state, &[(view, change.clone())]);
        let subject = SeenSubject::Session(view.key.clone());
        entry(subject, group, vec![change], vec![mark])
    }

    fn is_new(&self, view: &SessionView, change: &CatchUpChange) -> bool {
        change.ts_ms > self.seen.session_through(&view.key)
    }

    fn latest_change(&self, view: &SessionView) -> Option<CatchUpChange> {
        let session = self.sessions.get(view.key.as_str())?;
        let change = session.last_change?;
        let turn_open = matches!(
            view.state,
            SessionState::Working | SessionState::NeedsInput | SessionState::Stale
        );
        let compacted = session.raw_state == SessionState::Idle && session.turn_open;
        let kind = match change.kind {
            SessionChangeKind::TurnEnded => CatchUpChangeKind::TurnEnded,
            SessionChangeKind::TurnStopped if session.ended && session.open_turns_completed => {
                CatchUpChangeKind::TurnEnded
            }
            SessionChangeKind::TurnStopped => CatchUpChangeKind::TurnStopped,
            SessionChangeKind::NeedsInput if turn_open => CatchUpChangeKind::SessionWaiting,
            SessionChangeKind::Working if turn_open || compacted => {
                CatchUpChangeKind::SessionWorking
            }
            // The transcript shows an interrupt, or the session started again without an end.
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
    let more_changes = match changes.len().saturating_sub(SHOWN_CHANGES) {
        1 => 0,
        more => {
            changes.truncate(SHOWN_CHANGES);
            more as u64
        }
    };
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

fn session_mark(view: &SessionView, change: &CatchUpChange) -> SeenMark {
    SeenMark {
        source: SeenSource::Session(view.key.clone()),
        through_ms: change.ts_ms,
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
        | TaskOpKind::Undismiss
        | TaskOpKind::Pin
        | TaskOpKind::Unpin
        | TaskOpKind::Snooze
        | TaskOpKind::Unsnooze
        | TaskOpKind::Link
        | TaskOpKind::Unlink
        | TaskOpKind::Decline => return None,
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
