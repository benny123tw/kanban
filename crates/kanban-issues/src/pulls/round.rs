use std::collections::{HashMap, HashSet};
use std::num::NonZeroU64;
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;

use kanban_core::issues::{IssueServer, IssueTry, ServerSystem};
use kanban_core::pulls::{
    BranchListing, PullCopies, PullCopyStore, PullsFound, PullsToRead, RepositoryToList, ServerTry,
    PULLS_PER_ROUND,
};
use kanban_core::{now_ms, BoardError, FailedRead, IssueProblem, PullKey, PullValues};

use super::{of_the_server, Listing, ServerPull};
use crate::connection::{Connection, Issues};
use crate::error::{IssueError, ServerError};
use crate::http::LONGEST_WAIT_MS;
use crate::refresh::{lock, save_as_they_come, RefreshGate, REQUESTS_AT_ONCE_PER_SERVER};
use crate::token::TokenStore;

enum Found {
    Pull(PullKey, Result<PullValues, FailedRead>),
    Listing(BranchListing),
    Server(ServerTry),
}

impl<S: TokenStore> Issues<S> {
    /// Asks each connected host about what `to_read` holds for it, at the same time, and saves what they answer as it
    /// comes. A host that asked Kanban to wait is not asked until then, unless the wait ends more than
    /// [`LONGEST_WAIT_MS`] away, which only a clock that changed can cause. True means that a server did not answer at
    /// all, so another try can go better soon.
    ///
    /// Run it after [`Issues::refresh`] and not beside it: each sends up to [`REQUESTS_AT_ONCE_PER_SERVER`] requests at
    /// once, and together they would send twice as many to one server.
    pub fn refresh_pulls(
        &self,
        to_read: &[PullsToRead],
        copies: &PullCopyStore,
        gate: &RefreshGate,
    ) -> Result<bool, IssueError> {
        let servers = self.servers()?;
        let saved = copies.load();
        let now = now_ms();
        let hosts: Vec<(&PullsToRead, &IssueServer)> = to_read
            .iter()
            .filter_map(|to_read| {
                let server = servers.pull_server(to_read.host);
                let server = server.filter(|server| server.id == to_read.server)?;
                let tried = saved.server_try(&servers, to_read.host);
                let not_before = tried.and_then(|tried| tried.not_before_ms);
                let waits = not_before.is_some_and(|ms| ms > now && ms <= now + LONGEST_WAIT_MS);
                let empty = to_read.repositories.is_empty() && to_read.pulls.is_empty();
                (!waits && !empty).then_some((to_read, server))
            })
            .collect();
        if hosts.is_empty() {
            return Ok(false);
        }
        let mut branch_tasks = HashMap::new();
        for (to_read, _) in &hosts {
            branch_tasks.extend(to_read.branch_tasks.clone());
        }
        let unsaved = &AtomicBool::new(false);
        // A server connected after this check answers later, and the copies keep the newest try.
        let connected = |id: &str| {
            let host = hosts.iter().find(|(_, server)| server.id == id);
            host.is_some_and(|(to_read, server)| self.is_connected(to_read.host, server))
        };
        let save = |found: Vec<Found>| -> Result<(), BoardError> {
            let mut record = PullsFound {
                branch_tasks: branch_tasks.clone(),
                ..PullsFound::default()
            };
            for found in found {
                match found {
                    Found::Pull(key, result) => {
                        let server = hosts.iter().find(|(to_read, _)| to_read.host == key.host());
                        if server.is_some_and(|(_, server)| connected(&server.id)) {
                            record.pulls.push((key, result));
                        }
                    }
                    Found::Listing(listing) if connected(&listing.server) => {
                        record.branches.push(listing);
                    }
                    Found::Server(tried) if connected(&tried.server) => {
                        record.server_tries.push(tried);
                    }
                    Found::Listing(_) | Found::Server(_) => {}
                }
            }
            let empty = record.pulls.is_empty() && record.branches.is_empty();
            if empty && record.server_tries.is_empty() {
                return Ok(());
            }
            copies.record(&record)
        };
        thread::scope(|scope| {
            let (send, found) = mpsc::channel();
            let saved = &saved;
            let rounds: Vec<_> = hosts
                .iter()
                .map(|&(to_read, server)| {
                    let send = send.clone();
                    let ended = move || {
                        let connected = self.is_connected(to_read.host, server);
                        gate.is_closed() || unsaved.load(Ordering::SeqCst) || !connected
                    };
                    scope.spawn(move || self.read_pulls(server, to_read, saved, &send, &ended))
                })
                .collect();
            drop(send);
            let saved = save_as_they_come(&found, |found| gate.save(|| save(found)));
            unsaved.store(saved.is_err(), Ordering::SeqCst);
            let mut unanswered = false;
            for round in rounds {
                unanswered |= round.join().unwrap_or_else(|panic| resume_unwind(panic));
            }
            Ok(saved.map(|()| unanswered)?)
        })
    }

