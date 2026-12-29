use std::fs;

use kanban_core::paths::{PULLS_FILE, SEEN_FILE};
use kanban_core::pulls::{CheckState, PullCheck, PullHost, PullReviewer, PullsFound, Verdict};
use kanban_core::{
    BoardLogs, BoardSnapshot, CatchUpChange, CatchUpEntry, Kanban, NoGit, PullKey, PullNews,
    PullState, PullValues, Seen, SeenMark, SeenSource, SeenStore, SeenSubject, TaskCommand,
};
use serde_json::Value;
use tempfile::TempDir;

const START: u64 = 1_700_000_000_000;
const MIN: u64 = 60_000;

struct Board {
    dir: TempDir,
    kanban: Kanban,
    store: SeenStore,
}

struct Reading {
    logs: BoardLogs,
    snapshot: BoardSnapshot,
    seen: Seen,
}

impl Reading {
    fn entries(&self) -> Vec<CatchUpEntry> {
        self.logs.catch_up(&self.snapshot, &self.seen)
    }

    fn rows(&self) -> Vec<String> {
        self.entries().iter().map(row).collect()
    }
}

fn row(entry: &CatchUpEntry) -> String {
    let (SeenSubject::Task(subject) | SeenSubject::Session(subject)) = &entry.subject;
    let changes: Vec<_> = entry.changes.iter().map(line).collect();
    let more = match entry.more_changes {
        0 => String::new(),
        more => format!(" +{more}"),
    };
    format!("{:?} {subject}: {}{more}", entry.group, changes.join(" | "))
}

fn line(change: &CatchUpChange) -> String {
    let Some(pull) = &change.pull else {
        let text = change.text.as_deref().map(|text| format!(" {text}"));
        return format!("{:?}{}", change.kind, text.unwrap_or_default());
    };
    let number = match pull.shares_number {
        true => format!("{} #{}", pull.host.name(), pull.number),
        false => format!("#{}", pull.number),
    };
    match &pull.news {
        PullNews::ChecksFailed(checks) => format!("{number} failed {}", checks.join(", ")),
        PullNews::ChangesRequested(who) => format!("{number} changes by {who}"),
        PullNews::Conflicts(target) => format!("{number} conflicts with {target}"),
        PullNews::Merged => format!("{number} merged"),
        PullNews::Closed => format!("{number} closed"),
        PullNews::Approved(who) => format!("{number} approved by {who}"),
        PullNews::ChecksPassed => format!("{number} passed"),
    }
}

fn at(minute: u64) -> u64 {
    START + minute * MIN
}

fn key(number: u64) -> PullKey {
    PullKey::gitea("acme/web", number).unwrap()
}

fn open(number: u64) -> PullValues {
    PullValues {
        key: key(number),
        title: "Keep the query string on the login redirect".into(),
        url: format!("https://git.acme.test/acme/web/pulls/{number}"),
        state: PullState::Open,
        draft: false,
        source_branch: "fix/AUTH-123-redirect".into(),
        target_branch: "main".into(),
        from_fork: false,
        conflicts: false,
        head_sha: "a1".into(),
        checks: Vec::new(),
        checks_unreadable: false,
        reviewers: Vec::new(),
        closed_ms: None,
        read_ms: 0,
    }
}

fn checks(number: u64, checks: &[(&str, CheckState, u64)]) -> PullValues {
    let checks = checks.iter().map(|&(name, state, id)| PullCheck {
        name: name.into(),
        state,
        url: None,
        id,
        seen_ms: 0,
    });
    PullValues {
        checks: checks.collect(),
        ..open(number)
    }
}

fn reviews(values: PullValues, reviews: &[(&str, Verdict, u64)]) -> PullValues {
    let reviewers = reviews.iter().map(|&(name, verdict, id)| PullReviewer {
        name: name.into(),
        verdict,
        review: Some(id),
        seen_ms: 0,
    });
    PullValues {
        reviewers: reviewers.collect(),
        ..values
    }
}

const BUILD: &str = "build / unit-tests";
const E2E: &str = "e2e / login";

