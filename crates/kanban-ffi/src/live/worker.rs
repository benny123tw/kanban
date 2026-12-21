use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use kanban_core::{
    new_notifications, now_ms,
    reader::{log_fingerprint, FileFingerprint, LogFingerprint},
    rotate::{rotate_events, ROTATE_BYTES},
    session::{claude_transcript_shows_interrupt, SessionState},
    BoardLogs, BoardSnapshot, CommandGitResolver, Kanban, Project, SeenStore,
};

use super::{watch::DirectoryWatch, Publication, Shared};
use crate::{
    reading::Reading, BoardError, BoardIssue, BoardNotification, BoardObserver, ObserverError,
};

const DEBOUNCE: Duration = Duration::from_millis(150);
const SAFETY_POLL: Duration = Duration::from_secs(2);
const REPROJECT: Duration = Duration::from_secs(20);
const GIT_TTL: Duration = Duration::from_secs(30);
/// How long after a Codex session ends mid-turn a periodic pass rereads its rollout.
const ROLLOUT_WAIT_MS: u64 = 10 * 60 * 1000;

struct Replay {
    fingerprint: LogFingerprint,
    logs: Arc<BoardLogs>,
}

/// The last projects that could be read, and the file they were read from.
struct KnownProjects {
    fingerprint: Option<FileFingerprint>,
    list: Vec<Project>,
}

struct Worker<'a> {
    kanban: Kanban,
    seen: &'a SeenStore,
    observer: &'a dyn BoardObserver,
    shared: &'a Arc<Shared>,
    revision: &'a AtomicU64,
    explicit_directory: bool,
    watch: DirectoryWatch,
    replay: Option<Replay>,
    projects: Option<KnownProjects>,
    issue: Option<BoardIssue>,
    git: CommandGitResolver,
    git_deadline: Instant,
    /// A rotation dropped a generation since the last publication, so the fold lost history.
    dropped_history: bool,
}

pub(super) fn run(
    path: PathBuf,
    explicit_directory: bool,
    seen: &SeenStore,
    shared: &Arc<Shared>,
    revision: &AtomicU64,
    observer: &dyn BoardObserver,
) {
    Worker::new(path, explicit_directory, seen, shared, revision, observer).run();
}

impl<'a> Worker<'a> {
    fn new(
        path: PathBuf,
        explicit_directory: bool,
        seen: &'a SeenStore,
        shared: &'a Arc<Shared>,
        revision: &'a AtomicU64,
        observer: &'a dyn BoardObserver,
    ) -> Self {
        Worker {
            kanban: Kanban::open(path.clone()),
            seen,
            observer,
            shared,
            revision,
            explicit_directory,
            watch: DirectoryWatch::new(path),
            replay: None,
            projects: None,
            issue: None,
            git: CommandGitResolver::new(),
            git_deadline: Instant::now() + GIT_TTL,
            dropped_history: false,
        }
    }

    fn ensure_watch(&mut self) {
        let shared = self.shared.clone();
        self.watch.ensure(move |change| shared.schedule(change));
    }

    fn run(&mut self) {
        self.ensure_watch();
        let now = Instant::now();
        let mut poll_at = now + SAFETY_POLL;
        let mut project_at = now + REPROJECT;
        let mut read_at = Some(now);
        let mut force = false;
        let mut reprojection_requested = false;
        let mut waiters = Vec::new();

        loop {
            let periodic = poll_at.min(project_at).min(self.git_deadline);
            let deadline = [read_at, self.snooze_end()]
                .into_iter()
                .flatten()
                .fold(periodic, Instant::min);
            let Some(mut requests) = self.shared.wait(deadline) else {
                return;
            };
            let now = Instant::now();
            if requests.watch_lost {
                self.watch.invalidate();
            }
            if requests.files_changed || requests.rescan || requests.watch_lost {
                read_at.get_or_insert(now + DEBOUNCE);
            }
            force |= requests.rescan || requests.watch_lost;
            if !requests.refreshes.is_empty() {
                force = true;
                waiters.append(&mut requests.refreshes);
                read_at = Some(now);
            }
            reprojection_requested |= !requests.reprojections.is_empty();
            waiters.append(&mut requests.reprojections);

            let poll = now >= poll_at;
            if poll {
                self.ensure_watch();
                poll_at = now + SAFETY_POLL;
            }
            let git_expired = now >= self.git_deadline;
            if git_expired {
                self.reset_git(now);
            }
            let reproject = reprojection_requested
                || now >= project_at
                || git_expired
                || self.snooze_ended()
                || (poll && self.waiting_for_claude());
            let read = read_at.is_some_and(|at| now >= at);
            if !(read || poll || reproject) {
                continue;
            }
            if read {
                read_at = None;
            }
            if now >= project_at {
                project_at = now + REPROJECT;
            }

            let result = match self.reconcile(force, reproject) {
                Ok(Some(revision)) => Ok(revision),
                Ok(None) => {
                    // Writes during replay can leave the two logs from different points in time.
                    read_at.get_or_insert(Instant::now() + DEBOUNCE);
                    continue;
                }
                Err(error) => {
                    self.read_failed(&error, !waiters.is_empty());
                    Err(error)
                }
            };

            if self.shared.stopped() {
                return;
            }
            for waiter in waiters.drain(..) {
                let _ = waiter.send(result.clone());
            }
            force = false;
            reprojection_requested = false;
        }
    }

