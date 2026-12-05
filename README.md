# kanban (`kan`) — M0 kit + M1 core and CLI

An agent-first task tracker for one person, whose purpose is to retain activity and context across Claude Code and Codex work. **Agents write** through the `kan` CLI (`claim`, `note`, `block`, `done`); **you read** through a macOS menu-bar + window desktop app (board, per-task timeline, "needs you", unassigned list, resume-context view; planned for M2, not built yet). Formerly "AgentBoard". Design: `docs/DESIGN.md`.

> Status: the Rust binaries are built and tested on a Linux box against synthetic data shaped like the **real hook events observed in M0** (Claude Code 2.1.335, codex-cli 0.173.0, macOS 26.5.1). The Rust shim and CLI have **not been built on macOS or installed into a real agent** yet; the M0 shell shim in `m0/` is what ran on the Mac.

## Contents

| Path | What it is |
|---|---|
| `crates/kanban-core` | Core library: event schema v1, log reader / tailer, session state machine, task layer (`tasks.jsonl`), assignment, notification rules |
| `crates/kanban-hook` | Hook shim (`kanban-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `KANBAN_INTERNAL` guard against recursion |
| `crates/kanban-cli` | `kan` CLI |
| `crates/kanban-ffi` | Read-only UniFFI adapter that exports typed board snapshots for the M2 app |
| `m0/` | M0: shell shim + the checklist to run on your Mac (**read `m0/README.md` first**) |

## Build and test

The workspace declares Rust 1.85 as its minimum. Rustup installs the toolchain pinned in `rust-toolchain.toml`. Tests require `git`.

```sh
cargo build --release          # produces target/release/kan and kanban-hook
```

Run the CI checks locally from the workspace root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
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

Run `kan` without a command to list tasks. Use `kan --help` for all commands or
`kan <command> --help` for the options of a specific command.
Task and session commands accept `--json`. Help and version print plain text.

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
kan --version               print the CLI version (also -V or kan version)

Common flags: --json, --session <agent:id>, --task <task>
```

"Which session am I" is resolved in this order: `--session` → `KANBAN_SESSION` → the agent's own variable (`CLAUDE_CODE_SESSION_ID` for Claude Code, `CODEX_SESSION_ID` for Codex; both set by the agents in the shell they run commands in, ✅ verified in M0) → the only active session in the cwd worktree. If none or more than one, the CLI errors and lists candidates. `kan whoami` says which source was used (the `via` field with `--json`). `KANBAN_SESSION` is only an override you set yourself; the hook shim no longer exports it. If **both** agent variables are set (one agent started inside the other's shell), the CLI refuses to guess and asks for `--session`.

A Claude `/clear` starts a new session ID. It inherits the old session's claim at the time of the handoff when a single eligible end precedes the start by at most 60 seconds. For events in the same millisecond, the end must appear first in the log. If two starts in that millisecond qualify for the same end, both stay unmatched and you can `kan claim` again.

The hook records the worktree at both boundaries, so deleting a subdirectory later preserves the handoff. When either worktree is unavailable, including in older logs, the recorded directories must match. Releasing, reclaiming, or resuming the old session later leaves the inherited claim in place. The new session's own `claim` or `release` takes precedence.

Assignment: explicit claim → the session's (repo, branch) matches a task binding (`main` is the only default branch and is never bound) → unassigned. **Unassigned sessions never notify.**

## Permission requests

- A denied or dismissed Claude permission dialog resolves to `idle` through the transcript check after a few seconds. The next prompt clears old tool matches so a denied call can't capture a later approval, even if that request arrives before its `PreToolUse` hook.
- Codex approval requests use the turn ID. A request from a resumed turn opens `needs_input` even if it arrives before the prompt or session start. Requests for finished turns are ignored.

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
- The UniFFI adapter reads snapshots on demand. Swift bindings and the macOS app are planned for M2.
- No `doctor` yet.
- M0 was run on a Mac with real Claude Code and Codex CLI sessions (results: `docs/DESIGN.md` §14). Still unverified: the Claude and Codex **desktop apps** reading the same hook config, Esc during a running Claude tool, Ctrl-D / Ctrl-C exits, and macOS builds of the Rust binaries.