impl Board {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = SeenStore::new(dir.path());
        store.read_or_create(START).unwrap();
        let kanban = Kanban::open(dir.path());
        Self { dir, kanban, store }
    }

    fn task(&self, pulls: &[u64]) -> String {
        let id = self
            .kanban
            .create_task("Fix the login redirect", "user", None, None, at(1))
            .unwrap();
        for number in pulls {
            self.run(&id, TaskCommand::AddPull(&key(*number)), "user", 1);
        }
        id
    }

    fn run(&self, id: &str, command: TaskCommand<'_>, by: &str, minute: u64) {
        self.kanban
            .task_op(command, id, None, by, at(minute))
            .unwrap();
    }

    fn read(&self, minute: u64, values: PullValues) {
        let values = PullValues {
            read_ms: at(minute),
            ..values
        };
        let found = PullsFound {
            pulls: vec![(values.key.clone(), Ok(values))],
            ..PullsFound::default()
        };
        self.kanban.pull_copies().record(&found).unwrap();
    }

    fn at(&self, minute: u64) -> Reading {
        let logs = self.kanban.read_board_logs().unwrap();
        Reading {
            snapshot: self
                .kanban
                .project_board(&logs, at(minute), &NoGit, &|_| false),
            seen: self.store.read_or_create(at(minute)).unwrap(),
            logs,
        }
    }

    fn rows(&self, minute: u64) -> Vec<String> {
        self.at(minute).rows()
    }

    fn visit(&self, id: &str, minute: u64) {
        let reading = self.at(minute);
        let subject = SeenSubject::Task(id.into());
        let marks = reading
            .logs
            .unseen_marks(&reading.snapshot, &reading.seen, &subject);
        self.store.mark(&marks, &reading.logs, at(minute)).unwrap();
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.dir.path().join(name)).unwrap()).unwrap()
    }
}

#[test]
fn a_failed_check_is_listed_once_and_a_run_that_fails_again_is_listed_again() {
    let board = Board::new();
    let id = board.task(&[482]);
    let build = |state, id| checks(482, &[(BUILD, state, id), ("lint", CheckState::Passed, 2)]);
    board.read(2, build(CheckState::Failed, 3));
    assert_eq!(
        board.rows(2),
        [format!("NeedsYou {id}: #482 failed {BUILD}")]
    );

    board.visit(&id, 2);
    board.read(3, build(CheckState::Failed, 3));
    assert!(board.rows(3).is_empty(), "the same result");
    board.read(4, build(CheckState::Running, 9));
    assert!(board.rows(4).is_empty(), "{:?}", board.rows(4));
    board.read(5, build(CheckState::Failed, 9));
    assert_eq!(
        board.rows(5),
        [format!("NeedsYou {id}: #482 failed {BUILD}")]
    );
}

#[test]
fn a_failure_that_passes_on_a_second_run_lists_nothing_until_every_check_passed() {
    let board = Board::new();
    let id = board.task(&[482]);
    use CheckState::{Failed, Passed, Skipped};
    board.read(2, checks(482, &[(BUILD, Failed, 3), (E2E, Failed, 4)]));
    assert_eq!(
        board.rows(2),
        [format!("NeedsYou {id}: #482 failed {BUILD}, {E2E}")]
    );

    board.visit(&id, 2);
    board.read(3, checks(482, &[(BUILD, Passed, 9), (E2E, Failed, 4)]));
    assert!(board.rows(3).is_empty(), "{:?}", board.rows(3));
    let all_passed = [(BUILD, Passed, 9), (E2E, Passed, 10), ("docs", Skipped, 5)];
    board.read(4, checks(482, &all_passed));
    assert_eq!(board.rows(4), [format!("Other {id}: #482 passed")]);
}

#[test]
fn a_number_that_the_task_has_on_both_hosts_is_named_with_its_host() {
    let board = Board::new();
    let both = board.task(&[482]);
    let on_github = |number| PullKey::github("acme/web", number).unwrap();
    board.run(&both, TaskCommand::AddPull(&on_github(482)), "user", 1);
    let alone = board.task(&[]);
    board.run(&alone, TaskCommand::AddPull(&on_github(7)), "user", 1);
    let merged = |key: PullKey| {
        let number = key.number();
        PullValues {
            key,
            state: PullState::Merged,
            closed_ms: Some(at(2)),
            ..open(number)
        }
    };
    board.read(2, merged(key(482)));
    board.read(2, merged(on_github(482)));
    board.read(2, merged(on_github(7)));
    let mut rows = board.rows(3);
    rows.sort();
    let mut expected = [
        format!("Finished {both}: Gitea #482 merged | GitHub #482 merged"),
        format!("Finished {alone}: #7 merged"),
    ];
    expected.sort();
    assert_eq!(rows, expected);
    let change = board
        .at(3)
        .entries()
        .into_iter()
        .flat_map(|entry| entry.changes);
    let hosts: Vec<_> = change
        .filter_map(|change| Some(change.pull?.host))
        .collect();
    assert!(hosts.contains(&PullHost::Gitea) && hosts.contains(&PullHost::GitHub));
}

#[test]
fn checks_are_not_said_to_pass_while_the_check_runs_are_unreadable() {
    let board = Board::new();
    let id = board.task(&[482]);
    use CheckState::{Failed, Passed};
    board.read(2, checks(482, &[(BUILD, Failed, 3)]));
    board.visit(&id, 2);
    let statuses_only = PullValues {
        checks_unreadable: true,
        ..checks(482, &[("ci/legacy", Passed, 21)])
    };
    board.read(3, statuses_only);
    assert!(board.rows(3).is_empty(), "{:?}", board.rows(3));
}

