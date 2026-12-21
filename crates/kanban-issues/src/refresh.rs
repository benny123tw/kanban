use std::collections::{HashSet, VecDeque};
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kanban_core::issues::{IssueCopyStore, IssueServer, TaskIssue};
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
    /// A server that is disconnected or replaced meanwhile gets no more requests, and none of its answers is saved.
    ///
    /// It returns after the last request, or early with the error when the outcomes cannot be saved. True means that a
    /// server did not answer at all, so another try can go better soon.
    pub fn refresh(
        &self,
        linked: &[TaskIssue],
        copies: &IssueCopyStore,
        gate: &RefreshGate,
    ) -> Result<bool, IssueError> {
        let servers = self.servers()?;
        let rounds: Vec<_> = IssueSystem::ALL
            .into_iter()
            .filter_map(|system| Some((system, servers.get(system)?, keys_of(system, linked))))
            .filter(|(_, _, keys)| !keys.is_empty())
            .collect();
        if rounds.is_empty() {
            return Ok(false);
        }
        let unsaved = AtomicBool::new(false);
        let ended = || gate.is_closed() || unsaved.load(Ordering::SeqCst);
        // A server connected after this check answers later, and the copies keep the newest try.
        let save = |mut outcomes: Vec<Outcome>| {
            let now = self.servers.load()?;
            outcomes.retain(|(key, _)| now.get(key.system()) == servers.get(key.system()));
            match outcomes.is_empty() {
                true => Ok(()),
                false => copies.record(&outcomes),
            }
        };
        thread::scope(|scope| {
            let (send, outcomes) = mpsc::channel();
            let rounds: Vec<_> = rounds
                .into_iter()
                .map(|(system, server, keys)| {
                    let (send, ended) = (send.clone(), &ended);
                    scope.spawn(move || {
                        let ended = || ended() || !self.is_connected(system, server);
                        self.refresh_server(system, server, keys, &send, &ended)
                    })
                })
                .collect();
            drop(send);
            let saved = save_as_they_come(&outcomes, |outcomes| gate.save(|| save(outcomes)));
            unsaved.store(saved.is_err(), Ordering::SeqCst);
            let unanswered: Vec<bool> = rounds
                .into_iter()
                .map(|round| round.join().unwrap_or_else(|panic| resume_unwind(panic)))
                .collect();
            Ok(saved.map(|()| unanswered.contains(&true))?)
        })
    }

    /// Whether the settings still hold `server`. Each connection gets a new ID, also one to the same address.
    fn is_connected(&self, system: IssueSystem, server: &IssueServer) -> bool {
        let now = self.servers.load();
        now.is_ok_and(|now| now.get(system) == Some(server))
    }

    /// Whether the server did not answer at all
    fn refresh_server(
        &self,
        system: IssueSystem,
        server: &IssueServer,
        keys: VecDeque<IssueKey>,
        send: &Sender<Outcome>,
        ended: &(impl Fn() -> bool + Sync),
    ) -> bool {
        if ended() {
            return false;
        }
        match self.open_server(system, server) {
            Ok(connection) => Round::new(&connection, keys).run(send, ended),
            Err(_) => {
                let failed = FailedRead {
                    ts_ms: now_ms(),
                    problem: IssueProblem::NoToken,
                };
                for key in keys {
                    let _ = send.send((key, Err(failed)));
                }
                false
            }
        }
    }
}

/// Each issue once. The one with the oldest try comes first, so that each gets its turn, also when no round reaches them
/// all. A server that fails as a whole marks every issue at the same time, and then the oldest values decide.
fn keys_of(system: IssueSystem, linked: &[TaskIssue]) -> VecDeque<IssueKey> {
    let mut seen = HashSet::new();
    let mut issues: Vec<_> = linked
        .iter()
        .filter(|issue| issue.key.system() == system && seen.insert(&issue.key))
        .collect();
    issues.sort_by_key(|issue| {
        let read_ms = issue.values.as_ref().map(|values| values.read_ms);
        (issue.last_try.map(|last| last.ts_ms), read_ms)
    });
    issues.into_iter().map(|issue| issue.key.clone()).collect()
}

