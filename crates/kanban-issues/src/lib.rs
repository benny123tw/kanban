//! Reads issues from the connected Jira and Gitea servers (docs/DESIGN.md §5.8). It is a crate of its own so that
//! `kanban-core`, and with it `kanban-hook`, stays without network code.

mod connection;
mod error;
mod http;
mod keychain;
mod refresh;
mod token;

pub use connection::{token_page, CheckedServer, Connection, Issues};
pub use error::{IssueError, ServerError};
pub use keychain::SecurityTool;
pub use refresh::{Candidates, RefreshGate};
pub use token::{Token, TokenError, TokenStore};
