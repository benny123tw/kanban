//! Nothing here asks a server: the `kanban-issues` crate does, so that `kanban-hook`, which links this crate, has no
//! network code.

mod branch;
mod copies;
pub(crate) mod key;
mod remote;
mod servers;

pub use branch::{read_branches, remotes_to_read, BranchIssues, Candidate};
pub use copies::{
    CandidateServers, FailedRead, IssueCopies, IssueCopyStore, IssueProblem, IssueTry, IssueValues,
    TaskIssue,
};
pub use key::{is_web_address, IssueAddress, IssueKey, IssueSystem, ServerAddress, TypedKey};
pub use remote::{GitRemote, GitRemotes};
pub use servers::{
    Fingerprint, IssueServer, IssueServerStore, IssueServers, ServerSystem, TrustedCertificate,
};
