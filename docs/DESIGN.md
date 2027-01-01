# kanban design document

> **kanban (CLI: `kan`)** is an agent-first task tracker for one person (Benny), whose purpose is to **retain activity and context** across Claude Code and Codex work.
> **Agents write** through a small CLI (`kan claim / note / block / done`); **a human reads** through a native macOS menu-bar + window app (board, per-task timeline, "needs you", unassigned list, resume-context view).
> Rust core (`kanban-core`) + a thin SwiftUI shell, joined with UniFFI. Read-only Jira and Gitea issues, and pull requests from Gitea and github.com, are in.
> First draft: 2026-12-02 (as "AgentBoard"). Revised 2026-12-03 (task layer, CLI). **Rebranded and repositioned 2026-12-03 (v3: kanban).** Author: Boba (for Benny).

## 0. How to read this document

Marker legend:

- ✅ **Verified:** checked against official documentation or source (§12), or observed in real Claude Code and Codex CLI sessions where marked [**M0**](m0/README.md#results).
- 🧪 **Tested on the box:** Ran on the Linux box against **synthetic data** (`cargo test`, manual runs). **Not** a real agent, and not macOS.
- ⚠️ **Unverified:** Not tested, or I only saw search snippets. Confirm before building on it.
- 💡 **Opinion:** My design judgment; you can overrule it.

The initial review covered the Claude Code and Codex hooks documentation and the UniFFI documentation. M0 later tested real CLI sessions with a shell shim. See the [M2 plan](m2-plan.md) for implementation details and acceptance criteria for the desktop app.

### 0.1 What changed in v3 (2026-12-03, kanban)

1. **New name and positioning.** The project is now **kanban** (repo `benny123tw/kanban`, CLI command `kan`). It was "AgentBoard" (§1.2 has the full rename table).
2. **Two first-class surfaces.** The `kan` CLI is the **write interface** (agents call it); the macOS desktop app is the **read / triage surface** (you look at it). The desktop app is a product, not a late add-on (§9.0 lists the views it must have).
3. **Single user, activity log.** Built for Benny's own work. The point is not team coordination; it is that nothing you did with an agent gets forgotten (§1).
4. **Resolved decisions** from Benny are recorded in §13 (stale accepted, `--session` for several Codex sessions in one worktree, only `main` is the default branch, macOS 26.5.1, Claude Code + Codex including both desktop apps, self-hosted Jira / Gitea).
5. **Milestones re-cut** around the desktop app (§10): M0 hook validation on the Mac, M1 core + CLI (done on the box), M2 UniFFI + desktop app.
6. **The Rust workspace was renamed** to `kanban-core`, `kanban-hook`, and `kanban-cli`.
7. **M0 ran on a real Mac on 2026-12-03.** The [findings](m0/README.md#results) informed session resolution (§7.6), the `needs_input` transcript check (§5.3), `/clear` claim continuity (§5.5), session creation and non-final stops (§5.1 and §5.3), and the decision to ignore `idle_prompt` (§5.3).

---

## 1. Product vision and goals

**One sentence:** agents record what they are doing and what they learned through the `kan` CLI; the kanban desktop app lets you open a task later and see exactly where things stand and how to pick it back up.

- **Single user.** One person, one Mac, one data directory. No accounts, no sync, no server, no multi-user permissions.
- **Purpose: retain activity and context.** Sessions end, terminals close, you switch projects. The task, its notes, its blocks and the sessions that worked on it stay, as an append-only log you can read months later.
- **Two surfaces:**
  - **`kan` CLI (write).** Used by agents (Claude Code, Codex) and, from a terminal, by you. Short, predictable commands with `--json` (§7.6).
  - **Desktop app (read / triage).** A macOS menu-bar extra plus a window (SwiftUI over `kanban-core` through UniFFI). Its required views are in §9.0.

### 1.1 Goals

1. **Answer "what was I in the middle of."** Every unfinished **task** at a glance: which sessions sit under it, what you were doing (intent), the last note, the next step, the branch / worktree, and how to resume.
2. **Answer "who is waiting on me."** Distinguish "the agent is stuck on a permission or a question" (`needs_input`), "the agent said it is blocked" (`block`), and "the agent finished a turn and is waiting" (`idle`).
3. **Keep a timeline per task.** Notes, blocks, claims and the sessions that touched the task, in time order, kept after the sessions are gone.
4. **Notify, but only for what matters.** Only a session that belongs to an unfinished task entering `needs_input`, or a task being `block`ed. Casual sessions stay quiet.
5. **Agent-first writes.** Agents claim tasks, write notes, declare blocked or done. You mostly open tasks and read the board.
6. **Small and native.** Menu-bar extra plus one window, near-zero CPU when idle, small binaries (Rust + SwiftUI; measured sizes in §5.8).

**Non-goals (v1):**

- Do not start or drive the agent.
- Do not change the agent's data (hooks are read-only; the shim no longer writes Claude's `CLAUDE_ENV_FILE`, see §4.1).
- No usage or cost tracking.
- No multi-user, sync, server or web UI.
- Do not write back to Jira / Gitea (M5 is a read-only mapping).
- Do not support Cursor, Grok Build, or any other agent (Appendix A).

💡 **How this differs from Pitwall:** Pitwall infers state by parsing each app's internal files, and only for the desktop apps. This design uses **hook events as the source of truth for session state**, plus **task records the agent writes through the CLI**, so CLI agents are visible too, `needs_input` is an explicit signal, and we get tasks, intent, next step and notes.

### 1.2 The name change (AgentBoard → kanban)

| Thing | Before | After |
|---|---|---|
| Product / repo | AgentBoard (working title) | **kanban** (`github.com/benny123tw/kanban`) |
| CLI binary | `agentboard` | **`kan`** |
| Hook binary | `agentboard-hook` | **`kanban-hook`** |
| Crates | `agentboard-core` / `-hook` / `-cli` | **`kanban-core` / `kanban-hook` / `kanban-cli`** (Rust lib name `kanban_core`) |
| Entry-point type | `AgentBoard` | **`Kanban`** |
| Env vars | `AGENTBOARD_HOME` `_SESSION` `_INTERNAL` `_NO_TEXT` `_HOOK_WATCHDOG_MS` | **`KANBAN_HOME` `KANBAN_SESSION` `KANBAN_INTERNAL` `KANBAN_NO_TEXT` `KANBAN_HOOK_WATCHDOG_MS`** |
| Data dir (macOS) | `~/Library/Application Support/AgentBoard` | **`~/Library/Application Support/kanban`** |
| Data dir (Linux) | `$XDG_DATA_HOME/agentboard` | **`$XDG_DATA_HOME/kanban`** (or `~/.local/share/kanban`) |
| Install dir for binaries | `~/.agentboard/bin` | **`~/.kanban/bin`** |
| Task ids | `AB-n` | **`KAN-n`** (prefix is the single constant `TASK_ID_PREFIX` in `task.rs`) |
| M0 shim | `agentboard-m0-shim.sh` | **`kanban-m0-shim.sh`** (reads `KANBAN_HOME`, `KANBAN_INTERNAL`) |

- Existing data is **not migrated**: nothing real was ever recorded under the old names (synthetic data only), so the rename is a clean break.
- The CLI uses English for help, status labels, and errors.
- ⚠️ The macOS data dir is lower-case `kanban`, which is different from the `Kanban.app` bundle name. 💡 Both are my picks; easy to change.

---

## 2. Architecture

```mermaid
flowchart LR
    subgraph Agents["Agents (Claude Code and Codex only)"]
        CC["Claude Code"]
        CX["Codex"]
    end
    SHIM["kanban-hook<br/>(Rust, always exit 0)"]
    CLI["kan CLI<br/>claim / note / block / done"]
    LOG[("events.jsonl<br/>(hook, append-only)")]
    TASKS[("tasks.jsonl<br/>(CLI / UI, append-only)")]
    subgraph Core["kanban-core (Rust library)"]
        READ["Read events<br/>offset + skip bad lines"]
        GIT["git lookup<br/>open turns and old logs"]
        TREAD["Read tasks<br/>tasks + claims"]
        FOLD["Fold → Session state machine"]
        ASSIGN["Assignment<br/>claim → branch → unassigned"]
    end
    FFI["UniFFI (M2)<br/>typed records + observer"]
    EXT["Jira / Gitea<br/>(read-only, M5)<br/>GitHub pull requests (M6)"]
    subgraph UI["Desktop app (SwiftUI, M2)"]
        MB["Menu bar"]
        WIN["Window: board, timeline, resume"]
        UN["Notifications (task-backed sessions only)"]
    end
    CC -- "hook stdin JSON" --> SHIM
    CX -- "hook stdin JSON" --> SHIM
    CC -- "agent runs a command" --> CLI
    CX -- "agent runs a command" --> CLI
    SHIM -- "append one line" --> LOG
    CLI -- "append (locked)" --> TASKS
    LOG --> READ --> FOLD --> ASSIGN
    TASKS --> TREAD --> ASSIGN
    GIT --> ASSIGN
    ASSIGN --> FFI --> MB
    FFI --> WIN
    FFI -- "on_notification" --> UN
    EXT -. "one issue, when asked (§5.8)" .-> CLI
    UI -. "open task / mark done" .-> TASKS
```

**Data-flow rules:**

- The shim only writes events safely to a file, and after some of them the Git info of that moment (§4.2). It does not interpret them.
- The CLI only appends task ops to `tasks.jsonl` (under a file lock, so task ids do not collide).
- The core is a pure function: `fold(events) + fold(task_ops) + git → board snapshot`. Replaying both logs rebuilds state, which can be tested with synthetic events and task operations.
- The UI only reads snapshots and gets pushes via a callback. UI writes (open a task, mark done) go through the same core API as the CLI.

**Data directory** (🧪 implemented in `kanban-core/src/paths.rs`):

- `KANBAN_HOME` wins if set (tests always use a temp dir and never touch real dirs).
- macOS: `~/Library/Application Support/kanban/` (⚠️ this branch cannot be executed on Linux; it is compile-time only).
- Linux: `$XDG_DATA_HOME/kanban/`, or `~/.local/share/kanban/` if unset.
- In the directory: `events.jsonl` (hook), `events.1.jsonl` (the previous raw generation), `events.archive-*.jsonl` (compacted generations, §7.1), `.events.archive.tmp` (rotation scratch file), `tasks.jsonl` (CLI), `tasks.lock` and `events.lock` (ephemeral lock files), `seen.json` (what you have seen, §7.1), `projects.json` (projects and their repositories, §7.1), `issue-servers.json` (the Jira and Gitea servers, and GitHub), `issues.json` (the last known values of linked issues, §7.1), and `pulls.json` (the last known values of pull requests, §7.1), `projects.lock`, `issue-servers.lock`, `issues.lock`, and `pulls.lock` (ephemeral lock files), `raw-events.jsonl` (M0 shell shim only).

---
## 3. Hook events as documented (verified)

Scope is Claude Code and Codex only. Cursor and Grok Build findings are in Appendix A.

### 3.1 Config files, events, stdin fields, timeouts

| | Claude Code | Codex |
|---|---|---|
| Config file ✅ | `~/.claude/settings.json` (also `.claude/settings.json`, `.claude/settings.local.json`) | `~/.codex/hooks.json` (`$CODEX_HOME/hooks.json`; or `[hooks]` in `config.toml`; project `.codex/hooks.json` loads only in a trusted project) |
| Event-name style ✅ | PascalCase | PascalCase |
| Events we use ✅ | `SessionStart` `UserPromptSubmit` `PermissionRequest` `PostToolUse` `PostToolUseFailure` `Notification` `Stop` `StopFailure` `SessionEnd` | `SessionStart` `UserPromptSubmit` `PermissionRequest` `PostToolUse` `Stop` `Interrupt` `SessionEnd` |
| Session id field ✅ | `session_id` | `session_id` (**subagent hooks use the parent session id**) |
| Shared fields ✅ | `session_id` `transcript_path` `cwd` `hook_event_name`; most events also have `permission_mode` | `session_id` `transcript_path` (may be null) `cwd` `hook_event_name` `model`; turn-scoped events usually have `turn_id` |
| Default timeout ✅ | Commands default to **600 seconds**; `SessionEnd` shares a **1.5 second** budget (a per-hook `timeout` can raise the budget to 60, or use `CLAUDE_CODE_SESSIONEND_HOOKS_TIMEOUT_MS`) | Default **600 seconds**; `SessionEnd` / `Interrupt` default **1 second**, max 3 seconds; `SessionEnd` always runs synchronously |
| On failure ✅ | Timed-out hook output is discarded and does not block (unless `PreToolUse` is set `onFailure:"block"`) | A `PreToolUse` error or timeout may still let the tool run; hook failures are reported |
| Background ✅ | `async: true` (only `type:"command"`), no enforced timeout | `async: true`; at most 8 concurrent per session, **completion order is not guaranteed**; unfinished hooks are cancelled when the session ends |
| Trust ✅ | None | Non-managed hooks must be reviewed and trusted in `/hooks`; **a changed definition must be re-trusted** |

### 3.2 Fields we use from each event (verified)

- **Claude `Notification`:** also `message`, optional `title`, `notification_type`.
  - Types include: `permission_prompt` (fires after about 6 seconds), `idle_prompt` (about 60 seconds after a reply), `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input`, `agent_completed`, `auth_success`, and others.
- **Claude `PermissionRequest`:** fires just before the permission prompt. Has `tool_name`, `tool_input` (Bash uses `tool_input.description` as a human-readable reason), `permission_suggestions`. This is faster than `Notification`, which waits about 6 seconds.
- **Claude `Stop`:** has `stop_hook_active`, `last_assistant_message`, `background_tasks[]`, `session_crons[]`. **Pressing Esc does not fire `Stop`.** API errors fire `StopFailure` instead (`error`, `error_details`).
- **Claude `UserPromptSubmit`:** has `prompt`. **`SessionStart`:** has `source` (startup, resume, clear, compact, fork), `model`, optional `session_title`. A SessionStart hook may write **`CLAUDE_ENV_FILE`**; `export` lines in that file are applied to later shell commands Claude runs (✅ docs).
- **Claude `SessionEnd`:** has `reason` (clear, resume, logout, prompt_input_exit, other).
- **Codex `PermissionRequest`:** has `turn_id`, `tool_name`, `tool_input` (including `tool_input.description`, which may be null). Fires only when Codex is about to ask for approval, not for commands that need no approval. **Codex has no `Notification` event**; this is how we detect `needs_input`.
- **Codex `Stop`:** has `turn_id`, `stop_hook_active`, `last_assistant_message` (may be null). **Stdout must be JSON when exiting 0**; plain text is invalid.
- **Codex `UserPromptSubmit`:** has `turn_id`, `prompt`. `Interrupt` fires when the user interrupts a turn on the **main thread** (not for subagents or idle threads), with `turn_id` and `permission_mode`; plain-text output is invalid. `SessionEnd.reason` is currently always `other`.
- **Codex limits:** non-managed hooks must be reviewed and trusted in the CLI `/hooks` UI; **a changed definition (hash change) is skipped until re-trusted**. The docs also say the transcript format “is not a stable interface.”
- ✅ **M0: both agents put their session id in the shell they run commands in.** Claude Code sets `CLAUDE_CODE_SESSION_ID` (equal to the hook `session_id`); Codex sets `CODEX_SESSION_ID` and `CODEX_THREAD_ID` (checked with `codex exec`: `CODEX_SESSION_ID` equals the hook `session_id`, and the thread id is equal too). The `kan` CLI reads these (§7.6), so no cwd guessing is needed in the normal case. The Claude hook process also gets `CLAUDE_PROJECT_DIR`, and `CLAUDE_ENV_FILE` only on `SessionStart`.

---

## 4. Hook shim design

### 4.1 Principles (🧪 = implemented and tested on the box)

1. **Never block, never fail.** Always exit 0. 🧪 The shim **prints `{}` and flushes on startup**, so stdout is already valid JSON even if it later panics, times out, or fails to write (✅ Codex `Stop` / `Interrupt` require JSON). Because we rely on `catch_unwind`, the release profile **does not** use `panic = "abort"` (unlike the first draft).
2. **Built-in watchdog.** 🧪 Exits 0 after 800ms (overridable with `KANBAN_HOOK_WATCHDOG_MS` for tests). Claude does not enforce a timeout on `async:true` hooks (✅).
3. **Append one JSON line per event.** Some events get a second line with Git info (§4.2). The shim passes each entire line to `write_all` with `O_APPEND` and uses mode `0600` for new files. It targets 8 KiB by trimming or dropping long fields so the record can usually fit in one write. The concurrent-writer test checks for interleaving under normal writes. If the filesystem accepts only part of the buffer, `write_all` retries the remaining bytes and another hook can append in between.
4. **Do not store sensitive content.** 🧪 Do not store `tool_input` (only the first 300 characters of `tool_input.description`, used as the `needs_input` reason). Store the first 200 characters of `prompt`, and the **last** 600 characters of `last_assistant_message` (to extract `NEXT:`). `KANBAN_NO_TEXT=1` drops even those. A recap is conversation text too, so with `KANBAN_NO_TEXT` set, `kan show` and the app read no recap (§6). Each reads the variable from its own environment.
5. **No recursion.** 🧪 If `KANBAN_INTERNAL` is set, record nothing (the core must set this if it later calls an agent to summarize; see §6).
6. **Overridable data dir.** 🧪 `KANBAN_HOME` wins; see §2.
7. **No side effects besides the log.** 🧪 The first M1 slice appended `export KANBAN_SESSION=claude:<session_id>` to `CLAUDE_ENV_FILE` on `SessionStart`. That is **removed**: the agent shell already has `CLAUDE_CODE_SESSION_ID` (✅ **M0**, §7.6), and the exported variable was harmful, because an agent started from that shell inherited it and `KANBAN_SESSION` outranks the agent's own variable, so the child's `kan` commands silently targeted the parent. `KANBAN_SESSION` is now only an override you set yourself (🧪 the shim leaves `CLAUDE_ENV_FILE` untouched).
8. **Speed.** Linux release, without a Git lookup: median ~0.7ms per call, worst ~1.3ms (200 runs, including process startup). On an Apple silicon Mac with macOS 26.5.1, a tool event takes 2.6 ms. A prompt takes 12 ms with Homebrew git 2.54 and 18 ms with `/usr/bin/git`, because its Git lookup starts two `git` processes (§4.2). The line of the event is in the log after 2.5 ms in both cases. These are medians of 200 runs of the release shim, timed from a Python script, including process startup.
9. Rust is better than shell: a shell plus `jq` forks several times per event, and the hook PATH may not include `jq`. M0 deliberately uses a shell (it records raw stdin; no `jq`). From M1 on, use Rust.

### 4.2 The shim program

Implemented in `crates/kanban-hook/src/main.rs`. Normalization lives in the core as `schema::normalize()`, shared by the shim and the tests. Usage:

```
kanban-hook --agent claude    # or --agent codex
```

One written line (schema v1, 🧪 `kanban-core/src/schema.rs`):

```json
{"v":1,"ts_ms":1796289676174,"agent":"codex","event":"PermissionRequest","session_id":"thr_…","cwd":"/work/app-login",
 "turn_id":"t1","detail":{"tool_name":"Bash","tool_description":"Install browsers (needs network)"},"env":{"tmux_pane":"%3"}}
```

A turn end is followed by a Git line:

```json
{"v":1,"ts_ms":1796289702518,"agent":"codex","event":"Stop","session_id":"thr_…","cwd":"/work/app-login",
 "turn_id":"t1","detail":{},"env":{"tmux_pane":"%3"}}
{"v":1,"ts_ms":1796289702518,"agent":"codex","event":"KanbanGitInfo","session_id":"thr_…","cwd":"/work/app-login",
 "for_event":"Stop","repo_id":"/work/app/.git","worktree":"/work/app-login","branch":"feature/login","detail":{},"env":{}}
```

- Only the **raw event name** is stored. Normalizing to a kind (§5.1) happens at read time, so a fixed mapping table applies when an old log is replayed.
- Every field has `serde(default)`; unknown fields are ignored. A `v` newer than we know is still parsed for known fields (🧪 tested).
- For `/clear` starts and ends, the shim records the optional `worktree` root from `git rev-parse --show-toplevel` in the hook's `cwd`, on the line of the event. Replay uses these saved paths for handoffs (§5.5). This is the only lookup that an event waits for. Its deadline is the one below, so a `git` that hangs costs the root and not the event.
- 🧪 **Git lines.** After a `SessionStart`, `UserPromptSubmit`, `Stop`, `StopFailure`, `Interrupt`, or `SessionEnd`, the shim looks up the `repo_id`, `worktree`, and `branch` of the hook's `cwd`. It writes them on a second line, whose event name is `KanbanGitInfo`. The board reads them after the turn (§5.5).
  - **Why the shim.** The app is not always running, and nobody can recover a branch that was not recorded in time.
  - **Why a second line.** Claude kills its asynchronous hooks as it exits, and `Stop` is one of them. A shim that wrote one line after the lookup lost 3 of 10 `Stop` events of `claude -p` (2.1.341), where the shim without a lookup lost none. With two lines, a killed shim or a `git` that hangs costs the Git line at most. The event is also in the log while `git` runs, so a `kan claim` at the start of a turn already sees that turn. The Git fields take no room from an event near the line cap, and a Git line over the cap is not written.
  - **What a Git line holds.** `ts_ms`, `agent`, `session_id`, and `cwd` repeat the event, and `for_event` is its raw name. The equal `ts_ms` makes replay sort the line right after its event, however late it was written. It changes nothing but the session's Git record: no state, no activity time, no count, and no timeline row. `v` stays 1, because older readers ignore an event name that they do not know. An event without a `session_id` gets no Git line, because `kan doctor` would count one more bad line.
  - **No branch means a detached HEAD,** and only that. `git symbolic-ref -q` exits with 1 and prints nothing for one. After any other failure, such as a ref that Git cannot read or a worktree deleted between the two commands, the shim writes no Git line, so the last known branch stays. It also writes none outside a repository.
  - **The same lookup as the board.** The shim runs the two `git` commands that `CommandGitResolver` runs, so a recorded id equals the id in a task binding byte for byte. It does not read `.git` itself, because a repository in the reftable format has `refs/heads/.invalid` in `HEAD`.
  - **None after other events.** Tool events are too frequent. A permission request and its notification come during a turn, when the board asks Git itself (§5.5).
  - **Deadline.** A lookup may take 3/8 of the time left before the watchdog, which is at most 300 ms by default. The watchdog does not wait for a line that comes after the lookup, and an agent waits for a synchronous hook. The lookup runs on its own thread, so the deadline also covers a `stat` on a volume that does not answer. The shim does not kill a `git` that is still running. A slow one finishes soon after, and a signal does not reach one that waits for a dead volume.
  - **Inherited variables.** Every lookup, in the shim and in the board, clears `GIT_DIR`, `GIT_WORK_TREE`, `GIT_COMMON_DIR`, and `GIT_OBJECT_DIRECTORY`. Git sets such variables for its own hooks, and an agent started from one passes them on, so the shim would record the wrong repository for good. The other names that `git rev-parse --local-env-vars` prints do not choose the repository. The `GIT_CONFIG_*` ones can also carry a setting that the lookup needs, such as `safe.directory`.
- `detail` currently has: `notification_type` `tool_name` `tool_description` `message` `prompt` `last_message` `reason` `source` `error` `session_title` `agent_id` `tool_use_id`.

Build settings (size flags from the official Tauri docs, ✅ v2.tauri.app/concept/size; 💡 `panic = "abort"` was dropped, see §4.1 point 1):

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
```

### 4.3 Dedup and noise

- After cutting scope to Claude + Codex, the earlier worry that “Grok might also read Claude hooks and duplicate events” no longer applies.
- ⚠️ Duplicates are still possible: the same command registered at both the user layer and the project layer (✅ Codex docs say it will run twice). 💡 Do not dedup yet. If it happens, dedup on `(agent, session_id, event, turn_id, 1-second ts bucket)`.
- `env.tmux_pane`: ⚠️ unverified that hook child processes inherit the terminal environment (the M0 checklist looks at this).
- `PostToolUse` is frequent. It is only used to clear `needs_input` and bump the last-activity time. `PreToolUse` (optional, §4.4) only records the in-flight tool call, so an approval can be paired with its call (§5.3).

### 4.4 Claude Code config (`~/.claude/settings.json`, for M1)

Format ✅ from the official hooks docs: event → matcher group → handler. `async:true` is only valid on `type:"command"` (✅). `SessionEnd` has a 1.5 second budget, so it is synchronous with `timeout: 2`. 💡 `SessionStart` is also synchronous with `timeout: 2`, so a `/clear` start is stamped right after the `clear` end it continues (§5.5). The agent waits for the shim there, including its Git lookups (§4.1 point 8). 💡 `PreToolUse` is optional: with it, an approval is paired with its own tool call, so a parallel call finishing does not clear `needs_input` (§5.3); without it, any completion clears it.

```json
{
  "hooks": {
    "SessionStart":       [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "UserPromptSubmit":   [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "PermissionRequest":  [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "PreToolUse":         [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "PostToolUse":        [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "PostToolUseFailure": [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "Notification":       [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "Stop":               [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "StopFailure":        [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }],
    "SessionEnd":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-hook --agent claude" }] }]
  }
}
```

- ⚠️ I have not confirmed that every event accepts `async`. After installing, check with the `/hooks` menu.
- 💡 If an event rejects async, switch it to synchronous with `"timeout": 2`.
- ✅ User settings merge with project settings; they do not overwrite each other.
- The [M0 validation config](m0/README.md#2-claude-code-claudesettingsjson) uses synchronous hooks and includes `PreToolUse` to observe event order.

`kan hooks install --agent claude` merges exactly these groups into `~/.claude/settings.json` ([M2 hook installation](m2-plan.md#hook-installation)).

### 4.5 Codex config (`~/.codex/hooks.json`, for M1)

Format ✅ from the official docs. `Stop` must be synchronous (it requires JSON on stdout). `SessionEnd` is always synchronous. `Interrupt` timeout is capped at 3 seconds.

```json
{
  "description": "kanban event logger",
  "hooks": {
    "SessionStart":      [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "UserPromptSubmit":  [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "PostToolUse":       [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "Stop":              [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "Interrupt":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }],
    "SessionEnd":        [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-hook --agent codex", "statusMessage": "Kanban" }] }]
  }
}
```

The Codex CLI `/hooks` browser uses the trimmed `statusMessage` as the handler title, with “Unnamed hook” as the fallback. This field is the only title source. The running status line shows the message only after 300 ms, so Kanban's typical millisecond-long runs finish before it appears. Codex hashes the whole normalized handler, so adding a name to a trusted handler marks it modified and Kanban silently stops receiving its events until the user trusts it again in `/hooks`. The installer therefore sets the name only when it creates a handler, including timing repairs, and preserves existing correctly timed handlers. [Hook browser](https://github.com/openai/codex/blob/cc9222fb046b046abc02e57ef1d53540bee9c5fa/codex-rs/tui/src/bottom_pane/hooks_browser_view.rs#L420-L425), [reveal delay](https://github.com/openai/codex/blob/cc9222fb046b046abc02e57ef1d53540bee9c5fa/codex-rs/tui/src/history_cell/hook_cell.rs#L30-L35), [running status](https://github.com/openai/codex/blob/cc9222fb046b046abc02e57ef1d53540bee9c5fa/codex-rs/tui/src/history_cell/hook_cell.rs#L135-L147), [trust hash](https://github.com/openai/codex/blob/cc9222fb046b046abc02e57ef1d53540bee9c5fa/codex-rs/hooks/src/engine/discovery.rs#L1070-L1105), [trust check before execution](https://github.com/openai/codex/blob/cc9222fb046b046abc02e57ef1d53540bee9c5fa/codex-rs/hooks/src/engine/discovery.rs#L958-L967)

- ✅ Review and trust the hooks in the Codex CLI `/hooks` UI after installation. Updating the shim binary preserves trust because the hash covers the hook definition. See the [M3 closeout](m3-plan.md#closeout-results-pr-12).
- ✅ Codex enables hooks by default (`[features].hooks`).
- ✅ Async hooks may finish out of order. 🧪 The core sorts by `ts_ms` before folding, and a `PostToolUse` that arrives while idle does not pull the state back to working (§5.3).
- 🧪 The shim stamps `ts_ms` when the hook runs. An async `PermissionRequest` can arrive after its own turn's sync `Interrupt`, or before the async `UserPromptSubmit` and `SessionStart` of a resumed turn. The fold uses `turn_id` to drop requests from finished turns and to open `needs_input` for the resumed turn (§5.3).
- ⚠️ Codex also has a legacy top-level `notify` (an external command at end of turn). This design does not use it, to avoid two overlapping mechanisms.

`kan hooks install --agent codex` merges missing groups into `~/.codex/hooks.json` and uses the same definitions when repairing timing. See [M2 hook installation](m2-plan.md#hook-installation).

### 4.6 Removing every hook (`kan hooks uninstall --all`)

`kan hooks uninstall --agent <agent>` edits the one config that `kan`'s own environment names. `--all` finds every Claude Code and Codex config that has Kanban's hooks and removes them there. It also removes the agent instructions that Kanban has a record of (§6.1). It is for `brew uninstall --zap` ([#151](https://github.com/benny123tw/kanban/issues/151)), which deletes Kanban's tools next. A hook left behind would run a missing program on every event, so `--all` changes nothing and exits 1 unless it can check every place below.

- **Where it looks.** For each agent: the directory that `CLAUDE_CONFIG_DIR` or `CODEX_HOME` names in `kan`'s environment, the one it names in the login shell, and the default (`~/.claude`, `~/.codex`). A relative value is ignored. One directory under several names, such as a symlink, is handled once. `--all` cannot find a directory that only a past session or a project's environment named.
- **Why the login shell.** The setup guide installs to the directories that the login shell names. Homebrew clears its environment and keeps neither variable, so the zap script cannot pass them on.
- **All checks come first.** `--all` reads every config, the record of the instructions, and every file in that record before it changes any. A config that cannot be read or parsed stops the run. So does a missing directory whose path goes through a link to a missing target, because the config may be on a volume that is not mounted. The report names the path to fix. Any other missing directory, a missing config, and a config without Kanban's hooks are skipped. The `not_connected` state does not mean that a config has no Kanban hooks, because it also covers a handler with the wrong timing. `--all` removes that handler too.
- **Removal is the same as with `--agent`.** Each config goes through `hooks::uninstall`, which makes the backup. If a write fails, the other configs are still changed, the report says which ones, and the exit code is 1. A second run removes what is left.
- **The hooks go first, then the instructions.** Instructions without hooks only name commands that are about to go. A hook without its program fails on every event.
- **Output.** The same as with `--agent`, but only for configs that changed or failed. An agent can appear more than once, with a different `file_path` each time. The instructions follow, one entry for each recorded file.

**Asking the login shell.** `kanban-core::login_shell` starts the shell in the account record, the one the setup guide asks. It passes `-lic` to zsh, which reads `.zshrc` only when interactive, and `-lc` to any other shell. The inherited `SHELL` is not used, because it can name a shell with other startup files, and the probe would then succeed without the directory that the guide installed to. The app has its own copy of this probe in `LiveSetupService.swift`. Both print the values between NUL bytes after a marker, so a startup file can print other text. Both write to a temporary file, because a background child of a startup file can hold a pipe open. `--all` stops and prints the steps to remove the hooks by hand when the account has no login shell, or when the shell fails, takes longer than 10 seconds, or gives no complete answer. tcsh always fails, because it rejects `-lc`. The steps delete only Kanban's files from `~/.kanban/bin`, with the same command as the [uninstall steps](install.md#by-hand), because the folder can also hold the user's own tools.

`KANBAN_LOGIN_SHELL` replaces the account's shell, so that tests and manual checks never run the real startup files, as `KANBAN_SETUP_HOME` does for the app's home. Only `--all` reads it. If it is set to anything but an absolute path, `--all` changes nothing and exits 1.

The probe in `kan` differs from the app's in these ways:

- **It sets `SHELL` to the shell it starts.** A startup file may branch on that variable, and `kan` can inherit another value.
- **It has a session of its own.** `kan` usually has a terminal, and the app has none. An interactive zsh takes the terminal's foreground, even when `kan` runs in the background as it does under Homebrew, and then leaves it with a process group that no longer exists. A shell in a new session has no terminal to take.
- **It hides `kan`'s own `CLAUDE_CONFIG_DIR` and `CODEX_HOME`.** `kan` already checks those directories. A startup file that sets a variable only when it is unset would otherwise not set its own value.
- **It allows unset variables.** With `set -u` or `setopt nounset` in a startup file, the app's `"$CODEX_HOME"` fails when the variable is unset, and the app then uses the default directories. `kan` writes `"${CODEX_HOME-}"`, except for fish, which rejects that form and has no such option.
- **It accepts output after the values.** A `~/.zlogout` runs after the probe's command and can print. The app then uses the default directories, but `--all` would have to stop.
- **A timeout kills the shell's process group,** not only the shell, so the command that hung does not stay behind.

---
## 5. Unified events, session state machine, and the task layer

### 5.1 Event normalization (🧪 `Event::kind()` in `schema.rs`)

| Normalized kind | Claude | Codex |
|---|---|---|
| `session_start` | SessionStart | SessionStart |
| `prompt` | UserPromptSubmit | UserPromptSubmit |
| `blocked` | PermissionRequest; Notification of type `permission_prompt` / `elicitation_dialog` / `elicitation_url_dialog` / `agent_needs_input` | PermissionRequest |
| `tool_done` | PostToolUse / PostToolUseFailure (✅ **M0:** a settings deny rule gives `PreToolUse` then `PostToolUseFailure`, with no `PermissionRequest`) | PostToolUse |
| `turn_end` | Stop | Stop |
| `turn_error` | StopFailure | (none, ⚠️ not found) |
| `interrupted` | (no event on Esc or on deny at a dialog; stale rule + transcript fallback, §5.3) | Interrupt (✅ **M0:** also emitted for deny / Esc at a dialog and Esc during a running tool, with no `Stop`) |
| (ignored) | Notification of type `idle_prompt` (✅ **M0:** never observed, not even after ~4 minutes idle; nothing depends on it) | — |
| `session_end` | SessionEnd | SessionEnd |

Unknown events stay in the log and are ignored by fold, without error (🧪 `PreCompact`, `SubagentStop`, `Notification(auth_success)`, etc. are ignored). Unknown extra fields are ignored too; `agent_id` (✅ **M0:** tool events from a Claude subagent carry it; so does `SubagentStop`, which still changes nothing) and `tool_use_id` are kept. Neither creates a separate session: subagents share the parent `session_id`.

**Any event can create a session** (✅ **M0**). Codex fired `SessionStart` once in a whole run, and sessions that were only resumed or opened and closed without a prompt produced just `SessionEnd`. A tool event as the first event means the session is mid-turn (`working`). A later `UserPromptSubmit`, `SessionStart`, or Codex `PermissionRequest` for a live turn can revive an ended session (🧪). `/clear` continuity needs both clear boundaries (§5.5).

### 5.2 Session states

| State | Meaning | Entered on |
|---|---|---|
| `working` | The agent is running | `prompt` without an open approval for its turn, `tool_done` that clears an approval, a tool event as the session's first event, or a subagent tool event (`agent_id`) while idle |
| `needs_input` | Waiting for your permission, answer, or MCP form | `blocked` in an active session or for a live Codex `turn_id` |
| `idle` | This turn ended, **waiting for your next prompt** | `session_start` without active turn work, `turn_end`, `turn_error`, `interrupted`, or a Claude transcript that shows an interrupt (§5.3) |
| `completed` | The session ended with nothing left unfinished | `session_end` or idle age-out, when `!half_done`. Half-done sessions show as `idle` and count as ended in either case. |
| `stale` | working or needs_input with no events for too long; maybe interrupted or the process died | Derived, not an event |

💡 Difference from the first draft: “you manually marked it done” moved to the **task** layer (`kan done`). Sessions themselves no longer have a manual-completed flag.

### 5.3 Derived rules (🧪 `session.rs`)

```rust
fn effective_state_and_ended(s: &Session, now_ms: u64, cfg: &StateConfig, probe: &dyn Fn(&str) -> bool) -> (SessionState, bool) {
    let quiet = now_ms.saturating_sub(s.last_event_ms);
    let state = if s.ended { s.raw_state } else { live_state(s, quiet, cfg, probe) };
    let aged_out = state == Idle && quiet > cfg.idle_end_after_ms; // default 12 hours
    let ended = s.ended || aged_out;
    let state = if ended {
        if half_done(s) { Idle } else { Completed }
    } else {
        state
    };
    (state, ended)
}

fn live_state(s: &Session, quiet: u64, cfg: &StateConfig, probe: &dyn Fn(&str) -> bool) -> SessionState {
    match s.raw_state {
        // Claude Esc does not fire Stop: after 90s with no events, inspect the transcript tail
        Working if s.agent == Claude && quiet >= cfg.transcript_check_after_ms => {
            if probe(transcript_path) { Idle } else if quiet > cfg.stale_after_ms { Stale } else { Working }
        }
        // ✅ M0: deny / Esc at a permission dialog emits no event; the transcript gets
        // "[Request interrupted by user for tool use]". Check after 5s (cfg.needs_input_check_after_ms).
        NeedsInput if s.agent == Claude && quiet >= cfg.needs_input_check_after_ms => {
            if probe(transcript_path) { Idle } else if quiet > cfg.stale_after_ms { Stale } else { NeedsInput }
        }
        Working | NeedsInput if quiet > cfg.stale_after_ms => Stale,   // default 10 minutes
        other => other,
    }
}

/// "Half-done": has a next step (other than NEXT: done), the last turn ended on a question,
/// or it was ended while working / needs_input, unless Codex's rollout shows that turn completed
pub fn half_done(s: &Session) -> bool { … }
```

- 💡 **10-minute stale threshold:** Pitwall’s source uses 10 minutes (✅ `BoardRules.swift`). I kept it; it is configurable.
- **12-hour idle threshold.** For every agent, an `idle` session counts as ended once its last activity is older than `idle_end_after_ms`. This includes Claude sessions that resolve to `idle` through the transcript check. As with `SessionEnd`, a half-done session shows as `idle` and counts as ended. A session with nothing left unfinished shows as `completed`. The board derives this at read time, keeps any next-step information, and uses the existing event rules when new activity arrives. An otherwise open task whose only sessions age out rolls up as `open`. Its card stays in **Waiting for next** and moves from the Idle group to the Open group.
- ✅ **Claude blind spot:** pressing Esc does not fire `Stop`. Fallback (💡, from Pitwall): if working with no events for 90 seconds, read the last 64KB of `transcript_path`; if the last user / assistant message is `[Request interrupted by user…]`, go to `idle` (✅ string from Pitwall `ClaudeTranscript.swift`). This and the Codex rollout check below are the only places we parse a transcript. If either breaks, we fall back to stale or half-done. 🧪 Tested with synthetic transcripts shaped like the real ones.
- ✅ **M0: the same check now covers `needs_input`.** If the user **denies** at a Claude permission dialog, or presses **Esc** at it, Claude emits **no further event at all** (no `PostToolUse`, no `Stop`); the next event is the next `UserPromptSubmit`. Both cases append a user entry `[Request interrupted by user for tool use]` to the transcript, so a `needs_input` Claude session whose transcript tail is that marker resolves to `idle` (checked after 5 seconds of silence; while the dialog is open the tail is the assistant's tool call, so it does not fire early). **Codex needs no transcript:** deny at the dialog, Esc at the dialog and Esc during a running tool all emit `Interrupt` (with `turn_id`) and no `Stop`, so `Interrupt` → `idle` (🧪 tested; the probe is never consulted for Codex).
- ✅ **M3 PR 11: a Codex session can end without `Stop` after a finished turn (#33).** In the local log, 12 of 14 `codex exec` runs sent `Stop` and 2 did not, although Kanban installs Codex `Stop` as a synchronous hook (§4.5). Why it was skipped is not known. Both of those rollouts record `task_complete` for the turn.
  - **What the fold keeps.** When a Codex session ends while working or needing input, it keeps every turn ID still live (`open_turns_at_end`).
  - **What the read checks.** When the logs are read, core opens that session's rollout (`transcript_path`), but only if it is a regular file whose first line is `session_meta` with this session's ID. It reads the last 1 MiB, dropping the first partial line, and finds each open turn's newest marker.
  - **Completed or half-done.** The end counts as completed only when every open turn's newest marker is `task_complete` without an `error`. `turn_aborted`, a failed completion, `task_started` with no later marker, a marker beyond the window, or no usable rollout leave it half-done. So an interrupted run is never marked completed (M3 D6).
  - **A late rollout.** Codex may write the rollout after the hook, so for 10 minutes after such an end the app's live worker rereads the logs on each periodic pass, every 20 seconds, until the rollout confirms the turns.
  - 🧪 **The live worker reads a rollout again only after it changes.** Otherwise every pass reads the rollout of each such run in the 30 days of retained logs. Each check keeps its result with the rollout's size, times, and identity. The worker reads the rollout again when one of them changed, or when the session's open turns did. It takes them before it reads the rollout, so a rollout that Codex writes during the read is read again on the next pass. Refresh and a recovery read every rollout again. In the live read benchmark, 30 such runs with 90 MB of rollouts made the check 29 ms of a 31 ms pass after one new event. The check now takes 0.1 ms on an M2 Pro.
  - **No text.** The rollout's message text is not read. A turn that lost its `Stop` therefore has no `last_message` or `NEXT:` line, like a `Stop` without a message, and an earlier turn's `NEXT:` or question still keeps the session half-done.
  - **Unchanged.** A Claude session that ends while working.
  - 🧪 Tested with synthetic rollouts shaped like the real ones. On the local log, exactly the 2 exec runs changed.
- ✅ **M0: Esc while Claude is thinking or before a tool** emits no `Stop` (as documented), so the 90-second transcript check above stays. ⚠️ Esc during a *running* Claude tool was not verified (Claude auto-backgrounded the test command).
- 🧪 **Events are sorted by `ts_ms` before folding** (stable file order on ties), because an async hook may be written out of occurrence order.
- 💡 **A plain `tool_done` while idle does not change state.** A late async `PostToolUse` will not pull a finished turn back to working.
- ✅ **M0: `Stop` is not final.** A background Claude subagent keeps running after the main session emits `Stop`; its later events share the parent `session_id` (tool events carry an extra `agent_id`, one tool is named `SubagentHandback`), and a synthetic `UserPromptSubmit` (`<agent-message …>` / `<task-notification>`) reports back. A backgrounded Bash command gives an immediate `PostToolUse` and a `<task-notification>` prompt when it finishes. A Claude `UserPromptSubmit` or a **tool event** (`PreToolUse` / `PostToolUse` / `PostToolUseFailure`) **with `agent_id`** returns an idle session to `working`. `SubagentStop` (which also has `agent_id`) and a plain late `PostToolUse` without `agent_id` leave it idle. Synthetic prompts never overwrite the stored intent (🧪 tested).
- ✅ **M0: `Notification(idle_prompt)` never appeared** (not after ~4 minutes idle). It is ignored; "waiting for a long time" is computed from timestamps (`last_event_ms`), never from that notification. The first design used it to rescue a missed `Stop`; that rescue is gone. 🧪 If it does arrive it does **not** advance `last_event_ms` (it reports inactivity), so it cannot delay stale detection or restart the `needs_input` transcript check.
- 🧪 **Permission requests follow the turn ID.** `Stop`, `StopFailure`, and `Interrupt` close their turn ID. `SessionEnd` closes any observed turn IDs still open in that lifecycle. A later `blocked` event for a closed ID is ignored, including for `last_event_ms`. A request with a live Codex turn ID opens `needs_input` even after `SessionEnd`, and a delayed `SessionStart` or prompt for that turn preserves the approval. Requests without a turn ID require an active session.
- 🧪 **Parallel tool calls.** An approval uses its own `tool_use_id` when available. Claude's `PermissionRequest` can use the optional `PreToolUse` hook to identify the only unpaired in-flight call with the same tool name (§4.4). Once paired, that call is removed from the candidates for later requests. New prompts that begin work, session boundaries, and turn endings discard old candidates, including denied calls that never emitted a completion hook. A denied call therefore cannot capture a later approval, even one whose request arrives before its own `PreToolUse`. A `tool_done` with a different known `tool_use_id` leaves `needs_input` open. If either identity is unknown, as when `PermissionRequest` arrives before its matching `PreToolUse`, any completion clears it. This also covers Codex approvals requested after the sandbox attempt's `PostToolUse`.
- 💡 **needs_input also becomes stale** (same as the first draft). Reason: pressing Esc on a permission dialog may emit no event, and without stale it would sit on “waiting on you” forever. Cost: a session that really is waiting on you also drops to “no activity” if you walk away for more than 10 minutes. Accepted by Benny for now (§13, decision 1); the transcript check above removes the common Claude cause.
- **Leaving `needs_input`.** A matching or unidentified `tool_done`, a prompt that starts new work, a turn ending, or a session ending clears the open approval.
- `NEXT:` parsing: the last `NEXT:` / `Next:` / `下一步：` line, allowing Markdown bold and list markers (🧪).

### 5.4 Task layer (new, 🧪 `task.rs`)

A **task** is the unit of the board. A task may have many sessions (Claude and Codex mixed), or none.

| Field | Meaning |
|---|---|
| `id` | `KAN-1`, `KAN-2`, … (allocated under the lock; 🧪 8 parallel creates do not collide). 💡 A Jira or Gitea issue has its own key in `issue`, and this ID never changes |
| `title` | Task title |
| `status` | `open` → `blocked` ⇄ `open` → `done` (`reopen` returns to `open`) |
| `archived_ms` | Time a done task was archived, cleared by `unarchive` or `reopen` |
| `bindings[]` | Bound `(repo, branch)` pairs; see §5.5 |
| `issue` | The Jira or Gitea issue it is linked to (§5.8) |
| `activity[]` | Timeline of claim / note / block / unblock / done / reopen / archive / unarchive / intent / next_step / link / unlink, including which session wrote each entry |
| `intent`, `next_step` | What the task set out to do and what comes next, resolved from your edits and the sessions (§6) |
| `pinned`, `snooze_until_ms` | Your pin, and the time of the last snooze, which stays after it passed (§5.6) |

**Storage: append-only `tasks.jsonl`.** One operation per line:

```json
{"v":1,"ts_ms":1796289676163,"op":"claim","task":"KAN-1","session":"claude:7f3a…","by":"agent",
 "repo_id":"/Users/benny/src/app/.git","worktree":"/Users/benny/src/app-login","branch":"feature/login"}
```

Replaying these `v: 1` operations yields tasks, the claim map, and the dismissed sessions.

| `op` | Effect |
| --- | --- |
| `create` | Create an open task. A task created in a project carries its ID as `project` (§5.7) |
| `claim` / `release` | Set or clear a session's explicit claim |
| `note` | Add a note |
| `block` / `unblock` | Set or clear a block |
| `done` / `reopen` | Finish a task or return it to Open. Reopening also clears `archived_ms`. A `done` can carry `uncommitted`, the worktrees that still had changes that were not committed, each with its branch and number of files (§5.10) |
| `archive` | Set `archived_ms` on a done task. An open or blocked task must be marked done first. The app's automatic archive writes `by: "auto"` ([m2-app-ui §4.8](m2-app-ui.md#48-settings)). |
| `unarchive` | Clear `archived_ms`, returning the task to Done. |
| `intent` / `next_step` | Set or clear your edit to the task's intent or next step |
| `dismiss` / `undismiss` | Hide a `session` from the unassigned list, or return it (§5.6). These name no `task`, so they add no task activity. A `claim` for the session also clears its dismissal. |
| `pin` / `unpin` | Pin an unfinished task, or take the pin off (§5.6) |
| `snooze` / `unsnooze` | Snooze an unfinished task until `until_ms`, or end the snooze (§5.6). A new `snooze` replaces the last one |
| `link` / `unlink` | Link the task to the issue in `issue`, in place of the one it had, or take the link away (§5.8) |
| `decline` | You said that the task is not about the issue in `issue`, which its branch names. The app does not suggest that issue for the task again (§5.8) |
| `add_pull` / `decline_pull` | You added the pull request in `pull` to the task, or said that the task is not about it. For one task and one pull request, the last of the two decides (§5.9) |

`pin`, `unpin`, `snooze`, `unsnooze`, `decline`, `add_pull`, and `decline_pull` say something about the task, as `dismiss` does about a session. They are not work on it, so they leave `updated_ms` and `activity` alone and make no timeline row. `done` clears the pin and the snooze, and `reopen` does not bring them back. What is already so is not written again: a second `pin`, an `unpin` or `unsnooze` with nothing to clear, or a `snooze` until the time that is already set. The same goes for a `link` to the issue that the task has, an `unlink` without one, a second `decline` of an issue, and an `add_pull` or `decline_pull` of a pull request that is already added or hidden.

- 💡 **Why not a JSON file or SQLite:** append-only never overwrites old data; several agents writing at once only need a short file lock; easy to debug (`tail -f`); tests can construct logs directly. Add a SQLite snapshot later if volume requires it (§7.1).
- Every write is taken under `tasks.lock` (`O_EXCL` create as a lock, standard library only; a lock older than 10 seconds is treated as leftover and removed).
- A duplicate create of the same id keeps the first; ops that refer to a missing task are ignored; bad lines are skipped and counted (🧪).
- 🧪 **Version skew (M3).** A `kan` older than the `intent` and `next_step` ops counts those lines as bad lines and skips them, so it shows the derived intent and next step. It still writes its own ops, and a newer `kan` reads the mixed log. Checked on 2026-12-09 by running the `kan` from before the ops against a ledger with them. The health report (M3 PR 6) surfaces the skew. A `kan` or app older than `dismiss` and `undismiss` treats them the same way: it counts each line as a bad line and lists the dismissed sessions as unassigned. Nothing is lost, and a newer version reading the same log hides them again. 🧪 (M4) The same goes for `pin`, `unpin`, `snooze`, and `unsnooze`: a version older than them counts each as a bad line, lists the tasks without the pins, and still notifies about a snoozed task.
- 🧪 **The `project` field of `create` (M4).** Ops are parsed without rejecting unknown fields, so a `kan` or app older than projects reads such a `create` as before and ignores the field. Checked on 2026-12-20 by running the `kan` of 0.9.0 against a ledger with it. A `create` without the field, from any older version, has no project.
- 🧪 **`link` and `unlink` (M5).** A `kan` or app older than them counts each as a bad line and shows the task without its issue. A task that `kan claim <issue>` created is there, with the issue's title and the claim. Checked on 2026-12-22 by running the `kan` of 0.11.0 against a ledger with a link. It also wrote a note, and the newer `kan` then read the mixed log. A version that has the links but not `decline` counts that line as a bad one and shows the rest of the task. Checked on 2026-12-22 with a `kan` built before the op. An app of that version suggests nothing, so it cannot ask again.
- 🧪 **`add_pull` and `decline_pull` (M6).** A `kan` or app older than them counts each as a bad line, and shows no pull requests anyway. Checked on 2026-12-26 by running the `kan` of 0.13.3 against a ledger with both ops: `kan list` reported 2 bad task lines and showed the task, and its `note` and `pin` were read by the newer `kan` with no bad lines. An op whose `pull` cannot be read is a bad line too, and costs only itself.
- 🧪 **The `uncommitted` field of `done` (M7).** Ops are parsed without rejecting unknown fields, so a `kan` or app older than M7 reads such a `done` as a plain one and ignores the field. Going back to an older version loses only the warning. Checked on 2026-12-30 by running the `kan` of 0.15.0 against a ledger with it: `kan list --all` showed the task done with no bad lines. It then wrote a `reopen` and a `done`, and the newer `kan` read the mixed log. A `done` without the field, from any version, has no warning.
- 💡 **A `done` line always loads, whatever its `uncommitted` holds.** Each entry's `branch`, `files`, and `head` have defaults, an entry this version can't read is dropped, and a field that is not a list reads as none. A later version may change the entries, and that must never cost the task its Done status.

### 5.5 Session → task assignment (🧪 `board.rs`)

Priority order:

1. **Explicit claim.** The task this session last `claim`ed. Claiming another task replaces it; `release` drops it. A claim still wins even if the session sits on a branch bound to a different task (🧪 tested).
2. **Git branch / worktree.** The session has a `(repo, branch)`. If that matches a binding on an **unfinished** task, the session goes there (if several tasks bind the same pair, the most recent binding wins).
   - `repo` is the absolute path from `git rev-parse --git-common-dir`, so every worktree of the same repo shares one repo id. `branch` is `git symbolic-ref --short HEAD` (works on a branch with no commits yet; a detached HEAD is treated as no branch).
   - **Where bindings come from:** when a session `claim`s on a non-default branch, that `(repo, branch)` is bound to the task; or you run `kan new --here` on a branch. Filing a session in the app binds its branch only when you say so (below).
   - 💡 **Only `main` is a default branch and it is never bound** (Benny, §13 decision 4; `master`, `develop`, `dev`, `trunk` bind like any other branch), otherwise every session on main would collapse into one task.
   - 💡 After a task is `done`, its bindings no longer apply. A new session on that branch goes back to unassigned (already-claimed sessions stay under the finished task as history).
   - 🧪 **The app asks before one session brings others along** ([#191](https://github.com/benny123tw/kanban/issues/191)). A binding moves every unassigned session on the branch at once, which is right for an agent's own claim but surprising after a click on one session.
     - **When it asks.** The session is on a feature branch, and other sessions on that branch have no task. Nothing is written until you answer. **Only This Session** claims without the branch, so later sessions do not join either. **Include All** binds the branch, so they do. Dismissed sessions count, because a binding takes them too.
     - **Alone on the branch,** the session is filed without a question, and the branch stays unbound. Binding it would let later sessions join a task without anyone agreeing to that. The cost is that the next session on the branch has to be filed too, or claimed by its agent.
     - **The core decides, under `tasks.lock`.** `BranchChoice::Undecided` writes only when no other session is on the branch, so a session that shows up late still gets the question. `WholeBranch` names the branch that you were asked about. When the session has switched to another one by then, that answer counts as undecided.
     - **An unbound claim has no `branch`,** so an older `kan` reads it the same way.
     - **`kan claim` and `kan new --here` bind without asking.** They are the fallback for agents that never claim (§11), and an agent has nobody to ask.
   - 🧪 **Which repository, worktree, and branch a session has.** `Session::git_info` decides it for the board, `kan claim`, assignment, task creation from a session, and dismissal.
     - **While a turn is open,** it is what Git finds in the session's `cwd` now, so a session that switches branch during a turn moves with it. If Git finds nothing there, for example because the folder is gone, or cannot read the branch, it is the last record of the hook (§4.2).
     - **Otherwise,** it is the last record, and the board does not ask Git.
     - **Without a record,** which is so in a log written before the hook recorded Git info, the board asks Git in every state. Once the session has ended, aged out, or gone stale, it takes only the repository and the worktree from the answer, and has no branch. The branch that is checked out now says nothing about a session that is over. With it, every old session of a folder would join the task that the folder's current branch is bound to, and assigning one would bind that branch ([#191](https://github.com/benny123tw/kanban/issues/191)). A stale session counts too, because one whose process was killed during a turn never ends. The cost is that such a session leaves a task that it had only by its branch. If Git cannot read the branch, the session has none in any state.
     - **Why.** An old session keeps its repository after its worktree is deleted, and does not show a branch that was checked out later. Assigning it binds its own branch. The board also runs no `git` for a session whose turn is over.
     - **What counts as open.** The raw state is `working` or `needs_input`, or the last turn has no Git record from its own end, and the session has not ended or aged out (§5.3). The effective state would be wrong here. An interrupted Claude turn writes no event, so it shows as `idle` while its last record can be older than a branch that the turn created. The condition on the turn's own record covers the moment between a `Stop` and its Git line, and a `Stop` whose lookup failed. Without that condition, the session would show the branch of its prompt again, although the turn may have switched to another. Any event that puts the session in `working` or `needs_input` opens the turn, because the prompt's own hook can be lost. A new start closes it, except a Claude start with source `compact`, which happens in the middle of a turn.
     - **The session's end is a fallback.** The record of a `SessionEnd` counts only if the last turn has none from its own end, or the session has no record at all. `claude -p` can exit before the Git line of its `Stop` is written, and an interrupted Claude turn has no `Stop`. Otherwise the turn end wins, because an idle session can exit long after the folder moved to another branch.
     - **A shared folder.** An idle session stays on the task of its own branch when you or another session switch the branch in the same folder. It moves when its next prompt records the new branch.
     - **Events without a Git line.** They leave the last record in place, because the worktree may be gone by then. A session that moves to a folder outside any repository therefore keeps its last repository. A Git line whose session has no event left, because the archive with them expired (§7.1), creates no session.
     - **Cached lookups.** The app's worker reuses a live lookup for up to 30 seconds, but not one that is older than the session's last record. Otherwise a prompt soon after a turn that switched branch would put the session back on the old branch until the cache expired.
     - **A folder that does not answer.** On a network volume that is gone, `git` and even a `stat` can wait without end. Before the limit, one such folder kept the whole board from appearing.
       - **The limit.** A lookup gets 3 seconds. After the first one that takes longer, every other folder gets 0.3 seconds, also one that is only slow, because the folders that do not answer are often on the same volume. The counting starts again with each `kan` command and, in the app, every 30 seconds. A lookup normally takes milliseconds: the slowest of 200 took 83 ms on a busy Mac.
       - **What the board shows.** It goes on as if Git found nothing there. The app uses an answer that came too late for up to 60 seconds, so a folder that is always slow keeps its branch. `kan` is a new process each time and cannot.
       - **A claim waits longer, or fails.** It is permanent, so `kan claim`, `kan new --here`, assigning a session, and creating a task from one take no late answer for the session's own folder. They wait up to 8 seconds for it, less than the 10 seconds that quitting the app waits for a write, and then fail instead of leaving out the branch. The record of the hook is enough for a claim. A session that is over and has no record has no branch in any case, so it needs no answer.
       - **Other sessions do not hold up a claim.** When Kanban looks for other sessions on the branch, their folders have the limits of the board, and one that does not answer is left out.
       - **A dismissal still works,** because the branch rule wins over it once the folder answers.
       - **What stays behind.** Nothing can end a stuck `stat`, so an abandoned lookup waits on, and its `git` can outlive Kanban. The board does not ask for a folder again while a lookup waits there. Each `kan` command and each claim of a session in that folder asks anew, so it can leave another `git`.
       - **A macOS prompt** for access to a folder also holds up the lookup. After you answer it, the app asks again within 30 seconds, or at once with **Refresh**.
3. **Unassigned.** Everything else. A session you dismissed is listed separately (§5.6). Steps 1 and 2 come first, so a dismissal never hides a session that a task owns.

**`/clear` continuity (✅ M0).** `/clear` ends the old Claude session with `SessionEnd` reason `clear` and starts a **new** `session_id` with `SessionStart` source `clear`. Without special handling the work would fall out from under its task. Rule (🧪 tested, `board::clear_handoffs`):

- **Pairing.** Each session keeps the first `SessionStart` with source `clear` and every `SessionEnd` with reason `clear`, including each event's timestamp, log position, cwd, worktree root when available, and tmux pane. These records survive `--resume`. Starts are processed by timestamp. A start can pair with an unused end for another session of the same agent within the preceding 60 seconds. At the same timestamp, the end must appear earlier in the log. When both sides recorded a tmux pane, the panes must match. A repeated end without a new lifecycle is recorded once.
- **Recorded paths.** If both boundaries have worktree roots, those roots must match. If either root is unavailable, including in older logs, the recorded directories must match. Pairing uses these paths even if a directory has since been removed.
- **Ambiguous pairs stay unmatched.** A start must have exactly one eligible unused end, and that end must qualify for only one start in that millisecond. Unmatched sessions fall back to branch assignment and can be claimed with `kan claim`.
- **What is inherited.** The old session's claim **as it stood at its `clear` end**: its last explicit `claim` / `release` at or before then (from the claim history in `tasks.jsonl`), or, if it had none, what it had itself inherited across its own `/clear`. Chains work (clear several times within a minute; each start continues its own predecessor, never a later session). Releasing, reclaiming or resuming the old session **later** does not change the new session's task.
- **The new session's own claim or release always wins** over inheritance; after `kan release` it falls back to its branch binding, and `kan claim` makes it explicit again (🧪 CLI test).
- It does not apply to `/exit` (`prompt_input_exit`), to `--resume` (source `resume`, **same** `session_id`, so nothing to inherit), to another agent, or to another worktree. Codex has no equivalent signal (its `SessionEnd` reason is always `other`).

### 5.6 Notifications and the unassigned list (🧪)

- **Only these two cases notify** (`BoardSnapshot::notifications()`):
  1. A session that belongs to an **unfinished task** enters `needs_input`.
  2. A task is `block`ed by an agent.
- **Unassigned sessions never notify**, even if they are in needs_input (🧪 tested). Sessions under a completed task also do not notify.
- `new_notifications(prev, next)` returns only newly appeared notifications; recomputing the same state does not repeat them (🧪). The notification id (`needs-input:<session>`, `task-blocked:<task>`) is the `UNUserNotificationCenter` identifier, so duplicates can merge.
- The unassigned list is **collapsed by default** in both the CLI and the UI, showing only “unassigned: N sessions”. Expand with `kan list --all` or by opening it in the UI.

**Dismissed sessions (🧪).** You can hide an unassigned session that you do not want to track, such as a scratch session or a finished review, and you can undo it. Dismissing writes a `dismiss` op and deletes nothing.

- `BoardSnapshot.dismissed` is a list of its own rather than a flag on `SessionView`. Every reader of `unassigned` then leaves dismissed sessions out without a filter. `all_sessions()` includes them, so a command run from a dismissed session still resolves it and `kan claim` works there.
- A dismissed session stays dismissed when it becomes active again. Unassigned sessions never notify, so hiding one misses nothing.
- Claiming or assigning the session clears the dismissal. Releasing it later returns it to the unassigned list.
- The session that follows a `/clear` has a new key, so it is not dismissed.
- **Ownership is decided under `tasks.lock`.** `dismiss_sessions` reads the event logs and resolves Git for the named sessions first. Under the lock it applies the §5.5 rules to the current ledger and skips any session that a task owns by a claim, an inherited claim, or a branch. A claim that lands first wins, and a later claim clears the dismissal. It does not fingerprint the event logs and retry, as `assign_session` does. A claim built on old events would put a session on the wrong task, but a dismissal built on old events has no effect while a task owns the session.
- **A bulk dismissal checks again that each session has ended.** `dismiss_ended_sessions` takes the keys that the caller picked from a snapshot. Under the lock it reads the event logs again and skips a session that has resumed. Without the check, that session would stay hidden while it works. `dismiss_sessions` has no such check, because you can dismiss a running session on purpose.
- Undo always clears the dismissal, even when a task has come to own the session by its branch. The session stays under the task, and returns to the unassigned list once the task is done.
- One call takes any number of sessions and writes all its ops in one append. A session that needs no change gets no op.

**Pins and snoozes (🧪 M4).** A pinned task stays at the top of wherever its state puts it. A snoozed task does not ask for you until the time you chose. Then it does again, and you get one reminder.

- **They come only from you.** Core refuses a session or another `by`, as for intent edits (§6), and `kan` refuses in a shell that carries an agent's session ID. An agent must not be able to silence its own question.
- **A snooze changes what asks for you, not what is true.** `rollup` and the board column stay. `TaskView.snoozed_until_ms` is set only while that time is ahead, and `notifications()` leaves the task out meanwhile. A new question during the snooze also stays quiet, because that is what you asked for.
- **No second notification for the same question.** Usually a notification is new when its ID was not there in the previous publication. Where a snooze that the previous publication showed has ended, the time decides instead: the reminder covers every question and block that began before the end, and each one that began at or after it posts.
  - 💡 **The ID cannot decide there.** A question that was answered and the next question of the same session have the same ID, and so do two blocks of one task. Both can change between two publications.
  - A snooze that began and ended between two publications never had a reminder, so it covers nothing, and the ID decides.
  - **When it began is not when it was last heard of.** A question counts from the event that first asked it (`SessionView.asking_since_ms`, the time of the change that Catch Up shows). Claude's reminder of it, or a parallel tool that finishes, leaves that time. A block counts from the first of the latest `block` ops in a row with the same reason. Neither time is part of the JSON that `kan` prints.
- **`BoardSnapshot::reminders()` is a list to match, not a list of events.** It has one entry for each snooze that was not cleared: a stable ID (`reminder:<task>`), the time, and the text. The app makes the requests that macOS has equal to it ([M2 app UI §10](m2-app-ui.md#10-notifications-pr-7)). A snooze that ended stays in the list, because that is the moment macOS shows the reminder. The entry goes when the task is done. A new snooze gives it a new time.
- **The live worker wakes when the next snooze ends.** The end is not a line in a log, so no file event reports it. The worker also compares with the wall clock on each pass, because its own timer stands still while the Mac sleeps.

### 5.7 Projects and the board's scope (🧪 M4, `projects.rs`)

A **project** is a named group of repositories, such as the web app, the API, and the docs of one product. The board can show all projects, one project, or one repository ([#230](https://github.com/benny123tw/kanban/issues/230)).

- **Repositories.** A repository is its `repo_id` (§5.5), so every worktree of it counts as the same one. The board knows every repository that a session ran in, or that a task or a project names. Its name is the folder's name, or `parent/name` when two known repositories have folders of the same name. A bare repository is its own folder, named without one `.git` at the end. A submodule's repository is in `.git/modules/` of the repository that contains it, so its folder is the one that `core.worktree` in its `config` names. Without that setting, the folder is the repository itself.
- **A repository is in one project at most.** Adding it to a project moves it out of any other. A repository that is in no project still has a scope of its own.
- **A repository can be added from any folder in Git** (`projects::find_repository`). The folder, a file in it, or a folder or file anywhere in one of its worktrees, `.git` included, gives the repository, as a session's `repo_id` does (§5.5). A folder that is not in Git is refused with “~/Downloads is not in a Git repository.”, with the home folder as `~`, and nothing is written. A bare repository has no folder to work in, so Git names it only from one of its worktrees. Its own folder is refused with “~/src/site.git is a bare Git repository. Choose a folder in one of its worktrees.” `kan project add-repo`, `kan list --repo`, and the app's **Choose Folder…** (`Board.repository_for_folder`) share this rule. `kan` also takes a folder outside Git when it is the folder of a repository the board knows, such as one that was deleted, so it can still be taken out. Adding a repository that the project already has writes nothing.
- **Names** are trimmed, must not be empty, and are unique ignoring case. A project has a stable ID (`p` and a hex timestamp), so a rename changes nothing else.
- **A favorite** is a project that the app puts in its sidebar. It changes nothing on the board.

**Storage: `projects.json`.** Projects are settings, not history, so they are not ops in `tasks.jsonl`.

```json
{"version": 1,
 "projects": [{"id": "p19b2c4d1e2f", "name": "Acme web", "favorite": true,
               "repo_ids": ["/Users/benny/src/web/.git", "/Users/benny/src/api/.git"]}]}
```

- 💡 **Each change writes the whole file**, under `projects.lock`, a lock like `tasks.lock` (§5.4), to `projects.json.kanban-tmp`, which then replaces the file. A change that changes nothing writes nothing. Projects keep the order in which they were created, and repositories the order in which they were added.
- 💡 **Fields this version does not know are kept**, in the file and in each project, so a later version can add one without an older `kan` or app dropping it on its next write. A newer `version` is still refused, because a change in what a known field means cannot be kept that way.
- 💡 **A missing file holds no projects.** A file that cannot be read, or one with a newer `version`, is never replaced. Every change fails with the problem, and so do `kan project`, `kan list --project`, and `kan new --project`. The board and the app go on as if there were no projects, and the health report warns (§7.7).
- 💡 **The app keeps the last projects it could read.** An editor that saves the file in place, or an error that passes, would otherwise empty the sidebar for a moment. The live worker checks the file on each pass, after a file event and at the 2-second poll, and reads it again when its size, times, or identity changed. Only the first read, before any copy could be read, shows no projects.

**Which projects a task belongs to.** A task's repositories are those of its `create` and `claim` ops that name one, including a claim on `main`. A release does not take one away. The task belongs to the project of each of them, so a task that was worked on in two projects' repositories is in both. When none of them is in a project, which is always so while it has none, the task belongs to the project that its `create` names. That is where the app's **New task** puts it when a project is open, and where `kan new --project` puts it. Once a session claims it in a repository of a project, that project decides. A task whose project was deleted belongs to none.
- 💡 **A task is not created in one project on a branch of another.** `create_task` refuses a project together with a binding whose repository is in another project, and says which project has the repository. The task would land in that project at once. A repository in the same project or in none is fine.

**The scope rule** (`BoardSnapshot::shows_task`, `shows_session`, and `scoped`). `kan list` and the app use the same rule.

| What | All projects | One project | One repository |
|---|---|---|---|
| A task that has repositories | Shown | When it belongs to the project | When it is one of its repositories |
| A task with only a project | Shown | When it belongs to the project | When the repository is in that project |
| A task with neither | Shown | Shown | Shown |
| An unassigned or dismissed session | Shown | When its repository is in the project | When it is that repository |
| A session outside any repository | Shown | Not shown | Not shown |

- The rule covers Board, Working, Waiting for next, Done, the archive, Unassigned, Dismissed, and Catch Up, whose rows are tasks and sessions. A session under a task shows with its task.
- 💡 **Needs you stays global.** A question or a block in another project still asks for you, so the scope does not hide it. Each task carries its projects (`TaskView.project_ids`) for the tag that says where it is from. Notifications and reminders do not follow the scope either.
- 💡 **A task with neither shows everywhere** so that a task that was created before any session cannot get lost.
- 💡 **The app remembers the choice per data folder** and shows all projects while a snapshot lacks it. Only a snapshot that lists a project proves that `projects.json` was read, so only such a snapshot that lacks the choice makes the app forget it. A file that can't be read for a moment, which shows no projects, keeps the choice. Deleting the chosen project in the app forgets it at once ([m2-app-ui §4.13](m2-app-ui.md#413-projects-m4)).
- 💡 **Archive All Done… under a choice archives only the listed tasks.** `archive_all_done` takes the IDs of the done tasks that the Done page lists, under the same lock and count check as before. Archiving every project's done tasks from a page that shows one project would archive tasks the user never saw.

### 5.8 Issue links (🧪 M5, `issues.rs` and `crates/kanban-issues`)

A task can be linked to one issue on a self-hosted Jira or Gitea server ([#246](https://github.com/benny123tw/kanban/issues/246)). Kanban only reads issues. Several tasks can share an issue, so a large one can be split.

**Keys.** The form alone decides what a typed key names, before any request, so a key means the same thing offline.

| Typed | It names |
|---|---|
| `KAN-35`, in any case | Kanban's own task, always. An unknown one fails without asking Jira |
| `AUTH-123` | A Jira issue. A project key starts with a letter and can then have digits and underscores |
| `acme/web#45` | A Gitea issue |
| `jira:KAN-12`, `gitea:acme/web#45` | The same, with the system. Only a Jira project named KAN needs it |
| An address | An issue on the connected server that it matches, with or without a query, a fragment, or a slash at the end |
| Anything else, such as `45` | An error that shows these forms |

- **The stored form always has the system**: `jira:AUTH-123` or `gitea:acme/web#45`. Kanban shows a key without it, except `jira:KAN-12`, which would read as a task.
- 💡 **Jira keys become uppercase. Gitea names keep their case but compare without it**, because Gitea takes `Acme/Web` and `acme/web` for one repository.
- 💡 **An address matches by scheme, host, port, and the path of the base address.** With `https://host/jira` connected, `https://host/browse/AUTH-1` is no issue. A pull request's address is none either.
- **An address with an `@` is refused**, because it can have a password. An error never repeats such an address, or the query of one.

**Links are history.** `link` and `unlink` are ops in `tasks.jsonl` (§5.4), with the issue in `issue`. A second `link` replaces the first, and an `unlink` records the issue that it took away. A link counts as work on the task, so it has a timeline row and moves `updated_ms`. It is not in Catch Up, like a claim. An agent and you can both link. The issue's status never moves a card, and a card never changes the issue.

**The values are a copy.** The title, status, and assignee can be read again, so they stay out of the logs. `issues.json` holds them for each linked issue, with the address, the time of the read, and the outcome of the last try.

- A failed try keeps the old values and their time. The outcomes are no answer, a server that is restarting or busy (5xx and 429), a certificate that the Mac does not trust, a certificate other than the one that the connection trusts (below), a refused token (401), no permission (403), not found (404), a pull request, an answer that is no issue, such as a sign-in page with status 200, and a token that the keychain did not give, which sends no request.
- 💡 **An older result never replaces a newer one**, neither the values nor the last try. The app and `kan` can read an issue at the same time and save in the other order. A saved time that is still to come is from a clock that was wrong, and does not count.
- 💡 **Losing the file costs only the copy.** A damaged file counts as missing and is replaced. One from a newer version stays as it is. The board shows the links either way.
- 💡 **Each write drops the issues that no task links to**, apart from those that a branch names (below). It reads `tasks.jsonl` under `issues.lock` for that. A command links first and saves the values after, so a new link is there by then. If saving fails, the link stays and `kan` prints a warning.
- `TaskView.issue` has the link and the copy. `kan list`, `kan show`, `kan handoff`, and the board read only this file and ask no server.

**`kan claim <issue>`** looks for a task first and asks the server only when there is none.

1. One open task has the issue: the session claims it, without a request.
2. Several open tasks have it: the command lists them and fails.
3. 💡 Only done tasks have it: the command lists them, mentions `kan reopen`, and creates nothing. A second task for a finished issue is seldom what the agent wants, and `kan claim --new` with `kan link` still makes one.
4. No task has it: `kan` reads the issue, then creates, links, and claims a task in one append, with the issue's title. When the issue cannot be read, it creates nothing.

**While the app is open, it reads the linked issues again.** `Issues::refresh` reads each issue of the unarchived tasks once, however many tasks share it. The same round asks for what branches name (below). The app starts a round at launch, every 5 minutes, when a server is connected or gets a new token, on **Refresh** (⌘R), and when you return to the app. `kan` never refreshes.

- 💡 **A return reads only the issues of open tasks**, those that are not done. The issue of a done task seldom changes, so it waits for the 5 minutes, a launch, or **Refresh**.

- 💡 **A round after a return needs 30 seconds since the last round that got an answer ended.** Changing an issue in the browser takes longer than that, and switching between two apps does not.
- 💡 **A round in which a server did not answer at all is tried once more after 15 seconds**, for the issues that got no answer. Right after the Mac wakes, or after a login, the network may not be up yet, and every card would keep its triangle for up to 5 minutes. The second try is the last one, and neither counts for the 30 seconds of a return.
- 💡 **The 5 minutes leave out the time the Mac sleeps**, because right after it wakes no server can be reached yet. Your return to the app reads the issues then. macOS may add up to 30 seconds, to wake the app together with other timers.
- **Without a connected server that has linked tasks, or tasks whose branch may name an issue of it, nothing runs**: no request, no read of the keychain, and no timer.
- **One round runs at a time.** A second start joins it. **Refresh Issue** reads one issue at once beside a round, because the round may have to wait for a server that does not answer. It works for an archived task too.
- **Each server has its own thread and its token is read once per round**, so a server that is down does not delay the other one. The first request goes alone. After it, up to 4 run at once.
- 💡 **A failure of the server costs one request and not one per issue.** A refused token, an untrusted certificate, or a changed one ends the round for that server, and every issue left gets the same outcome without a request. No answer, a busy server, no permission, and an answer that is no issue can also belong to one issue. So the round asks the server itself once, as Settings does. If that fails too, every issue left gets that outcome. If it works, the failure stays with its issue. When the check fails after the server gave an issue, the round ends for that server. The issue and the ones left keep what they had, so the next round asks for them first: a busy server turns away whichever request comes after its limit, and a try marked there would leave that issue unread behind the others. When a second issue gets no answer or a busy one after a check that worked, the round ends too, and that issue keeps its failure, because it may be the issue's own.
- 💡 **A server that fails after it gave an issue ends the round in the same way**, unless it refuses the token. A server that limits requests would otherwise mark every issue that it did not get to, and those would count as tried.
- 💡 **“Not found” for the first issue also asks the server.** A proxy or a wrong base path answers 404 for everything, and every card would read “Not found”. Once the server has answered, a 404 belongs to its issue.
- **A server that is disconnected or replaced during a round** gets no more requests, its check included. Before each request, the round makes sure that the settings still hold the server it started with, and the save drops what that server answered. A new token is a new connection with a new ID, so an old token is never sent after it.
- **The issue with the oldest try comes first**, so each gets its turn, also when every round ends early. A request that was on its way when the round gave up on its server leaves the issue as it was. When a server failed as a whole, all its issues have the same try, and the one with the oldest values comes first.
- **The copy is saved as the round goes**, after the first outcome and then at most once a second. A round that is cut off keeps what it has read. When a save fails, the round ends.
- **Quitting** starts no more requests and saves nothing more. It waits only for a save in progress, because `issues.lock` is a file that only its writer removes.

**The app suggests a link when a branch names an issue** (`issues/branch.rs`). An open task without an issue has a suggestion once the connected server has confirmed that the issue exists. Kanban never links by itself. You link the issue, or say that the task is not about it. The branch is the one that the card shows.

A branch only has candidates, the keys that it may name.

| Branch | Candidate |
|---|---|
| `fix/AUTH-123-redirect`, `dana_AUTH-123` | `AUTH-123`. A key in capitals counts anywhere |
| `feature/auth-123` | `AUTH-123` |
| `MY_PROJ-12`, `feature_AUTH-12` | `MY_PROJ-12` and `AUTH-12`. 💡 In capitals, `_` joins the words of one key, because Jira allows it in a project key, so `FIX_AUTH-12` is one key too. After a word with a lowercase letter, `_` ends the word, as `-` does |
| `update-api-2` | None. 💡 A key in another case has to begin a part of the path, because this is a second try and not issue 2 of a project API |
| `52-new-tokens`, `fix/52`, `issue-52` | Issue 52 on Gitea. The number has to begin a part of the path, alone or after `issue` |
| `KAN-33`, in any case | None. It is always Kanban's own task |
| `utf-8-names`, `release-2`, `v2-3` | `UTF-8`, `RELEASE-2`, and `V2-3`. They have the form of a Jira key, and only the server knows that there is no such issue |
| `2026-12-plan`, `release/2`, `release-1.2` | None. These are a date and versions |

- A branch has at most three candidates, because each one costs a request. Those for Jira come first, then those for Gitea, each in the order of the branch. The app suggests the first one that the server confirmed and you did not decline.
- **A number has no repository, so Kanban takes it from the Git remote `origin`.** Without that remote, or with one on another server than the connected one, there is no candidate. For an `http` or `https` remote, the host, the port, and the base path have to match. The scheme does not count, because a server can answer to both.
- 💡 **For an SSH remote only the host counts**, also for `git+ssh://` and `ssh+git://`, which Git takes for `ssh://`. Its port is not the one of the web server, and Gitea leaves the base path out of SSH addresses. A server with another name for SSH, or with an alias in `~/.ssh/config`, gets no suggestions. Linking by hand still works.
- **A remote can hold a password.** Kanban drops the user name and the password when it reads the remote. It keeps the rest in memory and never saves it. No request has it, apart from the owner and the repository of the issue.
- 💡 **Git runs once per repository, and again after 5 minutes at the earliest.** A reading of the board starts Git for up to 8 repositories that are due at once, and they share 300 ms. The others keep what they had, and later readings of the board start them, so 20 new repositories take three readings. When Git takes longer, the board goes on without that remote, and a later reading of the board uses the answer. Git that still runs after its 300 ms is on a volume that does not answer. It cannot be ended, so it gives up its place. Git runs only for a branch with a number, and only while a Gitea server is connected.

**A round asks for each candidate once**, however many branches name it, and not at all when a task links to that issue already. The rounds at launch, every 5 minutes, after a return, and on **Refresh** ask for candidates. The try after 15 seconds and **Refresh Issue** do not. The rules above for a server that is down, busy, refuses the token, or is replaced count the linked issues and the candidates together, so a candidate that a busy server turned away keeps its place too. Linked issues come first, and among each the one with the oldest try.

- 💡 **An answer about a candidate counts for an hour**, also that there is no such issue. A branch like `utf-8-names` therefore costs one request an hour and not one every 5 minutes. When its “not found” is the first answer of a round, the round also asks the server, as above. An issue that is created after its branch shows within an hour, and **Link Issue…** finds it at once. A problem of the server or the token says nothing about the issue, so the next round asks again.
- A new branch waits for the next round, which is at most 5 minutes away while the app is open.
- 💡 **The answers are in a `candidates` section of `issues.json`**, each with the ID of the connection that gave it. A new server or a new token can give other answers, so Kanban asks again then. A round that asks for candidates drops those that no branch names any more, and all of them while the suggestions are off. A version without the section drops it on its next write, which costs one more request for each. 💡 Only a board that suggests issues reads the section, so that thousands of answers cost nothing while the suggestions are off.
- A confirmed issue that the server no longer finds, or no longer shows to the token, is not suggested. When the server does not answer, the suggestion stays.

💡 **Declining is history, like every other decision about a task.** `decline` is an op in `tasks.jsonl`, so it survives the loss of `issues.json` and an app of another version. Only you can decline, with **Not This One** and without a session. Every `unlink` counts as a decline too, also `kan unlink` by an agent, because the branch still names the issue that was taken away. A link that replaces another one does not. Both hold for one task and one issue, with the key that the server uses.

💡 **The setting is one of the app** (Settings › Issues & Pull Requests, [M2 app UI §4.14](m2-app-ui.md#414-settings--issues--pull-requests-m5)), in its own defaults, because only the app asks for suggestions. It is on until you turn it off. `Board` starts without suggestions and follows `set_suggests_issues`. Turning it off hides them at once, and a round that is running asks for no more candidates.

`kan` shows no suggestions and never asks for one, and its JSON has no field for them.

💡 **The address that the app opens is built from the connected server's address and the key.** Without a connected server it is the one that the server gave when Kanban last read the issue. Only an `http` or `https` address with a host opens or can be copied, because the logs and `issues.json` can be edited.

`tasks.lock` is never held during the request. `Kanban::claim_issue` runs once before it and once after, and looks for a task under the lock both times, so two agents that claim a new issue at once share one task.

💡 **An issue that moved keeps its link.** Jira answers an old key with the issue under its new key, and Gitea redirects a renamed repository. A new link stores the key that the server answered with. An existing link stays as it is, because the log is history. When Kanban next reads the issue under the old key, the copy records the new one, and from then on `kan claim` finds the task by either key. Before that read, a claim by the new key finds no task and creates another one.

**Servers.** `issue-servers.json` holds at most one Jira, one Gitea, and GitHub (§5.9), each with its base address, a random ID, and the certificate that the connection trusts, if any (below). The rules for its writes and versions are those of `projects.json` (§5.7), under `issue-servers.lock`. It never holds a token. GitHub's address is always `https://github.com`. 0.14 keeps the `github` field among the fields that it does not know when it writes the file.

- `CheckedServer::check` asks the server and saves nothing. For Gitea it uses `/api/v1/repos/issues/search?limit=1`, which needs only issue: Read, and for Jira `/rest/api/2/myself`. `Issues::save` takes only a checked server. It replaces the connection that the system had and deletes that token. The certificate that the check trusted is saved with the server.
- 💡 The two are apart so that a cancel can stop the save. A request can't be stopped, and a connect that also saved could finish after the user cancelled it.
- `Issues::disconnect` deletes the token first and then the address. The links and the copies stay.

**Tokens are in the login keychain, through `/usr/bin/security`.** The app is signed ad hoc, so each release has a new code identity. In a test on 2026-12-21 with two builds of a probe app, the second build could not read an item that the first had saved without a password dialog. The data protection keychain refuses an ad-hoc signed app (`-34018`). The identity of `security` does not change with an update, and `kan` reads the token the same way.

- **The cost** is that any program running as you can read the token while the keychain is unlocked. The Gitea token needs issue: Read, and repository: Read for pull requests (§5.9). A Jira token has all of its owner's permissions. A GitHub token is a classic one with the `repo` scope (§5.9), which can also write.
- **An item belongs to one connection and one address.** The settings file is not protected. With the ID alone, an edit of the address there would send the token to another server.

  | Attribute | Value |
  |---|---|
  | Account | The ID of the server, which is random and new for each connection. Kanban and Kanban Dev have different IDs, and neither can overwrite or delete the other's token |
  | Service | `io.github.benny123tw.kanban.issues`, a space, and the base address, such as `https://jira.example.com/jira`. The address is normalized: the scheme and the host in lowercase, no default port, and no slash at the end |
  | Kind | `Kanban issue token` |
  | Name | `Kanban: ` and the host, for people |

  - Reading matches the account and the service. An edited address finds nothing, and the error says to connect again in **Settings › Issues & Pull Requests**. The same address in another spelling still works.
  - Deleting matches the account and the kind, so a token does not stay behind when its address was edited.
  - ✅ `security` ignores every other attribute, such as the comment or the generic one, when it gets both an account and a service. That is why the address is in the service. Checked on macOS 26.5.1 with a temporary keychain.
- **The token goes in through standard input**, as hex in a line for `security -i`, because the arguments of a process are public. `security -i` can exit with 0 when the command in it failed, so a write counts only when the token reads back.
- **A locked keychain is an error, not a dialog.** `security` would open a password dialog and wait for it, so Kanban first asks `SecKeychainGetStatus`, which never does. `security` also has 10 seconds.
- `Token` prints as `Token(hidden)`, and nothing that `security` prints reaches an error.

**The app connects in Settings › Issues & Pull Requests** ([M2 app UI §4.14](m2-app-ui.md#414-settings--issues--pull-requests-m5)). `Board::issue_connections` returns an `IssueConnections` for the data folder of the board, so Kanban Dev and a board with `--data-dir` have their own servers and tokens. It holds no lock of the board, and every call but `servers` can wait 10 seconds or more, so the app makes them off the main actor. `save` and `disconnect` take the path of every other write of the app, which quitting waits for.

| Call | What it does |
|---|---|
| `servers()` | Reads `issue-servers.json`: for each server its connection's ID, the system (`ServerSystem`: Jira, Gitea, or GitHub), and the address with its host, whether others on the network could read a token sent to it, and the page where a user creates a token |
| `check(system)` | Asks a connected server whether it still takes the token |
| `connect(system, address, token, trusted)` | Checks a new server and returns a `CheckedIssueServer`, which has no fields for the app to read. It is the only call that takes a token. `trusted` is a certificate that the connection accepts beside those that macOS trusts |
| `check_certificate(system, certificate)` | Checks the connected server with its token, trusting `certificate` in place of the connection's, and returns a `CheckedIssueServer` |
| `save(checked)` | Saves that server, its token, and the certificate that it trusts |
| `stop_trusting(system)` | Deletes the trusted certificate. The connection keeps its ID and its token |
| `disconnect(system)` | Deletes the token, then the address and the trusted certificate |

- No record, error, or description has a token. `issue_server_address` reads an address while the user types it, without a request.
- An error is `Address`, `Token`, `Other`, `UntrustedCertificate`, or `CertificateChanged`, with a text to show. The first three say which of the two fields is wrong. A server that didn't answer is `Other`, because the address can be right. The last two carry a certificate that the user can trust, with whom it was issued to and by, its dates, and its SHA-256. A certificate that can't be trusted is `Other`. The texts are those of `kan` without the sentence that points to Settings › Issues & Pull Requests, and with the permission below when a server didn't answer.
- The app checks that its data folder exists before each call, as the board does before each read. A folder that is gone is therefore an error, not a folder without servers, and no token is sent then.
- `BoardSnapshot.linked_tasks` counts, for each system, the tasks with an issue that are not archived. `candidate_tasks` counts those whose branch may name an issue of a connected server.

**The board shows and changes the links through `Board`.** `BoardSnapshot.issue_servers` lists the connected servers. `TaskView.issue` has the system, the key as Kanban shows it, the last values with their time, the last try with its problem, the address, and the host of the connected server, which is empty without one. `TaskView.suggestion` has the system, the key, the values, and the branch, and is never set together with `issue`. These calls can wait for a server or the keychain, so they do not hold the lock of the board, and the app makes them off the main actor.

| Call | What it does |
|---|---|
| `read_issue(text)` | Reads the issue that a typed key or address names, and saves nothing. Its error says whether the text, the settings, or the server is the reason |
| `link_issue(task, issue)` | Links a task to an issue that `read_issue` read, and saves its values |
| `unlink_issue(task)` | Unlinks a task |
| `link_suggested_issue(task, key)` | Links a task to the issue that the board suggests, with the values that it shows and without a request. It fails when the board no longer suggests that issue, or when the task got another one meanwhile |
| `decline_suggested_issue(task, key)` | Never suggests that issue for the task again |
| `set_suggests_issues(on)` | Turns the suggestions on or off. It returns at once |
| `refresh_issues(which)` | Runs a round for `All`, `OpenTasks`, or `Unanswered`, or reads the issue of one `Task`. `All` and `OpenTasks` also ask for what branches name. True when a server did not answer at all |
| `stop_refreshing_issues()` | Ends every refresh for good, and returns when no save is running |

The app checks its data folder before each of these too, so a folder that is gone is an error there and not a board without servers. The texts of `read_issue` are those of `connect` for the same problem.

**Requests** are GET only, one for each issue. ⚠️ No real server has answered yet. The paths and the answers follow the documentation of Jira Data Center and Gitea, and the tests use a server on the local machine.

- **The token goes to the configured origin only.** Kanban follows up to 3 redirects itself, and none to another scheme, host, or port.
- **One deadline of 10 seconds** covers the lookup of the host, the redirects, and the body. A body can have 2 MiB.
- **Everything in an answer is untrusted.** The values are printed in a terminal and put in a handoff, so control characters and invisible ones are removed, line breaks become spaces, and a text ends after 300 characters. The invisible ones are `Default_Ignorable_Code_Point` of Unicode. They can turn the direction of a line, or carry text that an agent reads and nobody sees. U+200D and U+FE0F stay for emoji, and U+200C for Persian and some scripts of India. The address of an issue comes from the base address and not from the answer.
- **macOS decides which certificates to trust**, so a private certificate authority works once the Mac trusts it. When macOS refuses one, the user can trust that one certificate for the connection (below). There is no way to turn the check off. An `http` address works, and the app warns when `ServerAddress::is_exposed` says that others could read the token. That is every `http` address except this Mac's own: `localhost`, a name that ends in `.localhost`, `127.0.0.0/8`, and `::1`. A private network address such as `192.168.1.5` is exposed, because other devices share that network.
- **macOS asks before the app may reach the local network**, since macOS 15, and a self-hosted server is often there. `NSLocalNetworkUsageDescription` gives the reason in that dialog. From Apple's [TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy):
  - A plain connection needs only that key. `NSBonjourServices` is for Bonjour, and macOS has no multicast entitlement.
  - macOS can refuse the first connection before the user has answered, and nothing tells the app whether it has the permission. Kanban therefore doesn't guess. The app's text for a server that didn't answer names the permission, unless the address is this Mac's own.
  - `kan` in a terminal or over SSH needs no permission, so its text stays “{host} didn’t answer.” A `kan` that an agent runs inside a desktop app counts as that app, which then needs the permission itself.
  - ⚠️ macOS recognizes an app by its code signature, and Apple says that this is reliable only with a signature that Apple issued. Kanban is signed ad hoc, so after an update macOS may ask again, or keep an entry that no longer applies.
  - **Not run:** the dialog, a refusal, and what an update does to the answer. They need the app and a server on the local network.
- **Proxies** come from the usual variables, such as `HTTPS_PROXY`. The sandbox of Claude Code sets them, and lets a command reach the network only that way.

**A certificate that macOS refuses can be trusted for one connection** ([#255](https://github.com/benny123tw/kanban/issues/255)). A company's Jira can have a certificate that browsers accept and macOS refuses, such as one valid for more than 825 days, which macOS calls “not standards compliant”. The user can't change the server, and trusting its authority in the keychain changes the whole Mac and needs an administrator.

- **When it is offered**: macOS refuses the certificate of the server, the certificate names the host of the address, and today is within its dates. It names the host with a DNS name or an IP address among its alternative names, or with its common name when it has no extension of alternative names at all, and a `*` stands for one label under a name with a dot. A certificate with an extension twice is not read, as RFC 5280 forbids and macOS refuses. A certificate for another name keeps the error and offers nothing, and so do one that has expired, `http`, and a server that doesn't answer. A certificate that macOS reports as revoked is never trusted. Kanban knows only what macOS reports, so it can't tell of a revocation that macOS didn't check.
- 💡 **`*.co.uk` passes the name check.** Kanban carries no list of public suffixes, which would grow `kan`. The check decides only what is offered: the user still compares the SHA-256, and the trust holds for one certificate and one connection.
- **What is trusted** is the SHA-256 of the server's own certificate, not its authority, which could issue others. Kanban saves it as `trusted_certificate` with the connection in `issue-servers.json`, with its dates for Settings. It is no secret, so it stays out of the keychain, and `kan` uses it too. Nothing on the Mac changes.
- **macOS is asked first.** The verifier of the connection (`tls.rs`) passes what macOS accepts. Only when macOS refuses the certificate does it compare the SHA-256, the name, and the dates. The signatures of the handshake are checked with the key of the certificate either way, so the server has to hold its key.
- **The error says why macOS refused**, in plain words, in this order: a name that isn't the host's (“it was issued for other.test, not jira.acme.test”, with at most three names and then “and 2 more”), expired or not valid yet (from the dates of the certificate), issued by an authority that the Mac doesn't trust, and valid for too long. Any other reason gets the general sentence.
- **“Valid for too long” only for an issuer that the Mac trusts.** macOS reports its limit of 825 days (code `-67901`) before an issuer that it doesn't trust, so an attacker's long-lived certificate would read like the company's. Kanban then asks macOS again with the rules for any certificate (`SecPolicyCreateBasicX509`), which have no limit on the days. When that refuses the issuer too, the error names both reasons. ⚠️ An authority that Keychain Access trusts only for SSL reads as one that the Mac doesn't trust.
- **The certificate is trusted only once the connection works.** **Trust and Connect** checks the server again with the token and the certificate, and saves both only when that works. A connection whose certificate macOS accepts saves none, whatever the button. Cancel saves nothing.
- **Only a click trusts.** Return doesn't press **Trust and Connect**, **Trust Certificate**, or **Trust New Certificate**. Each stays off for a second after a certificate appears or takes the place of another, and trusts only the certificate that was on screen when it was clicked.
- 💡 **Change Token keeps it**, when the address stays the same. **Stop Trusting** and **Disconnect** delete it. A new connection to the same address starts without it.
- **A refused certificate on a connection without one** has **Review Certificate…** in Settings too, such as after **Stop Trusting**. **Trust Certificate** checks the server with the token that the connection has, so no new token is needed.
- A `trusted_certificate` that Kanban can't read counts as none, and the rest of `issue-servers.json` stays readable.
- **When the server shows another certificate** that macOS refuses too and that could be trusted, the outcome is `certificate_changed`. It ends the round like a refused token, and the linked issues keep their values. Settings, the card, and `kan` say that the certificate changed. **Review Certificate…** shows the old and the new certificate. **Trust New Certificate** checks the server with the new one, then saves a new connection, so the refresh and the link sheet start again as after a new token. It does so only while the connection is still the one whose certificate the user reviewed.
- 💡 **When macOS accepts the new certificate, it works, and the trusted one stays** until **Stop Trusting** or its date. A check never writes the settings, and the old certificate is accepted only from that server.
- ⚠️ `issues.json` written by this version can have `certificate_changed`, which 0.12.0 doesn't know. It drops that entry, which is a copy, so the next round reads the issue again.

💡 **The HTTP client is ureq with rustls.** The certificate check of macOS came first, then the size of `kan`, then Rust 1.85.

| Client | An empty program grows by | Result |
|---|---|---|
| ureq with native-tls | 0.37 MB | Rejected. It uses Secure Transport, which has no TLS 1.3, so it cannot connect to a server that allows only that |
| ureq with rustls, ring, and `rustls-platform-verifier` | 1.15 MB | Chosen |
| The same with aws-lc-rs instead of ring | 1.63 MB | Rejected for its size. rustls prefers it for its post-quantum algorithms |
| The `curl` of macOS | 0 | Rejected. It trusts its own list of certificates first |

`kan` grows from 1.55 MB to 2.84 MB. `kanban-hook` does not change, because the network code is in `kanban-issues` and the hook links only `kanban-core`.

- 💡 **ureq's settings have no place for a verifier of Kanban's own**, so `tls.rs` ends ureq's chain of connectors with a TLS step of its own, which is ureq's rustls step with Kanban's verifier. `certificate.rs` reads the names and dates of a certificate with a small DER reader, so no crate was added. `kan` went from 2.86 MB in 0.12.0 to 2.83 MB, because ureq's own TLS step is no longer linked.

### 5.9 Pull requests (🧪 M6, `pulls.rs` and `crates/kanban-issues/src/pulls.rs`)

A task has the pull requests of its branches, with the checks of their head commit and their reviews ([roadmap M6](roadmap.md)). Gitea came first, and step 4 adds github.com beside it. The types name the host, and Kanban's words are neither host's. Kanban only reads pull requests. It never comments, approves, merges, or runs a check again.

Step 1 is the core, the round in `kanban-issues`, and `kan`. Step 2 is the app: the card, the detail, Settings, and the rounds ([M2 app UI §4.17](m2-app-ui.md#417-pull-requests-m6)). Step 3 is Catch Up and archiving. Step 4 is GitHub (below).

**A pull request belongs to a task when its source branch is one of the task's branches**, in the repository of that branch's `origin` on the connected Gitea server, or on github.com while GitHub is connected. Kanban asks nothing.

- 💡 **Every branch counts**: the branch of each of the task's sessions with its repository, and every binding. A task whose sessions moved to a second branch has the pull requests of both. `main` never counts (`git::is_default_branch`).
- 💡 **A pull request from a fork is not found that way.** Its source branch is in another repository, and a branch of the same name there says nothing about the task. **Add Pull Request…** adds one by its address. Neither is one pushed with AGit, which has no branch.
- 💡 **The source branch is the head's `label`, and its `ref` only without one.** Gitea gives `refs/pull/N/head` as the `ref` once the branch is deleted, as it often is at a merge, and keeps the branch in `label` (`services/convert/pull.go`, lines 110–111 and 225 of v28.5.0, and 89–90 and 196 of v1.22.6). `label` is empty for AGit.
- 💡 **A task keeps what was found for it.** A listing records the tasks that had its branch, so a task keeps its pull requests when its sessions leave the logs after 30 days (§7.1) and its branch with them.
- 💡 **A branch of the same name brings no pull request that was merged or closed before the task began**, such as an old one on a reused `fix/typo` or a bound `develop`. Gitea's `closed_at`, or `merged_at`, says when. One added by hand always counts.
- Several tasks can share a pull request, and a task can have several.
- **The card shows the one that most needs you**, in this order: checks failed, changes requested, conflicts, checks running, waiting for review, approved, merged, closed. The others count as “+N”. One that was never read comes last. `TaskView.pulls` has them in that order.

**Added and hidden by hand is history.** `add_pull` and `decline_pull` are ops in `tasks.jsonl` (§5.4), with the pull request in `pull`, such as `gitea:acme/web#482` or `github:acme/web#482`. For one task and one pull request, the last of the two decides. Only you write them, without a session, as with `decline`. They say something about the task and are not work on it, so they have no timeline row.

- A hidden pull request stays hidden when a later listing finds it again. Adding it shows it again.
- **Keys** are stored with the host, `gitea:acme/web#482`, and shown without it, so `acme/web#482` on each host are two pull requests that show the same key. The app tells them apart by the stored key (`TaskPull.id`). The repository keeps its case and compares without it, as Gitea's issue keys do. `IssueServers::pull_at` takes an address on the connected Gitea server, `…/acme/web/pulls/482`, or on github.com while GitHub is connected, `https://github.com/acme/web/pull/482`, also with `/files`, `/commits`, or `/checks` after it, with or without a query, a fragment, or a slash at the end, under the rules of §5.8 for addresses.

**The values are a copy in `pulls.json`.** It sits next to `issues.json` and has a lock of its own, `pulls.lock`.

- 💡 **A file of its own and not a section of `issues.json`**, because `issues.json` of 0.13 has no place for unknown sections, so its next write would drop the pull requests. Issues and pull requests are also read in rounds of their own, and neither waits for the other's lock.
- `pulls` holds each pull request: its title, address, state (open, merged, or closed), whether it is a draft, its source and target branches, whether it comes from a fork, whether it has conflicts, its head commit, the checks of that commit (name, state, address, and its ID), its reviewers (name, verdict, and the ID of the review), when it was merged or closed, the time of the read, the time of the first read (`first_read_ms`, for Catch Up), and the last try.
- `branches` holds what each listing found for a branch: the repository ID, the branch, the ID of the connection, the pull requests, the time, and the tasks that had the branch. `servers` holds each host's last try of a round (below), with the ID of the connection and, after a rate limit, the time before which no round asks again (`not_before_ms`). 0.14 wrote one `server` for Gitea, which this version still reads.
- 💡 **Each check result and each verdict has the time that Kanban first saw it** (`seen_ms`), so that Catch Up in step 3 can list exactly what is new. A check result is the same one while its name, its ID, and the head commit stay. Gitea gives a check that runs again a new ID, so a run that fails again is new. Its ID counts only on one commit, because Gitea numbers the results of each commit from 1. A verdict is the same one while it comes from the same review.
- 💡 **Each status has the time that Kanban first saw it** (`since`). A status keeps its time while it holds for the same reasons or for fewer of them. When one of two failed checks passes on a second run, checks failed keeps its time, and when a new check fails, the time is new. The reasons of checks failed are the head commit and each failed result, those of changes requested and approved each review, and that of checks running the head commit.
- 💡 **A listing keeps the pull requests of the listings before it**, because a listing has only the open pull requests and the latest closed ones. A merged pull request stays with its branch.
- 💡 **A listing counts only for the connection that made it.** A new server or a new token lists again. Disconnecting hides what was found by branch, and keeps the pull requests added by hand with their last values.
- The rules of `issues.json` hold. A failed try keeps the last values and their age. An older result never replaces a newer one, and a time still to come does not count. A damaged file counts as missing, one entry that cannot be read costs only itself, and one from a newer version stays as it is.
- **Each write drops the listings whose tasks are all gone from `tasks.jsonl`, and the copies that no listing has and no task added.** It reads `tasks.jsonl` under `pulls.lock` for that. Tasks stay in the log, so this drops only what a lost log or a listing for no task leaves.
- `kan list`, `kan show`, `kan handoff`, and the board read only this file and ask no server. The handoff names each pull request with its title, its statuses, the age of the read, its address, and each failed check with its address.

**The setting “Show pull requests from the task's branches”** is on until you turn it off. Off, nothing is found by branch and no repository is listed. The pull requests added by hand still show and are still read.

- 💡 **It is in `issue-servers.json`, as `"pulls_from_branches": false`**, and not in the app's defaults like the suggestions of §5.8, because `kan` follows it too. On removes the field. A version without the setting keeps it, as it keeps every field it does not know. `IssueServerStore::pulls_from_branches` reads it and `set_pulls_from_branches` writes it.

**A round** is `Issues::refresh_pulls`. It reads what `BoardLogs::pulls_to_read` chose, which needs the `origin` of each repository, as suggestions do (`pull_remotes_to_read` names them for `GitRemotes`).

- **It reads the pull requests of the open tasks, then those that keep a done task out of automatic archiving (below), and last the closed ones of open tasks**, each time the one tried longest ago first. Archived tasks wait until they are restored. 💡 A done task's pull request that was never read holds its task, so the round reads it. One that no longer holds is not read again, such as one the server could not find, so a board of such tasks has nothing to read and no timer.
- **It runs when the issues do** (§5.8): at launch, every 5 minutes, on a return after 30 seconds, on **Refresh**, and once more after 15 seconds when the server did not answer. With nothing to read on a connected Gitea server or GitHub, there is no round, no timer, no request, and no keychain read.
- 💡 **It runs after the issue round for the same server, and not beside it.** Each sends up to 4 requests at once, and together they would send 8 to one server.
- **First, and alone, `GET /api/v1/repos/search?limit=1`.** Only a token with repository: Read may ask it, and it needs no permission on any repository, so a 403 there is the token's (below).
- **Then each repository of an open task's branches is listed**: `GET /api/v1/repos/{owner}/{repo}/pulls?state=open&sort=recentupdate&limit=50&page=N` while `X-Total-Count` says there are more, up to 3 pages, and one page of `state=closed`. 💡 Gitea's API cannot filter by source branch, so Kanban lists and compares. The closed page finds a pull request that was opened and merged between two rounds, or before the first one.
- **Then the pull requests are read**: `GET …/commits/{sha}/status?limit=50` for the latest state of each check of the head commit, and `GET …/pulls/{n}/reviews?limit=50`. One that is in no listing, such as one added by hand or one merged since, also takes `GET …/pulls/{n}`.
- 💡 **Reviews come oldest first, so with more than one page the round reads the last two.** `X-Total-Count` gives the number of reviews, and the first page how many a page holds, because an admin can make it smaller than 50. Gitea leaves the pending reviews of others out of a page, so the round can ask for a page past the last one, which costs a request and finds nothing.
- 💡 **The pull requests that a listing shows as new, or as changed since they were read, come first.** A new commit, a review, or a comment changes Gitea's `updated_at`, a check does not, so the others are read too. Then come those chosen above.
- 💡 **A merged or closed pull request that a listing shows as it was read needs no more requests.** A closed one that is opened again shows up in the open listing. One added by hand is in no listing, so a closed pull request of an open task is read again once an hour, in the last places.
- 💡 **The numbers.** A round lists up to 10 repositories, those listed longest ago first, and reads up to 30 pull requests (`PULLS_PER_ROUND`), those that a listing found among them. Those left wait for a later round, where the one tried longest ago comes first. A listing costs 2 to 4 requests, and a pull request 2 to 5: 2, one more when no listing had it, and one or two more for more than one page of reviews. Two repositories and three open pull requests cost 1 + 4 + 6 = 11 requests every 5 minutes. A round costs 191 requests at most. After the first request, up to 4 run at once.
- **Failures.** When the first request fails, a server that did not answer or was busy leaves every pull request as it was, and the next round asks again. Any other failure, such as a refused token, a certificate, or no permission, goes to every pull request to read, without a request. After the first request worked, no answer, a busy server, a refused token, or a certificate ends the round, the pull request that got it keeps it, and the server's try records it. 💡 The server's try is recorded when its round ends, because a listing without an answer leaves no pull request with a try, and the retry after 15 seconds looks for one. A pull request that is not found, or that the token may not read, keeps that failure as its own, and the round goes on. So does a repository, which keeps its last listings.
- The copy is saved as the round goes, at most once a second. Before each listing and each pull request, the round makes sure that the settings still hold the server it started with, and the save drops what another server answered. Quitting waits only for a save in progress, as in §5.8.

**What Kanban makes of a Gitea answer**, in its own words (GitHub's is below):

- **State**: `merged` is merged, and otherwise `state` is open or closed.
- **Conflicts**: an open pull request that is not a draft and that Gitea says is not `mergeable`. ⚠️ Gitea says that too for a moment while it checks a new commit, and the next round corrects it.
- **Checks**: `pending` is running, `success` and `warning` passed, `error` and `failure` failed, and `skipped` skipped. A state that this version does not know is left out. Only an `http` or `https` address of a check is kept.
- **Reviews**: each reviewer's latest review that approves, asks for changes, or asks for a review decides, unless it was dismissed. A request after a review makes the reviewer one that the pull request waits for again. Comments and pending reviews say nothing. A reviewer's name is the full name, or the login without one.
  - 💡 **Latest is in Gitea's order**, by `submitted_at` and then by ID. `submitted_at` is the time the review was created (`services/convert/pull_review.go`, line 37 of v28.5.0), and the list comes in that order (`FindReviews`, `models/issues/review_list.go`, lines 120–129). A pending review that is submitted keeps its ID and its time, and the submit deletes that reviewer's open request (`SubmitReview`, `models/issues/review.go`, lines 474–538).
  - 💡 **Who is asked comes from the requests among the reviews**, not from `requested_reviewers`. Gitea puts there everyone whose latest review approves, asks for changes, asks for a review, or only comments (`GetReviewsByIssueID`, lines 162–187 of `review_list.go`), so a reviewer who commented would read as one who hasn't reviewed. A team asked to review waits, from its request or from `requested_reviewers_teams`.
- **Waiting for review**: open, with nobody who approved or asked for changes.
- Everything is untrusted, as in §5.8: control and invisible characters go, a text ends after 300 characters, and the address of a pull request is built from the configured server and the key.

**Which token scope pull requests need** (the open question of the roadmap). **Answer: repository: Read.** A token that has only issue: Read, as M5 asked for, gets 403 for pull requests, their reviews, and commit statuses. From Gitea's source, `routers/api/v1/api.go`:

| Release | `tokenRequiresScopes` | Read for a GET / the 403 | `/repos` group that requires `AccessTokenScopeCategoryRepository` | Its `/pulls`, reviews, combined status | Issue group that requires `AccessTokenScopeCategoryIssue` |
|---|---|---|---|---|---|
| v28.5.0 (2026-12-17, the latest) | line 340 | 354 / 368 | 1310 (`/search` at 1311) to 1627 | 1514, 1532, 1565 | 1643 (`/issues/search` at 1644) to 1766 |
| v1.27.3 (2026-08-29) | 323 | 337 / 351 | 1231 (1232) to 1537 | 1428, 1446, 1475 | 1553 (1554) to 1673 |
| v1.22.6 | 296 | 310 / 324 | 1130 (1131) to 1368 | 1276, 1292, 1318 | 1380 (1381) to 1491 |

- The 403 says “token does not have at least one of required scope(s)”. A GET needs the Read level, and a POST, PUT, PATCH, or DELETE the Write level.
- 💡 **What Kanban records.** A 403 for the first request of a round is saved as the round's last try, `no_permission`, with the connection (`PullCopies::server_try` for the host). Every pull request to read gets the same outcome and keeps its values. Settings › Issues & Pull Requests shows “This token can’t read pull requests” with “Give a new token repository: Read as well as issue: Read” below the Gitea row. `kan show` says so under the pull requests.
- 💡 **Issues keep working with that token**, because their check and their reads need only issue: Read, and their round is a round of its own.
- **Not run:** a real Gitea server. The 403 and every answer above come from the source and from a server in the tests. Benny confirms them on a real server.

**GitHub (🧪 step 4)** is github.com, beside Gitea. Both can be connected, and one task can have pull requests on both. GitHub Enterprise Server is not in. GitHub brings pull requests only: no issues, no links, and no suggestions.

- 💡 **`ServerSystem` (Jira, Gitea, GitHub) names a connection, and `IssueSystem` stays Jira and Gitea**, so linking, suggestions, `kan link`, and the rounds of issues never meet GitHub. `IssueServers::pull_server(PullHost)` gives the server of a host.
- **The connection** asks only for a token. The address is always `https://github.com`, and the API `https://api.github.com`. The token is in the keychain like the others, under the address. Requests send `Authorization: Bearer`, `Accept: application/vnd.github+json`, and `X-GitHub-Api-Version: 2022-11-28`. Only the certificates that the Mac trusts count, so a refused certificate is never offered for trust. 💡 **A trusted certificate in the `github` entry of `issue-servers.json` is ignored** wherever a connection is made, because github.com's certificate is one the Mac trusts, and another one could only be someone else's. The check of Settings is `GET /user`, which any token may ask. 401 is a refused token.
- **Which token.** A classic personal access token with the `repo` scope reads private repositories, and one with no scope reads public ones. 💡 **A fine-grained token can't read checks**: GitHub lists the Checks API among what fine-grained tokens can't use ([managing your personal access tokens](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens)). So the connect sheet asks for a classic one, and **Open that page** opens `https://github.com/settings/tokens/new?description=Kanban&scopes=repo`. `repo` can also write, and Kanban sends only `GET`. An organization with SAML single sign-on needs the token authorized for it, and answers 403 without that.
- **Finding by branch** follows the rules for Gitea, with the `origin` of the branch on github.com: `https://github.com/acme/web.git`, `git@github.com:acme/web.git`, `ssh://git@github.com/acme/web`, or `ssh.github.com` on port 443, in any case (`GitRemote::repository_on_github`). `owner/name` is the repository's ID in a listing.
- **The requests** ([pulls](https://docs.github.com/en/rest/pulls/pulls), [check runs](https://docs.github.com/en/rest/checks/runs), [commit statuses](https://docs.github.com/en/rest/commits/statuses), [reviews](https://docs.github.com/en/rest/pulls/reviews)):
  - The round's first request is `GET /user`, alone, so a refused token costs one request.
  - One listing for each branch: `GET /repos/{owner}/{repo}/pulls?head={owner}:{branch}&state=all&per_page=100`. The owner in `head` is the repository's, so a fork's branch of the same name is not listed. 💡 **A round lists at most 10 branches** (`MAX_GITHUB_BRANCHES`), those listed longest ago first, across repositories. Clones of one repository with a branch of the same name share its listing. A repository's branches are listed in that order, and the first that fails ends the repository's listings: those before it are saved, and the others come first in the next round.
  - A pull request: `GET /repos/{owner}/{repo}/pulls/{n}`. 💡 A listing has no `mergeable`, so an open pull request needs this read to know whether it has conflicts. A merged or closed one doesn't.
  - Its checks: `GET …/commits/{sha}/check-runs?per_page=100&page=N` while `total_count` says there are more, up to 3 pages, then `GET …/commits/{sha}/status?per_page=100` for the statuses that older integrations set. 💡 **A 403 for the check runs costs only the check runs.** The pull request keeps its state, reviews, and statuses from the same read, with `checks_unreadable`, and GitHub's try is `no_permission`. The detail says “This token can’t read check runs. Use a classic token with the repo scope.” under **Checks**, and Catch Up never says that every check passed while it is set.
  - Its reviews: `GET …/pulls/{n}/reviews?per_page=100`. They come oldest first, so with more pages the round reads the last two, which the `rel="last"` of the `Link` header names.
- 💡 **The counts.** Each branch of an open task costs one listing. An open pull request costs 4 to 8 requests: the read, 1 to 3 pages of check runs, the statuses, and 1 to 3 pages of reviews. A merged or closed one that changed costs 3 to 7, and one that a listing shows as it was read costs none, as on Gitea. A round lists at most 10 branches and reads at most 30 pull requests (above), so it sends at most 1 + 10 + 30 × 8 = 251 requests, and a board with 3 branches and 3 open pull requests about 1 + 3 + 12 = 16. GitHub allows a token 5,000 an hour ([rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)), and a round runs every 5 minutes. ETags, which GitHub does not count when it answers 304, are a later improvement.
- **Rate limits make a busy server, not a token problem.** 429, or 403 with `retry-after`, `x-ratelimit-remaining: 0`, or “rate limit” in the body, is `unavailable`. The round stops, and GitHub's try records when to ask again (`not_before_ms`): after `retry-after`, else at `x-ratelimit-reset`, else in a minute, as GitHub asks when it says nothing ([rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit)). A round before then reads nothing from GitHub and sends it nothing. Another 403 is `no_permission`. 💡 **No wait is longer than an hour** (`LONGEST_WAIT_MS`), the period of GitHub's limits: a later time from a header is cut to an hour from now, and a saved time more than an hour ahead, which only a clock that changed can leave, is no wait. A wrong header or clock would otherwise stop GitHub's rounds for days, and **Refresh** would do nothing and say nothing.
- 💡 **A 404 for a listing is a token that can't see the repository.** GitHub answers 404, not 403, for a private repository that the token can't read ([troubleshooting](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api)). A listing asks for the `origin` of a branch that you work on, so the repository exists. A 404 or 403 for a listing, and a 403 for a pull request or its checks, make GitHub's try `no_permission`, and the round goes on. Settings shows “This token can’t read some pull requests or their checks” with “Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it” below the GitHub row, and `kan show` says so under the pull requests. A 404 for one pull request is `not_found` for it alone, as on Gitea.
- **What Kanban makes of GitHub's answer:**
  - **State**: `closed` with `merged_at` is merged. Otherwise `state` is open or closed. `draft` is a draft.
  - **Conflicts**: an open pull request that is not a draft, whose read says `mergeable: false` or `mergeable_state: "dirty"`. `null`, while GitHub computes it, is no conflict, and the next round asks again.
  - **From a fork**: `head.repo` is missing, as for a deleted fork, or is another repository than `base.repo`.
  - **Check runs**: `queued`, `in_progress`, `waiting`, `requested`, and `pending` are running. Then the conclusion: `success` and `neutral` passed, `skipped` and `stale` skipped, and `failure`, `timed_out`, `cancelled`, `action_required`, and `startup_failure` failed. A stale run is one that GitHub gave up on after 14 days. A state that this version does not know is left out. The address is `html_url`, or else `details_url`, under the rules for addresses.
  - **Commit statuses**: `pending` is running, `success` passed, and `error` and `failure` failed.
  - **Reviews**: each reviewer's latest `APPROVED` or `CHANGES_REQUESTED` decides, unless a later `DISMISSED` takes it away. `COMMENTED` decides nothing. 💡 **Who the pull request waits for is `requested_reviewers` and `requested_teams`**, because GitHub takes a reviewer off them once they review and puts them back when asked again ([review requests](https://docs.github.com/en/rest/pulls/review-requests)). Each of them is waited for, also after an earlier verdict. A team shows by its name.
  - The address of a pull request is `https://github.com/{owner}/{repo}/pull/{n}`, built from the key.
- 💡 **A number on both hosts names its host.** A task can have `acme/web#482` on Gitea and on GitHub. The card and Catch Up show a pull request by its number, so for a number that the task has on both hosts they say “GitHub #482” and “Gitea #482”, and “#482” otherwise (`TaskPull::shares_number`, and `host` and `shares_number` in `PullChange`). The detail and the palette already name the host.
- **One round reads both hosts at the same time**, each with up to 4 requests at once, and saves into one `pulls.json`. Each host's try is recorded when its part of the round ends, with the problem that stopped it, so a token that can't read a repository never shows as one that works in between.
- **Not run:** a real GitHub token in the app. The answers come from GitHub's documentation and from `gh api` reads of a public repository, trimmed into `crates/kanban-issues/src/pulls/tests/`.

**0.14.0 and GitHub's pull requests.** Going back to 0.14.0 after GitHub was connected keeps the data, but 0.14.0 doesn't see GitHub's pull requests. Checked with the 0.14.0 `kan` and core on a copy of a data folder.

- **`tasks.jsonl`**: 0.14.0 skips each line with a `github:` key as a bad line, and `kan list` ends with “(skipped bad lines: events 0, tasks 4)”. It never rewrites the file, so the lines are there for a later version.
- **`pulls.json`**: 0.14.0 drops GitHub's copies and listings as it reads, and the next round of its app writes the file without them and without `servers`. A later version reads them again at its next round, from the ops, and until then shows “not read yet”.
- **Archiving**: 0.14.0 doesn't know that a GitHub pull request holds a done task, so its app's daily pass and its `kan archive --done-before` archive such a task. **Unarchive** brings it back.
- 💡 **The files stay at version 1.** A `pulls.json` of version 2 would make 0.14.0 fail every save of a Gitea round, which costs more than reading GitHub's pull requests again.

**Catch Up (🧪 step 3)** lists what changed on a task's pull requests since you last looked at the task (§9.0, item 7, and [M2 app UI §4.12](m2-app-ui.md#412-catch-up-m4)). A change of a pull request alone brings the task there, also when no agent works on it.

| What happened | Group | Line |
|---|---|---|
| A check failed | Needs you | “#482: 2 checks failed: build / unit-tests, e2e / login” |
| A reviewer asked for changes | Needs you | “Lee Park asked for changes on #482” |
| A conflict appeared, and the next read still has it | Needs you | “#482: conflicts with main” |
| Merged or closed | Finished | “#476 was merged”, “#476 was closed” |
| A reviewer approved | Other changes | “Sam Ortiz approved #485” |
| Every check passed | Other changes | “#485: every check passed” |

- 💡 **Kanban keeps no history of a pull request, so its news is what holds now and became so since you last looked.** A failed check result and a verdict count from their `seen_ms`, conflicts, merged, and closed from the `since` of the status, and every check passed from the newest `seen_ms` of the checks, which is when the last of them passed. One line names the new failures of a pull request. A merged or closed one has only that line, because what failed before no longer needs you.
- 💡 **A failure is listed once.** The same result keeps its `seen_ms`, so it is not news again once you have seen it. A run that fails again has a new ID and a new time, so it is listed again. When one of two failures passes, the other keeps its time and nothing is listed, until every check has passed.
- 💡 **What Kanban saw at the first read of a pull request is news only in Needs you or Finished, and what it saw before is none.** The first round finds every pull request of the open tasks, and listing each approval and each passed check from before it would flood the page. A failure, a request for changes, a conflict, a merge, and a close at the first read are still worth a look. The copy keeps `first_read_ms` for this. A copy that a version without it saved counts from its last read.
- 💡 **A merge or a close is news only when the server dates it after you last looked at the task's pull requests**, as well as Kanban seeing it then. A first read that finds one merged long ago is otherwise news, which happens when `pulls.json` is lost or damaged, or when a branch finds a pull request later.
- 💡 **A pull request added by hand counts from when you added it.** Its seen time is at least the time of its last `add_pull`, so what Kanban knew of it before is not news, nor a merge or close the server dates before. What the first read after it finds still is: adding a pull request says which one it is, not that you have read its checks.
- 💡 **A conflict is listed once the next read still has it.** Gitea reports that a pull request can't be merged for a moment while it checks again after a push to the target branch, so one read would list a conflict that isn't there. It counts from the read that first saw it. The card and the detail show it at once.
- **The lines join the task's row** in the style of the others, newest first with the agent's changes, and a row still shows three. The news of one read comes most urgent first. 💡 **The line that puts the row in Needs you or Finished always shows**, the newest such line in place of the third, so the group never rests on a line hidden in “+N”. **The row's group is the most urgent** of the task's group by the rules of §9.0, item 7, and the groups of its pull request lines, in the order Needs you, Finished, Still working, Other changes. A change that would need you on a snoozed task is under Other changes, as any other.
- 💡 **A task's pull requests have a seen time of their own** in `seen.json` (`pulls`, by task ID), apart from the task's own. A round saves what it read a moment after the time of the read, so a note stamped just before could reach the log after you saw the pull request. Opening the task and **Mark All as Seen** write it with the task's other marks.
- Only the pull requests that the task shows count: a hidden one never does, and with “Show pull requests from the task's branches” off only those added by hand do. What you do yourself, adding and hiding one, is not listed.
- No notification. The sidebar's and the board's Needs you and the menu bar stay about agents (§5.6), so a pull request adds no task to them. The sidebar's count of Catch Up includes its rows.
- `CatchUpChange` has the kind `pull` and the change in `pull`: the number and what happened, with the failed checks, the reviewer, or the target branch.

**Archiving (🧪 step 3).** A done task with an open pull request is not archived automatically while Kanban can still learn that it was merged or closed, whatever the number of days of **Archive done tasks** ([M2 app UI §4.8](m2-app-ui.md#48-settings)). Archiving it by hand still works, and so does **Archive All Done…**.

- **Open is the last known state**, so a pull request that the server did not answer for, or that could not be read again, still holds. 💡 **One that was never read holds too**, so a task is not archived before its first read. The round reads those of done tasks for that reason.
- 💡 **The hold has limits, so a task can't stay for good on a read that will never come.** Only a pull request of a task's shown ones holds, and only while its host is connected: without the connection nothing reads it again. One that the server last could not find never holds, also after a good read, because it was deleted, the token can't see it, or the server's address changed (`PullKey` names no server). An open one last read more than 30 days ago counts as closed at that read, so a server that stopped answering or a token it refuses releases the task. One never read holds for 30 days after the task was done. A hidden one (**Not About This Task**) never holds. 30 days is the longest choice of **Archive done tasks**, so a working connection always has time to see the merge.
- **Once no pull request is open, the days count from the latest `closed_ms`**, or from the read that counts as a close, or from when the task was done if that is later. A task done long ago whose pull request was merged today stays for the chosen number of days, as a task finished today would.
- 💡 **The rule is in the core**, in `PullHolds` (`pulls/board.rs`), which `Kanban::archive_done_before` applies. The same rule picks the pull requests that the round reads for done tasks and `TaskView.kept_by_pull`. The app's pass (`Board::auto_archive_done`) and `kan archive --done-before` both decide there, so they select the same tasks. Each reads the board for it and asks no server. The app does not use its live board, because the pass runs at launch, before the live board's first snapshot.
- 💡 **Without the board or `issue-servers.json`, `kan archive --done-before` archives nothing** and says why. Holding every done task with a pull request instead would archive by another rule than the app's. The app's pass fails the same way when it can't read the board, and tries again the next day as for any failure. When the app can't read `issue-servers.json`, it has no Gitea and no GitHub, as everywhere else, so nothing holds.
- The detail of a done task kept this way says so under its status while **Archive done tasks** is on: “Kept on the board while #482 is open.” When the last read of that pull request was followed by one that failed, the line adds its age: “Kept on the board while #490 is open (last checked 3 days ago).” `TaskView.kept_by_pull` has the number of that pull request, the one that most needs you of those that hold the task, and `stale_read_ms`, the time of that read.

**The app (🧪 step 2).** `TaskView.pulls` has the task's pull requests in the order above, each a `TaskPull`: the key as shown, the stored key (`id`, such as `github:acme/web#482`), the host (`system`), the number, whether it was added by hand, the values (title, state, draft, branches, fork, the checks with name, state, and an `http` or `https` address, the reviewers with their verdicts, and the time of the read), the statuses, `since_ms` of the first status, the last try, and the address and host while its host is connected, as `TaskIssue` has them. `TaskOpKind` has the two new ops, which never reach a timeline. [M2 app UI §4.17](m2-app-ui.md#417-pull-requests-m6) has the views.

| Call | What it does |
|---|---|
| `Board::add_pull(task_id, address)` | Takes an address on the connected Gitea server or on github.com while GitHub is connected, also one of a fork, writes `add_pull`, and returns the stored key, such as `github:acme/web#482`. It asks no server. An address of no pull request fails with `Invalid` and Kanban's words, such as “That isn’t the address of a pull request on git.acme.test or github.com.”, or “Kanban isn’t connected to Gitea or GitHub.” |
| `Board::decline_pull(task_id, id)` | Writes `decline_pull` for a pull request that the task shows, also on an archived task |
| `Board::refresh_pulls(which)` | A round. `All`; `Unanswered`, which reads again only when the server or a pull request to read got no answer in the last round; or `Pull { task_id, id }` for one. It reads every connected host at the same time. It returns true when a server did not answer. Like `refresh_issues`, it holds no lock of the board while it asks, and the app calls it off the main actor |
| `IssueConnections::pulls_from_branches()`, `set_pulls_from_branches(on)` | The setting above. The live board reads `issue-servers.json` again when it changes. It keeps a reading whose pull requests to read changed even when the board looks the same and publishes no revision, so the next round follows the setting, and also a Git remote that was read late |
| `BoardSnapshot::pull_problems` | `PullCopies::server_try` for each connected host, by `PullHost`: what its last round ended with. Only `no_permission` makes Settings warn, below that host's row |
| `BoardSnapshot::reads_pulls` | Whether a round would read anything. The app's schedule counts it as a linked issue of each connected host |

- 💡 **The app runs the round of pull requests in the same task of its schedule, after the round of issues.** One schedule keeps the triggers of §5.8 for both, and the order keeps the two rounds from asking one server at the same time. **Refresh Issue** reads no pull request. **Refresh Pull Request** reads one, and so does the read after **Add Pull Request…**.
- 💡 **The app runs one read of pull requests at a time.** A read of one pull request waits for a round that runs, and a round for it, unlike **Refresh Issue**, which reads one issue with one request beside a round. A round sends up to 4 requests at once to the server and a read of one pull request up to 5 more, and side by side they would ask twice for the same pull request. Settings starts a round when its switch is turned on.
- 💡 **A task with no linked issue still starts the rounds** when `reads_pulls` is true, and the first time it becomes true, such as after the setting is turned on, a round starts at once.
- 💡 **The live board reloads `pulls.json` by its fingerprint**, and a read that changes only the times of a pull request publishes no revision (`TaskPull::says_the_same`), as for an issue ([M2 app UI §4.16](m2-app-ui.md#416-live-revisions)).

### 5.10 Parallel-work warnings (🧪 M7 step 1, `warnings.rs`)

A task warns when two agents may step on each other's work, and when it was finished with work left in its folder ([roadmap M7](roadmap.md#m7--parallel-work-and-task-dependencies)). Kanban warns only about what Git can show. It doesn't know which files each session edited, so no warning names a file that a session changed.

- **Three warnings**, in `TaskView.warnings`, newest first. Each has a `kind`, a `worktree`, and `since_ms`. `kan list --json` and `kan show --json` have them.
- 💡 **The board derives them each time it is built, from the logs and Git.** Nothing stores a warning. The only new data is the count that a `done` op records (below).
- 💡 **No macOS notification.** The sidebar's Needs you and the menu bar stay about agents. The app shows the warnings on the card, in the detail, before Mark Done, and in Catch Up ([M2 app UI §4.18](m2-app-ui.md#418-parallel-work-warnings-m7)).
- An archived task has none.

**Two sessions in one worktree** (`shared_worktree`). While two or more sessions have a turn open in one worktree, every task among them has the warning. It clears when all but one of the turns end.

- 💡 **A turn is open while the session is working or needs input** by its effective state (§5.3), and has not ended. An idle session doesn't count. Neither does a stale one, because a session that was killed during a turn never ends, nor a Claude turn that its transcript shows was interrupted.
- 💡 **The worktree is the top of the checkout** that `Session::git_info` already has (§5.5). `web/` and `web/src/` are one worktree, and two worktrees of one repository are two. An open turn's folder is the live lookup that the board already makes, so the warning costs no `git`.
- Unassigned sessions count, and so do sessions of other tasks. The warning lists the task's own sessions there (`sessions`) and the others (`others`). Two sessions of one task in one folder give that task one warning.
- `since_ms` is when the second turn began.

**The branch changed** (`branch_changed`). The folder of one of the task's sessions left a branch other than `main` while the session was on.

- It compares the session's Git records, one after another, and an open turn's live lookup with the last record (§5.5).
- 💡 **`Session.git_records` keeps one entry for each run of records with the same repository, worktree, and branch**, so the branch that was left stays known. The fold derives it from `events.jsonl`, whose lines don't change, so older versions read the log as before.
- 💡 **Leaving a default branch is not flagged** (`git::is_default_branch`). That is how work starts.
- It holds until the folder is back on the branch it left, or on one of the task's bound branches, or the session ends or goes stale. A move on to a third branch keeps the first `from`. A move to another worktree is not a branch change.
- 💡 **`since_ms` is the last record that still had the old branch**, so the time stays when the turn ends and its record takes the place of the live lookup.
- 💡 **`changed_ms` is when the change could first be known**: the start of the turn in which the new branch first shows, in a record or in the open turn's live lookup. A record between turns counts by its own time. Catch Up goes by it, not by `since_ms`, because you may have looked at the task after the last record on the old branch and before the switch. The start of the turn stays the same when its record takes the place of the live lookup, so the change is news once.
- 💡 **A detached HEAD during a rebase or a bisect is not a change.** Both detach HEAD for a while and then come back. While the worktree's Git folder has `rebase-merge`, `rebase-apply`, or `BISECT_LOG`, a move to a detached HEAD is not flagged. Kanban looks for those only when the folder is detached, by reading the folder and not by running `git`, under the limits of §5.5.
- 💡 **The words never say who switched it**: “The branch in ~/src/acme/web-2 changed to main”. The session, another session, or you in a terminal may have done it, and Kanban can't tell.

**Uncommitted changes when a task is done** (`uncommitted`).

- **The check** is `uncommitted_changes`. It runs `git status --porcelain=v2 --branch -z --no-renames --untracked-files=normal` once in each worktree that a session of the task last used, by the session's last Git record, while the folder is on that record's branch. The newest session in a folder decides the branch. Version 2 also gives the commit that HEAD names.
  - 💡 **The branch is the session's record, not the live lookup**, because the record is where the session worked, and the live lookup follows a folder that anyone may have switched since. One exception: an open turn whose record is on a default branch counts the branch the folder is on now. An agent that starts on `main`, makes `feat/x`, and runs `kan done` in the same turn has no record on `feat/x` yet.
  - A folder that is gone, or no longer in a repository, is left out. So is one that is now on another branch, because its changes belong to other work, and a clean one.
  - A folder that doesn't answer in time is in, without files. It is named as not checked, never as clean. The limits of §5.5 apply: 3 seconds, then 0.3 seconds once one folder did not answer.
- 💡 **Three kinds of change.** `??` and an `A` on either side are new, a `D` on either side is deleted, and anything else is changed. `--no-renames` makes a rename a deleted file and a new one, which is the closest without a fourth kind. An untracked folder is one entry, `docs/`, as Git lists it.
- **The app asks first.** Mark Done runs the check. When a worktree has changes or didn't answer, a sheet lists them. Without any, the task is done at once.
- **`kan done` does not ask.** The task is done at once. `kan` prints the files to stderr, so that the agent sees them and can commit, up to 20 for each worktree and then “and N more”. stdout keeps its shape, and the exit code stays 0.
- **The `done` op records the worktrees with changes** in an optional field, `"uncommitted": [{"worktree": "/src/acme/api", "branch": "feat/audit-paging", "files": 3, "head": "9f3e21a…"}]` (§5.4). `head` is the commit that HEAD named, and is left out before the first commit. A folder that didn't answer is not recorded, because nothing is known about it. A `done` without changes has no field.
- **A done task with a record is checked again in each round, until the warning is over for good**: its worktree is clean at a check, its HEAD names another commit than the record, a turn of any session began in it after the `done`, or it is on another branch or gone. Archiving or reopening the task ends it too. The app's round is its Git cache, which starts over every 30 seconds, and each `kan` command is one. The warning lists what `git status` lists now, or the recorded count when the folder didn't answer this round.
  - 💡 **A commit ends it**, because the changes that were left have been dealt with, and what the folder has after it is new work.
  - 💡 **A turn that begins there ends it**, because its changes are its own work, not the done task's. The turn that ran `kan done` began before the `done`, so it is the start of a turn that counts, not any record after the `done`: that turn's own Stop comes after it.
  - 💡 **The app remembers a worktree it found clean**, with the time, for as long as it runs, across its Git caches (`CleanWorktrees`). After a restart, and in `kan`, which has no memory between commands, a folder that has changes again on the same branch, at the same commit, with no turn since, warns again. Writing clean down would need a file for a rare case.
  - 💡 **A `done` on a default branch is checked at the time but not again** (`git::is_default_branch`). The Mark Done sheet and `kan done` still list the changes, but `main` is shared, and changes there after the task is done are most likely other work.
- 💡 **The cost is bounded**: one `git status` for each recorded worktree of a done task that is not archived, in each round, under the limits above, until one of the rules above ends it. A folder that still hasn't answered an earlier check is not asked again.

**Catch Up** (§9.0, item 7, and [M2 app UI §4.12](m2-app-ui.md#412-catch-up-m4)) lists a warning on its task's row when it starts.

- **Needs you**: another session started its turn in the worktree, once when it starts. The branch changed. An agent marked the task done with uncommitted files, while the warning for that worktree holds. Once it is over, that line is under Finished.
- **Other changes**: two turns in one worktree that are over, with their times, “Claude and Codex worked in ~/src/acme/ui at the same time, 13:05–13:12”, until you look. A row whose only news is such lines is under Other changes, whatever the task's state.
- 💡 **One line for each stretch of one pair of sessions in one worktree.** Their overlaps less than 30 minutes apart are one stretch, from the start of the first to the end of the last, so an hour of two sessions taking turns is one line. Two turns rarely touch, because each waits for its prompt, so the gap has to be wider than none. A stretch on another day has its day, as in the app's other times.
- A change that would need you on a snoozed task is under Other changes, as any other. You marking a task done yourself makes no line, as with all your own changes.
- 💡 **The times you have seen are a map of their own in `seen.json`, `warnings`, by task ID** (§7.1). A warning is new when it started after that time, and an overlap when it ended after it. Looking at the task marks both.
- 💡 **Warnings have a start of their own, `warnings_since_ms`**, and nothing about warnings before it is new. The logs hold 30 days of turns, so without it the first Catch Up after an upgrade would list every overlap in them. A file without it, from before warnings or written again by a version without them, takes the time of the read and drops the `warnings` map with it. A warning that still holds stays on the card.
- 💡 **Only warnings that still hold are listed as started.** A branch change that came back before you looked makes no line. Two turns that are over make the overlap line, not the start.
- 💡 **The overlap's start and end come from the logs, not from a new file.** The session's state changes give each turn's start and end, and its Git records give the worktree at the time. Both are already in `events.jsonl` for as long as Catch Up looks back. A file of its own would need a lock, a format, and a way to drop old entries, to say what the logs already say. The cost is that each Catch Up builds the turns that ended after the oldest warnings time among the tasks whose sessions had an event since, which `warnings_since_ms` keeps recent. A task whose sessions were quiet since its time can have no new overlap, because a turn ends by its session's last event. The turns are built once for the pass, sorted by start in each worktree and indexed by session. Each task looks at its own sessions' turns and, for each, at the turns that began before it ended, skipping those that had all ended before it began. `live_read_bench` measures a pass with every turn of 30 days new: 9 ms (median, 2026-12-30) for 40 sessions with about 3,000 stretches of overlap. Without the skip, the same pass took 86 ms.
- A turn takes the worktree of the record in force when it began, or else of the first record during it. A turn whose end was lost ends at the session's end, or its last event.

**The handoff** (§9.0, item 5) names each warning with what to do: in a shared folder, ask the user before changing files there. After a branch change, ask before working there, because Kanban can't tell who switched it. For uncommitted files, commit them or ask the user what to do with them.

- 🧪 Tested in `crates/kanban-core/tests/warnings.rs` and `catch_up_warnings.rs`, `git::tests` with real temporary repositories, `handoff_tests`, `crates/kanban-cli/tests/cli.rs`, the FFI's `tests/board.rs`, and the app's `WarningTests.swift`.
- **Not in step 1**: which files each session edited, unpushed commits, stashes, and task dependencies.
- **Not run**: the app's card, detail, sheet, and Catch Up checked by eye with real agents.

---

## 6. Intent / next-step fields (what Pitwall does not have)

Each session has three derived fields. Tasks also have notes the agent writes (§5.4 `activity`).

| Field | Sources, highest priority first |
|---|---|
| `title` | Claude `SessionStart.session_title` (✅ field) → first 80 characters of the first `prompt` → cwd folder name (🧪) |
| `intent` (what I was doing) | first 200 characters of the first `prompt` (🧪); on the task, your edit wins over the earliest session's (🧪 M3) |
| `next_step` | last `NEXT:` line in the last `Stop` message (🧪) → empty; on the task, see below (🧪 M3) |

**Your edits (M3, 🧪).** You can replace a task's intent and next step with `kan intent` and `kan next` (both need `--task`), and from the app. Each edit is an `intent` or `next_step` op in `tasks.jsonl` with `by: "user"` and no session, because only you edit these (M3 D2): core refuses an edit with a session or another `by`, and `kan` refuses to edit from a shell that carries `CLAUDE_CODE_SESSION_ID` or `CODEX_SESSION_ID`. An op without text, or with blank text, clears your edit and restores the derived value. An edit is stamped no earlier than the previous edit of the same field, so an edit that waited for `tasks.lock` cannot replay as older than the one before it. Core resolves both onto `TaskView` (`intent`, `next_step`), and the resume panel, the popover's half-done list, and `kan show` all read that one value:

- Intent: your edit, else the first prompt of the earliest-started session under the task that has one.
- Next step: the latest wins between your edit and any session's `NEXT:` line, `NEXT: done` included, so an agent that keeps working replaces a stale edit and a later edit wins again (M3 D1). A `Stop` without a `NEXT:` line does not replace your edit, and does not bring back an edit a `NEXT:` line already replaced (the session keeps `next_marker_ms`). Once your edit is replaced, the newest line written after it shows, or the latest note when that line is `done` or gone; lines older than your edit never return. With no edit at all, the newest session's usable `NEXT:` line, then the latest note.
- A task whose next step resolves to anything counts as half-done, alongside tasks with a half-done session.

**Recap (0.2, 🧪).** The task detail and `kan show` also show where an agent left off. Hooks do not pass a recap, so it comes from the agent's own files. `ResumeContext.recap` holds the first recap found in the task's sessions, newest activity first:

- Claude Code: the last `away_summary` line with non-blank text (`type: "system"`, text in `content`, time in `timestamp`) in the last 1 MiB of the session's `transcript_path`. Claude writes one when you come back to a session, so the current one sits near the end. A recap further back is out of date and is ignored.
- Codex writes no recap, so its thread title stands in: the last line for the session's thread ID with a non-blank `thread_name` (time in `updated_at`), in the last 4 MiB of `session_index.jsonl`. That file is in the Codex home, the parent of the `sessions` folder that holds the session's rollout (its `transcript_path`). A Codex hook may pass no `transcript_path` (§3.1). For such a session the Codex home is `$CODEX_HOME`, else `~/.codex`, as `kan hooks` resolves it (§4.5).

These formats are undocumented and can change in any agent update. A missing or unreadable file, a malformed line, a missing field, or blank text gives no recap for that session, and never an error. A time that does not parse leaves `ts_ms` empty, and the age is not shown. With `KANBAN_NO_TEXT` set, no recap is read at all (§4.1). Kanban never writes to these files. Only a detail read, of a task or of a single session, opens them: the board snapshot is read far more often and never does. The open detail is read again for every live revision, so a process keeps what it found in each file and reads the file again only once its size, times, or identity change.

`kan` reads `KANBAN_NO_TEXT`, `CODEX_HOME`, and `HOME` from its environment. The app reads them from the environment it was launched with, as it reads `KANBAN_HOME`. An app opened from Finder does not see a variable set only in a shell profile. Tests pass no environment, so they never read a real Codex home.

A recap never replaces the intent or the next step, and you cannot edit it. Kanban does not watch the agents' files. The detail is read again when the logs change, and on Refresh. Refresh reads the open detail again even when the logs have not changed, because a new recap or a Codex rename changes no log. Coming back to a Claude session submits a prompt, so the hook events that follow bring in its new recap. `kan show` prints the recap after the intent, as `recap: <text>  (Claude recap, 2h ago)` or `(Codex thread title, 3d ago)`, without the age when `ts_ms` is empty. It prints line breaks as spaces and escapes any other control character, for example as `\u{1b}`, so the text cannot drive the terminal. `--json` keeps the text as the agent wrote it.

**1) Task notes (new).** Agents call `kan note "<text>"` to record progress, findings, or a next step on the **task**. That outlives a session (sessions come and go; the task does not). Manual intent and next-step edits are ops in `tasks.jsonl` (see "Your edits" above), not a separate `annotations.json`.

**2) `NEXT:` and the CLI convention.** Agents learn both from [one short text](../crates/kanban-core/src/instructions/template.md), which `kan instructions install` adds for Claude Code and Codex (§6.1).

- The core takes the last `NEXT:` / `下一步：` line in `last_message`.
- ✅ `Stop.last_assistant_message` (Claude and Codex both have it) is designed for this; no need to parse the transcript.
- 🧪 `NEXT: done` means the session is not “half-done.”

**3) Optional auto-summary ([M8](roadmap.md#m8--optional-ai-summaries-and-prioritization), off by default).** After `Stop`, a background job may call a small model once to produce two sentences: “what we were doing, what’s next.”

- 💡 Set `KANBAN_INTERNAL=1` to prevent recursion (see §4.1; 🧪 already implemented in the shim).
- 💡 Limit: at most once per session every N minutes, and only when `NEXT:` is missing.
- ⚠️ I have not looked up the exact `claude -p` or `codex exec` flags or billing. Check before implementing.
- 💡 Privacy: a summary sends conversation text to a model, so it must be explicit opt-in.

### 6.1 Agent instructions (`kan instructions`)

`kanban-core::instructions` installs the text from §6 for Claude Code and Codex ([#158](https://github.com/benny123tw/kanban/issues/158)). Without it, an agent uses the board only when you ask it to. [cli.md](cli.md#tell-agents-how-to-use-the-board) lists the states.

**The text.** Both agents get the same [template](../crates/kanban-core/src/instructions/template.md), compiled into `kan`. It applies to every project, so it tells the agent to track work only when you give a Kanban task ID or a Jira or Gitea issue key, ask to track it, or project instructions enable Kanban. A test runs every command in the template against the real `kan`. `TEMPLATE_REVISION` goes up with every change to the text. A `kan` that finds its own untouched text from a newer revision reports `added` and leaves it, so an older build never puts an older text back.

**Why a rule and not a skill.** The agent loads a skill when it decides that the skill applies. The agent has to know when to claim a task before it can decide that, so the text must be there from the start of every session. It is short for the same reason.

**Where it goes.** Claude Code loads every `.md` file in `~/.claude/rules/`, so Kanban has a file there, `kanban.md`, and never edits `CLAUDE.md`. Codex has no such folder for text. It reads one `AGENTS.md`, so Kanban adds one block at the end, between two HTML comments. A missing config directory means the agent is not set up, and Kanban does not create it.

**The record decides what is Kanban's, not the text.** `~/.kanban/instructions.json` has one entry for each agent and file: the path, the file it resolved to, the SHA-256 of the exact text, the template revision, the line breaks that Kanban added around a Codex block, and whether Kanban created the file. A write in progress adds two fields, described below. Kanban changes or deletes only text whose hash is in the record. Matching the content instead would claim a copy that you pasted yourself, and would need every earlier text in `kan` to recognize an older one.

- A record that cannot be read, or that has an unknown version, stops every command. Taking it for an empty record would turn Kanban's own text into text that it must not touch.
- Only a path that does not exist counts as gone. If a recorded file cannot be checked, for example because its folder denies access, the command fails and the entry stays. Otherwise the text would stay in a file that Kanban no longer knows about.
- The record goes when its last entry goes. Released casks delete only the files they list, and this file is not among them. For the same reason the lock is on the `~/.kanban` directory itself, with no lock file.
- **Adoption.** `--adopt` records text that equals the current template. It changes nothing in the file and makes no backup. The line breaks around an adopted block are yours, so Kanban claims none of them. In `rules/kanban.md`, one final line break more or less still counts as equal, because copying and saving the text by hand can change it. An extra one can be LF or CRLF, whichever the rest of the file uses, because the program that adds it may not follow the rest. The record gets the hash of the bytes that are in the file. An uninstall later deletes an adopted `rules/kanban.md`, because the whole file is the text.
- **Text that you changed** stays, in an update and in an uninstall. An uninstall also drops its entry. Otherwise the record would outlive Kanban, and a zap could never finish the cleanup. If you put the text in yourself after that, it counts as yours.

**A write that stops halfway.** Kanban first saves the record with the new hash, then changes the agent's file. During an update the entry also keeps the old hash, under `replacing`, so either text in the file is known to be Kanban's. The next install finishes the update, and the next uninstall removes the text. If the first install stops between the two steps, the entry describes text that is not there, which counts as `not_added`. If the write itself fails, Kanban restores the earlier record.

Kanban writes the new text to a staged file next to the agent's file, then renames it. The staged file is named `.kanban-tmp-` and a random number. The name leaves out the target's own, so a link to a file with a very long name still works. The entry holds the number, under `staged`, from before the file exists until the write is done. The next install or uninstall of that entry deletes the file it names and no other. A fixed name would not do, because two Kanbans with different homes can share one dotfile, and each locks only its own `~/.kanban`. One of them could then delete the file that the other is writing.

**The preview binds the write.** `plan_install` returns the diff, the backup path, the warnings, and a token. The token is a hash of the configured path, the resolved path, the file's bytes, the record entry, and the new text. It has both paths because two profiles can link to one file, and the backup goes next to the link that the preview named. `install` takes the token, works all of it out again under the lock, and writes nothing if the token differs. `kan` does both in one command. The app can show the preview and install later.

The app also asks before it removes the text, and names the file. `uninstall_confirmed` takes the same token, so nothing is removed if the file or `CODEX_HOME` changed after the question. `kan instructions uninstall` does not ask, so it needs no token.

Before each change, the app asks the login shell for `CLAUDE_CONFIG_DIR` and `CODEX_HOME` again, so the token is checked against the file that they name now. When the shell does not answer within 10 s, the app uses the directories from the reading that it showed. The change can then still go only to the file that the user saw, and refusing would leave everyone whose shell never answers without a way to change anything. Installing hooks has no token, so it uses the directories behind the paths that the setup guide showed, even if a later reading found others.

**Every other byte stays.** The code works on bytes, so a byte order mark, CRLF, a missing last line break, and invalid UTF-8 survive. An install followed by an uninstall gives back the original file.

- The block takes the line endings of the file's first line. An update keeps those of the installed block.
- Kanban adds line breaks so that one blank line comes before the block, and records them. An uninstall removes them only if they are still what it would add there, so line breaks that you added later stay. It leaves one line break if two of your lines would otherwise become one.
- If Kanban created the file and nothing else is in it, an uninstall deletes the file. The `rules/` folder stays.
- Before it rewrites an existing file, Kanban makes the same backup as for hooks. The name ends in the time, not in `.md`, because Claude Code would load it as another rule. An uninstall that deletes the file makes no backup. It does that only when every byte is Kanban's own unchanged text, so a backup would hold nothing of yours and would only stay behind in `~/.claude/rules/`.

**Markers.** The block must have exactly one begin marker, followed by exactly one end marker. Anything else is a `conflict`. Markers in a fenced code block count too. Telling them apart needs a Markdown parser, and a wrong answer would delete your text.

**Links.** Dotfile managers link config files, so Kanban follows a link and reports both paths.

| What is a link | Result |
|---|---|
| `AGENTS.md` | Kanban edits the file it leads to. The link and its place stay. The backup goes next to the link |
| The config directory, or `rules/` | Allowed |
| `rules/kanban.md` | `conflict`. Kanban owns that whole file, so a link means that something else manages it |
| A link to a missing target | `conflict`. The target may be on a volume that is not mounted |
| A path that now leads to another file than the record says | `conflict`. The text may still be in the old file |

One file under two paths is one entry. If both agents' paths lead to one file, the second agent gets a `conflict`.

**Warnings do not block an install.** `AGENTS.override.md` with text in it makes Codex skip `AGENTS.md`. Any `kan claim` in `CLAUDE.md`, in another rule, or in `AGENTS.md` outside the block means that the agent may get two sets of instructions. Kanban names the file and never edits it.

**Why `kan hooks uninstall --all` also removes the instructions.** The casks of released versions run exactly that command in their zap. A separate command would leave the text behind for everyone whose installed cask does not know it. `kan instructions uninstall --all` does the same for the instructions alone and does not ask the login shell, because the record has the paths. These are the results for both commands:

| The recorded file | Exit code | Entry |
|---|---|---|
| Has Kanban's text, unchanged: the text is removed | 0 | Removed |
| Has text that you changed: it stays, and its path is printed | 0 | Removed |
| Has no Kanban text, or is gone | 0 | Removed |
| Cannot be checked, read, or written | 1 | Kept |
| Is behind a link to a missing target, or the path leads elsewhere now | 1 | Kept |

**In the app.** The setup guide has an optional step for the instructions, and Settings has a row per agent ([M2 app UI §11](m2-app-ui.md#11-setup-guide-pr-8b), [§4.8](m2-app-ui.md#48-settings)). `kanban-ffi` exposes `instructions_status`, `install_instructions`, and `uninstall_instructions`.

- `instructions_status` returns the state, the installed text, and the change together, so the app shows exactly one reading. The app passes the token of that reading back to `install_instructions` or `uninstall_instructions`, which does what the app showed or nothing. Reading never writes.
- The installed text comes from the file and not from the app's template, because a newer Kanban can have written it.
- The app always asks for adoption as a possible change and names it in the preview. `kan` needs `--adopt`, because a command has no preview to confirm.
- Adding, updating, and adopting wait until `~/.kanban/bin` has this app's tools. The app checks the tools again right before it writes, because they can change while a preview is open. Removing does not wait, because the app's own core does it.
- Nothing is added, restored, or updated at launch. A new text in a later version shows as **Update available** until you choose it.

**Permissions stay yours.** Codex's default sandbox blocks writes to the board, so an agent may ask before it runs `kan claim`. Kanban never edits an agent's permission settings. The [install guide](install.md#let-agents-write-to-the-board-without-asking-optional) has optional rules.

---
## 7. Rust core structure

### 7.1 Storage

💡 **Two append-only logs — `events.jsonl` and `tasks.jsonl` — are the source of truth.** 🧪 The CLI replays the retained logs in full. Measured in M3 PR 9, core replay takes about 3 ms per MB: 33 ms at 10 MB and 322 ms at 100 MB. The CLI's peak memory is about 4.5 times the log size ([M3 plan](m3-plan.md#replay-measurements-pr-9)). The app's live worker keeps the sessions it folded and parses only what was appended (§7.4).

- If replay gets slow, add SQLite later (`rusqlite`, bundled) for snapshots and the last-read offset.
- 🧪 **Rotation (M3 PR 10, #39).** Once `events.jsonl` holds 10 MB (10,000,000 bytes), the app renames it over `events.1.jsonl`. It compacts the previous raw generation first and retains its archive while its newest event is at most 30 days old. Readers replay archives by sequence number, then `events.1.jsonl`, then `events.jsonl`. `tasks.jsonl` never rotates.
  - 💡 **Hooks append to the current log.** Each hook opens `events.jsonl` with `O_APPEND` and writes its line with one `write_all`, which is a single write for a line this size. A hook that opened the file just before a rename writes its whole line into `events.1.jsonl`. The next hook creates a new `events.jsonl`.
  - 💡 **The lateness horizon is 10 minutes.** The next rotation skips while `events.1.jsonl` changed (renamed or appended to) within the last 10 minutes. This gives a hook stalled after opening time to append before the file is replaced. Hooks stamp the event before appending it. Compaction uses the same bound for that delay. It considers only events strictly before the earlier of the current time and the earliest timestamp in `events.jsonl`, minus 10 minutes. Everything from that cutoff forward stays intact. An event delivered beyond this horizon can invalidate compaction, just as a hook that keeps the old file open past the guard can lose its write.
  - 💡 **Compaction checks the session fold.** Within that older prefix, each session keeps its first event and checks runs of tool events against the next kept event. It compares the state with and without the run, using only new transitions and clear marks, the turn IDs named in the run, and whether any other live turns exist. If the states differ, it checks smaller runs. It keeps each session's last event in the prefix and every other kind of event. Git lines (§4.2) also stay. They are left out of the runs, because they and the other events change separate parts of the session, so a Git line between a prompt and its tools does not stop the compaction of those tools. A kept row records how many tool events it replaces, and the archive records each row's original position and the generation's total valid row count. Replay uses these to preserve session counts and exact ties.
  - 💡 **Some runs compact across generations.** For a session that appears in an earlier archive, compaction requires a run without turn IDs between a kept prompt without a turn ID and a kept `Stop`. The prompt must be newer than every earlier archived event for that session. The prompt puts the session in Working and clears approvals and in-flight tools regardless of earlier state. The candidate tools cannot change the state or live turns, and `Stop` clears in-flight tools and advances the activity clock. Any candidate working directory, transcript path, or tmux pane must already match the prompt or be overwritten by `Stop`. These conditions preserve the fold after any older segments expire or become unreadable. Other runs for that session stay raw. A synthetic log with two Claude sessions spanning four archived generations kept 17.05% of its raw bytes, down from 83.05% with compaction limited to each session's first archive. That log had no Git lines.
  - 💡 **Archive publication precedes rotation.** The app writes and syncs a scratch file, renames it to `events.archive-<sequence>-<newest-ts>-<source>.jsonl`, then syncs the directory before replacing `events.1.jsonl`. The sequence and timestamp are zero-padded. The source encodes the inode and birth time where available, plus the source byte length and the first 128 bits of SHA-256 over its first and last 4 KiB, with overlapping bytes included once. The fingerprint lives in the name so readers can recognize a pending archive even if its contents are damaged. They read the raw source while it still matches, and the raw rename commits the archive. An append after publication leaves the recorded prefix unchanged. Rotation reuses the pending archive, and rows appended after the recorded prefix can be lost when the raw source is replaced. Rotation can rebuild a damaged pending file from that same prefix before replacing the raw source.
  - 💡 **Only the app rotates and expires archives.** The live worker checks at startup and on every pass (normally every 2 seconds). It tries `events.lock` without waiting and checks the size again under the lock. On Unix, a file lock on the open lock inode prevents takeover of a live holder during compaction or fsync. The worker can take over an abandoned lock after 10 seconds. The newest timestamp recorded for expiry is capped at compaction time. The app expires committed archives older than 30 days, starting at the first sequence and stopping at the first pending or younger archive. This runs even when the current log is small. A failed rotation leaves the board readable and is retried. `kan doctor` warns when `events.jsonl` reaches 20 MB.
  - 💡 **Readers retry across rotation and expiry.** A full read compares the archive names and publication state plus the two raw file identities before and after. It retries a mixed read, including when an archive disappeared before it could be opened. An unreadable or corrupt committed segment is skipped as a unit because a bad row could hide both its event and the rows it represents. `kan doctor` names the file, and compaction keeps every valid source row when an earlier archive cannot be read. Kept rows retain their original JSON payload. Replay parses each event separately from its row's index and count so the archive wrapper uses none of the event's JSON nesting budget. The bad-event-line count covers the two raw files.
  - 💡 **No notification from expired history.** Expiring a segment can change how retained events fold. A Codex permission request whose turn ended in that segment reads as waiting again. When the worker loses an archive it already replayed, it posts a needs-input notification only for a session with an event newer than the previous snapshot.
  - ⚠️ **What an expired segment takes with it.**
    - Its sessions leave the board and timelines. Explicit claims live in `tasks.jsonl` and stay, but a task whose sessions are all gone shows no sessions.
    - A `/clear` successor inherits its task from the boundary events (§5.5). A successor still running after its `/clear` start was dropped returns to Unassigned, or to a task its branch binds. If one of two candidate predecessors was dropped, the successor can inherit from the other. Drag a session onto its task to make the claim explicit.
    - A task's timeline shows the first retained event of a session as its start.
    - An assignment that passes its checks just as its session's segment expires still writes its claim. The session is not on the board to show it.
- 🧪 **What you have seen (M4).** `seen.json` sits next to the logs. It has a format version, a baseline time, and the time of the newest change you have seen for each task ID and session key. A task's time covers what was done to the task, and not its sessions, which have their own. The end of a snooze, a task's pull requests (§5.9), and its warnings (§5.10) have their own too. Catch Up (§9.0, item 7) lists what is newer.
  - 💡 **It belongs to the data directory.** Task IDs do too, so a preference of the app would mix up two directories. It is not an op in `tasks.jsonl` either: looking at a task says nothing about the task, and that log is never rotated. Only the app reads and writes the file.
  - 💡 **The app creates it with the current time as the baseline.** Nothing up to that time is ever new, so the first launch after an update shows an empty page and not the whole history.
  - 💡 **Times only grow.** A mark carries the time of the newest change that was on screen, so a change that arrives between reading and marking stays new. Marks that go past nothing write nothing.
  - 💡 **A write replaces the file.** It goes to `seen.json.kanban-tmp` first, which is then renamed. The app's threads take turns. Two copies of the app on one directory do not: the last write wins, and a change can then show as new again.
  - 💡 **A damaged file counts as missing**, so the baseline starts over. A file with a newer format version, or one that cannot be read, stays as it is, and Catch Up says that it cannot tell what is new.
  - 💡 **Each write drops the sessions that the logs no longer have**, so the file cannot grow without end. Tasks never leave the log, and their entries stay.
  - 💡 **The end of a snooze has a time of its own**, in a third map, `snoozes`, by task ID. The end is the time you chose and not the time of an op. Under the task's own time, seeing the end could hide a note that reaches the log late with an earlier time. The map is left out while it is empty, and the format version stays 1. A version without the map drops it on its next write, and an end that you have seen can then show once more.
  - 💡 **A task's warnings have a time of their own** too, in a fourth map, `warnings`, by task ID. A warning has no op, so the task's own time cannot cover it. The map is left out while it is empty, and the format version stays 1. Beside it, `warnings_since_ms` is the time before which nothing about warnings is new. A version without them drops both on its next write. The next read then takes its own time and drops the map, so a warning that started meanwhile is not news, and none that you have seen shows again. Warnings need no other file (§5.10).

- 🧪 **Projects (M4).** `projects.json` sits next to the logs and holds the projects and their repositories (§5.7). It is replaced whole on each change, like `seen.json`, but under `projects.lock`, so two copies of the app and `kan` do not lose each other's changes.
- 🧪 **Issues (M5).** `issue-servers.json` has the addresses of the connected servers, and `issues.json` has a copy of what they said about each linked issue, and about each one that a branch names (§5.8). Both sit next to the logs and are replaced whole, each under a lock of its own. The first is a setting. The second can be read again, so a damaged one is replaced. Tokens are in the login keychain and never in the data directory.
- 🧪 **Pull requests (M6).** `pulls.json` has a copy of each pull request of a task, with its checks and reviews, and what each listing of a repository found for a branch (§5.9). It sits next to `issues.json`, under `pulls.lock`, and follows the same rules. `issue-servers.json` also holds the setting that finds pull requests by branch, while it is off.

### 7.2 Workspace layout

- Crates: `kanban-core`, `kanban-issues`, `kanban-hook`, `kanban-cli`, `kanban-ffi`, `uniffi-bindgen`.
- 💡 **All network code is in `kanban-issues`** (§5.8, §5.9). `kanban-core` has no network dependency, so the hook links none. The core still reads and writes the files about issues, because the board needs them without a server.
- `kanban-ffi` builds an `rlib` for Rust tests, a `staticlib` for the app, and a `cdylib` for binding generation. The binding generator and [Swift build](../swift/Makefile) use the same locked UniFFI version.
- 💡 Git resolution lives in the core. The CLI, the app, and the shim all use it. The shim runs it only on the events in §4.2 and with a deadline, because it must stay fast.

### 7.3 Key types

- Snapshots use owned data for the UniFFI adapter. The Rust `TaskCommand` borrows note text and block reasons. The persisted `TaskOp` owns its data.
- Main records: `SessionView` (key, agent, cwd, repo, worktree, branch, state, half_done, title, intent, next_step, blocked_reason, resume_command, task_id, assignment, notifiable, …), `TaskView` (id, title, status, rollup, pinned, snoozed until, bindings, activity, sessions), `BoardSnapshot` (tasks, unassigned, dismissed, bad-line counts), `TaskDetail` (task, resume context, timeline, handoff text), `SessionDetail` (session, dismissed, next step, recap, timeline), `BoardNotification` (deliberately not named `Notification`, to avoid clashing with Swift Foundation), `BoardReminder` (§5.6).
- 🧪 `SessionDetail` covers any session on the board, not only those without a task, because a session can be claimed while its page is open. `session.task_id` then names the task. Its timeline holds only the session's own rows, built by the same code as the session rows of `task_timeline`. Claims, dismissals, and notes stay with the task. Its next step is the session's own `NEXT:` line, and `NEXT: done` or a blank line gives none. Its recap follows the rules in §6.
- main entry point `Kanban`: `open(dir)`, `snapshot(now)`, `task_detail`, `create_task`, `claim`, `release`, `task_op`, `dismiss_sessions`, `dismiss_ended_sessions`, `undismiss_sessions`, `change_project`, `claim_issue`, `issue_servers`, `issue_copies`. All `&self`. `kanban_issues::Issues` connects a server and reads issues.
- 🧪 (M4) `create_task(title, by, binding, project, now)` returns `Invalid` when `binding` is in a repository of a project other than `project`, naming that project (§5.7). `kan new --here --project` therefore fails in a worktree of another project's repository, and works when the repository is in that project or in none.
- `BoardError::Io` carries the failed path and the original `std::io::Error`. The UniFFI adapter maps core errors to its own error type.
- `Kanban::snapshot` creates a `CommandGitResolver` per read. The resolver's `RefCell` cache stays local to the call, so the UniFFI `Board` can be shared across threads.

### 7.4 File watching

- The [M2 watcher plan](m2-plan.md#watching-the-logs) uses `notify` / FSEvents to watch the data directory, a two-second safety poll, and full log replay on changes. The worker also periodically recomputes time-based state.
- 🧪 **The worker parses only what was appended.** A full replay of a busy data directory (two 10 MB raw generations and 76 MB of archives) takes about 330 ms on an M2 Pro, and a working agent changes `events.jsonl` often enough to cost that on every 150 ms round. The worker keeps the folded sessions instead of the events. While the archives and `events.1.jsonl` are unchanged, `events.jsonl` is the same file, and the last 4 KB read from it still match, the worker parses only the lines after its last complete one. An unfinished last line is parsed as a full read parses it, and again once it ends. Anything else replays every log again: rotation, expiry, a stalled hook writing into `events.1.jsonl`, a truncated or replaced file, a failed read, Refresh, or a recovery. So does every round while an archive cannot be read, because a full read tries it again. Each session folds only its own events, so new events fold into their own sessions. A session keeps its newest 64 events and its state before them, and folds again from there when an older event arrives. The hook writes a Git line after its lookup, often after the session's next events, so this is common. A session without an event in the log's last 10 minutes keeps nothing, so the kept events do not grow with the number of sessions. An event older than what its session keeps, or one that would move where a session starts, replays every log again. The result equals a full replay, and the tests compare the two after appends, a torn line, late events, rotation, expiry, truncation, and replacement. A round after one new event or a late Git line takes about 1.2 ms, with 30 Codex runs in the logs that ended mid-turn (§5.3). The worker's memory stays where the first replay left it, about 180 MB for that directory. Keeping the parsed events instead took 410 MB. `tasks.jsonl` is read in full, because 300 ops take 0.2 ms.
- 🧪 The app applies only the newest revision waiting in its queue, because each one replaces the board. Notifications and issues are never skipped.
- 🧪 (M5) The worker also watches `issues.json` and `issue-servers.json`, so a `kan link` or a refresh shows by itself. 💡 A read that brings only a new time publishes no revision, so the board does not draw again every 5 minutes. The open detail reads its task after each round, because it shows that time.

### 7.5 Resilience to format changes

- There is a `v` version; events newer than we know are still parsed for known fields (🧪).
- Every field has `serde(default)` (🧪).
- Lines that lack `session_id` or an event name, are not an object, or are bad JSON are counted as bad, skipped, and never panic (🧪 `kan list` shows the counts).
- 🧪 `kan doctor` (M3) reports what can be checked without running an agent. See [§7.7](#77-health-report-kan-doctor).

### 7.6 CLI contract (🧪 `kanban-cli`, binary `kan`)

`kan` is the **write interface** for agents (and a terminal convenience for you). Commands should be **short, predictable, and `--json`-able**. The full list is `kan whoami / claim / link / unlink / note / block / unblock / done / reopen / archive / unarchive / pin / unpin / snooze / unsnooze / dismiss / undismiss / intent / next / new / list / project / show / handoff / release`, plus `kan hooks`, `kan instructions`, and `kan doctor` for setup.

| Command | Who | What it does |
|---|---|---|
| `kan list [--all]` | human / agent | Tasks and their sessions. A task with pull requests has a line for the one that most needs you, such as `pull request: acme/web#482 (2 checks failed) +1` (§5.9). A task with warnings has a line for the newest, such as `⚠ Codex on KAN-36 is also working in /src/acme/ui +1` (§5.10). Within one state, pinned tasks come first. A pinned or snoozed task says so, such as `pinned · snoozed, ends in 2h`. `--all` includes unarchived Done tasks, unassigned details, and dismissed sessions in their own section. Without it, one line counts the unassigned sessions and, after them, the dismissed ones. The line also shows when every one of them is dismissed. |
| `kan list --archived` | human / agent | Archived tasks and their sessions |
| `kan list --project <name>` / `--repo <path>` | human / agent | Only what the app shows for a project, or for the repository of a folder, which can be any folder in it or in one of its worktrees (§5.7). Combines with `--all` and `--archived`. A project name ignores case. A folder outside Git still finds a known repository whose folder it is, such as one that was deleted |
| `kan project` / `kan project list` | human | Projects with their repositories, then the repositories that are in no project. A favorite is marked `★` |
| `kan project create / rename / delete <name>` | human | Change a project. `rename` takes the new name after the old one. Deleting a project leaves its tasks and repositories |
| `kan project star / unstar <name>` | human | Put a project in the app's sidebar, or take it out |
| `kan project add-repo / remove-repo <name> <path>` | human | Add the repository of a folder to a project, moving it out of any other, or take it out. The output says when the repository moved from another project or was already in this one. `<path>` and `--repo` take any folder or file of the repository, its `.git`, or a file in it |
| `kan show <task>` | human / agent | Task details, session resume commands, activity. Each pull request has its state, branches, checks with the failed ones and their addresses, reviews, conflicts, and the last try that failed (§5.9). Each warning has a `warning:` line with its age, and uncommitted changes list their files (§5.10) |
| `kan handoff <task>` | human | Print the text that a fresh agent session continues the task from (§9.0, item 5), and nothing else. It writes nothing and needs no current session. It names the task's warnings (§5.10) |
| `kan new <title> [--here] [--project <name>]` | human | Open a task; `--here` binds the current git branch (default branches are not bound). `--project` creates it in a project, which it keeps until a session claims it in a repository of another project. With `--here`, the branch's repository must be in that project or in none (§7.3) |
| `kan claim <task>` | agent | Current session claims a task; missing ids error (**never created silently**) |
| `kan claim --new <title>` | agent | Open a new task and claim it |
| `kan claim <issue>` | agent | Claim the open task that is linked to a Jira or Gitea issue, by its key or address. When no task is, read the issue, then create, link, and claim one. It fails and creates nothing when the issue cannot be read, or when several open tasks or only done tasks have it (§5.8) |
| `kan link <issue> [--task <task>]` | agent / human | Read the issue and link the task to it, in place of the one it had. Links nothing when the issue cannot be read |
| `kan unlink [--task <task>]` | agent / human | Take the link away, without a request |
| `kan release` | agent | Drop the claim |
| `kan note <text>` | agent | Add a note on the current task |
| `kan block <reason>` | agent | Mark the task blocked (notifies) |
| `kan unblock` | agent / human | Clear blocked |
| `kan done` | agent / human | Complete the task at once. The files that a worktree of the task has not committed go to stderr, up to 20 for each worktree, and the `done` op records how many (§5.10). The exit code stays 0 |
| `kan reopen <task>` | human | Reopen |
| `kan archive <task>` | human | Archive a done task |
| `kan archive --all-done` | human | Archive every unarchived done task and print the count |
| `kan archive --done-before <duration>` | human | Archive every unarchived done task finished more than `<duration>` ago, written in whole days such as `7d`, and print the count. It skips a task unarchived since its latest `done`, and a task with an open pull request. When no pull request of a task is open, the days count from its last merge or close if that came later (§5.9). It writes `by: "user"`, selects the same tasks as the app's automatic archive, and never creates a missing data directory. It archives nothing when it can't read the board or `issue-servers.json` |
| `kan unarchive <task>` | human | Return an archived task to Done |
| `kan pin <task>` / `kan unpin <task>` | human | Keep an unfinished task at the top of its state, or take the pin off (§5.6) |
| `kan snooze <task> --for <duration>` | human | Keep an unfinished task from asking for you for `30m`, `2h`, or `3d`. A new snooze replaces the last one. The app shows the reminder, so a snooze set while Kanban is not running has none until the app starts |
| `kan unsnooze <task>` | human | End the snooze |
| `kan dismiss <session>...` | human | Hide unassigned sessions from the list (§5.6). Every session is checked before anything is written: an unknown name, an ambiguous prefix, or a session that a task owns is an error. A session already dismissed is not. If an agent claims one of them during the command, that one is reported and left alone, and the others are still hidden |
| `kan dismiss --ended` | human | Hide every unassigned session that has ended and print the count |
| `kan undismiss <session>...` | human | Return dismissed sessions to the unassigned list. A session that is not dismissed is left alone |
| `kan intent --task <task> <text>` / `--clear` | human | Replace the task's intent, or clear the edit (§6) |
| `kan next --task <task> <text>` / `--clear` | human | Replace the task's next step until a later `NEXT:` line, or clear the edit (§6) |
| `kan whoami` | agent | Show the resolved session, how it was resolved, and the current task |
| `kan hooks uninstall --agent <agent>` / `--all` | human | Remove Kanban's hooks from the agents named, or from every config that has them, together with the agent instructions (§4.6). Exactly one of the two is required |
| `kan instructions status` | human | Show whether each agent has Kanban's instructions (§6.1) |
| `kan instructions install --agent <agent> [--dry-run] [--adopt]` | human | Add or update the instructions. Text that is already current is left alone with exit code 0. Text that you changed, or that Kanban has no record of, is left alone with exit code 1 |
| `kan instructions uninstall --agent <agent>` / `--all` | human | Remove the instructions from the agents named, or from every recorded file. Exactly one of the two is required |
| `kan doctor [--app <Kanban.app>]` | human | Check hooks, installed tools, PATH, and logs (§7.7). Exits 1 when a check warns |

- Common flags: `--json`, `--session <agent:id>`, `--task <task>` (note / block / unblock / done can target a task directly; humans use this from a terminal; intent and next require it).
- **`dismiss` and `undismiss` take sessions only as arguments**, in the forms `--session` accepts. They never resolve the current session, so an agent cannot hide itself by accident, and they refuse `--session` and `--task` rather than ignore them. Both write `by: "user"`.
- **`pin`, `unpin`, `snooze`, and `unsnooze` refuse in an agent's shell**, that is, when `CLAUDE_CODE_SESSION_ID` or `CODEX_SESSION_ID` is set. They write `by: "user"`.
- **“Current task”** = the task the current session is assigned to (claim or branch). If there is none, error and tell the caller to claim first.
- **How the session is resolved** (`resolve.rs`):
  1. `--session` (full key, session id, or a unique prefix).
  2. Env `KANBAN_SESSION`: an override **you** set; nothing sets it automatically any more (§4.1).
  3. The agent's own variable (✅ **M0**): `CLAUDE_CODE_SESSION_ID` → `claude:<id>`, `CODEX_SESSION_ID` → `codex:<id>`. Both equal the hook `session_id`. **If both are set** (one agent started inside the other's shell, inheriting the parent's variable), the CLI errors, lists both keys, and asks for `--session` (or `KANBAN_SESSION`): the parent may be the one in the log or the more recently active one while the command really runs in the child, so it never guesses (🧪 a mutating command with an unlogged child writes nothing). An id not yet in the log is accepted and `whoami` says `in_log: false`.
  4. cwd: unfinished sessions whose own `cwd` is now in the same git worktree (or the same directory / a subdirectory if there is no git). The recorded worktree (§5.5) does not count here, because the session may have left it. Prefer working / needs_input, because an agent running the CLI is necessarily working. If exactly one matches, use it; if several, error and list candidates (🧪).
- ✅ **M0: Codex is no longer limited to step 4**, because `CODEX_SESSION_ID` identifies the session, so two Codex sessions in one worktree work without `--session` when the agent calls `kan` itself. `--session` is still needed when you run `kan` from a plain terminal (§13, decision 3).
- `kan whoami` prints which source was used, e.g. `session: codex:… (resolved via CODEX_SESSION_ID)`; with `--json` it is the `via` field (`--session`, `KANBAN_SESSION`, `CLAUDE_CODE_SESSION_ID`, `CODEX_SESSION_ID` or `cwd`).
- Successful commands exit with code 0. Command errors exit with code 1. A missing operand is one, so that `--json` can report it. Argument parsing errors print usage to stderr and exit with code 2.
- JSON responses use snake_case keys. Commands that return whole board records serialize the core types directly.

#### 7.6.1 JSON output (🧪 shapes from a real run on the box)

For task and session commands, `--json` writes a result to stdout. Success includes `"ok": true`. Command errors return `{"ok": false, "error": "<text>"}` with exit code 1. Argument parsing errors still write text to stderr.

| Command | JSON on success |
|---|---|
| `kan list --json [--all]` or `kan list --archived --json` | `{ok, now_ms, tasks: [TaskView], unassigned: [SessionView], dismissed: [SessionView], projects: [Project], notifications: [BoardNotification], bad_event_lines, bad_task_lines}`. `--project` and `--repo` keep only the tasks and sessions of the scope; `projects` and `notifications` are those of the whole board and of the tasks shown. `--all` includes unarchived Done tasks. `dismissed` holds the sessions hidden from `unassigned`. `--archived` returns archived tasks and empty `unassigned`, `dismissed`, and `notifications` arrays. |
| `kan show <task> --json` | `{ok, task: TaskView, resume: ResumeContext, timeline: [TimelineEntry]}`. It leaves out the handoff text, which only repeats these records. |
| `kan handoff <task> --json` | `{ok, task, handoff}`, with the task ID and the text |
| `kan whoami --json` | `{ok, session, via, task, in_log, assignment}`. The `session` is a session key, `via` is `--session`, `KANBAN_SESSION`, `CLAUDE_CODE_SESSION_ID`, `CODEX_SESSION_ID`, or `cwd`, and `in_log` is a boolean. The `task` ID and `assignment` can be `null`. |
| `kan new <title> --json` | `{ok, task, title}` |
| `kan project --json` | `{ok, projects: [Project], repositories: [Repository]}`. `Project` is `{id, name, favorite, repo_ids}`. `Repository` is `{id, name, folder, project_id}`, sorted by name |
| `kan project create / rename / delete / star / unstar --json` | `{ok, project: Project}`, as the command left it, or as it was before `delete` |
| `kan project add-repo / remove-repo --json` | `{ok, project: Project, repository}`, with the repository ID |
| `kan claim <task> --json` or `kan claim --new <title> --json` | `{ok, task, session, branch}`. The `branch` can be `null`. |
| `kan claim <issue> --json` | `{ok, task, session, branch, issue, created}`, with the stored key of the task's issue, and whether the command created the task |
| `kan link <issue> / unlink --json` | `{ok, op, task, session, issue}`. After an `unlink`, `issue` is the one that was taken away, or `null` when there was none. |
| `kan release --json` | `{ok, session}` |
| `kan note / block / unblock / done --json` | `{ok, op, task, session}`. The `session` can be `null` when targeting a task directly with `--task`. `done` adds `uncommitted[{worktree, branch, head, files}]`, the worktrees that the check found, where `head` is the commit that HEAD named (`null` before the first commit) and `files` is `[{change, path}]` or `null` for a folder that did not answer. The `change` is `changed`, `new`, or `deleted`. |
| `kan reopen / archive / unarchive / pin / unpin / snooze / unsnooze <task> --json` | `{ok, task}` |
| `kan archive --all-done --json` or `kan archive --done-before <duration> --json` | `{ok, archived}`, with the count of tasks just archived |
| `kan dismiss <session>... --json` or `kan dismiss --ended --json` | `{ok, dismissed}`, with the keys of the sessions just hidden. `kan undismiss` takes the same keys. |
| `kan undismiss <session>... --json` | `{ok, undismissed}`, with the keys of the sessions just returned |
| `kan intent / next --task <task> --json` | `{ok, task, op, cleared}`. The `op` is `intent` or `next_step`. |
| `kan hooks uninstall --agent <agent> --json` or `kan hooks uninstall --all --json` | `{ok, agents[{agent, file_path, state, events_to_add, events_to_fix, kept_count, backup_path, json_fragment, changed, error}]}`. `ok` is false when any entry has an `error`, and the exit code is then 1. With `--all`, `agents` holds only the configs that changed or failed, so it is empty when no hook was found. With `--all`, `instructions` holds one entry for each recorded file, in the shape of the next row. It is left out when there is none. If a file cannot be checked, both arrays hold only such files. If the login shell cannot be asked or the record of the instructions cannot be read, the result is `{ok: false, error}`. |
| `kan instructions status / install / uninstall --json` | `{ok, agents[{agent, file_path, resolved_path, state, reason, adoptable, warnings[{kind, path, message}], change{kind, text, diff}, backup_path, changed, error}]}`. `ok` is false when any entry has an `error`, and the exit code is then 1. `change` is what an install changed or, with `--dry-run`, would change. Its `kind` is `add`, `update`, or `adopt`. A warning's `kind` is `not_loaded`, `other_instructions`, or `not_checked`. If `uninstall --all` cannot read the record, the result is `{ok: false, error}`. |
| `kan doctor --json` | `{ok, data_dir, data_dir_exists, log_files[{name, bytes}], archive_count, archive_bytes, bad_event_lines, bad_task_lines, agents[{agent, config_path, hook_state, events_to_add, events_to_fix, error, last_event_ms}], tools[{name, path, present, executable, matches_app}], reference_tools, path{source, bin_on_path, kan}, findings[{level, code, message}]}`. `ok` is false when any finding is a `warning`, and the exit code is then 1. |

`TaskView` fields: `id`, `title`, `status`, `rollup`, `pinned`, `snoozed_until_ms` (`null` once the time has passed), `blocked_reason`, `created_ms`, `updated_ms`, `done_ms`, `archived_ms`, `bindings[{repo_id, branch, bound_ms}]`, `activity[{op, session, text, ts_ms}]`, `sessions[SessionView]`, `intent{text, source, session_key, ts_ms}`, `next_step{text, source, session_key, agent, ts_ms}`, `repo_ids` (where it was created or claimed), `project_ids` (§5.7), `issue{key, shown_key, values{key, title, status, assignee, url, read_ms}, last_try{ts_ms, problem}}` (§5.8), `pulls[{key, shown_key, added, values, statuses, since, first_read_ms, last_try}]` (§5.9), `warnings[{kind, worktree, since_ms, …}]` (§5.10). The `issue` is `null` without a link, its `values` and `last_try` before the first read, and `problem` when the last try worked. `pulls` comes with the one that most needs you first, and is empty without any. A pull request's `values` are `{key, title, url, state, draft, source_branch, target_branch, from_fork, conflicts, head_sha, checks[{name, state, url, id, seen_ms}], reviewers[{name, verdict, review, seen_ms}], closed_ms, read_ms}`, `statuses` are those that hold, in the order of §5.9, and `since` has the time that Kanban first saw each of them. The intent `source` is `first_prompt` or `edited`. The next-step `source` is `session_turn`, `latest_note`, or `edited`. A warning's `kind` is `shared_worktree` with `sessions` and `others` (`[{key, agent, task_id, turn_started_ms}]`), `branch_changed` with `session`, `agent`, `from`, `to` (`null` for a detached HEAD), and `changed_ms`, or `uncommitted` with `branch`, `files` (`[{change, path}]`, or `null` when the folder did not answer), and `recorded`, the count that the `done` op has.
`ResumeContext` fields: `task_id`, `intent`, `latest_note{ts_ms, text, session_key}`, `next_step`, `branch`, `worktree`, `sessions[SessionView]`, `recap{text, source, ts_ms, session_key}`. The recap `source` is `claude_recap` or `codex_thread_title`, and its `ts_ms` can be `null` (§6).
`SessionView` fields: `key`, `agent`, `session_id`, `cwd`, `repo`, `repo_id`, `worktree`, `branch`, `state`, `ended`, `half_done`, `title`, `intent`, `next_step`, `blocked_reason`, `started_ms`, `last_event_ms`, `resume_command`, `task_id`, `assignment`, `notifiable`.

The UniFFI adapter maps the same core snapshot that `kan list --json` uses into owned records.

### 7.7 Health report (`kan doctor`)

`health::report` in the core builds one read-only report. `kan doctor` prints it, including archive count and total bytes. The FFI `HealthReport` drops the archive totals, and Settings shows the rest of that report (§9.0, item 6). Its General pane adds the event log's total size, archives included, from the FFI's `event_log_bytes`.

| Check | How | Finding |
|---|---|---|
| Data directory and log sizes | `events.jsonl`, `events.1.jsonl`, and `tasks.jsonl` sizes. Archive count and total bytes are `kan doctor` output only; Settings shows only the event log's total | A missing directory is a note: it appears with the first event. A path that is not a directory, or cannot be read, is a warning. An `events.jsonl` of twice the rotation size (20 MB) is a warning: only the running app rotates it (§7.1) |
| Projects | Reads `projects.json` as `kan project` does | A file that cannot be read, or one from a newer version, is a warning: the board shows no projects and no change is written until it can be read (§5.7). A missing file is fine |
| Bad lines | The board's event replay reads the committed archives and both raw generations together. The task parser reads `tasks.jsonl` | Bad raw lines, unreadable logs, and skipped archive segments produce warnings. A torn write or a task op from a newer `kan` can make a bad raw line (§7.5, version skew) |
| Hooks per agent | `hooks::status`, the same check as `kan hooks status` | Not installed, needing repair, or an unreadable config is a warning. A missing config directory is a note |
| Last event per agent | Newest `ts_ms` per agent in the event log, with the board's agent aliases | Never a warning: a quiet log only means no agent ran. A connected agent with no events is a note, unless a log could not be read |
| Codex trust | Not checked | Always a note when Codex is connected. Configured hooks are not proof that Codex trusts them, and the Codex desktop app does not run them (M3 PR 0) |
| Installed tools | `~/.kanban/bin/kan` and `kanban-hook`: present, a regular file, an execute bit, and byte-equal to the app's bundled copies | Missing, not a file, not executable, or different from the app is a warning that points to **Replace Tools** in Settings ([D11](m3-plan.md#decisions-for-benny), [release plan D1](release-plan.md#decisions-for-benny)). A missing app copy is a note, not a difference |
| Session folders | The board's own Git lookups, which cover sessions with an open turn and sessions without recorded Git info (§5.5): `CommandGitResolver` records, per session folder, the latest lookup that failed because the process could not open a path (a `stat` error, or git's C-locale `Operation not permitted` / `Permission denied`), and forgets it when a later lookup gets past that. The report opens nothing itself. `kan doctor` resolves the board first, so it reports its own process | A permission failure is a warning: those sessions never reach their branch, or keep the recorded one while a turn is open. `EPERM`, which macOS returns for a privacy denial, makes one warning per protected folder (Desktop, Documents, Downloads, iCloud Drive), found by reading links without following them, that points at System Settings › Privacy & Security › Files & Folders and names the running app. Under `/Volumes` it names Removable or Network Volumes; elsewhere it names the path. `EACCES` names the path and its permissions |
| PATH | One `PATH` value and who it belongs to. An empty entry is the current directory, and paths compare after resolving symlinks | No `kan` on PATH, or a `kan` other than the installed one without `~/.kanban/bin`, is a warning. Another `kan` ahead of `~/.kanban/bin` is a note |

- 💡 **Bytes, not versions.** Every crate shares the workspace version, so two builds of `kan` print the same `--version`. Comparing the installed file with the app's copy catches every difference. The report never runs `kanban-hook`, because the shim reads stdin as a hook event.
- 💡 **Which app.** `kan doctor` compares with the app given by `--app`, else the app it runs from, else `Kanban.app` in `/Applications` or `~/Applications`. Each must be a `.app` with `Contents/Info.plist` and `Contents/Helpers/kan`. With none found, it says so in a note.
- 💡 **Execute bit only.** Any execute bit counts, because std cannot ask whether this process may run a file without running it. `install_tools` always writes mode 755.
- 💡 **Tool updates.** `kanban-core::tools` records each installed pair in `~/.kanban/bin/.kanban-tools.json`: the app's version, build number, and the SHA-256 of each tool. At launch the app replaces the pair only when both tools are regular files that still match the record, `~/.kanban` and `~/.kanban/bin` are not links, and the app is newer. Anything else waits for **Replace Tools**; the guide's **Install** changes nothing once a tool is there. Both tools are replaced together, or neither when the app lacks one. A replacement holds an advisory lock on `.kanban-tools.lock`, writes the journal `.kanban-tools.recovery.json`, stages both files, keeps a copy of each file it replaces, renames the staged files into place, then writes the record. The next install or launch finishes an interrupted replacement from its staged files or rolls it back from the copies, but only while each tool is still in a state the journal names; otherwise it leaves the tools for Replace Tools. `kanban-hook` is never run to read a version. [Release plan D1](release-plan.md#decisions-for-benny)
- 💡 **Whose folder access.** macOS grants folder access per app, and a rebuilt app can keep an earlier denial without asking again, so this warning may be the only sign of it. Settings reports what Kanban can open; `kan doctor` reports what its terminal can open. ([#59](https://github.com/benny123tw/kanban/issues/59))
- 💡 **Whose PATH.** `kan doctor` reports the shell it runs in. The app starts from launchd, whose PATH agents never see, so Settings reads `PATH` from the login shell with the same probe it uses for `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, and reports that.
- Nothing here runs in the hook's path. The report reads the whole event log, as the board already does; rotation bounds it (§7.1). Tools are compared in 64 KiB chunks.
- `--json` fails with the usual `{ok: false, error}` when a path is not UTF-8, instead of printing a partial report.

---

## 8. UniFFI interface (M2)

### 8.1 Choice

| Option | Pros | Cons |
|---|---|---|
| **A. Pass everything as JSON strings** (TokenBar’s approach, source: [the hackmd post](https://hackmd.io/@Nyanako0129/tokenbar-rust-swift-ffi-en); they measured ~1.6ms for a ~90KB JSON round trip) | Simplest, no type plumbing, schema drift is less painful | Swift has to hand-write `Codable`; not type-safe |
| **B. Typed records + enums (recommended)** | UniFFI generates Swift structs / enums; less glue | You have to learn UniFFI’s type rules (no `&mut self`, objects must be `Send + Sync`, ✅ official docs) |

The adapter uses typed records and enums. Use `kan list --json` to inspect the core projection from the terminal.

### 8.2 Rust side

[`kanban-ffi`](../crates/kanban-ffi/src/lib.rs) declares the interface with UniFFI 0.33 proc macros. `Board` wraps `kanban_core::Kanban` and exposes snapshots and task creation.

- `new(data_dir: Option<String>, environment: HashMap<String, String>) -> Result<Arc<Board>, BoardError>` opens an absolute data path. An omitted or empty value uses `KANBAN_HOME` or the platform default. A relative path returns `BoardError::Invalid`. `environment` is the app's environment. Without it, a detail ignores `KANBAN_NO_TEXT` and `CODEX_HOME`.
- `data_dir()` returns the configured path for display.
- `snapshot() -> Result<BoardSnapshot, BoardError>` reads on demand and includes tasks, sessions, and both bad-line counts. A missing directory yields an empty snapshot. I/O errors carry the failed path and its error message.
- 🧪 `task_detail(task_id)` and `session_detail(session_key)` read one task or one session for its page (§7.3). While the live board runs, they read its last publication. `task_detail_at(task_id, revision)` and `session_detail_at(session_key, revision)` read only the revision on screen, and return `Superseded` with the current revision once a newer one is published. An unknown task or session is `NotFound`.
- `create_task_from_session(session_key, title, choice) -> Result<Filing, BoardError>` creates a task and claims it for the selected session. It checks for existing assignment under the task lock. An assigned session returns `Conflict` with its task ID, and repeatedly changing event logs return `Unavailable`. `choice` works as in `assign_session`. `Filing` is `Filed` with the task ID, or `BranchShared` with the branch and the other sessions on it, which means that nothing was written (§5.5).
- 🧪 (M3) `health_report(home, claude_config_dir, codex_home, data_dir, app_tools, path, path_source, app_name) -> Result<HealthReport, BoardError>` is a free function over `health::report` (§7.7). Relative paths return `Invalid`; everything else becomes a finding.
- 🧪 (M3) `assign_session(session_key, task_id, choice) -> Result<Filing, BoardError>` claims an existing task for a session that is still unassigned. It shares those checks and the stamp after a `/clear`, and attaches the session's repository and worktree. `choice` says whether it also binds the feature branch (§5.5). Git is resolved outside `tasks.lock`. An ended session is accepted, so finished work can be filed. An already-assigned session returns `Conflict`. A done task returns `Invalid`. An unknown session or task returns `NotFound`. None of these refusals, nor exhausted retries, writes anything. An I/O error during the append itself can still leave the claim in the ledger, as with every ledger write.
- 🧪 `dismiss_sessions(session_keys) -> Result<Vec<String>, BoardError>` and `undismiss_sessions(session_keys) -> Result<Vec<String>, BoardError>` hide unassigned sessions and return them (§5.6). Each returns the keys it changed. A key that needs no change is skipped without an error, and `dismiss_sessions` also skips one that a task owns. `dismiss_ended_sessions(session_keys)` does the same for a bulk dismissal and also skips a session that has resumed. Undo passes the returned keys to the other call. `BoardSnapshot.dismissed` lists the hidden sessions.
- 🧪 (M4) `BoardSnapshot.catch_up` lists what Catch Up shows (§9.0, item 7): the task or session, its group, its newest changes, and the marks that make it seen. `catch_up_unavailable` is true when `seen.json` cannot be read. `TaskDetail.unseen` and `SessionDetail.unseen` are the marks for what that page shows, also for an archived task or a dismissed session, and empty when nothing is new. `mark_seen(marks) -> Result<Option<u64>, BoardError>` writes them. It returns the live revision that shows the result, or `None` when the caller has to read the board again. At that revision the page's `unseen` is empty too, also when the mark changed no row. `SeenMark.source` names the task, the session, the snooze, the task's pull requests, or the task's warnings that the mark is about.
- 🧪 (M4) `pin(task_id)`, `unpin(task_id)`, `snooze(task_id, until_ms)`, and `unsnooze(task_id)` write your pins and snoozes (§5.6). Each returns the task ID, writes nothing when nothing changes, and returns `Invalid` for a done task or a time that is not in the future. `BoardSnapshot.reminders` is what macOS should have scheduled or may still be showing. `notification_ids` leaves it out, because that list says which questions are still open.
- 🧪 (M4) **Projects** (§5.7). `BoardSnapshot.projects` and `repositories` are what Settings and the sidebar list. A project's repositories are those whose `project_id` is its ID. `scopes` has one entry for each project and each repository, with the IDs of the tasks (also archived) and the keys of the unassigned and dismissed sessions that it shows. All projects shows everything and has no entry. The rule stays in Rust: the app keeps the rows whose ID is in the entry, and a Catch Up row by its task or session. `TaskView.project_ids` is for the tag in Needs you, and `SessionView.repo_id` is the session's repository. `create_project(name)` returns the new ID. `rename_project`, `delete_project`, `set_project_favorite`, `add_repository(project_id, repo_id)`, and `remove_repository` change one project. `create_task(title, project_id)` creates the task in a project. `repository_for_folder(path)` returns the `Repository` of any folder in Git, with the project that has it, and writes nothing. A folder outside Git is `Invalid` (§5.7). While the board is live, each change is published before the call returns. A change from another process, such as `kan project`, shows after the next file event or poll, and a file that cannot be read keeps the last projects (§5.7).

### 8.3 Swift integration

The `--snapshot` command prints a one-shot summary and returns before the app starts. Swift fixture tests also compile a conformer to the generated `BoardObserver` protocol. The [M2 plan](m2-plan.md#uniffi-interface) describes the task actions and subscription lifecycle.

---

## 9. Desktop app (SwiftUI shell) and build (M2–M3)

### 9.0 What the desktop app must show (required)

The desktop app is the human-readable half of the product. These nine views are **required**, in this priority order. They read the core `BoardSnapshot`, whose task and session records are also available through `kan list --json` and `kan show --json` (§7.6.1). The timeline needs an additional projection.

1. **Task board with columns.** One card = one task. Columns follow `TaskRollup`: **Needs you / Blocked / Working / Waiting for next / Done**. A card shows id (`KAN-n`), title, the number of sessions, agent badges (Claude / Codex), branch, and "updated N ago". 🧪 (M3) The sidebar also opens Working, Waiting for next (grouped Idle, Stale, Open), and Done (every done task, grouped by day) as filtered lists with the same facts on one line each; Back and Forward restore them. See [M2 app UI §4.6](m2-app-ui.md#46-status-lists-m3).
2. **Per-task timeline.** Opening a card shows one time-ordered list merging: notes (`note`), blocks / unblocks, claims / releases / done / reopen, intent and next-step edits (from `activity`), and **sessions** (a session's start, each change between working, needs input, and idle, and its end or last activity). 💡 A small core projection `task_timeline(task) -> Vec<TimelineEntry>` does the merge so the CLI (`kan show`) and the app show the same thing. State changes come from the session fold, which records one on `Session.transitions` whenever the folded state changes while the session is live. They stay out of `SessionView`, so live board publishes do not grow; the live worker still publishes when only the transitions change, because it compares folded sessions as well as the board. Stale and transcript-inferred idle are derived at read time and never become rows. A last-activity row appears only when it is later than the last state change.
3. **"Needs you" attention.** A pinned list at the top of the popover and the window: tasks whose rollup is `needs_you` or `blocked`, showing `blocked_reason` or the pending `PermissionRequest` text, with "copy resume command" and "open task". This is the same set that notifies (§5.6). 🧪 (M4) Tasks you snoozed leave it until their time (item 8).
4. **Unassigned list (collapsed).** "Unassigned: N sessions" sits in a collapsed section. Expanding it lists sessions with no task. 🧪 Clicking one opens its page in the board window, with its first prompt, next step, recap, resume command, and its part of the timeline, so you can decide what to do with it ([#160](https://github.com/benny123tw/kanban/issues/160), [M2 app UI §9.2](m2-app-ui.md#92-session-page)). The page has the row's actions, and links to the task once one has the session. M2 lets you create a task from a session. 🧪 (M3) Drag a session from the board window's sidebar onto any card that is not Done to assign it with `assign_session`; the card shows a blue border while it would accept the drop. Each row's ghost **Assign** menu does the same from the keyboard or VoiceOver: **New Task…** (the M2 create-from-session field), then the open tasks in board order. One menu replaces the separate Create task button, because the sidebar row is too narrow for both and the session line. A drop accepts only the session this window started dragging, so text dragged in from another app is ignored, and a row a refresh removed mid-drag still reports its refusal. While the title of a new task is typed, the row hides its session line so Cancel and Create fit. A session with a create, assign, or dismiss in flight cannot be dragged or chosen again until it returns. Success selects the card unless a detail is open, and shows the task when that detail is the session's own page. A refusal (already assigned, done task, gone) shows in the Unassigned notice. Each row also has a **Dismiss** button, and **Dismiss N Ended Sessions** in the menu on the list's header hides the ended sessions on screen (§5.6). Both show a notice with **Undo** instead of asking first. The board window's sidebar lists dismissed sessions in a collapsed **Dismissed** section, where **Restore** returns one, and **Restore All** in its header's menu returns them all with a notice and **Undo**. The count here leaves them out. **No notifications** come from this list.
5. **Resume-context view.** The view you open when you come back to a task. It shows: **intent** (what you set out to do), the **last note**, the **next step** (your edit, `NEXT:` line, or last note; §6), the **branch / worktree**, and the **sessions** under the task (agent, state, last active, `resume_command`) with one-click copy of the resume command. This is the "what was I in the middle of" answer in one screen. 🧪 (M3) Edit replaces the intent or next step in place, and Clear edit drops your edit; Return saves, Esc cancels only the edit, and J/K do not switch tasks while an edit is open. The draft lives in `BoardModel`, so live refreshes of the same task keep it, and moving to another task drops it. Typing changes only the draft's text, which only the edit's field reads, so a keystroke does not run the board window or the rest of the task page again ([#204](https://github.com/benny123tw/kanban/issues/204)). Undo and redo in the field change the draft as typing does, so Return and Save write what the field shows ([#215](https://github.com/benny123tw/kanban/issues/215)). Every text field in the app follows this rule (§9.1). The text stays in the model rather than in the field's own state, so it lasts exactly as long as the edit, even when SwiftUI builds the field again. Saving the text already shown writes nothing, so opening and saving an agent's next step does not make it yours. Mark done and Reopen sit beside the title and write the same `done` and `reopen` ops as `kan`.

   🧪 (M4) **Copy handoff**, beside the title and in the command palette, copies a Markdown text to paste as the first prompt of a fresh Claude Code or Codex session. `kan handoff <task>` prints the same text. Its sections are the goal, blockers, progress (the recap), decisions and findings (the notes), the next step, where to work, and the first steps to take. A section without a record is left out. The rules:
   - **Core writes the text**, as `TaskDetail.handoff`, so the app and `kan` cannot drift apart.
   - **It uses only what the detail has already read.** It opens no other file and asks Git nothing more. A check made when you copy can be wrong when you paste, so the text tells the new session to run `git status` and what to do when the worktree is gone. It has no relative times for the same reason, except on the issue.
   - 🧪 (M5) **The issue comes before the sections**, on a line with its key, title, status, and how long ago Kanban read them, and a line with its address. The values are a copy, and their age says how far to trust them (§5.8). Its texts are single lines without control characters.
   - **Recorded text is quoted.** Prompts, notes, reasons, and recaps become quotes or list items without control characters, and the text opens by calling them records, not instructions. An old prompt then cannot read as an order, and no record can add a heading or a step.
   - **The branch, worktree, and repository come from one session**, the newest one with Git info. Taking each from the newest session that has it could pair one session's branch with another's worktree. Without such a session, the newest branch binding is used, then a session's folder.
   - **The task's other branches are listed too**, from its other sessions and its bindings: the newest 3, with the worktree when a session recorded one. `main` is left out, because it is never bound. A session that only looked around on `main` can be the newest, and its branch alone would hide the one with the work. When there are other branches, the first step does not name one to work on. It tells the agent to compare them with `git log` first, each in its own repository. A folder is listed only for the branch of the newest session that used it.
   - **A Git directory is not a place to work.** A bare repository, a submodule, or a separate Git directory has a `repo_id` that does not end in `/.git`. The text calls it the Git directory and tells the agent to find a checkout with `git worktree list`. That command also lists the Git directory itself, marked only when it is bare, so the text says that this entry is not a checkout.
   - **The transcript is the last resort.** Only its path is given, at the end, with a warning not to read it whole: it can fill the new session's context, and the board keeps only short excerpts on purpose (§4). The path is from the newest session that had a turn and recorded one, also when the log has only the end of that turn, because the session receiving the handoff can already be on the task through its branch.
   - **What may be missing is named.** The text says when the first prompt may have been cut at 200 characters. It has the newest 30 notes and counts the ones it leaves out. A first prompt that is itself a handoff is not given as the goal. Its first line and the sentence after it must both match, because a prompt you typed can start with the same words.
   - **The task's state changes the steps.** A working or waiting session adds a warning to ask before changing its files. A done task asks what is left to do before anything else, then runs `kan reopen` before `kan claim`, because a claim alone leaves it done.
   - **The claim has an exception.** `kan claim` binds the branch of the session, even when the agent runs it in another folder. The text tells a session that started in another checkout, on a branch of its own, to skip the claim.
6. 🧪 **(M3) Settings.** A separate window, opened with ⌘, from the app menu or the gear in the popover footer, also when only the menu bar item is showing. A sidebar switches between five panes, laid out as in macOS System Settings ([M2 app UI §4.8](m2-app-ui.md#48-settings)):
   - **Agents & Tools:** the §7.7 report. A status card leads with the first problem, or says everything is connected, then lists the other warnings and the notes. One row per agent, tool, PATH, and logs follows. Between them, one row per agent shows whether it has the [instructions](#61-agent-instructions-kan-instructions), with a sheet to add, update, adopt, or remove them. When a tool is missing, unusable, or not this app's copy, **Replace Tools** copies the bundled `kan` and `kanban-hook` into `~/.kanban/bin` and records the pair (D11, [release plan D1](release-plan.md#decisions-for-benny)). It runs only on that click, and the report is read again afterwards. A **Version** row says which build installed the tools, what launch replaced, and why a pair waits for Replace Tools. **Set Up Agents…** opens the setup guide. The sidebar item shows the check's result, in orange when something needs attention.
   - **General:** the app version and updates, the appearance, the notification permission, **Archive done tasks**, and the data folder with Show in Finder and the event log's size. **Turn On…** appears only when the permission was never asked; otherwise the button opens System Settings.
   - **Shortcuts:** the keymap editor ([M2 app UI §4.11](m2-app-ui.md#411-customizable-shortcuts)).
   - **Projects:** each project with its repositories, then the repositories in no project ([M2 app UI §4.13](m2-app-ui.md#413-projects-m4)). **New Project** is in the toolbar. The star puts a project in the sidebar. Deleting a project keeps its tasks and repositories.
   - **Issues & Pull Requests** (M5, M6)**:** the Jira and the Gitea server, and GitHub, each with its state, **Connect…**, **Change Token…**, and **Disconnect…**, a warning on the Gitea row when its token can't read pull requests, a warning on the GitHub row when its token can't read some pull requests or their checks, and the switches for suggestions and for pull requests found by branch ([M2 app UI §4.14](m2-app-ui.md#414-settings--issues--pull-requests-m5)). It asks the servers only while this pane shows.

   Opening Settings reads the report, the agent instructions, the permission, and the event log's size, off the main actor, and never asks for notification permission. It reads them again on Check Again and whenever the app becomes active. While its window is on screen, it also rereads the permission alone every 2 seconds, because System Settings changes it without telling Kanban, which may stay in the background the whole time. SwiftUI keeps a closed window's views alive, so the poll follows the window's occlusion state, not the view's lifetime: it stops when the window is closed, minimized, or fully covered, and resumes with an immediate reread when the window shows again. Each time the window shows again, Settings also reads the event log's size, which grows while the window is closed. Each check reads `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, and `PATH` from the login shell in one probe, and refreshes the overrides the setup guide uses. Settings gets the data folder from the board's model and shares the setup service, and it never opens a `Board`, so it starts no second live subscription. Readings of the permission count in the order they started, so the latest decides what is shown, and a permission answered in Settings wins over any reading still in flight. The app stays in the Dock while the board or Settings is visible, including after the Window menu reopens one.
7. 🧪 **(M4) Catch Up.** One page names every task, and every session without one, that changed since you last looked at it. [M2 app UI §4.12](m2-app-ui.md#412-catch-up-m4) has its layout and wording. The core decides the entries, the groups, and the changes, in `catch_up.rs`. The app only words and draws them. The rules:
   - **What counts on a task:** it was created, noted, blocked, unblocked, marked done, or reopened by anyone but you. An op without an author counts. Claims, releases, and edits of the intent or the next step are not news on their own.
   - **What counts on a session:** it started working, began to wait for you, or ended its turn. Each session shows only its latest change. A failed or interrupted turn also counts, and reads as stopped. A session end counts only when it cut off an open turn, so closing a terminal does not bring back a task whose end you have seen. A session start is no change, and neither is tool activity within a turn. Otherwise a running task would come back every two seconds.
   - **A second question while the first is still open counts**, and Claude's reminder of the same question does not. Two requests for known tool calls (§5.3) are the same when the call is. Without that, the same words are the same question. Two requests with the same words and no known call therefore count once.
   - **A turn goes on through a compaction.** Claude starts the session again when it compacts its context, which makes the session idle in the middle of a turn (§5.3). The fold therefore keeps whether a turn is open apart from the state, and a session that ends after a compaction still cut off its turn. Any other start means that the open turn is gone, and the session reads as stopped.
   - 🧪 **A snooze that ended is a change too**, at the time you chose, and the task is then in **Needs you** whatever its state, until you look at it. A reminder is easy to miss, and notifications can be off, so this page keeps it. Ending a snooze by hand leaves nothing here, and neither does a task that is done before the time. While a snooze runs, the task's other changes are listed in **Other changes** instead of **Needs you**: the page names every change, and you said “not now”.
   - **Groups follow the state now**, not at the time of the change: **Needs you** (waiting for you, or blocked), **Finished** (done, or the last turn ended), **Still working**, and **Other changes**. A stopped turn is in the last one, because nothing finished.
   - 💡 **An unanswered question stays in Needs you.** The board calls a session stale after 10 quiet minutes (§5.3). After a day away, that would empty the group that matters most, so here a session that still waits for an answer counts as waiting. The cost: a question closed with Esc that left no event also shows there, until you look at it once. The board itself is unchanged.
   - 🧪 **(M6) A task's pull requests count too:** a failed check, a request for changes, a conflict, a merge or close, an approval, and every check passed. §5.9 has the rules.
   - 🧪 **(M7) A task's warnings count too:** a shared worktree, a branch change, an agent marking it done with uncommitted files, and an overlap that is over. §5.10 has the rules.
   - **Archived tasks:** one that you archived is left out. One that Kanban archived by itself (`by = "auto"`) stays while it has a change you have not seen, so a long absence does not hide what finished. An archive without an author counts as yours. Dismissed sessions are left out.
   - 💡 **A task and each of its sessions are seen separately.** A task's page shows both, so it marks both. A session's page marks the session. Reading an unassigned session's page and then filing the session under a task therefore does not bring it back, and neither does a session that leaves its task, for example when the task is done and only its branch had bound the session. A session that you never looked at is new under a task that you have seen. The task's time cannot stand in for its sessions: the hook writes a line a moment after the time in it, so a turn that ended just before a note can reach the log after you read the note.
   - **Opening a task's or a session's page marks it** once the page shows a detail read in this visit. Leaving the page marks what it showed by then. A page that only stays open marks nothing more, because you may have walked away from it. The board, the lists, the palette, and the popover mark nothing by themselves.
   - **A page counts only while the board window shows it.** A notification can open a detail in the model while the window is closed, or while the setup guide or a failed read has the place of the pages. The pages report whether the window shows them, and nothing is marked until it does. When they go, because the window closes or the guide opens, you leave the page. A window that other windows cover still shows its page, because uncovering it would otherwise mark the page that you had walked away from. Quitting marks nothing: a restart of the Mac can quit the app while you are away.
   - 💡 **A seen row cannot come back from an older publication.** `mark_seen` writes the file first and then asks the live worker to project the board again. Every projection reads the file, and revisions only grow, so each revision after that one has the marks. A mark that advances a time always makes a revision, even when no row goes, as for a dismissed session. A page read at the returned revision therefore has nothing new. The app waits for it and hides no row early. In pull mode it reads the board again.
   - **Cost:** one pass over the ledger and the folded sessions, with no timeline per task. Measured on 2026-12-16 in a release build with 11 MB of events, 300 tasks, 400 sessions, and a change in every one: 0.3 ms for a board read that takes 54 ms, plus 0.1 ms to read `seen.json`. The fold takes as long as before. Marking a task writes the file in about 5 ms, off the main thread.
8. 🧪 **(M4) Pin and snooze.** “This one matters” and “not now, remind me then”. §5.6 has the rules of the data, and [M2 app UI](m2-app-ui.md#38-pinned-and-snoozed-m4) the layout and wording.
   - **Pinned first, everywhere a task is drawn in a group:** the board's columns, the groups of the lists, the popover's sections, the palette's tasks, and `kan list`. Core and the app each have one definition. Among pinned tasks the old order applies. In the popover, pinned tasks lead the whole Needs you section, also a blocked one before an unpinned question, so its limit of 5 drops no pinned task for another. The window has no such limit, and there a block never passes a question. Catch Up stays in the order of its changes, because it says what happened and when.
   - **A snoozed task is out of what asks for you:** the menu bar number, the Needs you strip and groups, and the popover with its counts. Its card stays in its column, and its row in the lists. The numbers follow the rows under them: Needs you counts without it, and Working and Waiting for next with it.
   - 💡 **It must not vanish.** The Needs you page ends with a **Snoozed** group of every snoozed task whatever its state, the first to end first. That page is the one place to see what you put off.
   - 💡 **macOS delivers the reminder, not a timer in the app.** A request with a time is scheduled for every snooze that is still ahead, so the reminder comes once, also when Kanban has quit or the Mac slept. Every snooze gets one, whether its task waits for you or not, because you asked for it.
   - 💡 **The app compares with what macOS has**, and keeps no list of its own. Requests outlive the app, and macOS drops the ones added without permission. Each comparison adds what is missing, replaces what changed, and removes what is gone. It runs when the set of reminders changes, and whenever the permission is read. It knows a reminder by its ID and its time, because every snooze of a task has the same ID: one that macOS still shows from an earlier snooze goes, also when the next one has ended too. A permission that is turned on later schedules every snooze that is still ahead. While a snooze runs, the app reads the permission every 10 seconds, because System Settings changes it without telling Kanban.
   - 💡 **A removal and an addition never name the same request.** macOS takes removals on a thread of its own and could drop the new request. Adding one with the same ID already replaces the old one.
   - **Quitting waits until macOS has confirmed the requests**, within the limit that quitting has for writes ([M2 app UI §6](m2-app-ui.md#6-actions)). A snooze is only worth its reminder, and you may quit right after setting it.
   - **Nothing is removed before the board was read**, so a slow or failed first read does not cancel the reminders of the last run.
   - **The time is in UTC in the request**, so the reminder stays at the moment that you chose when the Mac changes its time zone. It is rounded up to the next full second, because macOS counts in seconds, and the board then already asks for the task.
   - **Preset times follow the calendar.** Tomorrow and Next week are 9:00 on that day, also across a change of the clocks. The hours are real hours.
   - ⚠️ **Limits.** When a task is done or unsnoozed from a terminal while Kanban is not running, macOS still shows its reminder. A snooze that ended while notifications were off, or before Kanban first saw it, gets no notification later. Catch Up has it, and Needs you when the task waits for you.
9. 🧪 **(M4) Projects.** Group related repositories into a project, mark favorite projects, and filter the board by project or repository. **Needs you** stays available across all projects. §5.7 has the storage and the rule for what a project or a repository shows, and [M2 app UI §4.13](m2-app-ui.md#413-projects-m4) has the sidebar, the scoped lists and toolbar, Settings › Projects, the remembered choice, the ⌘K results, and the keys.

Data availability today (🧪 in `SessionView` / `TaskView`): intent, next_step, branch, worktree, resume_command, started_ms / last_event_ms, activity, bindings are all present. The merged timeline projection (M2), session state transitions (M3), and the resolved task intent and next step with your edits (M3) are present too.

### 9.1 Interface

Menu bar popover: [M2 app UI §5](m2-app-ui.md#5-menu-bar-popover).

**Notifications:** `UNUserNotificationCenter`. The app behavior is specified in [M2 app UI §10](m2-app-ui.md#10-notifications-pr-7).

- Request authorization with `requestAuthorization(options: [.alert, .sound])` from the setup guide's Notifications step ([M2 app UI §11](m2-app-ui.md#11-setup-guide-pr-8b)), not at launch. At launch, read the current authorization.
- Show the startup backlog in the menu bar, popover, and board. Post via `on_notification` for conditions that become eligible after startup (§5.6). Use `BoardNotification.id` to identify repeat deliveries.
- 🧪 (M4) Schedule the reminders of snoozed tasks with `UNCalendarNotificationTrigger` (§9.0, item 8). Their IDs never reach the code that withdraws answered questions.
- Tapping a notification opens the window and selects that task (needs `UNUserNotificationCenterDelegate`).
- **Bundle:** use the permanent ID `io.github.benny123tw.kanban` and ad-hoc signing with `codesign -s -`. `bundle-app.sh` writes `CFBundleShortVersionString` from the workspace version and `CFBundleVersion` from `KANBAN_BUILD_NUMBER`, so `swift/Info.plist` carries no version ([release plan](release-plan.md) PR 1). M2 PR 7 checked permission, delivery, and click-through in the signed bundle, and the [M3 closeout](m3-plan.md#closeout-results-pr-12) checked denial, delivery, and click-through. The earlier report of a bare executable failing or crashing also remains unverified.

**Text fields:** 🧪 Undo and redo change a field's value as typing does, so an action uses the text that the field shows ([#221](https://github.com/benny123tw/kanban/issues/221)). The command palette's results and Return, **Create** for a new task and for a task from a session, the Snooze time, the Intent and Next step edits, and the Settings search results all follow the rule. The secure field for a server's token is the exception: its typing is never an undo step ([M2 app UI §4.14](m2-app-ui.md#414-settings--issues--pull-requests-m5)).

- AppKit's field editor posts no text change for an undo or a redo. A SwiftUI text field updates its binding only on a text change. Without help, the binding keeps the text from before the undo until the next keystroke.
- Each of these fields applies `reportsUndo(while:)`. While the field has the keyboard, the modifier calls `didChangeText()` on the field editor after each undo and redo. The text then reaches the binding the same way typed text does. In these fields, SwiftUI writes nothing back into the field after the call, so the call adds no undo step and redo still works.
- The modifier looks only at the field editor of its own window. An undo in another window's field, or in another field of the same window, is left to that field's own modifier.
- The Settings search is the app's own `NSSearchField`, not a `searchable` field ([#223](https://github.com/benny123tw/kanban/issues/223)). Each time a `searchable` query changes, SwiftUI writes the previous query and then the new one back into the field, and both writes go on the field's undo stack. That left ⌘Z steps that changed nothing, and with the modifier, the writes after an undo cleared the redo stack. The app's field takes the query only when the app changes it, as when a result is chosen, so it applies the modifier like the other fields. The field also passes on its action, because the clear button empties a field that doesn't hold the keyboard without a text change.
- The field keeps `searchable`'s place, look, and keys. It sits above the sidebar list with the system's insets, and its cell scrolls a long query as `searchable`'s does. Unlike `searchable`'s, it keeps single-line mode, so a pasted line break becomes a space instead of going into the query. ↓ moves the keyboard to the sidebar's first pane, and Esc in an empty field plays no alert sound. The sidebar list takes the keyboard when Settings opens, because the field, as the first view in the sidebar, would otherwise take it.

**Keep it resident:** `LSUIElement = true` stays in `Info.plist`, so the process starts as an accessory app without a Dock entry. While the board window is open the app uses the regular activation policy, so the board appears in the Dock and Cmd-Tab. Closing the window returns to the accessory policy and leaves the menu bar item and the live worker running. [M2 menu bar, window, and notifications](m2-plan.md#menu-bar-window-and-notifications)

### 9.2 Build pipeline

Build and sign the arm64 app on macOS 26.

```sh
make -C swift app      # Kanban Dev
make -C swift release  # Kanban
make -C swift dmg      # Kanban-<version>.dmg
make -C swift smoke    # both, and the app inside the DMG
```

On a GitHub-hosted runner, `smoke` also starts the release app for 10 seconds ([smoke-launch.sh](../swift/scripts/smoke-launch.sh)). The tests and Kanban Dev use no real notification center, so nothing else runs that code before a release: 0.7.0-rc.1 stopped at every launch because of it. Anywhere else `smoke` skips the launch, because that app would withdraw the reminders of an installed Kanban.

[CI](../.github/workflows/ci.yml) runs two Mac jobs side by side when a change can affect the Mac build: **Mac build and test** for the Rust and Swift tests, and **Mac app and cask** for `smoke` and the Homebrew cask.

- **`main` repeats the checks of a merged pull request.** Pull requests can restore only the caches of `main` and their own, so the run on `main` fills the cache for the next one. It also checks a merge whose base had moved on.
- **SwiftPM's build is not cached, only its downloads.** SwiftPM decides what to build again from file times, and a fresh checkout changes all of them.
- **[Repeat the Swift tests](../.github/workflows/repeat-tests.yml)** runs the same build's tests many times on four runners. Start it by hand when a test fails now and then, or to check a fix for that.

The debug Rust dylib supplies metadata for Swift binding generation. The build pairs the generated header and Clang module map with the selected debug or release static archive. SwiftPM links that XCFramework into `KanbanBindings`. Both bundles come from the same build:

- **Kanban:** `swift/.build/Kanban.app`, with the permanent ID.
- **Kanban Dev:** `swift/.build/Kanban Dev.app`, with the ID `io.github.benny123tw.kanban.dev`. `DevSandbox` keeps it out of the real board, tools, and agent configs, and it posts no notifications ([release plan](release-plan.md) D2). [M2 build details](m2-plan.md#repo-layout-and-cli-build)

Releases come from [release.yml](../.github/workflows/release.yml). Pushing a tag `vX.Y.Z`, or `vX.Y.Z-rc.N` for a prerelease, starts it, and the release is public when the run succeeds. The build job reads only the repository: it checks that the tag names the workspace version, runs the macOS CI checks without a build cache, and runs `make -C swift smoke` with build number `run_number × 1000 + run_attempt`. It then uploads the DMG and its SHA-256. The notes job, also read-only, runs [release-notes.sh](../.github/scripts/release-notes.sh): git-cliff, set up in [cliff.toml](../cliff.toml), groups the conventional commit titles since the previous tag by type and links their PRs, under the tag's message as the opening. A candidate lists the changes since the previous version tag in its history, leaving out tags on its own commit, and a release those since the previous release, so its notes gather every candidate's changes. git-cliff orders the tags by commit time: its `topo_order` keeps them in name order, where `v0.10.0` sorts before `v0.9.0`. The publish job alone may write: it checks the SHA-256 and runs [publish-release.sh](../.github/scripts/publish-release.sh), which creates the release as a draft, or updates the draft an earlier run left, uploads the assets, checks the tag again, and only then publishes it. CI runs that script against a stand-in `gh` ([test-publish-release.sh](../.github/scripts/test-publish-release.sh)) on every change. A separate job runs the Rust checks on Ubuntu, as CI does, and publishing waits for it too. A release needs no candidate ([D7](release-plan.md#decisions-for-benny)). The publish job refuses notes that list no changes, a tag whose release is already published, a tag that has moved off the built commit, and, for a draft an earlier run left, one without the `kanban-release` line, one holding other files, or one holding a newer build. Runs for one tag queue rather than cancel each other. A hidden `kanban-release` line in the notes names the build and commit the release holds; a rerun writes it before replacing the assets, so an older run cannot replace a newer build. A published release is never changed: a fix needs a new tag. When there is a candidate, the [release check](release-plan.md) runs on it and the release is tagged on the same commit. After a stable release, the cask job writes the Homebrew cask to `benny123tw/homebrew-tap` ([release plan](release-plan.md#homebrew-cask)).

### 9.3 Minimum macOS version

✅ **Decision (Benny, 2026-12-03): you are on macOS 26.5.1**, and this is a single-user app. So the deployment target may simply be **macOS 26**: no back-deployment code paths. 💡 I would still avoid 26-only APIs unless they buy something real, so an older Mac stays possible. `MenuBarExtra` needs macOS 13 and `@Observable` needs macOS 14 (⚠️ from memory); both are satisfied. Pitwall requires macOS 26 as well (✅ `Package.swift`).

---

## 10. Milestones (re-cut 2026-12-03 for kanban)

The [roadmap](roadmap.md) explains the proposed M4–M8 sequence and the decisions still open for each milestone.

| Milestone | Scope | Status |
|---|---|---|
| **M0 hook validation on macOS** | Capture real Claude Code and Codex hook events with the [M0 kit](m0/README.md). | CLI sessions validated on 2026-12-03. [Remaining checks](m0/README.md#remaining-checks). |
| **M1 core + CLI** | Rust shim, event schema and session fold, task layer, assignment, notification rules, `kan` CLI, and synthetic fixtures | Core and CLI implemented, including the M0 findings. Passed a live macOS smoke test with real agents on 2026-12-09. |
| **M2 UniFFI + desktop app** | UniFFI bindings, `notify` / FSEvents, the five required app views of M2 (§9.0), system notifications, signed app bundle, and a user-invoked hook installer for selected agents | All PRs in the [M2 sequence](m2-plan.md#pr-sequence) are merged, and the [real-agent check](m2-plan.md#hook-installation) passed on 2026-12-09. The CLI carry-over checks passed in the [M3 closeout](m3-plan.md#closeout-results-pr-12). Desktop apps ([M3 PR 0](m3-plan.md#pr-0-results)): Claude desktop Code sessions logged their events, its `SessionStart` and `SessionEnd` were not run, and the Codex desktop app did not run hooks on the build tested. |
| **M3 polish** | Session state transitions in the timeline, manual intent / next-step edits (as ops in `tasks.jsonl`), Done and Reopen in the app, drag-to-assign, a health report behind `kan doctor` and a settings page, sidebar views for Working, Waiting for next, and Done, and rotation of `events.jsonl`. See the [M3 plan](m3-plan.md). The ⌘K palette and light theme moved out (#36, #37). | All PRs merged, and the [closeout](m3-plan.md#closeout-results-pr-12) passed on 2026-12-10. |
| **Release 0.1.0** | Ad-hoc-signed DMG for Benny, one version number, tool replacement after upgrades, idle CPU fix, separate development builds, install and upgrade docs. See the [release plan](release-plan.md). | Released as [v0.1.0](https://github.com/benny123tw/kanban/releases/tag/v0.1.0) on 2026-12-12, after the [release check](release-plan.md#pr-9-results) on `v0.1.0-rc.4`. |
| **[M4 handoffs, Catch Up and projects](roadmap.md#m4--copy-handoff-catch-up-and-projects)** | Record each session's branch as it was, copy context to another agent, catch up on local activity, pin tasks, snooze reminders, and filter by project or repository | Steps 1 to 5 are done |
| **[M5 read-only Jira / Gitea mapping](roadmap.md#m5--read-only-jira-and-gitea-issues)** | Link self-hosted issues by external key, suggest links from branches, and refresh title, status and assignee (§13, decisions 2 and 7) | 🧪 All steps are built (§5.8): the core, the servers, `kan`, Settings › Issues & Pull Requests, the card, the detail, ⌘K, the refresh, and the suggestions. The check with real servers is left |
| **[M6 delivery tracking](roadmap.md#m6--pull-requests-ci-and-review)** | Show pull requests, CI, review and merge status alongside local task progress | 🧪 All four steps are built (§5.9): the core, the Gitea round, `kan`, the app's card, detail, Settings, and rounds, Catch Up, archiving, and GitHub beside Gitea. Not run: a real Gitea server and a real GitHub token in the app |
| **[M7 parallel work and dependencies](roadmap.md#m7--parallel-work-and-task-dependencies)** | Flag worktree conflicts, and track task dependencies | 🧪 Step 1 is built (§5.10): two sessions in one worktree, a branch that changed, and uncommitted changes on done, in `kan`, the card, the detail, the Mark Done sheet, and Catch Up. Step 2, dependencies, is proposed |
| **[M8 optional AI summaries](roadmap.md#m8--optional-ai-summaries-and-prioritization)** | Opt-in summaries and suggested priorities | Only if tasks still lack context after M4 |

---

## 11. Risks

| Risk | Notes | Mitigation |
|---|---|---|
| **Hooks block the agent** | A stuck synchronous hook slows the agent. ✅ Claude does not enforce a timeout on async hooks | Shim has an 800ms watchdog, always exits 0, prefer `async:true`, set `SessionEnd` `timeout:2` |
| **Bad hook output is treated as a block** | ✅ Codex `Stop` / `Interrupt` require JSON on stdout | 🧪 The shim prints `{}` on startup |
| **Hook format or fields change** | Every vendor marks fields as evolving; ✅ Codex says the transcript format “is not a stable interface” | All fields Option, a `v` version, skip bad lines, `doctor`; the core does not depend on the transcript (interrupt detection is the one exception) |
| **Codex trust** | ✅ Non-managed hooks must be reviewed; a changed definition must be re-trusted | Keep the hook definition string fixed; only update the binary; the [install guide](install.md#set-up-your-agents) spells out the steps |
| **Claude interrupt has no event** | ✅ Esc does not fire `Stop` | Stale rule + transcript-tail fallback |
| **Gatekeeper / notifications** | An unsigned app is blocked; `UNUserNotificationCenter` needs a real `.app` bundle | For personal use: ad-hoc sign, allow once by hand; shipping needs an Apple Developer account and notarization (⚠️ cost and process not researched) |
| **Privacy** | The log contains prompt fragments, paths, and agent notes | 🧪 Store only truncated text, no `tool_input`, file mode `0600`, `KANBAN_NO_TEXT=1` to disable text and recaps; nothing is uploaded |
| **Auto-summary recursion and cost** | The summarizer itself would fire hooks | `KANBAN_INTERNAL=1`, opt-in, rate limit |
| **Learning curve** | No Swift or UniFFI experience | JSON fallback first, have an AI draft the SwiftUI skeleton, use Pitwall’s `PitwallCore` / `Pitwall` split as a template |
| **Logs grow without bound** | Append-only | Rotate at 10 MB, compact replaced generations, and expire archive segments after 30 days by their newest event. Replay the retained logs from oldest to newest. 🧪 M3 PR 10 and #39 (§7.1) |
| **Agents ignore the CLI convention** | The new direction relies on agents calling claim / note / block themselves | Branch binding as a fallback; unassigned list is collapsed but visible; spell it out in `CLAUDE.md` / `AGENTS.md` (§6) |
| **CLI resolves the wrong session** | ✅ **M0:** both agents expose a session variable in the shell they run commands in, so this mainly bites when a human runs `kan` from a terminal | Order is `--session`, `KANBAN_SESSION`, `CLAUDE_CODE_SESSION_ID` / `CODEX_SESSION_ID`, then cwd only when unique, otherwise error (🧪). Nested agents (both variables set) must pass `--session` (🧪) |
| **Desktop apps may not share the CLI hook config** | The Claude and Codex desktop apps might ignore `~/.claude/settings.json` / `~/.codex/hooks.json`, or fire different events, so their sessions would be invisible | [M3 PR 0](m3-plan.md#pr-0-results) ([#41](https://github.com/benny123tw/kanban/issues/41)). |
| **Wrong branch assignment** | A session switches branch mid-flight; another session switches the branch in the same folder; several tasks bind the same branch | An open turn follows the folder, and a finished one keeps the branch that the hook recorded, or has none (§5.5, 🧪). Default branches are not bound, claim wins, most recent binding wins (🧪); the UI can reassign by hand, and asks before it binds a branch that other sessions are on |

---

## 12. Sources (read on 2026-12-02; Cursor / Grok are only for Appendix A)

- Claude Code hooks: https://code.claude.com/docs/en/hooks
- Codex hooks: https://learn.chatgpt.com/docs/hooks
- Grok Build hooks (TUI): https://docs.grok.com/build/features/hooks
- Cursor / Agents Window hooks: <https://cursor.com/docs/hooks> (the content now lives on the Grok Build docs site)
- UniFFI: [proc-macro](https://mozilla.github.io/uniffi-rs/latest/proc_macro/index.html), [interfaces and `with_foreign`](https://mozilla.github.io/uniffi-rs/latest/types/interfaces.html), [library mode bindings](https://mozilla.github.io/uniffi-rs/latest/tutorial/foreign_language_bindings.html)
- Pitwall (state rules, read-only, `.app` packaging): https://github.com/afadil/pitwall
- Rust core + Swift shell examples: [TokenBar post](https://hackmd.io/@Nyanako0129/tokenbar-rust-swift-ffi-en), [vergissmeinnicht](https://github.com/hnsstrk/vergissmeinnicht), [UniFFISwiftFramework](https://github.com/apardee/UniFFISwiftFramework)
- Shrinking the binary / `target/`: [Tauri App Size](https://v2.tauri.app/concept/size/), [Samet Demir](https://sametdemir.com/programming/taming-rust-target-directory/)

---

## 13. Decisions (resolved by Benny, 2026-12-03)

These replace the earlier "questions that need a decision." Each says what it means for the design.

1. **Stale is accepted for now.** `needs_input` still turns into "no activity" after 10 minutes without events. A session that really is waiting on you also drops if you walk away; we live with that and revisit if it bites (§5.2).
2. **`claim` of an unknown key stays an error** for a `KAN-` ID. You need `kan claim --new "<title>"`. For an issue, decision 12 replaces this one.
3. **`--session` is fine for several Codex sessions in one worktree.** No "one agent per worktree" rule. M0 then found `CODEX_SESSION_ID` in the Codex shell, so an agent calling `kan` is identified without `--session`; the CLI errors and lists candidates only when it falls back to cwd and the cwd is ambiguous (§7.6).
4. **Only `main` is the default branch.** `master`, `develop`, `dev` and `trunk` are treated like any other branch and can bind a task (§5.5). 🧪 This is what the code does today (`is_default_branch`).
5. **macOS 26.5.1.** The deployment target may be macOS 26 (§9.3).
6. **Uses Claude Code + Codex, plus both desktop apps.** Hooks must work there too. [M3 PR 0](m3-plan.md#pr-0-results) ([#41](https://github.com/benny123tw/kanban/issues/41)).
7. **Jira and Gitea are self-hosted, and you can create API tokens without restriction.** Decision 12 has the mapping.
8. **Idle sessions age out after 12 hours by default.** (Benny, 2026-12-12) A closed terminal, killed process, or desktop app can leave a session that never sends `SessionEnd`. In the M3 closeout, closing an interactive Codex 0.175.0 terminal at an approval logged `Interrupt` without `SessionEnd`. Use the last activity time for every agent so the same rule works across CLIs and desktop apps (§5.3). [Issue #61](https://github.com/benny123tw/kanban/issues/61)
9. **Archive finished tasks with an append-only op.** (Benny, 2026-12-12) Archiving clears finished tasks off the board while preserving their detail and history. Archived tasks keep Done status, including its session assignment and notification rules. They are accessible through `kan show`, `kan list --archived`, and the Done section's archived list. Single and bulk archiving append `v: 1` operations. Older CLI and app versions skip `archive` and `unarchive` as bad lines, which Health reports. A rollback to those versions after writing archive operations requires restoring the pre-upgrade data backup. [Issue #38](https://github.com/benny123tw/kanban/issues/38), [Log compatibility and rollback](release-plan.md#facts-that-shape-the-plan)
10. **Show an agent's recap on the task, best effort.** (Benny, 2026-12-12) The detail and `kan show` show the latest Claude `away_summary`, or the Codex thread title when Codex has no recap, with its source and age. The recap sits beside the intent and the next step, never in their place. The formats are undocumented, so each read is bounded (the last 1 MiB of a transcript, the last 4 MiB of the Codex index) and anything unexpected shows nothing (§6). Codex's SQLite state is not read, so `kanban-core` stays std only. [Issue #46](https://github.com/benny123tw/kanban/issues/46)
11. **Archive old Done tasks automatically.** (Benny, 2026-12-14) Done tasks pile up, and few people archive them by hand. **Settings › General** offers **Off**, 1, 7, or 30 days, on at 7 days by default. The app runs the pass at launch and then once a day, and `kan archive --done-before <duration>` does the same from cron or a terminal. The clock is `done_ms`, so later notes do not delay the archive. 🧪 (M6) A pull request does: a done task with an open one stays, and a merge or close after `done_ms` starts the clock again (§5.9). A task unarchived since its latest `done` stays until it is finished again. The verb stays **archived**. The app writes `by: "auto"` and shows the actor as **Kanban**. `kan` writes `by: "user"` because a person ran it. Older app versions show `by: "auto"` as “You”, and nothing fails ([m2-app-ui §4.8](m2-app-ui.md#48-settings)). [Issue #135](https://github.com/benny123tw/kanban/issues/135)
12. **Link tasks to Jira and Gitea issues, read-only.** (Benny, 2026-12-21) A task has at most one issue, and the form of a key alone says which system it is for. `claim <issue>` creates a task only after Kanban read the issue. The two statuses stay side by side, and neither changes the other. Tokens are in the login keychain through `/usr/bin/security` (§5.8). [Issue #246](https://github.com/benny123tw/kanban/issues/246)

**Choices I made that you may overrule:** the `KAN-` id prefix (§1.2), the lower-case data dir `kanban`, the entry-point type name `Kanban`, and the install dir `~/.kanban/bin`.

---

## 14. M0 results (real sessions, macOS 26.5.1, 2026-12-03)

The [M0 hook validation notes](m0/README.md#results) record the event observations, their effect on the design, and the remaining checks.

---

## Appendix A: Out of scope (Cursor, Grok Build)

The company only uses Claude Code and Codex. The following was verified on 2026-12-02 and is kept for reference; it is not on any milestone:

- **Cursor / Agents Window** (✅ docs): `~/.cursor/hooks.json` (`"version": 1`), camelCase events (`sessionStart` `beforeSubmitPrompt` `postToolUse` `stop` `sessionEnd`); the session field is `conversation_id`; `stop` has `status` (completed, aborted, error); **a malformed response blocks permission-class actions** (the shim would have to print `{"continue":true}`). ⚠️ No “waiting for permission” event was found, so `needs_input` cannot be detected reliably.
- **Grok Build TUI** (✅ docs): `~/.grok/hooks/*.json`, PascalCase, fields `sessionId` `hookEventName` `workspaceRoot`; default timeout 5 seconds; every hook process gets a `GROK_HOOK_EVENT` environment variable. **It also reads `.claude/settings.json`.** ⚠️ Unverified whether it reads the user-level file (if it does, a Claude hook might mix Grok events into the log; 🧪 the current shim only accepts `--agent claude|codex`, anything else is tagged `unknown`).
