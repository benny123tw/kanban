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
    issues::{BranchIssues, IssueCopies},
    new_notifications, now_ms,
    pulls::PullCopies,
    reader::{log_fingerprint, EventLogCache, FileFingerprint, LogFingerprint},
    rotate::{rotate_events, ROTATE_BYTES},
    session::{claude_transcript_shows_interrupt, SessionState},
    BoardError as CoreError, BoardLogs, BoardSnapshot, CleanWorktrees, CommandGitResolver, Kanban,
    Project, SeenStore, TaskIssue, TaskPull, TaskView,
};

use super::{watch::DirectoryWatch, Publication, Shared};
use crate::{
    reading::{IssueSettings, Reading, Suggestions},
    BoardError, BoardIssue, BoardNotification, BoardObserver, ObserverError,
};

const DEBOUNCE: Duration = Duration::from_millis(150);
const SAFETY_POLL: Duration = Duration::from_secs(2);
const REPROJECT: Duration = Duration::from_secs(20);
const GIT_TTL: Duration = Duration::from_secs(30);
const ROLLOUT_WAIT_MS: u64 = 10 * 60 * 1000;

struct Replay {
    fingerprint: LogFingerprint,
    logs: Arc<BoardLogs>,
}

#[derive(Default)]
struct Known<T> {
    fingerprint: Option<Option<FileFingerprint>>,
    value: T,
}

impl<T: PartialEq> Known<T> {
    /// A file that cannot be read keeps its last value, so that an editor's save in progress does not empty the
    /// sidebar.
    fn reload(
        &mut self,
        fingerprint: Result<Option<FileFingerprint>, CoreError>,
        load: impl FnOnce() -> Result<T, CoreError>,
    ) -> bool {
        let Ok(fingerprint) = fingerprint else {
            return false;
        };
        if self.fingerprint.as_ref() == Some(&fingerprint) {
            return false;
        }
        let Ok(value) = load() else {
            return false;
        };
        let changed = value != self.value;
        *self = Self {
            fingerprint: Some(fingerprint),
            value,
        };
        changed
    }
}

struct Worker<'a> {
    kanban: Kanban,
    seen: &'a SeenStore,
    suggestions: &'a Suggestions,
    observer: &'a dyn BoardObserver,
    shared: &'a Arc<Shared>,
    revision: &'a AtomicU64,
    explicit_directory: bool,
    watch: DirectoryWatch,
    replay: Option<Replay>,
    event_logs: EventLogCache,
    projects: Known<Vec<Project>>,
    issue_servers: Known<IssueSettings>,
    issue_copies: Known<IssueCopies>,
    pull_copies: Known<PullCopies>,
    issue: Option<BoardIssue>,
    git: CommandGitResolver,
    /// Outlives each resolver, so that a done task's worktree that a round found clean stays so for the app run.
    clean: CleanWorktrees,
    git_deadline: Instant,
    dropped_history: bool,
}

pub(super) fn run(
    path: PathBuf,
    explicit_directory: bool,
    (seen, suggestions): (&SeenStore, &Suggestions),
    shared: &Arc<Shared>,
    revision: &AtomicU64,
    observer: &dyn BoardObserver,
) {
    let stores = (seen, suggestions);
    Worker::new(path, explicit_directory, stores, shared, revision, observer).run();
}

