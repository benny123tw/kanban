# `kan` command reference

Agents use `kan` to keep the board up to date, and you can run it from any terminal. Run `kan` without a command to list tasks. Use `kan --help` for all commands or `kan <command> --help` for the options of one command.

Task and session commands accept `--json`. Help and version print plain text. [DESIGN §7.6](DESIGN.md#76-cli-contract--kanban-cli-binary-kan) has the exit codes and JSON shapes.

```
kan list [--all] [--archived]  tasks and their sessions (unassigned collapsed; --all expands; --archived lists archived tasks)
kan list --project <name>   only one project (or --repo <path> for one repository)
kan show <task>             details, agent recap, resume command, pull requests, activity
kan handoff <task>          text that a new agent session can continue the task from
kan new <title> [--here]    open a task (--here binds the current git branch; --project <name> puts it in a project)
kan claim <task>            current session claims a task
kan claim <issue>           claim the task of a Jira or Gitea issue, or create one from it
kan claim --new <title>     open a new task and claim it
kan link <issue>            link a task to an issue, in place of the one it had
kan unlink                  take the link away
kan release                 drop the claim
kan note <text>             add a note on the current task
kan block <reason>          mark the task blocked (notifies)
kan unblock / done          unblock / complete (done lists uncommitted files on stderr)
kan reopen <task>           reopen
kan intent / next <text>    replace a task's intent or next step, or --clear the edit (needs --task)
kan archive <task>          clear a done task from the board
kan unarchive <task>        return an archived task to Done
kan pin / unpin <task>      keep a task at the top of its state, or stop
kan snooze <task> --for 2h  keep a task from asking for you (30m, 2h, 3d)
kan unsnooze <task>         end the snooze
kan dismiss <session>...    hide unassigned sessions (--ended hides every ended one)
kan undismiss <session>...  return them to the unassigned list
kan project <command>       list, create, rename, delete, star, unstar, add-repo, or remove-repo
kan whoami                  which session, which task
kan hooks <command>         status, install, or uninstall of the agent hooks
kan instructions <command>  status, install, or uninstall of the agent instructions
kan doctor [--app <path>]   check hooks, installed tools, PATH, and logs
kan --version               print the CLI version (also -V or kan version)

Common flags: --json, --session <agent:id>, --task <task>
```

`kan` reads and writes the logs in the [data directory](install.md#data-directory).

## Continue a task in a new session

`kan handoff <task>` prints what the board recorded about a task: its issue, its pull requests, the goal, blockers, the last recap, notes, the next step, and the branch and worktree. Paste it as the first prompt of a new Claude Code or Codex session:

```
kan handoff KAN-42 | pbcopy
```

The command changes nothing and needs no current session. **Copy handoff** in the app copies the same text. Read it before you paste it into an agent that runs somewhere else, because it contains your prompts, notes, and local paths. [DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required) has the rules for the text.

## Link a task to a Jira or Gitea issue

A task can have one issue, and several tasks can share one. Kanban only reads issues, so the task and the issue keep their own statuses.

```
kan claim AUTH-123                  a Jira issue
kan claim acme/web#45               a Gitea issue
kan claim https://jira.example.com/browse/AUTH-123
kan link AUTH-123 --task KAN-42     link by hand, in place of the issue it had
kan unlink --task KAN-42
```

`KAN-42` always names a task of Kanban. For an issue of a Jira project named KAN, write `jira:KAN-42`.

`kan claim <issue>` claims the open task that has the issue. It asks no server for that, so it works offline. When no task has the issue, `kan` reads it, then creates a task with its title, links it, and claims it. The command fails and creates nothing when:

- the issue is not found, or the server does not answer
- several open tasks have the issue. `kan` lists them, and you claim one by its ID
- only done tasks have it. Run `kan reopen` on one, or open a new task with `kan claim --new "<title>"`

`kan show`, `kan list`, and `kan handoff` print the values that Kanban last read, with their age in `show` and `handoff`. They never ask the server.

The servers are in **Settings › Issues & Pull Requests** of the app, at most one Jira and one Gitea, and GitHub for pull requests. Their tokens are in your macOS keychain, where any program that runs as you can read them. [DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) has the rules.

An agent in a sandbox without network access gets “didn’t answer” for every new issue. `kan` uses the proxy that `HTTPS_PROXY` and the other usual variables name.

`kan` trusts the certificate that you trusted for the connection in the app. When the server shows another one, `kan` says “The certificate of jira.example.com changed, so Kanban sent it nothing. Review it in Settings › Issues & Pull Requests.”, and `kan show` says “last try …: the server’s certificate changed”.

## Follow a task's pull requests

A task has the pull requests of its branches on the connected Gitea server and on github.com, and any that you added in the app. Kanban only reads them, so the task and the pull request keep their own statuses.

`kan list` prints the one that most needs you, such as `pull request: acme/web#482 (2 checks failed) +1`. One that has not been read yet says `not read yet`. `kan show` prints each pull request with its title, statuses, and the age of the last read, then its address, state, branches, checks with the failed ones, reviews, and conflicts. When a later try failed, it keeps the last values and says what happened. A Gitea token that cannot read pull requests gets “This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.” A GitHub token that cannot read some of them or their checks gets “The GitHub token can’t read some pull requests or their checks. Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it.” `kan handoff` names each pull request with its title, statuses, the age of the read, its address, and each failed check with its address.

`kan show`, `kan list`, and `kan handoff` print the values that Kanban last saved. They never ask the server. The app reads the pull requests while it is open. [DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) has the rules.

## Warnings about parallel work

A task warns when two sessions have a turn open in one worktree, when the folder of one of its sessions left a branch other than `main` while the session was on, and when it was marked done with changes that are not committed. `kan list` prints the newest on a line of its own, `⚠ Codex on KAN-36 is also working in /src/acme/ui +1`. `kan show` prints each with its age, and the handoff names them, so the next agent knows. `kan list --json` and `kan show --json` have them as `warnings`.

`kan done` marks the task done at once. When a worktree that the task's sessions used still has changes on the same branch, `kan` lists them on stderr, so that the agent sees them and can commit. The exit code stays 0:

```
$ kan done
KAN-31 marked done
kan: KAN-31 was marked done with 3 uncommitted files in /src/acme/api on feat/audit-paging:
  M src/audit/list.rs
  ? docs/audit-paging.md
  D src/audit/old.rs
```

`M` is changed, `?` new, and `D` deleted. A folder where Git doesn't answer in time is named as not checked. The task warns until the folder is clean, on another branch or gone, gets a commit, or a turn starts there. Changes left on `main` are listed but not watched afterwards. [DESIGN §5.10](DESIGN.md#510-parallel-work-warnings--m7-step-1-warningsrs) has the rules.

## Clear finished tasks

Archive one task with `kan archive <task>`, or every done task with `kan archive --all-done`. `kan archive --done-before 7d` archives the tasks finished more than 7 days ago. It skips a done task that one of its pull requests still holds while that pull request's host is connected, for 30 days at most. A pull request that was open when last read holds its task until that read is 30 days old. One that has never been read holds it for 30 days after the task was done. One that the server no longer finds holds nothing. When no pull request holds the task, the days count from the last merge or close, or from the last read of one still open, if that came later. The command asks no server. When it cannot read `issue-servers.json` or the board, it archives nothing and says so. Archiving a task by hand, or with `--all-done`, still works while a pull request is open. The app runs the same archive as `--done-before` at launch and once a day, using the number of days in **Settings › General**, 7 by default.

Find archived tasks with `kan list --archived` and restore them to Done with `kan unarchive <task>`.

## Pin or snooze a task

`kan pin <task>` keeps an unfinished task at the top of its state, on the board and in `kan list`. `kan snooze <task> --for 2h` keeps a task that waits for you from asking until then. It sends no notification, and the menu bar does not count it. At that time the task asks for you again, and the app shows one reminder.

`kan unpin` and `kan unsnooze` take it back, and `kan done` clears both. An agent cannot pin or snooze: the commands refuse in a shell that has an agent's session ID.

The app schedules the reminder, so set the snooze while Kanban runs. One that ends before Kanban starts again shows only under **Needs you** and **Catch Up**.

## Group repositories into projects

A project is a named group of repositories, such as the web app, the API, and the docs of one product. `kan project create Acme` makes one, and `kan project add-repo Acme ~/src/web` adds the repository of a folder. Any folder or file in the repository or in one of its worktrees names it, and so does its `.git`. A repository is in one project at most, so adding it to another moves it, and `kan` says so.

`kan project` lists the projects with their repositories, then the repositories that are in no project: every one that a session ran in, or that a task names. `kan project star Acme` puts a project in the app's sidebar.

`kan list --project Acme` shows only what the app shows for the project: tasks worked on in its repositories, and unassigned sessions that ran in them. `kan list --repo .` does the same for the repository you are in. A task that has no repository yet shows in every project, unless you created it with `kan new --project Acme`. It then stays in that project until a session claims it in a repository of another project. `kan new --here --project Acme` fails when the branch's repository is in another project, because the task would belong to that one. [DESIGN §5.7](DESIGN.md#57-projects-and-the-boards-scope--m4-projectsrs) has the whole rule.

## Hide sessions you do not want to track

Use `kan dismiss <session>`, or `kan dismiss --ended` for every unassigned session that has ended. Dismissing deletes nothing, and a dismissed session stays hidden when it becomes active again.

Find dismissed sessions with `kan list --all` and bring them back with `kan undismiss <session>`. Claiming a dismissed session also brings it back.

## Connect the agent hooks

`kan hooks` records whether each Claude Code and Codex session is working, idle, or waiting for you. The [install guide](install.md#build-from-source) covers what it writes and where.

```
kan hooks status
kan hooks install [--agent <AGENT>...] [--dry-run]
kan hooks uninstall (--agent <AGENT>... | --all)
```

`<AGENT>` is `claude` or `codex`. Repeat `--agent` to name both.

| State | Meaning |
|---|---|
| `not_found` | The agent has no config directory |
| `not_connected` | No event has a working Kanban hook: they are missing, or every one needs repair |
| `partial` | Some of Kanban's hooks are there, and others are missing or need repair |
| `connected` | Kanban's hooks are there |
| `invalid` | The config cannot be read or parsed |

- Without `--agent`, `install` asks which detected agents to install when stdin and stdout are a terminal and `--json` is not set. Otherwise it prints status and usage and changes nothing.
- `--dry-run` shows what would change and writes nothing.
- `uninstall` requires exactly one of `--agent` or `--all`. `--agent` edits the config that `CLAUDE_CONFIG_DIR` or `CODEX_HOME` names. `--all` removes Kanban's hooks from every Claude Code and Codex config that has them, and Kanban's instructions from every file where it added them.
- An agent whose config directory does not exist reports `not_found` and is never written. A config that cannot be parsed reports `invalid` and is left untouched.

A command that fails for one agent still handles the others, and exits 1. The exception is `uninstall --all`, which changes nothing if it cannot check every file.

## Tell agents how to use the board

`kan instructions` manages a short text that tells Claude Code and Codex when to claim, block, and finish a task. The [install guide](install.md#agent-instructions) covers what it writes and where.

```
kan instructions status
kan instructions install --agent <AGENT>... [--dry-run] [--adopt]
kan instructions uninstall (--agent <AGENT>... | --all)
```

`<AGENT>` is `claude` or `codex`. Repeat `--agent` to name both.

| State | Meaning | What `install` does |
|---|---|---|
| `not_found` | The agent has no config directory | Fails. It never creates the directory |
| `not_added` | The text is not there | Adds it |
| `added` | Kanban's text is there | Nothing |
| `update_available` | Kanban's text is there, but this `kan` has a newer one | Replaces it |
| `edited` | Kanban added the text and you changed it | Fails and keeps your version |
| `conflict` | Kanban has no record of adding the text, or cannot tell which file or text is its own | Fails and says why |
| `invalid` | The file or Kanban's record cannot be read | Fails |

- `--dry-run` prints the diff, the backup path, and any warnings. It changes nothing.
- `--adopt` takes over text that equals Kanban's current text but has no matching record, such as a `rules/kanban.md` that you saved yourself. One final line break more or less in that file does not matter. The file stays as it is.
- `uninstall --agent` uses the config directory that `CLAUDE_CONFIG_DIR` or `CODEX_HOME` names. `uninstall --all` covers every file that Kanban has a record of.
- `uninstall` keeps text that you changed and prints its path. Kanban then no longer tracks it.

A command that fails for one agent still handles the others, and exits 1.

## How `kan` finds the current session

`kan` uses the first of these that applies:

1. `--session`.
2. `KANBAN_SESSION`. This is an override that only you set. The hook does not export it.
3. The agent's own variable: `CLAUDE_CODE_SESSION_ID` for Claude Code, `CODEX_SESSION_ID` for Codex. Both agents set it in the shell they run commands in, as [M0](m0/README.md#results) verified. If both variables are set, because one agent started inside the other's shell, `kan` refuses to guess and asks for `--session`.
4. The only active session in the worktree of the current directory. If there is none or more than one, `kan` stops with an error and lists the candidates.

`kan whoami` says which source it used. With `--json`, that is the `via` field.

## How a session gets its task

1. The task that the session claimed.
2. Otherwise, an unfinished task bound to the session's repository and branch. Claiming a task on a branch binds that branch, and so does `kan new --here`. Assigning a session in the app binds its branch only when you choose **Include All**. `main` is the only default branch, and it is never bound. A session that has ended, or has gone stale, and has no branch on record gets no task this way.
3. Otherwise, the session is unassigned. **Unassigned sessions never notify.**

## After `/clear`

Claude Code's `/clear` starts a new session ID. The new session inherits the old session's claim, as it was at the handoff, when exactly one eligible end precedes the start by at most 60 seconds. For events in the same millisecond, the end must appear first in the log. If two starts in that millisecond qualify for the same end, both stay unmatched, and you can run `kan claim` again.

The hook records the worktree at both boundaries, so deleting a subdirectory later preserves the handoff. When either worktree is unavailable, as in older logs, the recorded directories must match.

Releasing, reclaiming, or resuming the old session later leaves the inherited claim in place. The new session's own `claim` or `release` takes precedence.

[DESIGN §5.5](DESIGN.md#55-session--task-assignment--boardrs) has every assignment and handoff rule.

## Example

This is the output of a real run. The hook was fed a few synthetic events: a Claude and a Codex session in a `feature/login` worktree, and a Claude session in another folder.

```
$ kan new Fix login page redirect
created KAN-1: Fix login page redirect

$ cd ../app-login && kan whoami
session: claude:7f3a9c2e-demo (resolved via cwd)
task: (none, unassigned)

$ kan claim KAN-1
claude:7f3a9c2e-demo claimed KAN-1
(future sessions on branch feature/login will be assigned to KAN-1 automatically)

$ kan note redirect lives in the auth middleware, not the frontend
KAN-1 noted

# (the Codex session on the same branch received a PermissionRequest)
$ kan list
KAN-1   ⏳ needs you  Fix login page redirect  · just now
        └ codex  needs you  feature/login        Help write e2e tests  · just now
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude working    feature/login        Fix the login page redirect bug  · just now
▸ unassigned: 1 session(s) (1 still open; --all to expand)

$ kan block --session claude:7f3a9c2e-demo need the staging API key
KAN-1 marked blocked

$ kan list --json     # notifications only include task_blocked and the Codex needs_input; the unassigned session is not listed

$ kan done --task KAN-1
KAN-1 marked done
```