    /// Whether the projects changed. A file that cannot be read leaves the last projects that could, so that an
    /// editor's save in progress does not empty the sidebar. It is read again on the next pass, and Health warns.
    fn reload_projects(&mut self) -> bool {
        let store = self.kanban.project_store();
        let Ok(fingerprint) = store.fingerprint() else {
            return false;
        };
        if let Some(known) = &self.projects {
            if known.fingerprint == fingerprint {
                return false;
            }
        }
        let Ok(list) = store.load() else {
            return false;
        };
        let changed = self
            .projects
            .as_ref()
            .is_none_or(|known| known.list != list);
        self.projects = Some(KnownProjects { fingerprint, list });
        changed
    }

    fn reset_git(&mut self, now: Instant) {
        kanban_core::git::forget_access_failures();
        self.git = CommandGitResolver::new();
        self.git_deadline = now + GIT_TTL;
    }

    fn next_snooze_end_ms(&self) -> Option<u64> {
        let current = self.shared.latest.lock().unwrap().clone();
        current?.reading.snapshot.next_snooze_end()
    }

    /// None for an end that has passed, so that a board that cannot be read does not wake the loop again at once.
    fn snooze_end(&self) -> Option<Instant> {
        let left = self.next_snooze_end_ms()?.checked_sub(now_ms())?;
        Some(Instant::now() + Duration::from_millis(left).min(SAFETY_POLL))
    }

    /// `Instant` stands still while the Mac sleeps, so every pass asks the clock.
    fn snooze_ended(&self) -> bool {
        self.next_snooze_end_ms().is_some_and(|end| end <= now_ms())
    }

    fn waiting_for_claude(&self) -> bool {
        let current = self.shared.latest.lock().unwrap().clone();
        current.is_some_and(|current| {
            current
                .reading
                .snapshot
                .tasks
                .iter()
                .flat_map(|task| &task.sessions)
                .any(|session| {
                    session.agent == "claude"
                        && session.state == SessionState::NeedsInput
                        && session.notifiable
                })
        })
    }

    fn reconcile(&mut self, force: bool, reproject: bool) -> Result<Option<u64>, BoardError> {
        let projects_changed = self.reload_projects();
        let dir = self.kanban.dir();
        if self.explicit_directory {
            require_directory(dir)?;
        }
        let mut fingerprint = log_fingerprint(dir)?;
        // A failed rotation keeps the board readable and is tried again on the next pass.
        if fingerprint.current_events_len() >= ROTATE_BYTES
            || fingerprint.has_expired_archives(now_ms())
        {
            if let Ok(maintenance) = rotate_events(dir, ROTATE_BYTES) {
                self.dropped_history |= maintenance.expired;
            }
            fingerprint = log_fingerprint(dir)?;
        }
        self.dropped_history |= self
            .replay
            .as_ref()
            .is_some_and(|replay| fingerprint.lost_archives_since(&replay.fingerprint));
        let previous = self.shared.latest.lock().unwrap().clone();
        let changed = self.replay.as_ref().is_none_or(|replay| {
            replay.fingerprint != fingerprint
                || (reproject && replay.logs.awaits_codex_rollout(now_ms(), ROLLOUT_WAIT_MS))
        });
        let recovering = self.issue.is_some();
        if !changed && !force && !recovering && !reproject && !projects_changed {
            return Ok(previous.map(|current| current.revision));
        }

        let logs = match &self.replay {
            Some(replay) if !changed && !force && !recovering => replay.logs.clone(),
            _ => {
                let logs = Arc::new(self.kanban.read_board_logs()?);
                if log_fingerprint(dir)? != fingerprint {
                    return Ok(None);
                }
                if self.explicit_directory {
                    require_directory(dir)?;
                }
                logs
            }
        };
        // Refresh explicitly rechecks branch metadata. Ordinary writes reuse the cache within its TTL,
        // except for a folder where the hook has recorded Git info since the lookup.
        if force {
            self.reset_git(Instant::now());
        }
        let projects = self.projects.as_ref().map_or(&[][..], |known| &known.list);
        let snapshot = self.kanban.project_board_with(
            &logs,
            projects,
            &self.kanban.issue_copies().load(),
            now_ms(),
            &self.git,
            &claude_transcript_shows_interrupt,
        );

        let reading = Reading::new(snapshot, logs.clone(), self.seen);

        let unchanged = previous.as_ref().is_some_and(|current| {
            let current = &current.reading;
            same_board(&current.snapshot, &reading.snapshot)
                && (Arc::ptr_eq(&current.logs, &logs) || current.logs.same_detail_inputs(&logs))
                && current.same_seen(&reading)
        });
        let revision = if unchanged && !recovering {
            previous.as_ref().unwrap().revision
        } else {
            self.publish(previous.as_deref(), reading)
        };
        self.dropped_history = false;
        self.replay = Some(Replay { fingerprint, logs });
        self.issue = None;
        Ok(Some(revision))
    }