    fn read_pulls(
        &self,
        server: &IssueServer,
        to_read: &PullsToRead,
        saved: &PullCopies,
        send: &Sender<Found>,
        ended: &(dyn Fn() -> bool + Sync),
    ) -> bool {
        if ended() {
            return false;
        }
        let tried = |problem: Option<IssueProblem>, ts_ms: u64, not_before_ms: Option<u64>| {
            let server = server.id.clone();
            let last_try = IssueTry { ts_ms, problem };
            let tried = ServerTry {
                server,
                last_try,
                not_before_ms,
            };
            let _ = send.send(Found::Server(tried));
        };
        let fail_all = |problem: IssueProblem, ts_ms: u64| {
            let failed = FailedRead { ts_ms, problem };
            for key in &to_read.pulls {
                let _ = send.send(Found::Pull(key.clone(), Err(failed)));
            }
        };
        let Ok(connection) = self.open_server(to_read.host.into(), server) else {
            let ts_ms = now_ms();
            tried(Some(IssueProblem::NoToken), ts_ms, None);
            fail_all(IssueProblem::NoToken, ts_ms);
            return false;
        };
        // Alone and first, so that a token without the repository permission costs one request and says so.
        if let Err(error) = connection.check_pulls() {
            let problem = of_the_server(error.problem);
            tried(
                Some(problem),
                error.ts_ms,
                error.retry_at_ms.map(NonZeroU64::get),
            );
            // The pull requests keep what they had until the next round, which asks for them first.
            if !matches!(problem, IssueProblem::NoAnswer | IssueProblem::Unavailable) {
                fail_all(problem, error.ts_ms);
            }
            return problem == IssueProblem::NoAnswer;
        }
        let round = Round {
            connection: &connection,
            server: &server.id,
            to_read,
            saved,
            send,
            ended,
            stopped: Mutex::new(None),
            cannot_read: AtomicBool::new(false),
        };
        round.run();
        // Sent once the round ends, so that a token that can't read a repository is not shown as one that works first.
        let (problem, not_before_ms) = round.outcome();
        tried(problem, now_ms(), not_before_ms);
        problem == Some(IssueProblem::NoAnswer)
    }
}

struct Listed<'a> {
    repository: &'a RepositoryToList,
    listing: Listing<'a>,
}

struct Round<'a> {
    connection: &'a Connection,
    server: &'a str,
    to_read: &'a PullsToRead,
    saved: &'a PullCopies,
    send: &'a Sender<Found>,
    ended: &'a (dyn Fn() -> bool + Sync),
    /// The first problem of the server or the token, with the time that the server asked Kanban to wait until
    stopped: Mutex<Option<(IssueProblem, Option<u64>)>>,
    /// GitHub answered that the token can't read a repository of a task, or a part of a pull request.
    cannot_read: AtomicBool,
}

