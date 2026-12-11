# kanban (`kan`)

An agent-first task tracker that retains activity and context across Claude Code and Codex work. Agents write through the `kan` CLI (`claim`, `note`, `block`, `done`). The macOS app reads the same logs and currently shows a summary of tasks and unassigned sessions. Formerly "AgentBoard".

> M0 recorded real Claude Code and Codex CLI hook events on macOS with a shell shim. The Rust implementation is tested against synthetic fixtures. See the [M0 results](docs/m0/README.md#results) and the [M2 plan](docs/m2-plan.md).

## Contents

| Path | What it is |
|---|---|
| `crates/kanban-core` | Core library: event schema v1, log reader / tailer, session state machine, task layer (`tasks.jsonl`), assignment, notification rules |
| `crates/kanban-hook` | Hook shim (`kanban-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `KANBAN_INTERNAL` guard against recursion |
| `crates/kanban-cli` | `kan` CLI |
| `crates/kanban-ffi` | UniFFI adapter for board snapshots and task creation from an unassigned session |
| `crates/uniffi-bindgen` | Build-time Swift binding generator |
| `swift/` | Swift package, fixture tests, and signed macOS app build |
| [`docs/`](docs/README.md) | Product design, milestone plans, and the M0 hook validation kit |

## Build and test

The core, CLI, hook, and FFI crates support Rust 1.85. The Swift binding generator requires Rust 1.88. Use the toolchain pinned in `rust-toolchain.toml` for workspace builds. Tests require `git`.

```sh
cargo build --locked --release -p kanban-cli -p kanban-hook
```

Run the CI checks locally from the workspace root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests always set `KANBAN_HOME` to a temp directory. They never touch real data dirs, `~/.claude`, or `~/.codex`.

### macOS app

Build on Apple silicon with macOS 26, full Xcode, and Swift 6.3 or later. Use the Makefile to generate bindings and select the Rust archive for the Swift build configuration. Direct SwiftPM builds require generated bindings and a matching `KANBAN_RUST_PROFILE` (`debug` or `release`). The manifest defaults to the debug Rust archive.

```sh
make -C swift build test
make -C swift smoke
```

There are two app bundles, both ad-hoc signed:

- `make -C swift app` builds **Kanban Dev** (`swift/.build/Kanban Dev.app`, bundle ID `io.github.benny123tw.kanban.dev`) for development. It keeps its board, tools, and hooks in `~/Library/Application Support/kanban-dev`. It ignores `KANBAN_HOME` and `KANBAN_SETUP_HOME` and refuses a `--data-dir` inside the real data directory. Setup fails rather than write through a link that leads outside that folder. It never posts notifications, so it can run next to the installed app.
- `make -C swift release` builds **Kanban** (`swift/.build/Kanban.app`) with the permanent bundle ID. It uses the real data directory, tools, and hooks.
- `make -C swift dmg` builds Kanban and packages it, without signing it again, as `swift/.build/Kanban-<version>.dmg` with a link to `/Applications`.

The app takes its version from `version` in the workspace `Cargo.toml`, the same one `kan version` prints, and its build number from `KANBAN_BUILD_NUMBER` (default `0`). The smoke check builds both and the DMG, verifies each bundle and the version, and reads test logs through the `--snapshot` command. It also mounts the DMG and runs the same checks on the app inside it.

`make -C swift run` opens Kanban Dev. Quit any running Kanban Dev before launching it with the sample logs.

```sh
make -C swift run DATA_DIR="$(pwd)/swift/Tests/KanbanBindingsTests/Fixtures"
```

Opening the app, or choosing **Open Board** (⌘O) from its menu bar icon, shows the board window and puts Kanban in the Dock and Cmd-Tab. Closing the window removes those entries and leaves the menu bar item, which shows what needs you. The board, open task detail, and menu bar follow changes to the logs automatically. **Refresh** (⌘R) requests an immediate reread. The [M2 app UI specification](docs/m2-app-ui.md) describes every view.

Omit `DATA_DIR` for a normal launch. An explicit `DATA_DIR` must point to an existing directory. To print a one-shot summary from the executable with a data directory from your shell, run `KANBAN_HOME=/absolute/path swift/.build/Kanban.app/Contents/MacOS/Kanban --snapshot`.

## Data directory

- `KANBAN_HOME` wins if set.
- macOS: `~/Library/Application Support/kanban/`.
- Linux: `$XDG_DATA_HOME/kanban/`, or `~/.local/share/kanban/` if unset.

Inside: `events.jsonl` (written by the hook) and `tasks.jsonl` (written by the CLI). Both are append-only; you can `tail -f` them.

## Installing the hook (after M0, and only you do this)

```sh
mkdir -p ~/.kanban/bin
cp target/release/kanban-hook target/release/kan ~/.kanban/bin/
kan hooks status
kan hooks install --agent claude --agent codex --dry-run   # show what would change
kan hooks install --agent claude --agent codex
kan doctor                                                 # check hooks, tools, PATH, and logs
```

`kan hooks install` writes only the agents you name. It backs up each config first (`~/.claude/settings.json`, `~/.codex/hooks.json`), merges the [Claude Code](docs/DESIGN.md#44-claude-code-config-claudesettingsjson-for-m1) or [Codex](docs/DESIGN.md#45-codex-config-codexhooksjson-for-m1) handlers next to your existing hooks, and leaves a file it cannot parse untouched. For Codex, review and trust the hooks in `/hooks`. `kan hooks uninstall --agent <agent>` removes only Kanban's handlers. Put `~/.kanban/bin` on PATH so agents can find the CLI, and add the [agent convention](docs/DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have) to `CLAUDE.md` / `AGENTS.md`.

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

- The app rotates `events.jsonl` at 10 MB and keeps one previous file, `events.1.jsonl`, so older sessions drop off the board. `kan` never rotates; `kan doctor` warns when the log has grown past 20 MB without the app.
- See the [M0 findings and open checks](docs/m0/README.md#remaining-checks) for desktop agent hook compatibility and other checks still open.
