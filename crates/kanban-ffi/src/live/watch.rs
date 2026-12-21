use std::{
    fs,
    path::{Path, PathBuf},
};

use kanban_core::paths::{
    is_archive_name, EVENTS_FILE, EVENTS_ROTATED_FILE, ISSUES_FILE, ISSUE_SERVERS_FILE,
    PROJECTS_FILE, TASKS_FILE,
};
use notify::{event::ModifyKind, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone, Copy)]
pub(super) enum Change {
    Files,
    Rescan,
    WatchLost,
}

pub(super) struct DirectoryWatch {
    root: PathBuf,
    active: Option<(DirectoryId, RecommendedWatcher)>,
}

#[derive(PartialEq, Eq)]
struct DirectoryId {
    #[cfg(unix)]
    device_inode: (u64, u64),
    #[cfg(not(unix))]
    created: Option<std::time::SystemTime>,
}

impl DirectoryId {
    fn read(root: &Path) -> Option<Self> {
        let metadata = fs::metadata(root).ok()?;
        if !metadata.is_dir() {
            return None;
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            #[cfg(unix)]
            device_inode: (metadata.dev(), metadata.ino()),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
        })
    }
}

impl DirectoryWatch {
    pub(super) fn new(root: PathBuf) -> Self {
        Self { root, active: None }
    }

    pub(super) fn invalidate(&mut self) {
        self.active = None;
    }

    pub(super) fn ensure(&mut self, signal: impl Fn(Change) + Send + 'static) {
        let id = DirectoryId::read(&self.root);
        if self.active.as_ref().map(|(id, _)| id) == id.as_ref() {
            return;
        }
        self.invalidate();
        if let Some(id) = id {
            // FSEvents paths can resolve aliases such as /tmp and /var before delivery.
            let root = self
                .root
                .canonicalize()
                .unwrap_or_else(|_| self.root.clone());
            // The safety poll still reads the logs if creating the native watch fails.
            if let Ok(watcher) = attach(&root, signal) {
                self.active = Some((id, watcher));
            }
        }
    }
}

fn attach(
    root: &Path,
    signal: impl Fn(Change) + Send + 'static,
) -> notify::Result<RecommendedWatcher> {
    let event_root = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let change = match event {
            Ok(event) => classify(&event_root, &event),
            Err(_) => Some(Change::WatchLost),
        };
        if let Some(change) = change {
            signal(change);
        }
    })?;
    watcher.watch(root, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

fn classify(root: &Path, event: &Event) -> Option<Change> {
    if event.need_rescan() {
        return Some(Change::Rescan);
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return None;
    }
    if event.paths.is_empty() {
        return Some(Change::Files);
    }
    let root_changed = event.paths.iter().any(|path| path == root);
    if root_changed
        && matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        )
    {
        return Some(Change::WatchLost);
    }
    let read_file_changed = event.paths.iter().any(|path| {
        path.parent() == Some(root)
            && path.file_name().is_some_and(|name| {
                name == EVENTS_FILE
                    || name == EVENTS_ROTATED_FILE
                    || name == TASKS_FILE
                    || name == PROJECTS_FILE
                    || name == ISSUES_FILE
                    || name == ISSUE_SERVERS_FILE
                    || is_archive_name(name)
            })
    });
    (root_changed || read_file_changed).then_some(Change::Files)
}

#[cfg(test)]
#[test]
fn classify_rescans_root_changes_and_log_writes() {
    use notify::event::{AccessKind, Flag, RemoveKind};

    let root = Path::new("/kanban");
    let event = |kind, path: &Path| Event::new(kind).add_path(path.to_path_buf());
    assert!(matches!(
        classify(root, &Event::new(EventKind::Other).set_flag(Flag::Rescan)),
        Some(Change::Rescan)
    ));
    assert!(matches!(
        classify(root, &event(EventKind::Remove(RemoveKind::Folder), root)),
        Some(Change::WatchLost)
    ));
    assert!(matches!(
        classify(root, &event(EventKind::Any, &root.join(TASKS_FILE))),
        Some(Change::Files)
    ));
    assert!(classify(root, &event(EventKind::Any, &root.join("tasks.lock"))).is_none());
    for name in [PROJECTS_FILE, ISSUES_FILE, ISSUE_SERVERS_FILE] {
        let change = classify(root, &event(EventKind::Any, &root.join(name)));
        assert!(matches!(change, Some(Change::Files)), "{name}");
        let staged = root.join(format!("{name}.kanban-tmp"));
        assert!(classify(root, &event(EventKind::Any, &staged)).is_none());
    }
    assert!(classify(root, &event(EventKind::Any, &root.join("issues.lock"))).is_none());
    let archive =
        root.join("events.archive-00000000000000000001-00000001766000000000-1-2-ff-00000000000000000000000000000004.jsonl");
    assert!(matches!(
        classify(root, &event(EventKind::Remove(RemoveKind::File), &archive)),
        Some(Change::Files)
    ));
    assert!(classify(
        root,
        &event(EventKind::Any, &root.join(".events.archive.tmp"))
    )
    .is_none());
    assert!(classify(
        root,
        &event(EventKind::Access(AccessKind::Read), &root.join(TASKS_FILE))
    )
    .is_none());
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn native_fsevents_wake_for_appended_and_replaced_logs() {
        assert_native_wake(|_, tasks| {
            fs::OpenOptions::new()
                .append(true)
                .open(tasks)
                .and_then(|mut file| std::io::Write::write_all(&mut file, b"second\n"))
                .unwrap();
        });
        assert_native_wake(|root, tasks| {
            let replacement = root.join("replacement");
            fs::write(&replacement, b"replacement\n").unwrap();
            fs::rename(replacement, tasks).unwrap();
        });
    }

    #[test]
    fn native_fsevents_wake_when_watched_directory_is_a_symlink() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("logs");
        fs::create_dir(&root).unwrap();
        let alias = directory.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();

        let (send, receive) = mpsc::channel();
        let mut watch = DirectoryWatch::new(alias.clone());
        watch.ensure(move |change| {
            let _ = send.send(change);
        });
        assert!(watch.active.is_some());
        fs::write(alias.join(EVENTS_FILE), b"event\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !matches!(
            receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap(),
            Change::Files
        ) {}
    }

    fn assert_native_wake(mutate: impl FnOnce(&Path, &Path)) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let tasks = root.join(TASKS_FILE);
        fs::write(&tasks, b"first\n").unwrap();

        let (send, receive) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(send).unwrap();
        watcher.watch(&root, RecursiveMode::NonRecursive).unwrap();
        mutate(&root, &tasks);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let event = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("FSEvents did not report the task log change")
                .unwrap();
            if event.paths.contains(&tasks) && classify(&root, &event).is_some() {
                break;
            }
        }
    }
}
