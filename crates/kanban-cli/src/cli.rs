use clap::{ArgGroup, Parser, Subcommand, ValueEnum};
use kanban_core::hooks::Agent;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "kan",
    version,
    about = "An agent-first kanban board",
    after_help = "Run kan without a command to list tasks. Set KANBAN_HOME to override the data directory."
)]
pub(crate) struct Cli {
    /// Output JSON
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

    /// Target a task directly. Required for intent and next.
    #[arg(long, global = true, value_name = "TASK", overrides_with = "task")]
    pub task: Option<String>,

    /// Include completed tasks and unassigned and dismissed session details when listing tasks
    #[arg(short, long)]
    pub all: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

// Report missing command operands through our error handler to honor --json.
#[derive(Subcommand)]
pub(crate) enum Command {
    /// List tasks and their sessions
    #[command(visible_alias = "ls")]
    List {
        /// Include completed tasks and unassigned and dismissed session details
        #[arg(short, long)]
        all: bool,
        /// List only archived tasks
        #[arg(long)]
        archived: bool,
        /// List only what the app shows for this project
        #[arg(long, value_name = "NAME", conflicts_with = "repo")]
        project: Option<String>,
        /// List only what the app shows for the repository of this folder or one of its worktrees
        #[arg(long, value_name = "PATH")]
        repo: Option<PathBuf>,
    },
    /// Show task details and activity
    Show {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Print what a new agent session needs to continue a task
    ///
    /// Paste the text as the first prompt of a new Claude Code or Codex session, for example after
    /// kan handoff KAN-42 | pbcopy.
    Handoff {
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
        /// Create the task in this project, which it keeps until a session claims it in a repository of another
        /// project. With --here, the branch's repository must be in this project or in none.
        #[arg(long, value_name = "NAME")]
        project: Option<String>,
    },
    /// Claim an existing task or create and claim a new one
    ///
    /// <TASK> is an ID such as KAN-35. <ISSUE> is a Jira key such as AUTH-123, a Gitea issue such as
    /// acme/web#45, or the address of either. kan claims the open task that is linked to the issue. When
    /// no task is, kan reads the issue and creates a task with its title. Write jira:KAN-12 for an issue
    /// of a Jira project named KAN.
    #[command(
        override_usage = "kan claim [OPTIONS] <TASK|ISSUE>\n       kan claim [OPTIONS] --new <TITLE>"
    )]
    Claim {
        #[arg(value_name = "TASK|ISSUE", conflicts_with = "new")]
        task_id: Option<String>,
        /// Create and claim a task with this title
        #[arg(long, value_name = "TITLE")]
        new: Option<String>,
    },
    /// Release the current session's claim
    Release,
    /// Link a task to a Jira or Gitea issue, in place of the issue it had
    ///
    /// <ISSUE> is a Jira key such as AUTH-123, a Gitea issue such as acme/web#45, or the address of
    /// either. kan reads the issue first, and links nothing when it can't.
    Link {
        #[arg(value_name = "ISSUE")]
        issue: Option<String>,
    },
    /// Take away the link between a task and its issue
    Unlink,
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
    /// Archive a finished task, or finished tasks in bulk
    Archive {
        #[arg(value_name = "TASK", conflicts_with_all = ["all_done", "done_before"])]
        task_id: Option<String>,
        /// Archive all done tasks that are still on the board
        #[arg(long, conflicts_with = "done_before")]
        all_done: bool,
        /// Archive done tasks finished more than this long ago, such as 7d. A task unarchived
        /// since it was finished stays until it is finished again.
        #[arg(long, value_name = "DURATION", value_parser = parse_days)]
        done_before: Option<u64>,
    },
    /// Return an archived task to Done
    Unarchive {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Hide unassigned sessions from the list without assigning them
    ///
    /// Name each session by its key, ID, or a unique prefix. kan never picks the current session
    /// here. Claiming a dismissed session or running kan undismiss brings it back.
    #[command(
        override_usage = "kan dismiss [OPTIONS] <SESSION>...\n       kan dismiss [OPTIONS] --ended"
    )]
    Dismiss {
        #[arg(value_name = "SESSION", conflicts_with = "ended")]
        sessions: Vec<String>,
        /// Dismiss every unassigned session that has ended
        #[arg(long)]
        ended: bool,
    },
    /// Return dismissed sessions to the unassigned list
    #[command(override_usage = "kan undismiss [OPTIONS] <SESSION>...")]
    Undismiss {
        #[arg(value_name = "SESSION")]
        sessions: Vec<String>,
    },
    /// Set a task's intent, or clear the edit to show the first prompt again
    #[command(
        override_usage = "kan intent --task <TASK> <TEXT>...\n       kan intent --task <TASK> --clear"
    )]
    Intent {
        #[arg(num_args = 1.., conflicts_with = "clear")]
        text: Vec<String>,
        /// Clear the edit
        #[arg(long)]
        clear: bool,
    },
    /// Set a task's next step until an agent's next NEXT: line, or clear the edit
    #[command(
        override_usage = "kan next --task <TASK> <TEXT>...\n       kan next --task <TASK> --clear"
    )]
    Next {
        #[arg(num_args = 1.., conflicts_with = "clear")]
        text: Vec<String>,
        /// Clear the edit
        #[arg(long)]
        clear: bool,
    },
    /// Keep an unfinished task at the top of its state
    Pin {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Return a pinned task to the order of the others
    Unpin {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Stop an unfinished task from asking for your attention for a while
    ///
    /// Kanban.app reminds you once when the time is over. A new snooze replaces the old one.
    #[command(override_usage = "kan snooze [OPTIONS] --for <DURATION> <TASK>")]
    Snooze {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
        /// How long from now, such as 30m, 2h or 3d
        #[arg(long = "for", value_name = "DURATION", value_parser = parse_duration_ms)]
        duration_ms: Option<u64>,
    },
    /// End a task's snooze now, without a reminder
    Unsnooze {
        #[arg(value_name = "TASK")]
        task_id: Option<String>,
    },
    /// Show the resolved session and task
    Whoami,
    /// Show the CLI version
    Version,
    /// Check hooks, installed tools, PATH, and logs, and exit 1 if any check warns
    Doctor {
        /// Compare the installed tools with this Kanban.app instead of one found in Applications
        #[arg(long, value_name = "PATH")]
        app: Option<PathBuf>,
    },
    /// List projects and repositories, or change a project
    ///
    /// A project is a named group of repositories. A repository belongs to one project at most.
    Project {
        #[command(subcommand)]
        command: Option<ProjectCommand>,
    },
    /// Inspect or configure agent hooks
    Hooks {
        #[command(subcommand)]
        command: HooksCommand,
    },
    /// Inspect or configure the text that tells agents how to use the board
    Instructions {
        #[command(subcommand)]
        command: InstructionsCommand,
    },
}

#[derive(Subcommand)]
pub(crate) enum ProjectCommand {
    /// List the projects and every repository a session ran in
    #[command(visible_alias = "ls")]
    List,
    /// Create a project
    #[command(override_usage = "kan project create [OPTIONS] <NAME>")]
    Create { name: Option<String> },
    /// Rename a project
    #[command(override_usage = "kan project rename [OPTIONS] <NAME> <NEW_NAME>")]
    Rename {
        name: Option<String>,
        #[arg(value_name = "NEW_NAME")]
        new_name: Option<String>,
    },
    /// Delete a project. Its tasks and repositories stay.
    #[command(override_usage = "kan project delete [OPTIONS] <NAME>")]
    Delete { name: Option<String> },
    /// Add a project to the app's sidebar
    #[command(override_usage = "kan project star [OPTIONS] <NAME>")]
    Star { name: Option<String> },
    /// Take a project out of the app's sidebar
    #[command(override_usage = "kan project unstar [OPTIONS] <NAME>")]
    Unstar { name: Option<String> },
    /// Add the repository of a folder to a project, moving it out of any other project
    #[command(override_usage = "kan project add-repo [OPTIONS] <NAME> <PATH>")]
    AddRepo {
        name: Option<String>,
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Take the repository of a folder out of a project
    #[command(override_usage = "kan project remove-repo [OPTIONS] <NAME> <PATH>")]
    RemoveRepo {
        name: Option<String>,
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub(crate) enum HooksCommand {
    /// Show connection status for each agent
    Status,
    /// Install Kanban hooks for the selected agents
    ///
    /// Without --agent, kan asks which detected agents to install when stdin and stdout are a
    /// terminal and --json is not set. Otherwise it prints status and usage and changes nothing.
    Install {
        /// Agent to configure, repeatable
        #[arg(long = "agent", value_name = "AGENT")]
        agents: Vec<HookAgent>,
        /// Show what would change
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove Kanban hooks from the selected agents
    #[command(group = ArgGroup::new("target").required(true))]
    Uninstall {
        /// Agent to configure, repeatable
        #[arg(long = "agent", value_name = "AGENT", group = "target")]
        agents: Vec<HookAgent>,
        /// Remove the hooks from every Claude Code and Codex config that has them, and Kanban's
        /// instructions from every file where it added them
        ///
        /// For the hooks, kan looks in the default directories and where CLAUDE_CONFIG_DIR and
        /// CODEX_HOME point, both in its own environment and in your login shell. For the
        /// instructions, it uses its own record. If it cannot check a file or ask the login shell, it
        /// changes nothing and exits 1. Instructions that you changed stay, and kan prints their path.
        #[arg(long, group = "target")]
        all: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum InstructionsCommand {
    /// Show whether each agent has Kanban's instructions
    Status,
    /// Add or update Kanban's instructions for the selected agents
    ///
    /// Claude Code gets its own rule file, rules/kanban.md. Codex gets one marked block at the end of
    /// AGENTS.md. Both apply to all your projects. Text that you changed, and text that Kanban has no
    /// record of adding, stays as it is, and kan exits 1.
    Install {
        /// Agent to configure, repeatable
        #[arg(long = "agent", value_name = "AGENT", required = true)]
        agents: Vec<HookAgent>,
        /// Show what would change
        #[arg(long)]
        dry_run: bool,
        /// Take over a copy of the current text that Kanban has no record of adding
        #[arg(long)]
        adopt: bool,
    },
    /// Remove Kanban's instructions
    ///
    /// Text that you changed stays. kan prints its path and no longer tracks it.
    #[command(group = ArgGroup::new("target").required(true))]
    Uninstall {
        /// Agent to configure, repeatable
        #[arg(long = "agent", value_name = "AGENT", group = "target")]
        agents: Vec<HookAgent>,
        /// Remove the instructions from every file where Kanban has a record of adding them
        #[arg(long, group = "target")]
        all: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum HookAgent {
    Claude,
    Codex,
}

impl From<HookAgent> for Agent {
    fn from(agent: HookAgent) -> Self {
        match agent {
            HookAgent::Claude => Self::Claude,
            HookAgent::Codex => Self::Codex,
        }
    }
}

impl From<Agent> for HookAgent {
    fn from(agent: Agent) -> Self {
        match agent {
            Agent::Claude => Self::Claude,
            Agent::Codex => Self::Codex,
        }
    }
}

fn parse_duration_ms(text: &str) -> Result<u64, String> {
    [("m", 1), ("h", 60), ("d", 24 * 60)]
        .into_iter()
        .find_map(|(unit, minutes)| {
            let count: u64 = text.strip_suffix(unit)?.parse().ok()?;
            count.checked_mul(minutes * 60_000)
        })
        .filter(|&ms| ms > 0)
        .ok_or_else(|| "expected a whole number above zero with m, h or d, such as 2h".to_owned())
}

fn parse_days(text: &str) -> Result<u64, String> {
    text.strip_suffix('d')
        .and_then(|days| days.parse::<u64>().ok())
        .filter(|&days| days > 0)
        .ok_or_else(|| "expected a whole number of days above zero, such as 7d".to_owned())
}
