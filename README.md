# AgentBoard (M0 + first M1 slice)

An agent-first task board: it tracks Claude Code and Codex sessions and hangs them under tasks. Agents report via the `agentboard` CLI (`claim`, `note`, `block`, `done`); you open tasks and look at the board. Design: `docs/DESIGN.md`.

> Status: built and tested on a Linux box against **synthetic data** only. **Not built on macOS, and never wired to a real Claude Code or Codex session.** Start with `m0/`.

## Contents

| Path | What it is |
|---|---|
| `crates/agentboard-core` | Core library: event schema v1, log reader / tailer, session state machine, task layer (`tasks.jsonl`), assignment, notification rules. No UI; UniFFI not added yet |
| `crates/agentboard-hook` | Hook shim (`agentboard-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `AGENTBOARD_INTERNAL` guard against recursion |
| `crates/agentboard-cli` | `agentboard` CLI |
| `m0/` | M0: shell shim + the checklist to run on your Mac (**read `m0/README.md` first**) |

## Build and test

Needs Rust 1.85+ and `git`.

```sh
cargo build --release          # produces target/release/agentboard and agentboard-hook
cargo test                     # 47 tests (core 30, hook 12, CLI 5)
cargo clippy --all-targets     # should be clean
```

Tests always set `AGENTBOARD_HOME` to a temp directory. They never touch real data dirs, `~/.claude`, or `~/.codex`.

## Data directory

- `AGENTBOARD_HOME` wins if set.
- macOS: `~/Library/Application Support/AgentBoard/` (⚠️ not run on macOS).
- Linux: `$XDG_DATA_HOME/agentboard/`, or `~/.local/share/agentboard/` if unset.

Inside: `events.jsonl` (written by the hook) and `tasks.jsonl` (written by the CLI). Both are append-only; you can `tail -f` them.

## Installing the hook (after M0, and only you do this)

```sh
mkdir -p ~/.agentboard/bin
cp target/release/agentboard-hook target/release/agentboard ~/.agentboard/bin/
```

Config snippets are in DESIGN §4.4 (Claude) and §4.5 (Codex — remember to trust them in `/hooks`). Put `~/.agentboard/bin` on PATH so agents can find the CLI, and add the §6 convention to `CLAUDE.md` / `AGENTS.md`.

## CLI

```
agentboard list [--all]            tasks and their sessions (unassigned collapsed; --all expands)
agentboard show <task>             details, resume command, activity
agentboard new <title> [--here]    open a task (--here binds the current git branch)
agentboard claim <task>            current session claims a task
agentboard claim --new <title>     open a new task and claim it
agentboard release                 drop the claim
agentboard note <text>             add a note on the current task
agentboard block <reason>          mark the task blocked (notifies)
agentboard unblock / done          unblock / complete
agentboard reopen <task>           reopen
agentboard whoami                  which session, which task

Common flags: --json, --session <agent:id>, --task <task>
```

"Which session am I" is resolved in this order: `--session` → `AGENTBOARD_SESSION` (Claude: the shim sets this via `CLAUDE_ENV_FILE`, ⚠️ unverified) → the only active session in the cwd worktree. If none or more than one, the CLI errors and lists candidates.

Assignment: explicit claim → the session's (repo, branch) matches a task binding (main / master / develop / dev / trunk are not bound) → unassigned. **Unassigned sessions never notify.**

## Example (output from a real run on the box)

The release shim was fed a few synthetic events: a Claude and a Codex session in a `feature/login` worktree, plus a Claude session in `/tmp`.

```
$ agentboard new Fix login page redirect
created AB-1: Fix login page redirect

$ cd ../app-login && agentboard whoami
session: claude:7f3a9c2e-demo (resolved via cwd)
task: (none, unassigned)

$ agentboard claim AB-1
claude:7f3a9c2e-demo claimed AB-1
(future sessions on branch feature/login will be assigned to AB-1 automatically)

$ agentboard note redirect lives in the auth middleware, not the frontend
AB-1 noted

# (the Codex session on the same branch received a PermissionRequest)
$ agentboard list
AB-1    ⏳ needs you  Fix login page redirect  · just now
        └ codex  needs you  feature/login        Help write e2e tests  · just now
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude working    feature/login        Fix the login page redirect bug  · just now
▸ unassigned: 1 session(s) (1 still open; --all to expand)

$ agentboard block --session claude:7f3a9c2e-demo need the staging API key
AB-1 marked blocked

$ agentboard list --json     # notifications only include task_blocked and the Codex needs_input; the unassigned /tmp session is not listed

$ agentboard done --task AB-1
AB-1 marked done
```

## Known limits

- File watching is a polling `Tailer` only; FSEvents / `notify` waits for M2.
- Log rotation is not implemented (the reader already accepts `events.1.jsonl`).
- No `doctor`, UniFFI, or SwiftUI yet.
- Real hook behaviour, the Claude transcript format, `CLAUDE_ENV_FILE`, and the Codex trust flow all have to be confirmed on a Mac during M0.
