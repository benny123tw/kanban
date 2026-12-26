use std::collections::{HashMap, HashSet};
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;

use kanban_core::issues::{IssueServer, IssueTry};
use kanban_core::pulls::{
    BranchListing, PullCopies, PullCopyStore, PullsFound, PullsToRead, RepositoryToList,
    PULLS_PER_ROUND,
};
use kanban_core::{now_ms, BoardError, FailedRead, IssueProblem, IssueSystem, PullKey, PullValues};

use super::{of_the_server, GiteaPull, PAGE};
use crate::connection::{Connection, Issues};
use crate::error::{IssueError, ServerError};
use crate::refresh::{lock, save_as_they_come, RefreshGate, REQUESTS_AT_ONCE_PER_SERVER};
use crate::token::TokenStore;

/// A repository with more open pull requests than these pages hold has the others of its tasks read one by one.
const OPEN_PAGES: u64 = 3;
/// The latest closed ones, so that a pull request that was opened and merged between two rounds is still found
const CLOSED_PAGES: u64 = 1;

enum Found {
    Pull(PullKey, Result<PullValues, FailedRead>),
    Listing(BranchListing),
    Server(IssueTry),
}

impl<S: TokenStore> Issues<S> {
    /// Asks the connected Gitea server about `to_read` and saves what it answers as it comes. True means that the server
    /// did not answer at all, so another try can go better soon.
    ///
    /// Run it after [`Issues::refresh`] and not beside it: each sends up to [`REQUESTS_AT_ONCE_PER_SERVER`] requests at
    /// once, and together they would send twice as many to one server.
    pub fn refresh_pulls(
        &self,
        to_read: &PullsToRead,
        copies: &PullCopyStore,
        gate: &RefreshGate,
    ) -> Result<bool, IssueError> {
        let servers = self.servers()?;
        let gitea = servers.gitea.as_ref();
        let Some(server) = gitea.filter(|server| server.id == to_read.server) else {
            return Ok(false);
        };
        if to_read.repositories.is_empty() && to_read.pulls.is_empty() {
            return Ok(false);
        }
        let saved = copies.load();
        let unsaved = AtomicBool::new(false);
        let connected = || self.is_connected(IssueSystem::Gitea, server);
        let ended = || gate.is_closed() || unsaved.load(Ordering::SeqCst) || !connected();
        // A server connected after this check answers later, and the copies keep the newest try.
        let save = |found: Vec<Found>| -> Result<(), BoardError> {
            if !connected() {
                return Ok(());
            }
            let mut record = PullsFound {
                server: server.id.clone(),
                branch_tasks: to_read.branch_tasks.clone(),
                ..PullsFound::default()
            };
            for found in found {
                match found {
                    Found::Pull(key, result) => record.pulls.push((key, result)),
                    Found::Listing(listing) => record.branches.push(listing),
                    Found::Server(last_try) => record.server_try = Some(last_try),
                }
            }
            copies.record(&record)
        };
        thread::scope(|scope| {
            let (send, found) = mpsc::channel();
            let ended = &ended;
            let round = scope.spawn(move || self.read_pulls(server, to_read, &saved, &send, ended));
            let saved = save_as_they_come(&found, |found| gate.save(|| save(found)));
            unsaved.store(saved.is_err(), Ordering::SeqCst);
            let unanswered = round.join().unwrap_or_else(|panic| resume_unwind(panic));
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
        let fail_all = |problem: IssueProblem, ts_ms: u64| {
            let failed = FailedRead { ts_ms, problem };
            for key in &to_read.pulls {
                let _ = send.send(Found::Pull(key.clone(), Err(failed)));
            }
        };
        let Ok(connection) = self.open_server(IssueSystem::Gitea, server) else {
            let ts_ms = now_ms();
            let problem = Some(IssueProblem::NoToken);
            let _ = send.send(Found::Server(IssueTry { ts_ms, problem }));
            fail_all(IssueProblem::NoToken, ts_ms);
            return false;
        };
        // Alone and first, so that a token without the repository permission costs one request and says so.
        if let Err(error) = connection.check_pulls() {
            let problem = of_the_server(error.problem);
            let last_try = IssueTry {
                ts_ms: error.ts_ms,
                problem: Some(problem),
            };
            let _ = send.send(Found::Server(last_try));
            // The pull requests keep what they had until the next round, which asks for them first.
            if !matches!(problem, IssueProblem::NoAnswer | IssueProblem::Unavailable) {
                fail_all(problem, error.ts_ms);
            }
            return problem == IssueProblem::NoAnswer;
        }
        let answered = IssueTry {
            ts_ms: now_ms(),
            problem: None,
        };
        let _ = send.send(Found::Server(answered));
        let round = Round {
            connection: &connection,
            server: &server.id,
            to_read,
            saved,
            send,
            ended,
            gave_up: AtomicBool::new(false),
            unanswered: AtomicBool::new(false),
        };
        round.run();
        let unanswered = round.unanswered.into_inner();
        if unanswered {
            // A listing without an answer leaves no pull request with a try, and the retry looks for one.
            let problem = Some(IssueProblem::NoAnswer);
            let _ = send.send(Found::Server(IssueTry {
                ts_ms: now_ms(),
                problem,
            }));
        }
        unanswered
    }
}

struct Listed<'a> {
    repository: &'a RepositoryToList,
    pulls: Vec<GiteaPull>,
}

struct Round<'a> {
    connection: &'a Connection,
    server: &'a str,
    to_read: &'a PullsToRead,
    saved: &'a PullCopies,
    send: &'a Sender<Found>,
    ended: &'a (dyn Fn() -> bool + Sync),
    gave_up: AtomicBool,
    unanswered: AtomicBool,
}