#[test]
fn a_first_read_lists_only_what_needs_you_or_is_merged_or_closed() {
    let board = Board::new();
    let approved = board.task(&[485]);
    let merged = board.task(&[476]);
    let asked = board.task(&[482]);
    let sam = ("Sam Ortiz", Verdict::Approved, 7);
    let passed = checks(485, &[(BUILD, CheckState::Passed, 3)]);
    board.read(2, reviews(passed.clone(), &[sam]));
    let closed_ms = Some(at(2));
    let state = PullState::Merged;
    board.read(
        2,
        PullValues {
            state,
            closed_ms,
            ..open(476)
        },
    );
    let lee = ("Lee Park", Verdict::ChangesRequested, 8);
    let conflicts = PullValues {
        conflicts: true,
        ..open(482)
    };
    board.read(2, reviews(conflicts.clone(), &[lee]));
    assert_eq!(
        board.rows(2),
        [
            format!("NeedsYou {asked}: #482 changes by Lee Park"),
            format!("Finished {merged}: #476 merged"),
        ],
        "an approval and passed checks from before the first read are no news"
    );

    let kim = ("Kim Wu", Verdict::Approved, 9);
    board.read(3, reviews(passed, &[sam, kim]));
    board.read(3, reviews(conflicts, &[lee]));
    assert_eq!(
        board.rows(3),
        [
            format!("NeedsYou {asked}: #482 changes by Lee Park | #482 conflicts with main"),
            format!("Finished {merged}: #476 merged"),
            format!("Other {approved}: #485 approved by Kim Wu"),
        ],
        "a conflict at the first read that the second still sees"
    );
}

#[test]
fn a_conflict_is_listed_once_a_second_read_still_sees_it() {
    let board = Board::new();
    let id = board.task(&[482]);
    let conflicts = PullValues {
        conflicts: true,
        ..open(482)
    };
    board.read(2, open(482));
    board.read(3, conflicts.clone());
    assert!(board.rows(3).is_empty(), "{:?}", board.rows(3));
    board.read(4, open(482));
    assert!(
        board.rows(4).is_empty(),
        "Gitea checking again after a push"
    );

    board.read(5, conflicts.clone());
    board.read(6, conflicts);
    let entries = board.at(6).entries();
    assert_eq!(
        entries.iter().map(row).collect::<Vec<_>>(),
        [format!("NeedsYou {id}: #482 conflicts with main")]
    );
    assert_eq!(
        entries[0].changed_ms,
        at(5),
        "since the read that first saw it"
    );
}

#[test]
fn a_merge_from_before_you_looked_is_no_news() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.read(2, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    board.visit(&id, 3);
    fs::remove_file(board.dir.path().join(PULLS_FILE)).unwrap();
    let merged = |closed_ms| PullValues {
        state: PullState::Merged,
        closed_ms: Some(closed_ms),
        ..open(482)
    };
    board.read(5, merged(at(2)));
    assert!(
        board.rows(5).is_empty(),
        "a first read again, of a merge that the server dates to what you saw"
    );
    board.read(6, merged(at(2) + 1));
    assert_eq!(board.rows(6), [format!("Finished {id}: #482 merged")]);
}

