use std::collections::{HashSet, VecDeque};
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kanban_core::issues::{
    Candidate, CandidateServers, IssueCopyStore, IssueServer, ServerSystem, TaskIssue,
};
use kanban_core::{
    now_ms, BoardError, FailedRead, IssueKey, IssueProblem, IssueServers, IssueSystem, IssueValues,
};

use crate::connection::{Connection, Issues};
use crate::error::{IssueError, ServerError};
use crate::token::TokenStore;

pub(crate) const REQUESTS_AT_ONCE_PER_SERVER: usize = 4;
/// Each save replaces `issues.json`, and the board reads it again.
const SAVE_GAP: Duration = Duration::from_secs(1);

/// Most candidates are words with a number, such as `utf-8`, and the server has no such issue.
const CANDIDATE_GAP_MS: u64 = 60 * 60 * 1000;

type Outcome = (IssueKey, Result<IssueValues, FailedRead>);

pub struct Candidates<'a> {
    pub named: Vec<Candidate>,
    /// The user can turn the suggestions off during a refresh.
    pub wanted: &'a (dyn Fn() -> bool + Sync),
}

impl Candidates<'_> {
    fn due(&self) -> impl Iterator<Item = &TaskIssue> {
        let open = self.named.iter().filter(|candidate| !candidate.declined);
        open.map(|candidate| &candidate.issue)
            .filter(|issue| is_due(issue, now_ms()))
    }

    fn servers(&self, servers: &IssueServers) -> CandidateServers {
        let server_of = |key: &IssueKey| Some(servers.get(key.system())?.id.clone());
        let keys = self.named.iter().map(|candidate| &candidate.issue.key);
        keys.filter_map(|key| Some((key.clone(), server_of(key)?)))
            .collect()
    }
}

/// A problem of the server or the token says nothing about the issue, so the next round asks again.
fn is_due(candidate: &TaskIssue, now_ms: u64) -> bool {
    candidate.last_try.is_none_or(|last| {
        let answered = last.problem.is_none_or(IssueProblem::is_refusal);
        // A saved time that is still to come is from a clock that was wrong.
        !answered || now_ms.abs_diff(last.ts_ms) >= CANDIDATE_GAP_MS
    })
}

/// Nothing is saved after `close` returns, but a request can still be on its way.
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

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub(crate) fn save(
        &self,
        save: impl FnOnce() -> Result<(), BoardError>,
    ) -> Result<(), BoardError> {
        let _saving = lock(&self.saving);
        if self.is_closed() {
            return Ok(());
        }
        save()
    }
}

