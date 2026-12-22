#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BranchChoice {
    Undecided,
    OnlyThisSession,
    WholeBranch { repo_id: String, branch: String },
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
    Filed {
        task_id: String,
    },
    /// Nothing was written. `others` holds the keys of the sessions that binding the branch would add.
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
