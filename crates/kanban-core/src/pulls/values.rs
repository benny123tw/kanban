use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::key::PullKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Running,
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCheck {
    pub name: String,
    pub state: CheckState,
    /// Always http or https
    pub url: Option<String>,
    /// The server's ID for this result of the check on the head commit. A run that starts again gets a new one.
    pub id: u64,
    /// When Kanban first saw this result. The copy fills it in.
    #[serde(default)]
    pub seen_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    ChangesRequested,
    /// Asked to review and has not reviewed since
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullReviewer {
    pub name: String,
    pub verdict: Verdict,
    /// None for a reviewer who has only been asked
    pub review: Option<u64>,
    /// When Kanban first saw this verdict from this review. The copy fills it in.
    #[serde(default)]
    pub seen_ms: u64,
}

/// Single lines without control characters
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullValues {
    pub key: PullKey,
    pub title: String,
    pub url: String,
    pub state: PullState,
    #[serde(default)]
    pub draft: bool,
    pub source_branch: String,
    pub target_branch: String,
    #[serde(default)]
    pub from_fork: bool,
    /// Gitea reports only that an open pull request can't be merged, which it also does for a moment while it checks.
    #[serde(default)]
    pub conflicts: bool,
    #[serde(default)]
    pub head_sha: String,
    /// Those of the head commit
    #[serde(default)]
    pub checks: Vec<PullCheck>,
    /// GitHub refused the token its check runs, as it does a fine-grained one, so `checks` holds only the statuses.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checks_unreadable: bool,
    #[serde(default)]
    pub reviewers: Vec<PullReviewer>,
    /// When the server says that it was merged or closed
    #[serde(default)]
    pub closed_ms: Option<u64>,
    pub read_ms: u64,
}

/// Kanban's own words, so that every server reads the same. The order is how much each one needs you.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullStatus {
    ChecksFailed,
    ChangesRequested,
    Conflicts,
    ChecksRunning,
    WaitingForReview,
    Approved,
    Merged,
    Closed,
}

impl PullStatus {
    pub fn words(self) -> &'static str {
        match self {
            Self::ChecksFailed => "checks failed",
            Self::ChangesRequested => "changes requested",
            Self::Conflicts => "conflicts",
            Self::ChecksRunning => "checks running",
            Self::WaitingForReview => "waiting for review",
            Self::Approved => "approved",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }
}

/// The first time Kanban saw each status that holds now
pub type PullSince = BTreeMap<PullStatus, u64>;

impl PullValues {
    /// Every status that holds, the one that most needs you first. An open pull request has at least one.
    pub fn statuses(&self) -> Vec<PullStatus> {
        let open = match self.state {
            PullState::Merged => return vec![PullStatus::Merged],
            PullState::Closed => return vec![PullStatus::Closed],
            PullState::Open => true,
        };
        let has_check = |state| self.checks.iter().any(|check| check.state == state);
        let has_verdict = |verdict| self.reviewers.iter().any(|r| r.verdict == verdict);
        let changes_requested = has_verdict(Verdict::ChangesRequested);
        let approved = has_verdict(Verdict::Approved);
        [
            (has_check(CheckState::Failed), PullStatus::ChecksFailed),
            (changes_requested, PullStatus::ChangesRequested),
            (self.conflicts && !self.draft, PullStatus::Conflicts),
            (has_check(CheckState::Running), PullStatus::ChecksRunning),
            (
                !approved && !changes_requested,
                PullStatus::WaitingForReview,
            ),
            (approved, PullStatus::Approved),
        ]
        .into_iter()
        .filter_map(|(holds, status)| (open && holds).then_some(status))
        .collect()
    }

    pub fn failed_checks(&self) -> impl Iterator<Item = &PullCheck> {
        self.checks
            .iter()
            .filter(|check| check.state == CheckState::Failed)
    }

    pub fn is_final(&self) -> bool {
        self.state != PullState::Open
    }

