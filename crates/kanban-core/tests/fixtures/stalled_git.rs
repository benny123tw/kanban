//! A repository whose `git` commands wait for `HEAD`, as they wait for a volume that does not answer.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub struct StalledGit {
    git_dir: PathBuf,
    head: Vec<u8>,
}

impl StalledGit {
    pub fn new(repository: &Path) -> Self {
        let init = Command::new("git")
            .args(["init", "-q", "-b", "feature/slow"])
            .arg(repository)
            .status();
        assert!(init.unwrap().success());
        let git_dir = repository.join(".git");
        let head = fs::read(git_dir.join("HEAD")).unwrap();
        let stalled = Self { git_dir, head };
        stalled.stall();
        stalled
    }

    pub fn stall(&self) {
        let head = self.git_dir.join("HEAD");
        fs::remove_file(&head).unwrap();
        let made = Command::new("mkfifo").arg(&head).status();
        assert!(made.unwrap().success());
    }

    /// Lets every `git` that waits read `HEAD`, which is an ordinary file from then on.
    pub fn answer(&self) {
        let mut rounds = 0..20;
        self.answer_until(|| rounds.next().is_none());
    }

    pub fn answer_until(&self, mut done: impl FnMut() -> bool) {
        let head = self.git_dir.join("HEAD");
        let fifo = self.git_dir.join("HEAD.fifo");
        if fs::rename(&head, &fifo).is_err() || fs::write(&head, &self.head).is_err() {
            return;
        }
        // A reader can miss a writer that closes at once. The open fails when there is no reader, but macOS can
        // go on counting one that has exited.
        while !done() {
            if let Ok(mut writer) = fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&fifo)
            {
                let _ = writer.write_all(&self.head);
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = fs::remove_file(&fifo);
    }
}

impl Drop for StalledGit {
    fn drop(&mut self) {
        self.answer();
    }
}
