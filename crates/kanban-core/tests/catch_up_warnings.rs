use std::fs::OpenOptions;
use std::io::Write;

use kanban_core::catch_up::WarningNews;
use kanban_core::paths::{EVENTS_FILE, TASKS_FILE};
use kanban_core::{
    CatchUpChange, CatchUpEntry, ChangedFile, FileChange, Kanban, SeenStore, SeenSubject,
    StaticGitResolver, WorktreeStatus,
};
use serde_json::{json, Value};
use tempfile::TempDir;

const START: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;
const REPO: &str = "/src/acme/ui/.git";
const UI: &str = "/src/acme/ui";
const API: &str = "/src/acme/api";

struct Board {
    dir: TempDir,
    store: SeenStore,
    git: StaticGitResolver,
}

impl Board {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = SeenStore::new(dir.path());
        store.read_or_create(START).unwrap();
        Self {
            dir,
            store,
            git: StaticGitResolver::default(),
        }
    }

    fn append(&self, file: &str, line: &Value) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.path().join(file))
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    /// An event and its Git line
    fn event(&self, minute: u64, key: &str, event: &str, worktree: &str, branch: &str) {
        let (agent, id) = key.split_once(':').unwrap();
        let ts_ms = START + minute * MIN;
        let line = json!({"ts_ms": ts_ms, "agent": agent, "session_id": id, "event": event, "cwd": worktree});
        self.append(EVENTS_FILE, &line);
        let git = json!({
            "ts_ms": ts_ms, "agent": agent, "session_id": id, "event": "KanbanGitInfo", "cwd": worktree,
            "for_event": event, "repo_id": REPO, "worktree": worktree, "branch": branch,
        });
        self.append(EVENTS_FILE, &git);
    }

    /// A tool event, which has no Git line and keeps a turn from going stale
    fn tool(&self, minute: u64, key: &str, worktree: &str) {
        let (agent, id) = key.split_once(':').unwrap();
        let ts_ms = START + minute * MIN;
        let line = json!({"ts_ms": ts_ms, "agent": agent, "session_id": id, "event": "PostToolUse", "cwd": worktree});
        self.append(EVENTS_FILE, &line);
    }

    fn op(&self, minute: u64, line: Value) {
        let mut line = line;
        line["ts_ms"] = (START + minute * MIN).into();
        self.append(TASKS_FILE, &line);
    }

    fn task(&self, id: &str, sessions: &[&str]) {
        self.op(
            0,
            json!({"op": "create", "task": id, "text": "Title", "by": "user"}),
        );
        for key in sessions {
            self.op(
                0,
                json!({"op": "claim", "task": id, "session": key, "by": "user"}),
            );
        }
    }

    fn entries(&self, minute: u64) -> Vec<CatchUpEntry> {
        let kanban = Kanban::open(self.dir.path());
        let logs = kanban.read_board_logs().unwrap();
        let now = START + minute * MIN;
        let snapshot = kanban.project_board(&logs, now, &self.git, &|_| false);
        let seen = self.store.read_or_create(now).unwrap();
        logs.catch_up(&snapshot, &seen)
    }

    fn rows(&self, minute: u64) -> Vec<String> {
        self.entries(minute).iter().map(row).collect()
    }

    fn visit(&self, id: &str, minute: u64) {
        let kanban = Kanban::open(self.dir.path());
        let logs = kanban.read_board_logs().unwrap();
        let now = START + minute * MIN;
        let snapshot = kanban.project_board(&logs, now, &self.git, &|_| false);
        let seen = self.store.read_or_create(now).unwrap();
        let marks = logs.unseen_marks(&snapshot, &seen, &SeenSubject::Task(id.into()));
        self.store.mark(&marks, &logs, now).unwrap();
    }
}

fn row(entry: &CatchUpEntry) -> String {
    let subject = match &entry.subject {
        SeenSubject::Task(id) | SeenSubject::Session(id) => id,
    };
    let changes: Vec<_> = entry
        .changes
        .iter()
        .filter_map(|change| change.warning.as_ref().map(|_| line(change)))
        .collect();
    format!("{:?} {subject}: {}", entry.group, changes.join(" | "))
}

fn minute(ms: u64) -> u64 {
    (ms - START) / MIN
}