    fn publish(&self, previous: Option<&Publication>, reading: Reading) -> u64 {
        let revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        let snapshot = &reading.snapshot;
        let previous = previous.map(|current| &current.reading.snapshot);
        let mut notifications = previous
            .map(|previous| new_notifications(Some(previous), snapshot))
            .unwrap_or_default();
        if let (true, Some(previous)) = (self.dropped_history, previous) {
            notifications.retain(|n| has_new_evidence(n, previous.now_ms, snapshot));
        }
        let value = Arc::new(Publication { revision, reading });
        *self.shared.latest.lock().unwrap() = Some(value.clone());

        if !self.shared.stopped() {
            callback(self.observer.on_change(revision, value.reading.board()));
        }
        for notification in notifications {
            if self.shared.stopped() {
                break;
            }
            callback(self.observer.on_notification(notification.into()));
        }
        revision
    }

    fn read_failed(&mut self, error: &BoardError, refreshing: bool) {
        let (code, message) = match error {
            BoardError::NotFound { message } => ("data_dir_missing", message.clone()),
            BoardError::Invalid { message } => ("read_failed", message.clone()),
            _ => ("read_failed", error.to_string()),
        };
        let issue = BoardIssue {
            code: code.into(),
            message,
        };
        if !self.shared.stopped() && (refreshing || self.issue.as_ref() != Some(&issue)) {
            report(self.observer, issue.clone());
        }
        self.issue = Some(issue);
    }
}

/// Dropping history can change how retained events fold, such as a Codex permission request whose
/// turn ended in the dropped file. A session needs a new event to notify on that pass.
fn has_new_evidence(
    notification: &kanban_core::BoardNotification,
    since_ms: u64,
    snapshot: &BoardSnapshot,
) -> bool {
    let Some(key) = &notification.session_key else {
        return true;
    };
    snapshot
        .all_sessions()
        .any(|session| &session.key == key && session.last_event_ms > since_ms)
}

fn same_board(left: &BoardSnapshot, right: &BoardSnapshot) -> bool {
    left.tasks == right.tasks
        && left.projects == right.projects
        && left.archived_tasks == right.archived_tasks
        && left.unassigned == right.unassigned
        && left.dismissed == right.dismissed
        && left.bad_event_lines == right.bad_event_lines
        && left.bad_task_lines == right.bad_task_lines
}

fn require_directory(path: &Path) -> Result<(), BoardError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(BoardError::Invalid {
            message: format!("data path is not a directory: {}", path.display()),
        }),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Err(BoardError::NotFound {
                message: format!("data directory does not exist: {}", path.display()),
            })
        }
        Err(error) => Err(BoardError::Io {
            path: path.to_string_lossy().into_owned(),
            message: error.to_string(),
        }),
    }
}

fn callback(result: Result<(), ObserverError>) {
    if let Err(error) = result {
        eprintln!("kanban board observer: {error}");
    }
}

pub(super) fn report(observer: &dyn BoardObserver, issue: BoardIssue) {
    callback(observer.on_error(issue));
}

