//! Issues on a Jira or Gitea server that tasks link to (docs/DESIGN.md §5.8). Nothing here asks a server: the
//! `kanban-issues` crate does, so that `kanban-hook`, which links this crate, has no network code.

mod branch;
mod copies;
mod key;
mod remote;
mod servers;

pub use branch::{read_branches, remotes_to_read, BranchIssues, Candidate};
pub use copies::{
    CandidateServers, FailedRead, IssueCopies, IssueCopyStore, IssueProblem, IssueTry, IssueValues,
    TaskIssue,
};
pub use key::{IssueAddress, IssueKey, IssueSystem, ServerAddress, TypedKey};
pub use remote::{GitRemote, GitRemotes};
pub use servers::{Fingerprint, IssueServer, IssueServerStore, IssueServers, TrustedCertificate};
