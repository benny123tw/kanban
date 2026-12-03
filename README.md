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

Human-facing CLI text is still Traditional Chinese for now (including errors and `list` labels).

## Example (output from a real run on the box)

The release shim was fed a few synthetic events: a Claude and a Codex session in a `feature/login` worktree, plus a Claude session in `/tmp`.

```
$ agentboard new 登入頁 redirect 修正
已建立 AB-1：登入頁 redirect 修正

$ cd ../app-login && agentboard whoami
session：claude:7f3a9c2e-demo（由 cwd 判斷）
任務：（無，未指派）

$ agentboard claim AB-1
claude:7f3a9c2e-demo 已認領 AB-1
（branch feature/login 上之後的 session 會自動歸到 AB-1）

$ agentboard note redirect 在 auth middleware，不是前端
AB-1 已加註記

# (the Codex session on the same branch received a PermissionRequest)
$ agentboard list
AB-1    ⏳ 等你       登入頁 redirect 修正  · 剛剛
        └ codex  等你     feature/login        幫忙寫 e2e 測試  · 剛剛
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude 進行中    feature/login        修好登入頁的 redirect bug  · 剛剛
▸ 未指派：1 個 session（1 個還開著；--all 展開）

$ agentboard block --session claude:7f3a9c2e-demo 需要 staging 的 API key
AB-1 已標記卡住

$ agentboard list --json     # notifications only include task_blocked and the Codex needs_input; the unassigned /tmp session is not listed

$ agentboard done --task AB-1
AB-1 已完成
```

## Known limits

- File watching is a polling `Tailer` only; FSEvents / `notify` waits for M2.
- Log rotation is not implemented (the reader already accepts `events.1.jsonl`).
- No `doctor`, UniFFI, or SwiftUI yet.
- Real hook behaviour, the Claude transcript format, `CLAUDE_ENV_FILE`, and the Codex trust flow all have to be confirmed on a Mac during M0.
