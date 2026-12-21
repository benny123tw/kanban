use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kanban_core::issues::{IssueCopyStore, TaskIssue};
use kanban_core::{
    now_ms, BoardError, FailedRead, IssueKey, IssueProblem, IssueSystem, IssueValues,
};

use crate::connection::{Connection, Issues};
use crate::error::{IssueError, ServerError};
use crate::token::TokenStore;

/// For one server
const REQUESTS_AT_ONCE: usize = 4;
/// Each save replaces `issues.json`, and the board reads it again.
const SAVE_GAP: Duration = Duration::from_secs(1);

type Outcome = (IssueKey, Result<IssueValues, FailedRead>);

/// Ends refreshes for good. A request cannot be stopped, but nothing is sent or saved after `close` returns.
#[derive(Default)]
pub struct RefreshGate {
    closed: AtomicBool,
    saving: Mutex<()>,
}

impl RefreshGate {
    /// Waits for a save in progress, because a process that exits during one leaves `issues.lock` behind.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        drop(lock(&self.saving));
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn save(&self, save: impl FnOnce() -> Result<(), BoardError>) -> Result<(), BoardError> {
        let _saving = lock(&self.saving);
        if self.is_closed() {
            return Ok(());
        }
        save()
    }
}

impl<S: TokenStore> Issues<S> {
    /// Reads each issue of `linked` once and saves what comes of it, about every second. It leaves out the issues of a
    /// system without a connected server, and with none left it touches neither the keychain nor a file. A server
    /// that refuses the token or does not answer gets one or two requests, and its other issues share that outcome.
    ///
    /// It returns after the last request, or early with the error when the outcomes cannot be saved.
    pub fn refresh(
        &self,
        linked: &[TaskIssue],
        copies: &IssueCopyStore,
        gate: &RefreshGate,
    ) -> Result<(), IssueError> {
        let servers = self.servers()?;
        let rounds: Vec<_> = IssueSystem::ALL
            .into_iter()
            .filter(|system| servers.get(*system).is_some())
            .map(|system| (system, keys_of(system, linked)))
            .filter(|(_, keys)| !keys.is_empty())
            .collect();
        if rounds.is_empty() {
            return Ok(());
        }
        let unsaved = AtomicBool::new(false);
        let ended = || gate.is_closed() || unsaved.load(Ordering::SeqCst);
        let saved = thread::scope(|scope| {
            let (send, outcomes) = mpsc::channel();
            for (system, keys) in rounds {
                let (send, ended) = (send.clone(), &ended);
                scope.spawn(move || self.refresh_server(system, keys, &send, ended));
            }
            drop(send);
            let saved =
                save_as_they_come(&outcomes, |outcomes| gate.save(|| copies.record(outcomes)));
            unsaved.store(saved.is_err(), Ordering::SeqCst);
            saved
        });
        Ok(saved?)
    }

    fn refresh_server(
        &self,
        system: IssueSystem,
        keys: VecDeque<IssueKey>,
        send: &Sender<Outcome>,
        ended: &(impl Fn() -> bool + Sync),
    ) {
        if ended() {
            return;
        }
        let failed = match self.open(system) {
            Ok(connection) => return Round::new(&connection, keys).run(send, ended),
            Err(IssueError::NoToken(..) | IssueError::Token(_)) => FailedRead {
                ts_ms: now_ms(),
                problem: IssueProblem::NoToken,
            },
            // Someone disconnected the server a moment ago.
            Err(_) => return,
        };
        for key in keys {
            let _ = send.send((key, Err(failed)));
        }
    }
}

/// Each issue once. Those whose last try failed come last, so that one that never answers cannot keep a round from
/// reaching the others.
fn keys_of(system: IssueSystem, linked: &[TaskIssue]) -> VecDeque<IssueKey> {
    let mut seen = HashSet::new();
    let mut issues: Vec<_> = linked
        .iter()
        .filter(|issue| issue.key.system() == system && seen.insert(&issue.key))
        .collect();
    issues.sort_by_key(|issue| issue.last_try.is_some_and(|last| last.problem.is_some()));
    issues.into_iter().map(|issue| issue.key.clone()).collect()
}