impl From<kanban_core::BoardNotification> for BoardNotification {
    fn from(notification: kanban_core::BoardNotification) -> Self {
        Self {
            id: notification.id,
            task_id: notification.task_id,
            session_key: notification.session_key,
            title: notification.title,
            body: notification.body,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanban_core::{paths, NoGit, ProjectCommand};

    struct Quiet;

    impl BoardObserver for Quiet {
        fn on_change(&self, _: u64, _: crate::BoardSnapshot) -> Result<(), ObserverError> {
            Ok(())
        }

        fn on_notification(&self, _: BoardNotification) -> Result<(), ObserverError> {
            Ok(())
        }

        fn on_error(&self, _: BoardIssue) -> Result<(), ObserverError> {
            Ok(())
        }
    }

    fn published_projects(shared: &Shared) -> Vec<String> {
        let latest = shared.latest.lock().unwrap();
        let projects = &latest.as_ref().unwrap().reading.snapshot.projects;
        projects
            .iter()
            .map(|project| project.name.clone())
            .collect()
    }

    #[test]
    fn every_pass_reads_a_changed_projects_file_and_keeps_the_last_one_it_could_read() {
        let dir = tempfile::tempdir().unwrap();
        let (seen, shared, revision) = (
            SeenStore::new(dir.path()),
            Arc::new(Shared::default()),
            AtomicU64::new(0),
        );
        let path = dir.path().to_path_buf();
        let mut worker = Worker::new(path, true, &seen, &shared, &revision, &Quiet);
        worker.reconcile(false, false).unwrap();
        assert!(published_projects(&shared).is_empty());

        let kanban = Kanban::open(dir.path());
        let create = ProjectCommand::Create { name: "Acme" };
        kanban.change_project(create, now_ms()).unwrap();
        // A pass without a reprojection is what a file event and the safety poll make.
        worker.reconcile(false, false).unwrap();
        assert_eq!(published_projects(&shared), ["Acme"]);

        let file = kanban.project_store().path();
        fs::write(&file, r#"{"version":1,"projects":[{"id":"p1","#).unwrap();
        worker.reconcile(false, false).unwrap();
        worker.reconcile(false, true).unwrap();
        assert_eq!(published_projects(&shared), ["Acme"], "a save in progress");

        let saved =
            r#"{"version":1,"projects":[{"id":"p1","name":"Acme"},{"id":"p2","name":"Tools"}]}"#;
        fs::write(&file, saved).unwrap();
        worker.reconcile(false, false).unwrap();
        assert_eq!(published_projects(&shared), ["Acme", "Tools"]);
    }

    #[test]
    fn after_dropped_history_only_a_session_with_a_new_event_notifies() {
        let dir = tempfile::tempdir().unwrap();
        let now = now_ms();
        fs::write(
            dir.path().join(paths::TASKS_FILE),
            "{\"ts_ms\":1,\"op\":\"create\",\"task\":\"KAN-1\",\"text\":\"T\"}\n\
             {\"ts_ms\":2,\"op\":\"claim\",\"task\":\"KAN-1\",\"session\":\"codex:s\"}\n\
             {\"ts_ms\":3,\"op\":\"block\",\"task\":\"KAN-1\"}\n",
        )
        .unwrap();
        let ask = |ts: u64, name: &str| {
            format!(
                "{{\"ts_ms\":{ts},\"agent\":\"codex\",\"session_id\":\"s\",\"event\":\"{name}\",\"turn_id\":\"t\",\"detail\":{{\"tool_name\":\"Bash\"}}}}\n"
            )
        };
        let events =
            ask(now - 60_000, "UserPromptSubmit") + &ask(now - 50_000, "PermissionRequest");
        fs::write(dir.path().join(paths::EVENTS_FILE), events).unwrap();
        let kanban = Kanban::open(dir.path());
        let snapshot =
            kanban.project_board(&kanban.read_board_logs().unwrap(), now, &NoGit, &|_| false);
        let notifications = snapshot.notifications();
        let needs_input = notifications
            .iter()
            .find(|n| n.session_key.as_deref() == Some("codex:s"))
            .unwrap();
        let blocked = notifications
            .iter()
            .find(|n| n.session_key.is_none())
            .unwrap();

        assert!(!has_new_evidence(needs_input, now - 10_000, &snapshot));
        assert!(has_new_evidence(needs_input, now - 55_000, &snapshot));
        assert!(has_new_evidence(blocked, now - 10_000, &snapshot));
    }
}
