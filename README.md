# kanban (`kan`) — M0 kit + M1 core and CLI

An agent-first task tracker for one person, whose purpose is to retain activity and context across Claude Code and Codex work. **Agents write** through the `kan` CLI (`claim`, `note`, `block`, `done`); **you read** through a macOS menu-bar + window desktop app (board, per-task timeline, "needs you", unassigned list, resume-context view; planned for M2, not built yet). Formerly "AgentBoard". Design: `docs/DESIGN.md`.

> Status: built and tested on a Linux box against **synthetic data** only. **Not built on macOS, and never wired to a real Claude Code or Codex session.** Start with `m0/`.

## Contents

| Path | What it is |
|---|---|
| `crates/kanban-core` | Core library: event schema v1, log reader / tailer, session state machine, task layer (`tasks.jsonl`), assignment, notification rules. No UI; UniFFI not added yet |
| `crates/kanban-hook` | Hook shim (`kanban-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `KANBAN_INTERNAL` guard against recursion |
| `crates/kanban-cli` | `kan` CLI |
| `m0/` | M0: shell shim + the checklist to run on your Mac (**read `m0/README.md` first**) |

## Build and test

Needs Rust 1.85+ and `git`.

```sh
cargo build --release          # produces target/release/kan and kanban-hook
cargo test
cargo clippy --all-targets     # should be clean
```

Tests always set `KANBAN_HOME` to a temp directory. They never touch real data dirs, `~/.claude`, or `~/.codex`.

## Data directory

- `KANBAN_HOME` wins if set.
- macOS: `~/Library/Application Support/kanban/` (⚠️ not run on macOS).
- Linux: `$XDG_DATA_HOME/kanban/`, or `~/.local/share/kanban/` if unset.

Inside: `events.jsonl` (written by the hook) and `tasks.jsonl` (written by the CLI). Both are append-only; you can `tail -f` them.

## Installing the hook (after M0, and only you do this)

```sh
mkdir -p ~/.kanban/bin
cp target/release/kanban-hook target/release/kan ~/.kanban/bin/
```

Config snippets are in DESIGN §4.4 (Claude) and §4.5 (Codex — remember to trust them in `/hooks`). Put `~/.kanban/bin` on PATH so agents can find the CLI, and add the §6 convention to `CLAUDE.md` / `AGENTS.md`.

## CLI

```
kan list [--all]            tasks and their sessions (unassigned collapsed; --all expands)
kan show <task>             details, resume command, activity
kan new <title> [--here]    open a task (--here binds the current git branch)
kan claim <task>            current session claims a task
kan claim --new <title>     open a new task and claim it
kan release                 drop the claim
kan note <text>             add a note on the current task
kan block <reason>          mark the task blocked (notifies)
kan unblock / done          unblock / complete
kan reopen <task>           reopen
kan whoami                  which session, which task

Common flags: --json, --session <agent:id>, --task <task>
```

"Which session am I" is resolved in this order: `--session` → `KANBAN_SESSION` (Claude: the shim sets this via `CLAUDE_ENV_FILE`, ⚠️ unverified) → the only active session in the cwd worktree. If none or more than one, the CLI errors and lists candidates.

Assignment: explicit claim → the session's (repo, branch) matches a task binding (`main` is the only default branch and is never bound) → unassigned. **Unassigned sessions never notify.**

## Example (output from a real run on the box)

The release shim was fed a few synthetic events: a Claude and a Codex session in a `feature/login` worktree, plus a Claude session in `/tmp`.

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
KAN-1    ⏳ needs you  Fix login page redirect  · just now
        └ codex  needs you  feature/login        Help write e2e tests  · just now
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude working    feature/login        Fix the login page redirect bug  · just now
▸ unassigned: 1 session(s) (1 still open; --all to expand)

$ kan block --session claude:7f3a9c2e-demo need the staging API key
KAN-1 marked blocked

$ kan list --json     # notifications only include task_blocked and the Codex needs_input; the unassigned /tmp session is not listed

$ kan done --task KAN-1
KAN-1 marked done
```

## Known limits

- File watching is a polling `Tailer` only; FSEvents / `notify` waits for M2.
- Log rotation is not implemented (the reader already accepts `events.1.jsonl`).
- No `doctor`, UniFFI, or SwiftUI yet.
- Real hook behaviour, the Claude transcript format, `CLAUDE_ENV_FILE`, and the Codex trust flow all have to be confirmed on a Mac during M0.