fn line(change: &CatchUpChange) -> String {
    match change.warning.as_ref().unwrap() {
        WarningNews::SharedWorktree {
            worktree,
            started,
            working,
        } => format!(
            "{} on {:?} started where {} on {:?} works, {worktree}",
            started.key, started.task_id, working.key, working.task_id
        ),
        WarningNews::SharedWorktreeEnded(overlap) => format!(
            "{} and {} worked in {} at the same time, {}–{}",
            overlap.agents.0,
            overlap.agents.1,
            overlap.worktree,
            minute(overlap.start_ms),
            minute(overlap.end_ms)
        ),
        WarningNews::BranchChanged {
            worktree,
            agent,
            from,
            to,
        } => format!("{agent}: {worktree} from {from} to {to:?}"),
        WarningNews::DoneUncommitted {
            worktree,
            files,
            more_worktrees,
        } => format!(
            "{:?} done with {files} in {worktree} +{more_worktrees}",
            change.agent
        ),
    }
}

#[test]
fn a_shared_worktree_is_news_once_and_its_overlap_stays_until_you_look() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.task("KAN-36", &["codex:x"]);
    board.event(1, "claude:c", "UserPromptSubmit", UI, "fix/login");
    board.event(5, "codex:x", "UserPromptSubmit", UI, "fix/login");
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("fix/login"));

    let rows = board.rows(6);
    assert!(rows.contains(
        &"NeedsYou KAN-35: codex:x on Some(\"KAN-36\") started where claude:c on Some(\"KAN-35\") works, /src/acme/ui".to_owned()
    ), "{rows:?}");
    assert!(rows.contains(
        &"NeedsYou KAN-36: codex:x on Some(\"KAN-36\") started where claude:c on Some(\"KAN-35\") works, /src/acme/ui".to_owned()
    ), "{rows:?}");

    board.visit("KAN-35", 6);
    assert!(
        board
            .rows(6)
            .iter()
            .all(|row| !row.starts_with("NeedsYou KAN-35")),
        "seen once"
    );

    board.tool(11, "claude:c", UI);
    board.event(12, "codex:x", "Stop", UI, "fix/login");
    let rows = board.rows(13);
    let kan_35 = rows.iter().find(|row| row.contains(" KAN-35:")).unwrap();
    assert!(
        kan_35.ends_with(": claude and codex worked in /src/acme/ui at the same time, 5–12"),
        "{kan_35}"
    );

    board.visit("KAN-35", 13);
    assert!(board.rows(13).iter().all(|row| !row.contains(" KAN-35:")));
}

#[test]
fn a_branch_change_needs_you() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.op(0, json!({"op": "claim", "task": "KAN-35", "session": "claude:c", "by": "agent", "repo_id": REPO, "worktree": UI, "branch": "fix/login"}));
    board.event(1, "claude:c", "UserPromptSubmit", UI, "fix/login");
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("main"));

    assert_eq!(
        board.rows(2),
        ["NeedsYou KAN-35: claude: /src/acme/ui from fix/login to Some(\"main\")"]
    );
}

#[test]
fn done_with_uncommitted_files_needs_you_until_the_worktree_is_clean() {
    let mut board = Board::new();
    board.task("KAN-31", &[]);
    board.op(
        2,
        json!({"op": "done", "task": "KAN-31", "by": "agent", "session": "claude:c",
            "uncommitted": [{"worktree": API, "branch": "feat/audit-paging", "files": 3}]}),
    );
    let listed = |files: Vec<ChangedFile>| WorktreeStatus::Listed {
        branch: Some("feat/audit-paging".into()),
        files,
    };
    let changed = ChangedFile {
        change: FileChange::Changed,
        path: "src/audit/list.rs".into(),
    };
    board.git = StaticGitResolver::default().with_status(API, listed(vec![changed]));
    assert_eq!(
        board.rows(3),
        ["NeedsYou KAN-31: Some(\"claude\") done with 3 in /src/acme/api +0"]
    );

    board.git = StaticGitResolver::default().with_status(API, listed(vec![]));
    assert_eq!(
        board.rows(3),
        ["Finished KAN-31: Some(\"claude\") done with 3 in /src/acme/api +0"]
    );
}