#[test]
fn a_pull_request_added_by_hand_counts_from_when_it_was_added() {
    let board = Board::new();
    let again = board.task(&[482]);
    board.read(2, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    assert_eq!(board.rows(2).len(), 1);
    board.run(&again, TaskCommand::DeclinePull(&key(482)), "user", 3);
    board.run(&again, TaskCommand::AddPull(&key(482)), "user", 4);
    assert!(board.rows(4).is_empty(), "{:?}", board.rows(4));
    board.read(5, checks(482, &[(BUILD, CheckState::Failed, 9)]));
    assert_eq!(
        board.rows(5),
        [format!("NeedsYou {again}: #482 failed {BUILD}")]
    );

    let late = board.task(&[]);
    board.run(&late, TaskCommand::AddPull(&key(476)), "user", 10);
    let merged = PullValues {
        state: PullState::Merged,
        closed_ms: Some(at(9)),
        ..open(476)
    };
    board.read(11, merged);
    let rows = board.rows(11);
    assert!(
        !rows.iter().any(|row| row.contains(&format!(" {late}:"))),
        "a merge before you added it is yours: {rows:?}"
    );
}

#[test]
fn a_copy_without_its_first_read_counts_from_its_last_read() {
    let board = Board::new();
    let id = board.task(&[482]);
    let failing = checks(482, &[(BUILD, CheckState::Failed, 3)]);
    board.read(2, failing.clone());
    let sam = ("Sam Ortiz", Verdict::Approved, 7);
    board.read(3, reviews(failing, &[sam]));
    assert_eq!(board.rows(3).len(), 1, "{id}");

    let mut file = board.json(PULLS_FILE);
    let copy = file["pulls"]["gitea:acme/web#482"].as_object_mut().unwrap();
    assert!(copy.remove("first_read_ms").is_some());
    fs::write(board.dir.path().join(PULLS_FILE), file.to_string()).unwrap();
    assert!(
        board.rows(3).is_empty(),
        "the failure came before, and the approval at that read: {:?}",
        board.rows(3)
    );
}

#[test]
fn a_row_takes_the_most_urgent_group_of_its_lines() {
    let board = Board::new();
    let done = board.task(&[482]);
    board.run(&done, TaskCommand::Done(&[]), "agent", 2);
    let merged = board.task(&[476]);
    let approved = board.task(&[485]);
    let snoozed = board.task(&[490]);
    let until_ms = at(60 * 24);
    board.run(&snoozed, TaskCommand::Snooze { until_ms }, "user", 1);

    let failed = |number| checks(number, &[(BUILD, CheckState::Failed, 3)]);
    board.read(3, failed(482));
    board.read(3, failed(490));
    board.read(
        3,
        PullValues {
            state: PullState::Merged,
            ..open(476)
        },
    );
    board.read(3, open(485));
    let sam = ("Sam Ortiz", Verdict::Approved, 7);
    board.read(4, reviews(open(485), &[sam]));
    assert_eq!(
        board.rows(4),
        [
            format!("NeedsYou {done}: #482 failed {BUILD} | Done"),
            format!("Finished {merged}: #476 merged"),
            format!("Other {approved}: #485 approved by Sam Ortiz"),
            format!("Other {snoozed}: #490 failed {BUILD}"),
        ],
        "a snoozed task waits like any other change of it"
    );
}

#[test]
fn a_row_shows_its_newest_three_lines_with_those_of_the_pull_requests() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.run(&id, TaskCommand::Note("one"), "agent", 2);
    board.read(3, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    let lee = ("Lee Park", Verdict::ChangesRequested, 8);
    let asked = reviews(checks(482, &[(BUILD, CheckState::Failed, 3)]), &[lee]);
    board.read(4, asked.clone());
    board.run(&id, TaskCommand::Note("two"), "agent", 5);
    let conflicts = PullValues {
        conflicts: true,
        ..asked
    };
    board.read(6, conflicts.clone());
    board.read(7, conflicts);
    assert_eq!(
        board.rows(7),
        [format!(
            "NeedsYou {id}: #482 conflicts with main | Noted two | #482 changes by Lee Park +2"
        )]
    );
}

#[test]
fn a_row_always_shows_the_line_that_puts_it_in_its_group() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.read(2, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    for (minute, note) in [(3, "one"), (4, "two"), (5, "three"), (6, "four")] {
        board.run(&id, TaskCommand::Note(note), "agent", minute);
    }
    assert_eq!(
        board.rows(6),
        [format!(
            "NeedsYou {id}: Noted four | Noted three | #482 failed {BUILD} +2"
        )]
    );
}

#[test]
fn seeing_the_task_marks_its_pull_requests_apart_from_its_log() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.read(3, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    let marks = board.at(3).entries().remove(0).marks;
    assert_eq!(
        marks,
        [SeenMark {
            source: SeenSource::Pulls(id.clone()),
            through_ms: at(3),
        }]
    );

    board.visit(&id, 3);
    assert_eq!(board.json(SEEN_FILE)["pulls"][&id], at(3));
    board.run(&id, TaskCommand::Note("written late"), "agent", 2);
    assert_eq!(
        board.rows(3),
        [format!("Other {id}: Noted written late")],
        "a note stamped before the read but written after it is still news"
    );
}

#[test]
fn a_hidden_pull_request_is_not_listed() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.read(2, checks(482, &[(BUILD, CheckState::Failed, 3)]));
    assert_eq!(board.rows(2).len(), 1);
    board.run(&id, TaskCommand::DeclinePull(&key(482)), "user", 3);
    assert!(board.rows(3).is_empty(), "{:?}", board.rows(3));
}

#[test]
fn the_news_of_one_read_comes_most_urgent_first() {
    let board = Board::new();
    let id = board.task(&[482]);
    board.read(2, open(482));
    let sam = ("Sam Ortiz", Verdict::Approved, 7);
    let lee = ("Lee Park", Verdict::ChangesRequested, 8);
    let conflicts = PullValues {
        conflicts: true,
        ..open(482)
    };
    board.read(3, reviews(conflicts.clone(), &[sam, lee]));
    board.read(4, reviews(conflicts, &[sam, lee]));
    assert_eq!(
        board.rows(4),
        [format!(
            "NeedsYou {id}: #482 changes by Lee Park | #482 conflicts with main | #482 approved by Sam Ortiz"
        )]
    );
}