/// Saves the first outcome at once and then what came in each `SAVE_GAP`, until every sender is gone.
fn save_as_they_come(
    outcomes: &Receiver<Outcome>,
    save: impl Fn(&[Outcome]) -> Result<(), BoardError>,
) -> Result<(), BoardError> {
    let mut due = Instant::now();
    while let Ok(first) = outcomes.recv() {
        let mut batch = vec![first];
        while let Ok(next) = outcomes.recv_timeout(due.saturating_duration_since(Instant::now())) {
            batch.push(next);
        }
        save(&batch)?;
        due = Instant::now() + SAVE_GAP;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Server {
    Unproven,
    /// It answered a request that has nothing to do with one issue, so a failure can be of that issue alone.
    Works,
    GaveUp,
    /// For every issue
    Failed(FailedRead),
}

/// One server's part of a refresh
struct Round<'a> {
    connection: &'a Connection,
    keys: Mutex<VecDeque<IssueKey>>,
    server: Mutex<Server>,
}

impl<'a> Round<'a> {
    fn new(connection: &'a Connection, keys: VecDeque<IssueKey>) -> Self {
        Self {
            connection,
            keys: Mutex::new(keys),
            server: Mutex::new(Server::Unproven),
        }
    }

    fn run(self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) {
        // Alone, so that a refused token costs one request and not several
        self.read_next(send, ended);
        let left = lock(&self.keys).len();
        thread::scope(|scope| {
            for _ in 0..left.min(REQUESTS_AT_ONCE) {
                scope.spawn(|| while self.read_next(send, ended) {});
            }
        });
        if let Server::Failed(failed) = *lock(&self.server) {
            for key in lock(&self.keys).drain(..) {
                let _ = send.send((key, Err(failed)));
            }
        }
    }

    /// False when nothing is left to ask for.
    fn read_next(&self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) -> bool {
        if ended() || matches!(*lock(&self.server), Server::GaveUp | Server::Failed(_)) {
            return false;
        }
        let Some(key) = lock(&self.keys).pop_front() else {
            return false;
        };
        let read = self.connection.read(&key).map_err(|e| e.failed_read());
        if let Err(failed) = read {
            self.judge(failed);
        }
        let _ = send.send((key, read));
        true
    }

    /// Keeps the lock while it asks the server, so that no other request starts before the answer.
    fn judge(&self, failed: FailedRead) {
        use IssueProblem as P;

        let mut server = lock(&self.server);
        *server = match (failed.problem, *server) {
            (_, Server::GaveUp | Server::Failed(_)) | (P::NotFound | P::PullRequest, _) => return,
            (P::TokenRefused | P::UntrustedCertificate | P::NoToken, _) => Server::Failed(failed),
            (P::NoPermission | P::UnexpectedAnswer, Server::Works) => return,
            // It works and still answers nothing for a second issue. The rest keep their values until the next round,
            // which asks for them first.
            (P::NoAnswer | P::Unavailable, Server::Works) => Server::GaveUp,
            (_, Server::Unproven) => match self.connection.check() {
                Ok(()) => Server::Works,
                Err(IssueError::Server(error)) => Server::Failed(of_the_server(&error)),
                Err(_) => Server::Failed(failed),
            },
        };
    }
}

/// A 404 for the address that every server has says nothing about an issue.
fn of_the_server(error: &ServerError) -> FailedRead {
    let failed = error.failed_read();
    let problem = match failed.problem {
        IssueProblem::NotFound | IssueProblem::PullRequest => IssueProblem::UnexpectedAnswer,
        problem => problem,
    };
    FailedRead { problem, ..failed }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
