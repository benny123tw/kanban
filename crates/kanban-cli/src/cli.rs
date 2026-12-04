use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "kan",
    about = "An agent-first kanban board",
    after_help = "Run kan without a command to list tasks. Set KANBAN_HOME to override the data directory."
)]
pub(crate) struct Cli {
    /// Output JSON for agents to parse
    #[arg(long, global = true, overrides_with = "json")]
    pub json: bool,

    /// Use this session instead of resolving it from the environment or current worktree
    #[arg(
        long,
        global = true,
        value_name = "AGENT:ID",
        overrides_with = "session",
        long_help = "Use this session explicitly. Otherwise, kan checks KANBAN_SESSION, then \
                     CLAUDE_CODE_SESSION_ID or CODEX_SESSION_ID, then the current worktree. \
                     If both agent variables are set, pass --session or set KANBAN_SESSION."
    )]
    pub session: Option<String>,

    /// Target a task directly for show, note, block, unblock, done, or reopen
    #[arg(long, global = true, value_name = "TASK", overrides_with = "task")]
    pub task: Option<String>,

    /// Include completed tasks and unassigned session details when listing tasks
    #[arg(short, long)]
    pub all: bool,

    /// Show the CLI version (top-level option)
    #[arg(short = 'V', long)]
    pub version: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

// Report missing command operands through our error handler to honor --json.
#[derive(Subcommand)]
pub(crate) enum Command {
    /// List tasks and their sessions
    #[command(visible_alias = "ls")]
    List {
        /// Include completed tasks and unassigned session details
        #[arg(short, long)]
        all: bool,
    },
    /// Show task details and activity
    Show {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Create a task
    #[command(override_usage = "kan new [OPTIONS] <TITLE>...")]
    New {
        #[arg(num_args = 1..)]
        title: Vec<String>,
        /// Bind the task to the current Git branch
        #[arg(long)]
        here: bool,
    },
    /// Claim an existing task or create and claim a new one
    #[command(
        override_usage = "kan claim [OPTIONS] <TASK>\n       kan claim [OPTIONS] --new <TITLE>"
    )]
    Claim {
        #[arg(value_name = "TASK", conflicts_with = "new")]
        task_id: Option<String>,
        /// Create and claim a task with this title
        #[arg(long, value_name = "TITLE")]
        new: Option<String>,
    },
    /// Release the current session's claim
    Release,
    /// Add a note to a task
    #[command(override_usage = "kan note [OPTIONS] <TEXT>...")]
    Note {
        #[arg(num_args = 1..)]
        text: Vec<String>,
    },
    /// Mark a task as blocked
    #[command(override_usage = "kan block [OPTIONS] <REASON>...")]
    Block {
        #[arg(num_args = 1..)]
        reason: Vec<String>,
    },
    /// Clear the blocked state of a task
    Unblock,
    /// Mark a task as done
    Done,
    /// Reopen a task
    Reopen {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Show the resolved session and task
    Whoami,
    /// Show the CLI version
    Version,
}