impl<'a> Worker<'a> {
    fn new(
        path: PathBuf,
        explicit_directory: bool,
        (seen, suggestions): (&'a SeenStore, &'a Suggestions),
        shared: &'a Arc<Shared>,
        revision: &'a AtomicU64,
        observer: &'a dyn BoardObserver,
    ) -> Self {
        let clean = CleanWorktrees::default();
        Worker {
            kanban: Kanban::open(path.clone()),
            seen,
            suggestions,
            observer,
            shared,
            revision,
            explicit_directory,
            watch: DirectoryWatch::new(path),
            replay: None,
            event_logs: EventLogCache::default(),
            projects: Known::default(),
            issue_servers: Known::default(),
            issue_copies: Known::default(),
            pull_copies: Known::default(),
            issue: None,
            git: CommandGitResolver::remembering(clean.clone()),
            clean,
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

    fn reload_files(&mut self) -> bool {
        let projects = self.kanban.project_store();
        let servers = self.kanban.issue_servers();
        let copies = self.kanban.issue_copies();
        let pulls = self.kanban.pull_copies();
        let with_candidates = self.suggestions.are_on();
        if with_candidates && !self.issue_copies.value.have_candidates() {
            self.issue_copies.fingerprint = None;
        }
        let changed = [
            self.projects
                .reload(projects.fingerprint(), || projects.load()),
            self.issue_servers.reload(servers.fingerprint(), || {
                Ok(IssueSettings {
                    servers: servers.load()?,
                    pulls_from_branches: servers.pulls_from_branches()?,
                })
            }),
            self.issue_copies.reload(copies.fingerprint(), || {
                Ok(match with_candidates {
                    true => copies.load_with_candidates(),
                    false => copies.load(),
                })
            }),
            self.pull_copies
                .reload(pulls.fingerprint(), || Ok(pulls.load())),
        ];
        changed.contains(&true)
    }

    fn reset_git(&mut self, now: Instant) {
        kanban_core::git::forget_access_failures();
        self.git = CommandGitResolver::remembering(self.clean.clone());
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
        let files_changed = self.reload_files();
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
        if !changed && !force && !recovering && !reproject && !files_changed {
            return Ok(previous.map(|current| current.revision));
        }

        let logs = match &self.replay {
            Some(replay) if !changed && !force && !recovering => replay.logs.clone(),
            _ => {
                if force || recovering {
                    self.event_logs = EventLogCache::default();
                }
                let logs = Arc::new(self.kanban.read_board_logs_with(&mut self.event_logs)?);
                if log_fingerprint(dir)? != fingerprint {
                    return Ok(None);
                }
                if self.explicit_directory {
                    require_directory(dir)?;
                }
                logs
            }
        };
        if force {
            self.reset_git(Instant::now());
        }
        let mut snapshot = self.kanban.project_board_with(
            &logs,
            &self.projects.value,
            &self.issue_copies.value,
            now_ms(),
            &self.git,
            &claude_transcript_shows_interrupt,
        );

        let settings = &self.issue_servers.value;
        let copies = &self.issue_copies.value;
        self.suggestions
            .add_to(&mut snapshot, &logs, &settings.servers, copies);
        let pulls =
            self.suggestions
                .add_pulls(&mut snapshot, &logs, settings, &self.pull_copies.value);
        let servers = settings.servers.clone();
        let mut reading = Reading::new(snapshot, logs.clone(), self.seen, (servers, pulls));

        let unchanged = previous.as_ref().is_some_and(|current| {
            let current = &current.reading;
            same_board(&current.snapshot, &reading.snapshot)
                && (Arc::ptr_eq(&current.logs, &logs) || current.logs.same_detail_inputs(&logs))
                && current.same_seen(&reading)
                && current.servers == reading.servers
                && current.pulls.shown() == reading.pulls.shown()
        });
        let revision = match &previous {
            Some(current) if unchanged && !recovering => {
                let revision = current.revision;
                if current.reading.snapshot.tasks != reading.snapshot.tasks
                    || current.reading.snapshot.archived_tasks != reading.snapshot.archived_tasks
                    || current.reading.pulls != reading.pulls
                {
                    // Only the times of the issues and pull requests are new, or what a round of pull requests reads. The
                    // board shows none of them, but a detail and the next round read them.
                    reading.snapshot.now_ms = current.reading.snapshot.now_ms;
                    let publication = Publication { revision, reading };
                    *self.shared.latest.lock().unwrap() = Some(Arc::new(publication));
                }
                revision
            }
            previous => self.publish(previous.as_deref(), reading),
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

/// Dropping history can change how retained events fold, such as a Codex permission request whose turn ended in the
/// dropped file.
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
    same_tasks(&left.tasks, &right.tasks)
        && left.projects == right.projects
        && same_tasks(&left.archived_tasks, &right.archived_tasks)
        && left.unassigned == right.unassigned
        && left.dismissed == right.dismissed
        && left.bad_event_lines == right.bad_event_lines
        && left.bad_task_lines == right.bad_task_lines
}

/// A refresh that finds nothing new changes only when each issue and pull request was read, and must not draw the
/// board again.
fn same_tasks(left: &[TaskView], right: &[TaskView]) -> bool {
    fn alike<T>(left: &Option<T>, right: &Option<T>, same: impl Fn(&T, &T) -> bool) -> bool {
        match (left, right) {
            (Some(left), Some(right)) => same(left, right),
            _ => left.is_none() && right.is_none(),
        }
    }
    let same_pulls = |left: &[TaskPull], right: &[TaskPull]| {
        let mut pairs = left.iter().zip(right);
        left.len() == right.len() && pairs.all(|(left, right)| left.says_the_same(right))
    };
    let same_but_for_times = |left: &TaskView, right: &TaskView| {
        alike(&left.issue, &right.issue, TaskIssue::says_the_same)
            && alike(
                &left.branch_issues,
                &right.branch_issues,
                BranchIssues::says_the_same,
            )
            && same_pulls(&left.pulls, &right.pulls)
            && *left
                == TaskView {
                    issue: left.issue.clone(),
                    branch_issues: left.branch_issues.clone(),
                    pulls: left.pulls.clone(),
                    ..right.clone()
                }
    };
    let mut pairs = left.iter().zip(right);
    left.len() == right.len()
        && pairs.all(|(left, right)| left == right || same_but_for_times(left, right))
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
        let (seen, suggestions, shared, revision) = (
            SeenStore::new(dir.path()),
            Suggestions::default(),
            Arc::new(Shared::default()),
            AtomicU64::new(0),
        );
        let path = dir.path().to_path_buf();
        let stores = (&seen, &suggestions);
        let mut worker = Worker::new(path, true, stores, &shared, &revision, &Quiet);
        worker.reconcile(false, false).unwrap();
        assert!(published_projects(&shared).is_empty());

        let kanban = Kanban::open(dir.path());
        let create = ProjectCommand::Create { name: "Acme" };
        kanban.change_project(create, now_ms()).unwrap();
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
