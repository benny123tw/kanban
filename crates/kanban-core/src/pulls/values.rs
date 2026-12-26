use std::collections::BTreeMap;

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
    /// The server's ID for this result of the check. A run that starts again gets a new one.
    pub id: u64,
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
    #[serde(default)]
    pub reviewers: Vec<PullReviewer>,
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

    /// What makes a status the same one as before. Another failed run of the same checks, or another review, is a new one.
    fn evidence(&self, status: PullStatus) -> Vec<String> {
        let checks = |state| {
            let ids = self.checks.iter().filter(|check| check.state == state);
            let mut ids: Vec<_> = ids
                .map(|check| format!("{}\n{}", check.name, check.id))
                .collect();
            ids.sort_unstable();
            ids.insert(0, self.head_sha.clone());
            ids
        };
        let reviews = |verdict| {
            let reviews = self.reviewers.iter().filter(|r| r.verdict == verdict);
            let mut reviews: Vec<_> = reviews
                .map(|r| format!("{}\n{:?}", r.name, r.review))
                .collect();
            reviews.sort_unstable();
            reviews
        };
        match status {
            PullStatus::ChecksFailed => checks(CheckState::Failed),
            PullStatus::ChecksRunning => vec![self.head_sha.clone()],
            PullStatus::ChangesRequested => reviews(Verdict::ChangesRequested),
            PullStatus::Approved => reviews(Verdict::Approved),
            PullStatus::Conflicts
            | PullStatus::WaitingForReview
            | PullStatus::Merged
            | PullStatus::Closed => Vec::new(),
        }
    }

    /// A status keeps its time while it holds for the same reason. Otherwise it is new at this reading.
    pub(crate) fn since(&self, before: Option<(&Self, &PullSince)>) -> PullSince {
        let statuses = self.statuses().into_iter();
        let kept = |status: PullStatus| {
            let (values, since) = before?;
            let same = values.evidence(status) == self.evidence(status);
            since.get(&status).copied().filter(|_| same)
        };
        let since = |status| (status, kept(status).unwrap_or(self.read_ms));
        statuses.map(since).collect()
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
            reviewers: Vec::new(),
            read_ms: 1_000,
        }
    }

    fn check(name: &str, state: CheckState, id: u64) -> PullCheck {
        PullCheck {
            name: name.into(),
            state,
            url: None,
            id,
        }
    }

    fn reviewer(name: &str, verdict: Verdict, review: Option<u64>) -> PullReviewer {
        PullReviewer {
            name: name.into(),
            verdict,
            review,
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

    #[test]
    fn a_status_keeps_its_time_until_it_holds_for_another_reason() {
        let mut first = open();
        first.checks = vec![check("build", CheckState::Failed, 3)];
        let since = first.since(None);
        assert_eq!(since[&PullStatus::ChecksFailed], 1_000);

        let mut again = first.clone();
        again.read_ms = 2_000;
        assert_eq!(
            again.since(Some((&first, &since)))[&PullStatus::ChecksFailed],
            1_000
        );

        let mut rerun = again.clone();
        rerun.read_ms = 3_000;
        rerun.checks = vec![check("build", CheckState::Failed, 9)];
        let after_rerun = rerun.since(Some((&again, &since)));
        assert_eq!(after_rerun[&PullStatus::ChecksFailed], 3_000);

        let mut pushed = rerun.clone();
        pushed.read_ms = 4_000;
        pushed.head_sha = "b2".into();
        assert_eq!(
            pushed.since(Some((&rerun, &after_rerun)))[&PullStatus::ChecksFailed],
            4_000
        );
        assert_eq!(
            pushed.since(Some((&rerun, &after_rerun)))[&PullStatus::WaitingForReview],
            1_000
        );
    }
}
