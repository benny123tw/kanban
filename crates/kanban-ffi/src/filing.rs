/// Whether filing a session under a task binds the session's feature branch. The other sessions on a bound branch that
/// have no task join it, and so do later ones.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BranchChoice {
    /// The user was not asked. Nothing is bound, and nothing is written while others are on the branch.
    Undecided,
    OnlyThisSession,
    /// Pass back what `Filing::BranchShared` named.
    WholeBranch {
        repo_id: String,
        branch: String,
    },
}

impl From<BranchChoice> for kanban_core::BranchChoice {
    fn from(choice: BranchChoice) -> Self {
        match choice {
            BranchChoice::Undecided => Self::Undecided,
            BranchChoice::OnlyThisSession => Self::OnlyThisSession,
            BranchChoice::WholeBranch { repo_id, branch } => Self::WholeBranch { repo_id, branch },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Filing {
    /// Holds the canonical task ID.
    Filed { task_id: String },
    /// Nothing was written. `others` are the keys of the sessions that binding the branch would add now.
    BranchShared {
        repo_id: String,
        branch: String,
        others: Vec<String>,
    },
}

impl From<kanban_core::Filing> for Filing {
    fn from(filing: kanban_core::Filing) -> Self {
        match filing {
            kanban_core::Filing::Filed { task_id } => Self::Filed { task_id },
            kanban_core::Filing::BranchShared {
                repo_id,
                branch,
                others,
            } => Self::BranchShared {
                repo_id,
                branch,
                others,
            },
        }
    }
}
