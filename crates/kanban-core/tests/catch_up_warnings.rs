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
    assert_eq!(
        kan_35, "Other KAN-35: claude and codex worked in /src/acme/ui at the same time, 5–12",
        "an overlap alone is another change"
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
        head: None,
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

impl Board {
    /// What a version without warnings leaves: no `warnings` map and no time for them
    fn seen_by_an_older_version(&self, minute: u64) {
        let through = START + minute * MIN;
        let seen = json!({
            "version": 1, "baseline_ms": START,
            "tasks": {"KAN-35": through, "KAN-36": through},
            "sessions": {"claude:c": through, "codex:x": through},
        });
        std::fs::write(
            self.dir.path().join(kanban_core::paths::SEEN_FILE),
            seen.to_string(),
        )
        .unwrap();
    }

    fn overlap(&self, from: u64, to: u64) {
        self.event(from, "claude:c", "UserPromptSubmit", UI, "fix/login");
        self.event(from + 1, "codex:x", "UserPromptSubmit", UI, "fix/login");
        self.event(to, "claude:c", "Stop", UI, "fix/login");
        self.event(to + 1, "codex:x", "Stop", UI, "fix/login");
    }
}

#[test]
fn overlaps_from_before_warnings_existed_are_not_news_after_an_upgrade_or_an_older_version() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.task("KAN-36", &["codex:x"]);
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("fix/login"));
    board.overlap(1, 10);
    board.seen_by_an_older_version(20);

    assert_eq!(board.rows(300), Vec::<String>::new(), "the upgrade");

    board.overlap(301, 310);
    let rows = board.rows(320);
    assert!(
        rows.iter()
            .any(|row| row.ends_with("at the same time, 302–310")),
        "{rows:?}"
    );

    board.seen_by_an_older_version(320);
    board.overlap(330, 340);
    let rows = board.rows(400);
    assert!(
        rows.iter().all(|row| row.ends_with(": ")),
        "an older version wrote the file: {rows:?}"
    );
}

#[test]
fn a_branch_change_after_a_look_at_the_task_is_news() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.op(0, json!({"op": "claim", "task": "KAN-35", "session": "claude:c", "by": "agent", "repo_id": REPO, "worktree": UI, "branch": "fix/login"}));
    board.event(1, "claude:c", "UserPromptSubmit", UI, "fix/login");
    board.event(2, "claude:c", "Stop", UI, "fix/login");
    board.event(3, "codex:x", "UserPromptSubmit", UI, "fix/login");
    board.tool(4, "claude:c", UI);
    board.event(5, "claude:c", "UserPromptSubmit", UI, "fix/login");
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("fix/login"));
    board.visit("KAN-35", 6);
    board.event(7, "claude:c", "Stop", UI, "fix/login");
    board.event(8, "codex:x", "Stop", UI, "fix/login");
    board.visit("KAN-35", 9);

    board.event(20, "claude:c", "UserPromptSubmit", UI, "main");
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("main"));
    let rows = board.rows(21);
    assert!(
        rows.contains(
            &"NeedsYou KAN-35: claude: /src/acme/ui from fix/login to Some(\"main\")".to_owned()
        ),
        "{rows:?}"
    );
}

#[test]
fn alternating_turns_of_two_sessions_make_one_overlap_line() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.task("KAN-36", &["codex:x"]);
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("fix/login"));
    for start in [1, 11, 21, 31] {
        board.overlap(start, start + 5);
    }
    board.overlap(100, 105);

    let rows = board.rows(120);
    let kan_35 = rows.iter().find(|row| row.contains(" KAN-35:")).unwrap();
    assert_eq!(
        kan_35,
        "Finished KAN-35: claude and codex worked in /src/acme/ui at the same time, 101–105 | claude and codex worked in /src/acme/ui at the same time, 2–36",
        "turns 30 minutes or more apart are another stretch"
    );
}

#[test]
fn a_done_line_needs_you_only_while_its_own_worktree_has_the_changes() {
    let mut board = Board::new();
    board.task("KAN-31", &[]);
    board.op(
        2,
        json!({"op": "done", "task": "KAN-31", "by": "agent", "session": "claude:c",
        "uncommitted": [
            {"worktree": API, "branch": "feat/audit-paging", "files": 3},
            {"worktree": UI, "branch": "feat/audit-paging", "files": 1},
        ]}),
    );
    let listed = |files: Vec<ChangedFile>| WorktreeStatus::Listed {
        branch: Some("feat/audit-paging".into()),
        head: None,
        files,
    };
    let changed = ChangedFile {
        change: FileChange::Changed,
        path: "src/audit/list.rs".into(),
    };
    board.git = StaticGitResolver::default()
        .with_status(API, listed(vec![]))
        .with_status(UI, listed(vec![changed]));

    assert_eq!(
        board.rows(3),
        ["Finished KAN-31: Some(\"claude\") done with 3 in /src/acme/api +1"]
    );
}

#[test]
fn a_long_turn_that_began_after_shorter_ones_ended_still_overlaps_a_later_turn() {
    let mut board = Board::new();
    board.task("KAN-35", &["claude:c"]);
    board.task("KAN-36", &["codex:x"]);
    board.task("KAN-37", &["claude:y"]);
    board.git = StaticGitResolver::default().with(UI, REPO, UI, Some("fix/login"));
    for start in [1, 5] {
        board.event(start, "claude:y", "UserPromptSubmit", UI, "fix/login");
        board.event(start + 2, "claude:y", "Stop", UI, "fix/login");
    }
    board.event(10, "codex:x", "UserPromptSubmit", UI, "fix/login");
    board.event(50, "claude:c", "UserPromptSubmit", UI, "fix/login");
    board.event(60, "claude:c", "Stop", UI, "fix/login");
    board.event(100, "codex:x", "Stop", UI, "fix/login");

    let rows = board.rows(110);
    let kan_35 = rows.iter().find(|row| row.contains(" KAN-35:"));
    assert_eq!(
        kan_35.map(String::as_str),
        Some("Finished KAN-35: claude and codex worked in /src/acme/ui at the same time, 50–60"),
        "{rows:?}"
    );
}