/// Saves the first outcome at once and then what came in each `SAVE_GAP`, until every sender is gone.
fn save_as_they_come(
    outcomes: &Receiver<Outcome>,
    save: impl Fn(Vec<Outcome>) -> Result<(), BoardError>,
) -> Result<(), BoardError> {
    let mut due = Instant::now();
    while let Ok(first) = outcomes.recv() {
        let mut batch = vec![first];
        while let Ok(next) = outcomes.recv_timeout(due.saturating_duration_since(Instant::now())) {
            batch.push(next);
        }
        save(batch)?;
        due = Instant::now() + SAVE_GAP;
    }
    Ok(())
}

/// What a round knows about its server
#[derive(Clone, Copy)]
enum Server {
    Unproven,
    /// It answered for the first issue.
    Answered,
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
    unanswered: AtomicBool,
}

impl<'a> Round<'a> {
    fn new(connection: &'a Connection, keys: VecDeque<IssueKey>) -> Self {
        Self {
            connection,
            keys: Mutex::new(keys),
            server: Mutex::new(Server::Unproven),
            unanswered: AtomicBool::new(false),
        }
    }

    /// Whether the server did not answer at all
    fn run(self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) -> bool {
        // Alone, so that a refused token costs one request and not several
        self.read_next(send, ended);
        {
            let mut server = lock(&self.server);
            if matches!(*server, Server::Unproven) {
                *server = Server::Answered;
            }
        }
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
        self.unanswered.into_inner()
    }

    /// False when nothing is left to ask for.
    fn read_next(&self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) -> bool {
        if ended() || matches!(*lock(&self.server), Server::GaveUp | Server::Failed(_)) {
            return false;
        }
        let Some(key) = lock(&self.keys).pop_front() else {
            return false;
        };
        let read = match self.connection.read(&key) {
            Ok(values) => Ok(values),
            Err(error) => match self.judge(error.failed_read(), ended) {
                Some(failed) => Err(failed),
                None => return true,
            },
        };
        let _ = send.send((key, read));
        true
    }

    /// What went wrong for the issue, after a look at whether it is the issue or the whole server. None when the issue
    /// keeps what it had, because the server itself failed the check that this answer led to, or the round gave up
    /// before the answer came. A busy server turns away whichever request comes after its limit, so a try marked there
    /// would send an issue that was never read behind the ones that were. Keeps the lock while it asks
    /// the server, so that no other request starts before the answer.
    fn judge(&self, failed: FailedRead, ended: &impl Fn() -> bool) -> Option<FailedRead> {
        use IssueProblem as P;

        let mut server = lock(&self.server);
        match (failed.problem, *server) {
            // A try that failed would count as the issue's turn, and the next round would ask for it last.
            (_, Server::GaveUp) => return None,
            (_, Server::Failed(_)) | (P::PullRequest, _) => return Some(failed),
            (P::TokenRefused | P::UntrustedCertificate | P::NoToken, _) => {
                *server = Server::Failed(failed);
                return Some(failed);
            }
            (P::NotFound, Server::Answered | Server::Works)
            | (P::NoPermission | P::UnexpectedAnswer, Server::Works) => return Some(failed),
            // It works and still answers nothing for a second issue. The rest keep what they had until the next round,
            // which asks for them first.
            (P::NoAnswer | P::Unavailable, Server::Works) => {
                *server = Server::GaveUp;
                return Some(failed);
            }
            (_, Server::Unproven | Server::Answered) if ended() => return Some(failed),
            (_, Server::Unproven | Server::Answered) => {}
        }
        let of_the_server = match self.connection.check() {
            Ok(()) => {
                *server = Server::Works;
                return Some(failed);
            }
            Err(IssueError::Server(error)) => of_the_server(&error),
            Err(_) => failed,
        };
        let problem = of_the_server.problem;
        self.unanswered
            .store(problem == P::NoAnswer, Ordering::SeqCst);
        match (*server, problem) {
            // Busy, or down since a moment ago. The issues left keep what they had, as after a second failure.
            (Server::Answered, problem) if problem != P::TokenRefused => {
                *server = Server::GaveUp;
                None
            }
            _ => {
                *server = Server::Failed(of_the_server);
                Some(of_the_server)
            }
        }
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