impl Round<'_> {
    fn stopped(&self) -> bool {
        (self.ended)() || self.gave_up.load(Ordering::SeqCst)
    }

    /// Only a problem of the server or the token stops the round. The others are of one repository or one pull request.
    fn judge(&self, error: &ServerError) {
        use IssueProblem as P;

        match error.problem {
            P::NoAnswer => {
                self.unanswered.store(true, Ordering::SeqCst);
                self.gave_up.store(true, Ordering::SeqCst);
            }
            P::Unavailable
            | P::TokenRefused
            | P::UntrustedCertificate
            | P::CertificateChanged
            | P::NoToken => self.gave_up.store(true, Ordering::SeqCst),
            P::NoPermission | P::NotFound | P::PullRequest | P::UnexpectedAnswer => {}
        }
    }

    fn run(&self) {
        let repositories = self.to_read.repositories.iter().collect();
        let listed = at_once(repositories, |repository| {
            if self.stopped() {
                return None;
            }
            match self.list(&repository.repository) {
                Ok(pulls) => Some(Listed { repository, pulls }),
                Err(error) => {
                    self.judge(&error);
                    None
                }
            }
        });
        let mut items: HashMap<PullKey, GiteaPull> = HashMap::new();
        let mut found: Vec<PullKey> = Vec::new();
        let listed_ms = now_ms();
        for Listed { repository, pulls } in listed.into_iter().flatten() {
            for branch in &repository.branches {
                let of_branch = pulls
                    .iter()
                    .filter(|pull| pull.head.name() == branch.branch && !pull.is_from_fork());
                let keys = of_branch.filter_map(|pull| pull.key(&repository.repository));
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
                if let Some(key) = pull.key(&repository.repository) {
                    items.insert(key, pull);
                }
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
            match items.get_key_value(&key) {
                Some((listed, pull)) if self.changes(&key, pull) => {
                    reads.push((key, Some((listed.clone(), pull.clone()))));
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

    /// The open pull requests of a repository that fit in [`OPEN_PAGES`], and its latest closed ones
    fn list(&self, repository: &str) -> Result<Vec<GiteaPull>, ServerError> {
        let mut pulls = Vec::new();
        for page in 1..=OPEN_PAGES {
            let (open, count) = self.connection.list_pulls(repository, "open", page)?;
            let read = open.len() as u64;
            pulls.extend(open);
            let more = count.map_or(read >= PAGE, |count| (pulls.len() as u64) < count);
            if read == 0 || !more {
                break;
            }
        }
        for page in 1..=CLOSED_PAGES {
            pulls.extend(self.connection.list_pulls(repository, "closed", page)?.0);
        }
        Ok(pulls)
    }

    /// A merged or closed pull request that a listing shows as it was read needs no more requests.
    fn changes(&self, key: &PullKey, pull: &GiteaPull) -> bool {
        let saved = self.saved.values(key);
        pull.is_open() || saved.is_none_or(|saved| saved.state != pull.state())
    }

    /// New, or changed since it was read, so it comes before the others. A check does not change it, which is why
    /// the others are read too.
    fn changed(&self, key: &PullKey, pull: &GiteaPull) -> bool {
        let Some(saved) = self.saved.values(key) else {
            return true;
        };
        let updated = pull.updated_ms().is_some_and(|ms| ms > saved.read_ms);
        saved.state != pull.state() || (pull.is_open() && updated)
    }

    /// A key whose repository moved keeps the values under the key that was asked for, as an issue that moved does.
    fn read(&self, asked: PullKey, listed: Option<(PullKey, GiteaPull)>) {
        let read = match listed {
            Some(listed) => Ok(listed),
            None => self.connection.pull(&asked).map(|pull| {
                let key = pull.key(asked.repository());
                (key.unwrap_or_else(|| asked.clone()), pull)
            }),
        };
        let values = read.and_then(|(key, pull)| self.connection.pull_values(&key, &pull));
        let result = values.map_err(|error| {
            self.judge(&error);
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
