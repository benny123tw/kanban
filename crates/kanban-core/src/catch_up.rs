use std::cmp::Reverse;
use std::collections::HashMap;
use std::iter::once;

use crate::board::{BoardSnapshot, SessionView, TaskRollup, TaskView};
use crate::pulls::{CheckState, PullHost, PullState, PullStatus, TaskPull, Verdict};
use crate::seen::{Seen, SeenMark, SeenSource, SeenSubject};
use crate::session::{Session, SessionChangeKind, SessionState};
use crate::task::{Task, TaskNote, TaskOpKind, BY_AUTO};
use crate::warnings::{has_open_turn, Overlap, TaskWarning, TurnIndex, WarningSession};
use crate::BoardLogs;

/// One change more is shown too, because a count of one takes as much room as the change.
const SHOWN_CHANGES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatchUpGroup {
    NeedsYou,
    Finished,
    Working,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CatchUpChangeKind {
    Created,
    Noted,
    Blocked,
    Unblocked,
    Done,
    Reopened,
    SessionWorking,
    SessionWaiting,
    TurnEnded,
    TurnStopped,
    SnoozeEnded,
    /// With the change in `pull`
    Pull,
    /// With the change in `warning`
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpChange {
    pub ts_ms: u64,
    pub kind: CatchUpChangeKind,
    pub text: Option<String>,
    pub agent: Option<String>,
    pub pull: Option<PullChange>,
    pub warning: Option<WarningNews>,
}

/// A warning that started, or an overlap of two turns that is over
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarningNews {
    /// `started` began its turn in `worktree` while `working` had one open there.
    SharedWorktree {
        worktree: String,
        started: WarningSession,
        working: WarningSession,
    },
    SharedWorktreeEnded(Overlap),
    BranchChanged {
        worktree: String,
        agent: String,
        from: String,
        to: Option<String>,
    },
    /// The `agent` of the change marked the task done with `files` uncommitted in `worktree`, and some in
    /// `more_worktrees` others.
    DoneUncommitted {
        worktree: String,
        files: u32,
        more_worktrees: u32,
    },
}

/// What changed on one of the task's pull requests
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullChange {
    pub number: u64,
    pub host: PullHost,
    /// The task has the same number on the other host too, so the line names the host.
    pub shares_number: bool,
    pub news: PullNews,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullNews {
    /// The checks that failed since you last looked
    ChecksFailed(Vec<String>),
    /// Who asked for changes
    ChangesRequested(String),
    /// The branch that the pull request goes into
    Conflicts(String),
    Merged,
    Closed,
    /// Who approved
    Approved(String),
    ChecksPassed,
}

impl PullNews {
    pub fn group(&self) -> CatchUpGroup {
        match self {
            Self::ChecksFailed(_) | Self::ChangesRequested(_) | Self::Conflicts(_) => {
                CatchUpGroup::NeedsYou
            }
            Self::Merged | Self::Closed => CatchUpGroup::Finished,
            Self::Approved(_) | Self::ChecksPassed => CatchUpGroup::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpEntry {
    pub subject: SeenSubject,
    pub group: CatchUpGroup,
    pub changed_ms: u64,
    pub changes: Vec<CatchUpChange>,
    pub more_changes: u64,
    pub marks: Vec<SeenMark>,
}

impl BoardLogs {
    pub fn catch_up(&self, snapshot: &BoardSnapshot, seen: &Seen) -> Vec<CatchUpEntry> {
        let warnings_after_ms = snapshot
            .tasks
            .iter()
            .chain(&snapshot.archived_tasks)
            .map(|task| (task, seen.warnings_through(&task.id)))
            .filter(|(task, through_ms)| worked_since(task, *through_ms))
            .map(|(_, through_ms)| through_ms)
            .min()
            .unwrap_or(u64::MAX);
        let news = News::new(self, snapshot, seen, warnings_after_ms);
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

    pub fn unseen_marks(
        &self,
        snapshot: &BoardSnapshot,
        seen: &Seen,
        subject: &SeenSubject,
    ) -> Vec<SeenMark> {
        let warnings_after_ms = match subject {
            SeenSubject::Task(id) => seen.warnings_through(id),
            SeenSubject::Session(_) => u64::MAX,
        };
        let news = News::new(self, snapshot, seen, warnings_after_ms);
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
    turns: TurnIndex<'a>,
}

impl<'a> News<'a> {
    /// The turns that ended before `warnings_after_ms` say nothing new about any task.
    fn new(
        logs: &'a BoardLogs,
        snapshot: &BoardSnapshot,
        seen: &'a Seen,
        warnings_after_ms: u64,
    ) -> Self {
        Self {
            seen,
            turns: TurnIndex::new(&logs.sessions, snapshot.all_sessions(), warnings_after_ms),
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
                pull: None,
                warning: None,
            });
        }
        for (session, change) in &sessions {
            if self.is_new(session, change) {
                marks.push(session_mark(session, change));
                changes.push(change.clone());
            }
        }
        changes.reverse();
        let pulls_through = self.seen.pulls_through(&view.id);
        let pull_changes: Vec<_> = view
            .pulls
            .iter()
            .flat_map(|pull| {
                let added_ms = task.pulls_added_ms.get(&pull.key).copied();
                let through_ms = pulls_through.max(added_ms.unwrap_or_default());
                pull_changes(pull, pull.shares_number(&view.pulls), through_ms)
            })
            .collect();
        if let Some(through_ms) = pull_changes.iter().map(|change| change.ts_ms).max() {
            marks.push(SeenMark {
                source: SeenSource::Pulls(view.id.clone()),
                through_ms,
            });
        }
        let pulls_group = pull_changes
            .iter()
            .filter_map(|change| Some(change.pull.as_ref()?.news.group()))
            .min();
        changes.extend(pull_changes);
        let warning_changes = self.warning_changes(view);
        if let Some(through_ms) = warning_changes.iter().map(|change| change.ts_ms).max() {
            marks.push(SeenMark {
                source: SeenSource::Warnings(view.id.clone()),
                through_ms,
            });
        }
        changes.extend(warning_changes);
        let group_of = |change: &CatchUpChange| Some(warning_group(view, change.warning.as_ref()?));
        let warnings_group = changes.iter().filter_map(group_of).min();
        let only_other_warnings = changes
            .iter()
            .all(|change| group_of(change) == Some(CatchUpGroup::Other));
        let group = match only_other_warnings {
            true => CatchUpGroup::Other,
            false => [pulls_group, warnings_group]
                .into_iter()
                .flatten()
                .fold(group(view.rollup, &sessions), CatchUpGroup::min),
        };
        let group = match group {
            _ if snooze_end.is_some() => CatchUpGroup::NeedsYou,
            CatchUpGroup::NeedsYou if view.snoozed_until_ms.is_some() => CatchUpGroup::Other,
            group => group,
        };
        let says_why = |change: &CatchUpChange| match &change.pull {
            _ if group == CatchUpGroup::Other => false,
            Some(pull) => pull.news.group() == group,
            None if change.warning.is_some() => group_of(change) == Some(group),
            None => snooze_end.is_some() && change.kind == CatchUpChangeKind::SnoozeEnded,
        };
        let subject = SeenSubject::Task(view.id.clone());
        entry(subject, group, changes, says_why, marks)
    }

    /// A warning is news once, when it starts. An overlap that is over is news until you look, with its times.
    fn warning_changes(&self, view: &TaskView) -> Vec<CatchUpChange> {
        let through_ms = self.seen.warnings_through(&view.id);
        let started = view
            .warnings
            .iter()
            .filter(|warning| warning.news_ms() > through_ms)
            .filter_map(|warning| {
                let news = match warning {
                    TaskWarning::SharedWorktree {
                        worktree,
                        sessions,
                        others,
                        ..
                    } => {
                        let (started, working) = who_started(sessions, others)?;
                        WarningNews::SharedWorktree {
                            worktree: worktree.clone(),
                            started,
                            working,
                        }
                    }
                    TaskWarning::BranchChanged {
                        worktree,
                        agent,
                        from,
                        to,
                        ..
                    } => WarningNews::BranchChanged {
                        worktree: worktree.clone(),
                        agent: agent.clone(),
                        from: from.clone(),
                        to: to.clone(),
                    },
                    TaskWarning::Uncommitted { .. } => return None,
                };
                Some((warning.news_ms(), news))
            });
        let own: Vec<&str> = view.sessions.iter().map(|s| s.key.as_str()).collect();
        let ended = self
            .turns
            .overlaps(&own, through_ms)
            .into_iter()
            .map(|overlap| (overlap.end_ms, WarningNews::SharedWorktreeEnded(overlap)));
        started
            .chain(ended)
            .map(|(ts_ms, news)| CatchUpChange {
                ts_ms,
                kind: CatchUpChangeKind::Warning,
                text: None,
                agent: None,
                pull: None,
                warning: Some(news),
            })
            .collect()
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
        entry(subject, group, vec![change], |_| false, vec![mark])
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
            pull: None,
            warning: None,
        })
    }
}

/// The session whose turn began last, and one that was working there already: of another task if it started, or else
/// any other.
fn who_started(
    sessions: &[WarningSession],
    others: &[WarningSession],
) -> Option<(WarningSession, WarningSession)> {
    let all = || sessions.iter().chain(others);
    let started = all().max_by_key(|session| session.turn_started_ms)?;
    let mine = sessions.iter().any(|session| session.key == started.key);
    let rest = |list: &[WarningSession]| {
        list.iter()
            .filter(|session| session.key != started.key)
            .min_by_key(|session| session.turn_started_ms)
            .cloned()
    };
    let working = match mine {
        true => rest(others).or_else(|| rest(sessions)),
        false => rest(sessions),
    }?;
    Some((started.clone(), working))
}

/// A marking done with changes needs you while the worktree still has some, and is only finished once it has none.
/// A turn ends by its session's last event, so a task whose sessions were quiet since `through_ms` has no new overlap.
fn worked_since(task: &TaskView, through_ms: u64) -> bool {
    task.sessions
        .iter()
        .any(|session| has_open_turn(session) || session.last_event_ms > through_ms)
}

fn warning_group(view: &TaskView, news: &WarningNews) -> CatchUpGroup {
    match news {
        WarningNews::SharedWorktree { .. } | WarningNews::BranchChanged { .. } => {
            CatchUpGroup::NeedsYou
        }
        WarningNews::SharedWorktreeEnded(_) => CatchUpGroup::Other,
        WarningNews::DoneUncommitted { worktree, .. } => {
            let holds = view.warnings.iter().any(|warning| {
                matches!(warning, TaskWarning::Uncommitted { .. }) && warning.worktree() == worktree
            });
            match holds {
                true => CatchUpGroup::NeedsYou,
                false => CatchUpGroup::Finished,
            }
        }
    }
}

/// A pull request has no history, so its news is what holds now and became so after `through_ms`. What Kanban saw at
/// its first read is news only when it needs you or the pull request is merged or closed, and what came before is none.
/// A merge or close is news only when the server's time of it is after `through_ms` too. A conflict is news once a
/// second read still sees it, because Gitea reports one for a moment while it checks again after a push.
fn pull_changes(pull: &TaskPull, shares_number: bool, through_ms: u64) -> Vec<CatchUpChange> {
    let Some(values) = &pull.values else {
        return Vec::new();
    };
    let first_read_ms = pull.first_read_ms.unwrap_or_default();
    let is_news = |ts_ms: u64, group: CatchUpGroup| {
        ts_ms > through_ms
            && (ts_ms > first_read_ms || ts_ms == first_read_ms && group != CatchUpGroup::Other)
    };
    let since = |status| pull.since.get(&status).copied();
    let closed_since =
        |status| since(status).filter(|_| values.closed_ms.is_none_or(|ms| ms > through_ms));
    let mut news: Vec<(Option<u64>, PullNews)> = Vec::new();
    match values.state {
        PullState::Merged => news.push((closed_since(PullStatus::Merged), PullNews::Merged)),
        PullState::Closed => news.push((closed_since(PullStatus::Closed), PullNews::Closed)),
        PullState::Open => {
            let failed: Vec<_> = values
                .failed_checks()
                .filter(|check| is_news(check.seen_ms, CatchUpGroup::NeedsYou))
                .collect();
            if let Some(seen_ms) = failed.iter().map(|check| check.seen_ms).max() {
                let names = failed.iter().map(|check| check.name.clone()).collect();
                news.push((Some(seen_ms), PullNews::ChecksFailed(names)));
            }
            for reviewer in &values.reviewers {
                let said = match reviewer.verdict {
                    Verdict::ChangesRequested => PullNews::ChangesRequested,
                    Verdict::Approved => PullNews::Approved,
                    Verdict::Waiting => continue,
                };
                news.push((Some(reviewer.seen_ms), said(reviewer.name.clone())));
            }
            let conflicts = since(PullStatus::Conflicts).filter(|ms| *ms < values.read_ms);
            if pull.statuses.contains(&PullStatus::Conflicts) {
                let target = values.target_branch.clone();
                news.push((conflicts, PullNews::Conflicts(target)));
            }
            let checks = &values.checks;
            let passed = !values.checks_unreadable
                && checks.iter().any(|check| check.state == CheckState::Passed)
                && checks
                    .iter()
                    .all(|check| matches!(check.state, CheckState::Passed | CheckState::Skipped));
            if passed {
                let passed_ms = checks.iter().map(|check| check.seen_ms).max();
                news.push((passed_ms, PullNews::ChecksPassed));
            }
        }
    }
    news.sort_by_key(|(_, news)| news.group());
    let (number, host) = (pull.key.number(), pull.key.host());
    news.into_iter()
        .filter_map(|(ts_ms, news)| Some((ts_ms?, news)))
        .filter(|(ts_ms, news)| is_news(*ts_ms, news.group()))
        .map(|(ts_ms, news)| CatchUpChange {
            ts_ms,
            kind: CatchUpChangeKind::Pull,
            text: None,
            agent: None,
            pull: Some(PullChange {
                number,
                host,
                shares_number,
                news,
            }),
            warning: None,
        })
        .collect()
}

/// The newest changes are shown, and the one that `says_why` the row is in its group always is.
fn entry(
    subject: SeenSubject,
    group: CatchUpGroup,
    mut changes: Vec<CatchUpChange>,
    says_why: impl Fn(&CatchUpChange) -> bool,
    marks: Vec<SeenMark>,
) -> Option<CatchUpEntry> {
    changes.sort_by_key(|change| Reverse(change.ts_ms));
    let changed_ms = changes.first()?.ts_ms;
    let more_changes = match changes.len().saturating_sub(SHOWN_CHANGES) {
        1 => 0,
        more => {
            let why = changes.iter().position(says_why);
            if let Some(why) = why.filter(|why| *why >= SHOWN_CHANGES) {
                changes.swap(SHOWN_CHANGES - 1, why);
            }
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
        | TaskOpKind::Decline
        | TaskOpKind::AddPull
        | TaskOpKind::DeclinePull => return None,
    };
    let warning = op
        .uncommitted
        .split_first()
        .map(|(first, more)| WarningNews::DoneUncommitted {
            worktree: first.worktree.clone(),
            files: first.files,
            more_worktrees: more.len() as u32,
        });
    Some(CatchUpChange {
        ts_ms: op.ts_ms,
        kind: match warning {
            Some(_) if kind == CatchUpChangeKind::Done => CatchUpChangeKind::Warning,
            _ => kind,
        },
        text: match kind {
            CatchUpChangeKind::Noted | CatchUpChangeKind::Blocked => op.text.clone(),
            _ => None,
        },
        agent: op.session.as_deref().and_then(agent_of),
        pull: None,
        warning: warning.filter(|_| kind == CatchUpChangeKind::Done),
    })
}

fn agent_of(session_key: &str) -> Option<String> {
    let (agent, _) = session_key.split_once(':')?;
    Some(agent.to_owned())
}