    /// What a status holds for. Another failed run of a check, or another review, is another reason.
    fn reasons(&self, status: PullStatus) -> BTreeSet<String> {
        let head = || format!("head {}", self.head_sha);
        let checks = |state| {
            let checks = self.checks.iter().filter(move |check| check.state == state);
            checks.map(|check| format!("check {}\n{}", check.name, check.id))
        };
        let reviews = |verdict| {
            let reviews = self.reviewers.iter().filter(move |r| r.verdict == verdict);
            reviews.map(|r| format!("review {}\n{:?}", r.name, r.review))
        };
        match status {
            PullStatus::ChecksFailed => checks(CheckState::Failed).chain([head()]).collect(),
            PullStatus::ChecksRunning => [head()].into(),
            PullStatus::ChangesRequested => reviews(Verdict::ChangesRequested).collect(),
            PullStatus::Approved => reviews(Verdict::Approved).collect(),
            PullStatus::Conflicts
            | PullStatus::WaitingForReview
            | PullStatus::Merged
            | PullStatus::Closed => BTreeSet::new(),
        }
    }

    /// Fills in when each check result and each verdict was first seen, and returns when each status was. A status
    /// keeps its time while it holds for the same reasons or for fewer of them, so a failed check that passes on a
    /// second run leaves the time of the others alone.
    pub(crate) fn remember(&mut self, before: Option<(&Self, &PullSince)>) -> PullSince {
        let read_ms = self.read_ms;
        let earlier = before.map(|(values, _)| values);
        let same_head = earlier.filter(|values| values.head_sha == self.head_sha);
        for check in &mut self.checks {
            let seen = same_head.and_then(|values| {
                let mut checks = values.checks.iter();
                checks.find(|c| c.name == check.name && c.id == check.id && c.state == check.state)
            });
            check.seen_ms = seen.map_or(read_ms, |seen| seen.seen_ms);
        }
        for reviewer in &mut self.reviewers {
            let seen = earlier.and_then(|values| {
                let mut reviewers = values.reviewers.iter();
                reviewers.find(|r| {
                    (&r.name, r.verdict, r.review)
                        == (&reviewer.name, reviewer.verdict, reviewer.review)
                })
            });
            reviewer.seen_ms = seen.map_or(read_ms, |seen| seen.seen_ms);
        }
        let kept = |status: PullStatus| {
            let (values, since) = before?;
            let fewer = self.reasons(status).is_subset(&values.reasons(status));
            since.get(&status).copied().filter(|_| fewer)
        };
        let statuses = self.statuses().into_iter();
        statuses
            .map(|status| (status, kept(status).unwrap_or(read_ms)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> PullValues {
        PullValues {
            key: PullKey::gitea("acme/web", 482).unwrap(),
            title: "Keep the query string on the login redirect".into(),
            url: "https://git.acme.test/acme/web/pulls/482".into(),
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
            read_ms: 1_000,
        }
    }

    fn check(name: &str, state: CheckState, id: u64) -> PullCheck {
        PullCheck {
            name: name.into(),
            state,
            url: None,
            id,
            seen_ms: 0,
        }
    }

    fn reviewer(name: &str, verdict: Verdict, review: Option<u64>) -> PullReviewer {
        PullReviewer {
            name: name.into(),
            verdict,
            review,
            seen_ms: 0,
        }
    }

    #[test]
    fn the_statuses_come_in_the_order_of_how_much_they_need_you() {
        use PullStatus as S;

        let mut values = open();
        assert_eq!(values.statuses(), [S::WaitingForReview]);
        values.reviewers = vec![reviewer("Sam Ortiz", Verdict::Waiting, None)];
        assert_eq!(values.statuses(), [S::WaitingForReview]);
        values
            .reviewers
            .push(reviewer("Lee Park", Verdict::Approved, Some(7)));
        assert_eq!(values.statuses(), [S::Approved]);
        values.checks = vec![
            check("build / unit-tests", CheckState::Failed, 3),
            check("e2e / login", CheckState::Running, 4),
            check("lint", CheckState::Passed, 5),
        ];
        values.conflicts = true;
        values
            .reviewers
            .push(reviewer("Kim Wu", Verdict::ChangesRequested, Some(8)));
        assert_eq!(
            values.statuses(),
            [
                S::ChecksFailed,
                S::ChangesRequested,
                S::Conflicts,
                S::ChecksRunning,
                S::Approved
            ]
        );
        values.draft = true;
        assert!(
            !values.statuses().contains(&S::Conflicts),
            "a draft can't be merged anyway"
        );
        values.state = PullState::Merged;
        assert_eq!(values.statuses(), [S::Merged]);
        values.state = PullState::Closed;
        assert_eq!(values.statuses(), [S::Closed]);
    }

    fn read(values: &PullValues, read_ms: u64, change: impl FnOnce(&mut PullValues)) -> PullValues {
        let mut read = PullValues {
            read_ms,
            ..values.clone()
        };
        change(&mut read);
        read
    }

    #[test]
    fn a_status_keeps_its_time_until_it_holds_for_another_reason() {
        let mut first = open();
        first.checks = vec![check("build", CheckState::Failed, 3)];
        let since = first.remember(None);
        assert_eq!(since[&PullStatus::ChecksFailed], 1_000);
        assert_eq!(first.checks[0].seen_ms, 1_000);

        let mut again = read(&first, 2_000, |_| {});
        let since = again.remember(Some((&first, &since)));
        assert_eq!(since[&PullStatus::ChecksFailed], 1_000);
        assert_eq!(again.checks[0].seen_ms, 1_000);

        let mut rerun = read(&again, 3_000, |v| {
            v.checks = vec![check("build", CheckState::Failed, 9)];
        });
        let after_rerun = rerun.remember(Some((&again, &since)));
        assert_eq!(after_rerun[&PullStatus::ChecksFailed], 3_000);
        assert_eq!(rerun.checks[0].seen_ms, 3_000);

        let mut pushed = read(&rerun, 4_000, |v| v.head_sha = "b2".into());
        let after_push = pushed.remember(Some((&rerun, &after_rerun)));
        assert_eq!(after_push[&PullStatus::ChecksFailed], 4_000);
        assert_eq!(after_push[&PullStatus::WaitingForReview], 1_000);
        assert_eq!(
            pushed.checks[0].seen_ms, 4_000,
            "an ID counts on one commit only"
        );
    }

    #[test]
    fn a_status_that_holds_for_fewer_reasons_keeps_its_time() {
        let mut first = open();
        first.checks = vec![
            check("build", CheckState::Failed, 3),
            check("lint", CheckState::Failed, 4),
        ];
        first.reviewers = vec![
            reviewer("Lee Park", Verdict::ChangesRequested, Some(7)),
            reviewer("Kim Wu", Verdict::ChangesRequested, Some(8)),
        ];
        let since = first.remember(None);

        let mut fewer = read(&first, 2_000, |v| {
            v.checks[0] = check("build", CheckState::Passed, 9);
            v.reviewers[0] = reviewer("Lee Park", Verdict::Approved, Some(10));
        });
        let after = fewer.remember(Some((&first, &since)));
        assert_eq!(after[&PullStatus::ChecksFailed], 1_000);
        assert_eq!(after[&PullStatus::ChangesRequested], 1_000);
        assert_eq!(after[&PullStatus::Approved], 2_000);
        assert_eq!(fewer.checks[1].seen_ms, 1_000);
        assert_eq!(fewer.reviewers[1].seen_ms, 1_000);
        assert_eq!(fewer.reviewers[0].seen_ms, 2_000);

        let mut more = read(&fewer, 3_000, |v| {
            v.checks.push(check("e2e", CheckState::Failed, 11));
        });
        let after = more.remember(Some((&fewer, &after)));
        assert_eq!(
            after[&PullStatus::ChecksFailed],
            3_000,
            "a new failure is new"
        );
        assert_eq!(more.checks[1].seen_ms, 1_000);
        assert_eq!(more.checks[2].seen_ms, 3_000);
    }
}