impl Round<'_> {
    fn stopped(&self) -> bool {
        (self.ended)() || lock(&self.stopped).is_some()
    }

    /// Only a problem of the server or the token stops the round. The others are of one repository or one pull request.
    ///
    /// GitHub answers 404 for a repository that the token can't see. A listing asks for the origin of a branch that the
    /// user works on, so it exists, and either answer says that the token can't read it.
    fn judge(&self, error: &ServerError, listing: bool) {
        use IssueProblem as P;

        let github = error.system == ServerSystem::GitHub;
        match error.problem {
            P::NoAnswer
            | P::Unavailable
            | P::TokenRefused
            | P::UntrustedCertificate
            | P::CertificateChanged
            | P::NoToken => {
                let mut stopped = lock(&self.stopped);
                stopped.get_or_insert((error.problem, error.retry_at_ms.map(NonZeroU64::get)));
            }
            P::NoPermission if github => self.cannot_read.store(true, Ordering::SeqCst),
            P::NotFound if github && listing => self.cannot_read.store(true, Ordering::SeqCst),
            P::NoPermission | P::NotFound | P::PullRequest | P::UnexpectedAnswer => {}
        }
    }

    /// The try of the server that the round ends with
    fn outcome(&self) -> (Option<IssueProblem>, Option<u64>) {
        if let Some((problem, not_before_ms)) = *lock(&self.stopped) {
            return (Some(of_the_server(problem)), not_before_ms);
        }
        let cannot_read = self.cannot_read.load(Ordering::SeqCst);
        (cannot_read.then_some(IssueProblem::NoPermission), None)
    }

    fn run(&self) {
        let repositories = self.to_read.repositories.iter().collect();
        let listed = at_once(repositories, |repository| {
            if self.stopped() {
                return None;
            }
            let mut branches: Vec<&str> = Vec::new();
            for branch in &repository.branches {
                if !branches.contains(&branch.branch.as_str()) {
                    branches.push(&branch.branch);
                }
            }
            let listing = self
                .connection
                .list_pulls(&repository.repository, &branches);
            if let Some(error) = &listing.error {
                self.judge(error, true);
            }
            Some(Listed {
                repository,
                listing,
            })
        });
        let mut items: HashMap<PullKey, ServerPull> = HashMap::new();
        let mut found: Vec<PullKey> = Vec::new();
        let listed_ms = now_ms();
        for Listed {
            repository,
            listing,
        } in listed.into_iter().flatten()
        {
            let Listing {
                pulls, branches, ..
            } = listing;
            let listed_branches = repository.branches.iter();
            for branch in
                listed_branches.filter(|branch| branches.contains(&branch.branch.as_str()))
            {
                let of_branch = pulls
                    .iter()
                    .filter(|pull| pull.source_branch == branch.branch && !pull.from_fork);
                let keys = of_branch.map(|pull| pull.key.clone());
                let listing = BranchListing {
                    repo_id: branch.repo_id.clone(),
                    branch: branch.branch.clone(),
                    server: self.server.to_owned(),
                    pulls: keys.collect(),
                    listed_ms,
                    tasks: Vec::new(),
                };
                found.extend(listing.pulls.iter().cloned());
                let _ = self.send.send(Found::Listing(listing));
            }
            for pull in pulls {
                items.insert(pull.key.clone(), pull);
            }
        }
        let declined = &self.to_read.declined;
        let found = found.into_iter().filter(|key| !declined.contains(key));
        let changed =
            found.filter(|key| items.get(key).is_some_and(|pull| self.changed(key, pull)));
        let mut asked = HashSet::new();
        let mut reads = Vec::new();
        for key in changed.chain(self.to_read.pulls.iter().cloned()) {
            if reads.len() == PULLS_PER_ROUND {
                break;
            }
            if !asked.insert(key.clone()) {
                continue;
            }
            match items.get(&key) {
                Some(pull) if self.changes(&key, pull) => {
                    reads.push((key, Some(pull.clone())));
                }
                Some(_) => {}
                None => reads.push((key, None)),
            }
        }
        at_once(reads, |(key, listed)| {
            if !self.stopped() {
                self.read(key, listed);
            }
        });
    }

    /// A merged or closed pull request that a listing shows as it was read needs no more requests.
    fn changes(&self, key: &PullKey, pull: &ServerPull) -> bool {
        let saved = self.saved.values(key);
        pull.is_open() || saved.is_none_or(|saved| saved.state != pull.state)
    }

    /// New, or changed since it was read, so it comes before the others. A check does not change it, which is why
    /// the others are read too.
    fn changed(&self, key: &PullKey, pull: &ServerPull) -> bool {
        let Some(saved) = self.saved.values(key) else {
            return true;
        };
        let updated = pull.updated_ms.is_some_and(|ms| ms > saved.read_ms);
        saved.state != pull.state || (pull.is_open() && updated)
    }

    /// A key whose repository moved keeps the values under the key that was asked for, as an issue that moved does.
    fn read(&self, asked: PullKey, listed: Option<ServerPull>) {
        let read = match listed {
            Some(listed) => Ok(listed),
            None => self.connection.pull(&asked),
        };
        let values = read.and_then(|pull| self.connection.pull_values(&pull));
        if values.as_ref().is_ok_and(|values| values.checks_unreadable) {
            self.cannot_read.store(true, Ordering::SeqCst);
        }
        let result = values.map_err(|error| {
            self.judge(&error, false);
            error.failed_read()
        });
        let _ = self.send.send(Found::Pull(asked, result));
    }
}

fn at_once<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = items.len().min(REQUESTS_AT_ONCE_PER_SERVER);
    let items = Mutex::new(items.into_iter());
    let results = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some(item) = lock(&items).next() else {
                    break;
                };
                let result = work(item);
                lock(&results).push(result);
            });
        }
    });
    results.into_inner().unwrap_or_else(PoisonError::into_inner)
}
