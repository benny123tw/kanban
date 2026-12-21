//! Issues on a Jira or Gitea server that tasks link to (docs/DESIGN.md §5.8). Nothing here asks a server: the
//! `kanban-issues` crate does, so that `kanban-hook`, which links this crate, has no network code.

mod copies;
mod key;
mod servers;

pub use copies::{
    FailedRead, IssueCopies, IssueCopyStore, IssueProblem, IssueTry, IssueValues, TaskIssue,
};
pub use key::{IssueAddress, IssueKey, IssueSystem, ServerAddress, TypedKey};
pub use servers::{IssueServer, IssueServerStore, IssueServers};
