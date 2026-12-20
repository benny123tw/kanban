mod watch;
mod worker;

use std::{
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{
        atomic::AtomicU64,
        mpsc::{self, SyncSender},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle, ThreadId},
    time::{Duration, Instant},
};

use kanban_core::SeenStore;

use crate::{reading::Reading, BoardError, BoardIssue, BoardObserver};

type Waiter = SyncSender<Result<u64, BoardError>>;

#[derive(Default)]
pub(super) struct LiveBoard {
    subscription: Mutex<Option<Subscription>>,
    revision: Arc<AtomicU64>,
}

struct Subscription {
    shared: Arc<Shared>,
    worker_id: ThreadId,
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    requests: Mutex<Requests>,
    wake: Condvar,
    latest: Mutex<Option<Arc<Publication>>>,
}

#[derive(Default)]
struct Requests {
    stopped: bool,
    exited: bool,
    files_changed: bool,
    /// `projects.json` changes the projection and not the logs.
    projects_changed: bool,
    rescan: bool,
    watch_lost: bool,
    refreshes: Vec<Waiter>,
    reprojections: Vec<Waiter>,
}

impl Requests {
    fn has_work(&self) -> bool {
        self.stopped
            || self.files_changed
            || self.projects_changed
            || self.rescan
            || self.watch_lost
            || !self.refreshes.is_empty()
            || !self.reprojections.is_empty()
    }
}

impl Shared {
    fn wait(&self, deadline: Instant) -> Option<Requests> {
        let requests = self.requests.lock().unwrap();
        let (mut requests, _) = self
            .wake
            .wait_timeout_while(
                requests,
                deadline.saturating_duration_since(Instant::now()),
                |r| !r.has_work(),
            )
            .unwrap();
        if requests.stopped {
            return None;
        }
        Some(std::mem::take(&mut *requests))
    }

    fn signal_stop(&self) {
        self.requests.lock().unwrap().stopped = true;
        self.wake.notify_all();
    }

    fn stopped(&self) -> bool {
        self.requests.lock().unwrap().stopped
    }

    fn schedule(&self, change: watch::Change) {
        let mut requests = self.requests.lock().unwrap();
        match change {
            watch::Change::Files => requests.files_changed = true,
            watch::Change::Projects => requests.projects_changed = true,
            watch::Change::Rescan => requests.rescan = true,
            watch::Change::WatchLost => requests.watch_lost = true,
        }
        self.wake.notify_one();
    }
}

struct WorkerExit(Arc<Shared>);

impl Drop for WorkerExit {
    fn drop(&mut self) {
        let mut requests = self.0.requests.lock().unwrap();
        requests.exited = true;
        requests.refreshes.clear();
        requests.reprojections.clear();
        self.0.wake.notify_all();
    }
}

pub(super) struct Publication {
    pub(super) revision: u64,
    pub(super) reading: Reading,
}

fn inactive() -> BoardError {
    BoardError::Unavailable {
        message: "the live board is not running".into(),
    }
}

impl LiveBoard {
    pub(super) fn start(
        &self,
        directory: &Path,
        explicit_directory: bool,
        seen: Arc<SeenStore>,
        observer: Arc<dyn BoardObserver>,
    ) -> Result<(), BoardError> {
        let mut subscription = self.subscription.lock().unwrap();
        if let Some(active) = subscription.as_ref() {
            let requests = active.shared.requests.lock().unwrap();
            if !requests.exited {
                return Err(BoardError::Unavailable {
                    message: if requests.stopped {
                        "the live board is still stopping"
                    } else {
                        "the live board is already running"
                    }
                    .into(),
                });
            }
        }

        let path = std::path::absolute(directory).map_err(|error| BoardError::Io {
            path: directory.to_string_lossy().into_owned(),
            message: error.to_string(),
        })?;
        let shared = Arc::new(Shared::default());
        let worker = {
            let shared = shared.clone();
            let revision = self.revision.clone();
            thread::Builder::new()
                .name("kanban-board".into())
                .spawn(move || {
                    // Drop the observer and watcher before allowing a replacement subscription.
                    let _exit = WorkerExit(shared.clone());
                    let observer = observer;
                    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                        worker::run(
                            path,
                            explicit_directory,
                            &seen,
                            &shared,
                            &revision,
                            &*observer,
                        );
                    }));
                    if outcome.is_err() && !shared.stopped() {
                        worker::report(
                            &*observer,
                            BoardIssue {
                                code: "worker_stopped".into(),
                                message: "the live board worker stopped unexpectedly".into(),
                            },
                        );
                    }
                })
                .map_err(|error| BoardError::Unavailable {
                    message: format!("could not start the live board: {error}"),
                })?
        };
        *subscription = Some(Subscription {
            shared,
            worker_id: worker.thread().id(),
            worker: Some(worker),
        });
        Ok(())
    }

    pub(super) fn stop(&self) {
        let (shared, worker) = {
            let mut subscription = self.subscription.lock().unwrap();
            let Some(active) = subscription.as_mut() else {
                return;
            };
            active.shared.signal_stop();
            if active.worker_id == thread::current().id() {
                return;
            }
            (active.shared.clone(), active.worker.take())
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        } else {
            let _exited = shared
                .wake
                .wait_while(shared.requests.lock().unwrap(), |requests| !requests.exited)
                .unwrap();
        }
    }

    pub(super) fn refresh(&self) -> Result<u64, BoardError> {
        self.request(|requests| &mut requests.refreshes)
    }

    /// Projects the board again without rereading the logs or the Git metadata that a refresh rechecks.
    pub(super) fn reproject(&self) -> Result<u64, BoardError> {
        self.request(|requests| &mut requests.reprojections)
    }

    fn request(
        &self,
        waiters: impl FnOnce(&mut Requests) -> &mut Vec<Waiter>,
    ) -> Result<u64, BoardError> {
        let (send, receive) = mpsc::sync_channel(1);
        {
            let subscription = self.subscription.lock().unwrap();
            let active = subscription.as_ref().ok_or_else(inactive)?;
            let mut requests = active.shared.requests.lock().unwrap();
            if requests.stopped || requests.exited || active.worker_id == thread::current().id() {
                return Err(inactive());
            }
            waiters(&mut requests).push(send);
            active.shared.wake.notify_one();
        }
        receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => BoardError::RefreshTimedOut {
                    message: "timed out refreshing the live board".into(),
                },
                mpsc::RecvTimeoutError::Disconnected => inactive(),
            })?
    }

    pub(super) fn publication(&self) -> Result<Option<Arc<Publication>>, BoardError> {
        let subscription = self.subscription.lock().unwrap();
        let Some(active) = subscription.as_ref() else {
            return Ok(None);
        };
        if active.shared.requests.lock().unwrap().exited {
            return Ok(None);
        }
        let current = active.shared.latest.lock().unwrap().clone();
        current.map(Some).ok_or_else(|| BoardError::Unavailable {
            message: "the first live board snapshot is not ready".into(),
        })
    }

    /// The current publication, when it is still the one the caller has on screen.
    pub(super) fn publication_at(&self, revision: u64) -> Result<Arc<Publication>, BoardError> {
        let current = self.publication()?.ok_or_else(inactive)?;
        if current.revision != revision {
            return Err(BoardError::Superseded {
                current: current.revision,
            });
        }
        Ok(current)
    }
}

impl Drop for LiveBoard {
    fn drop(&mut self) {
        if let Some(active) = self.subscription.get_mut().unwrap().as_ref() {
            active.shared.signal_stop();
        }
    }
}