impl<S: TokenStore> Issues<S> {
    /// True means that a server did not answer at all, so another try can go better soon.
    pub fn refresh(
        &self,
        linked: &[TaskIssue],
        candidates: Option<&Candidates<'_>>,
        copies: &IssueCopyStore,
        gate: &RefreshGate,
    ) -> Result<bool, IssueError> {
        let servers = self.servers()?;
        let rounds: Vec<_> = IssueSystem::ALL
            .into_iter()
            .filter_map(|system| {
                let asks = asks_of(system, linked, candidates);
                Some((system, servers.get(system)?, asks))
            })
            .filter(|(_, _, asks)| !asks.is_empty())
            .collect();
        if rounds.is_empty() {
            return Ok(false);
        }
        let unsaved = AtomicBool::new(false);
        let ended = || gate.is_closed() || unsaved.load(Ordering::SeqCst);
        let wants_candidates = || candidates.is_some_and(|candidates| (candidates.wanted)());
        let named = candidates.map(|candidates| candidates.servers(&servers));
        // A server connected after this check answers later, and the copies keep the newest try.
        let save = |mut outcomes: Vec<Outcome>| {
            let now = self.servers.load()?;
            outcomes.retain(|(key, _)| now.get(key.system()) == servers.get(key.system()));
            match (outcomes.is_empty(), &named) {
                (true, _) => Ok(()),
                (false, Some(named)) => copies.record_with_candidates(&outcomes, named),
                (false, None) => copies.record(&outcomes),
            }
        };
        thread::scope(|scope| {
            let (send, outcomes) = mpsc::channel();
            let rounds: Vec<_> = rounds
                .into_iter()
                .map(|(system, server, asks)| {
                    let (send, ended, wants_candidates) = (send.clone(), &ended, &wants_candidates);
                    scope.spawn(move || {
                        let ended = || ended() || !self.is_connected(system, server);
                        let round = (asks, wants_candidates as &(dyn Fn() -> bool + Sync));
                        self.refresh_server(system, server, round, &send, &ended)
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

    pub(crate) fn is_connected(
        &self,
        system: impl Into<ServerSystem>,
        server: &IssueServer,
    ) -> bool {
        let now = self.servers.load();
        now.is_ok_and(|now| now.get(system) == Some(server))
    }

    fn refresh_server(
        &self,
        system: IssueSystem,
        server: &IssueServer,
        (asks, wants_candidates): (VecDeque<Ask>, &(dyn Fn() -> bool + Sync)),
        send: &Sender<Outcome>,
        ended: &(impl Fn() -> bool + Sync),
    ) -> bool {
        if ended() {
            return false;
        }
        match self.open_server(system.into(), server) {
            Ok(connection) => Round::new(&connection, asks, wants_candidates).run(send, ended),
            Err(_) => {
                let failed = FailedRead {
                    ts_ms: now_ms(),
                    problem: IssueProblem::NoToken,
                };
                for ask in asks {
                    let _ = send.send((ask.key, Err(failed)));
                }
                false
            }
        }
    }
}

struct Ask {
    key: IssueKey,
    is_candidate: bool,
}

/// The oldest try comes first, so that each issue gets its turn even when no round reaches them all. A server that
/// fails as a whole marks every issue at the same time, and then the oldest values decide.
fn asks_of(
    system: IssueSystem,
    linked: &[TaskIssue],
    candidates: Option<&Candidates<'_>>,
) -> VecDeque<Ask> {
    let mut seen = HashSet::new();
    let linked = linked.iter().map(|issue| (issue, false));
    let candidates = candidates.into_iter().flat_map(Candidates::due);
    let mut issues: Vec<_> = linked
        .chain(candidates.map(|issue| (issue, true)))
        .filter(|(issue, _)| issue.key.system() == system && seen.insert(&issue.key))
        .collect();
    issues.sort_by_key(|(issue, is_candidate)| {
        let read_ms = issue.values.as_ref().map(|values| values.read_ms);
        (
            *is_candidate,
            issue.last_try.map(|last| last.ts_ms),
            read_ms,
        )
    });
    let asks = issues.into_iter().map(|(issue, is_candidate)| Ask {
        key: issue.key.clone(),
        is_candidate,
    });
    asks.collect()
}

pub(crate) fn save_as_they_come<T>(
    outcomes: &Receiver<T>,
    save: impl Fn(Vec<T>) -> Result<(), BoardError>,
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

#[derive(Clone, Copy)]
enum Server {
    Unproven,
    Answered,
    /// It answered a request that has nothing to do with one issue, so a failure can be of that issue alone.
    Works,
    GaveUp,
    Failed(FailedRead),
}

struct Round<'a> {
    connection: &'a Connection,
    asks: Mutex<VecDeque<Ask>>,
    wants_candidates: &'a (dyn Fn() -> bool + Sync),
    server: Mutex<Server>,
    unanswered: AtomicBool,
}

impl<'a> Round<'a> {
    fn new(
        connection: &'a Connection,
        asks: VecDeque<Ask>,
        wants_candidates: &'a (dyn Fn() -> bool + Sync),
    ) -> Self {
        Self {
            connection,
            asks: Mutex::new(asks),
            wants_candidates,
            server: Mutex::new(Server::Unproven),
            unanswered: AtomicBool::new(false),
        }
    }

    fn run(self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) -> bool {
        // Alone, so that a refused token costs one request and not several
        self.read_next(send, ended);
        {
            let mut server = lock(&self.server);
            if matches!(*server, Server::Unproven) {
                *server = Server::Answered;
            }
        }
        let left = lock(&self.asks).len();
        thread::scope(|scope| {
            for _ in 0..left.min(REQUESTS_AT_ONCE_PER_SERVER) {
                scope.spawn(|| while self.read_next(send, ended) {});
            }
        });
        if let Server::Failed(failed) = *lock(&self.server) {
            for ask in lock(&self.asks).drain(..) {
                let _ = send.send((ask.key, Err(failed)));
            }
        }
        self.unanswered.into_inner()
    }

    fn read_next(&self, send: &Sender<Outcome>, ended: &(impl Fn() -> bool + Sync)) -> bool {
        if ended() || matches!(*lock(&self.server), Server::GaveUp | Server::Failed(_)) {
            return false;
        }
        let Some(Ask { key, is_candidate }) = lock(&self.asks).pop_front() else {
            return false;
        };
        if is_candidate && !(self.wants_candidates)() {
            return true;
        }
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

    /// None leaves the issue as it was: a busy server turns away whichever request comes after its limit, so a try
    /// marked there would send an issue that was never read behind the ones that were. Keeps the lock while it asks the
    /// server, so that no other request starts before the answer.
    fn judge(&self, failed: FailedRead, ended: &impl Fn() -> bool) -> Option<FailedRead> {
        use IssueProblem as P;

        let mut server = lock(&self.server);
        match (failed.problem, *server) {
            // A try that failed would count as the issue's turn, and the next round would ask for it last.
            (_, Server::GaveUp) => return None,
            (_, Server::Failed(_))
            | (P::PullRequest, _)
            | (P::NotFound, Server::Answered | Server::Works)
            | (P::NoPermission | P::UnexpectedAnswer, Server::Works) => return Some(failed),
            (P::TokenRefused | P::UntrustedCertificate | P::CertificateChanged | P::NoToken, _) => {
                *server = Server::Failed(failed);
                return Some(failed);
            }
            // The rest keep what they had until the next round, which asks for them first.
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
            // Busy, or down since a moment ago.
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

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
