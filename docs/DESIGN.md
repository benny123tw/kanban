# AgentBoard design document (working title)

> **An agent-first task board:** track Claude Code and Codex sessions, hang them under tasks, and answer “what was I in the middle of, and who is waiting on me?”
> Agents report through a small CLI (`claim`, `note`, `block`, `done`); you open tasks; later, a read-only mapping to Jira and Gitea.
> Rust core + a thin SwiftUI shell (menu bar + window), later joined with UniFFI.
> First draft: 2026-12-02. **Revised 2026-12-03** (task layer, CLI, narrowed scope, M0 / M1 implementation). Author: Boba (for Benny).

## 0. How to read this document

Marker legend:

- ✅ **Verified:** I read official docs or source. Sources are in §12.
- 🧪 **Tested on the box:** Ran on the Linux box against **synthetic data** (`cargo test`, manual runs). **Not** a real agent, and not macOS.
- ⚠️ **Unverified:** Not tested, or I only saw search snippets. Confirm before building on it.
- 💡 **Opinion:** My design judgment; you can overrule it.

What was reviewed: the full Claude Code hooks docs, the Codex hooks docs, and the UniFFI official docs (proc-macro, `with_foreign`, library mode). **No hook was installed on any real machine, and no real Claude Code or Codex session was run.** Actual hook behaviour is still untested — that is what M0 is for.

### 0.1 Highlights of the 2026-12-03 revision

1. **New task layer (§5.4–5.6).** The board’s unit is a **task**, not a session. One task can have many sessions (Claude and Codex mixed), grouped by explicit claim, then by git branch / worktree.
2. **Agent-first CLI contract (§7.6).** Agents call `agentboard claim / note / block / done` themselves; you mostly just open tasks (`agentboard new`).
3. **Unassigned list.** Sessions with no task sit in a collapsed “unassigned” list and **never notify**.
4. **Scope cut to Claude Code and Codex only.** Those are the only agents the company uses. Findings about Cursor and Grok Build moved to Appendix A and are off the milestone list.
5. **Read-only Jira / Gitea mapping** is a later milestone (M5). We do not write back.
6. **The M0 kit and the first M1 slice are already on the box:** `/workspace/agent-board/` (Cargo workspace, shim, core, CLI, 47 tests) and `/workspace/agent-board/m0/` (shell shim + the checklist for you to run on a Mac). Anywhere below that says “implemented” refers to that code.

---

## 1. Goals

1. **Answer “what was I in the middle of.”** When you switch context back, see every unfinished **task** at a glance: which sessions sit under it, what you were doing (intent), what is next, and any notes the agent left.
2. **Answer “who is waiting on me.”** Distinguish “the agent is stuck on a permission or a question” (`needs_input`), “the agent itself said it is blocked” (`block`), and “the agent finished a turn and is waiting for the next prompt” (`idle`).
3. **Notify, but only for what matters.** Notify only when a session that **belongs to an unfinished task** enters `needs_input`, or when a task is `block`ed. Casual sessions stay quiet.
4. **Agent-first.** Agents claim tasks, write notes, and declare blocked or done; you mainly open tasks and look at the board.
5. **Small and native.** A menu-bar extra plus one window, near-zero CPU when idle, a small binary (Rust + SwiftUI; 🧪 Linux release shim ~400KB, CLI ~650KB; macOS builds not measured).

**Non-goals (v1):**

- Do not start or drive the agent.
- Do not change the agent’s data (hooks are read-only; the only exception is Claude’s `CLAUDE_ENV_FILE`, see §4.1).
- No usage or cost tracking.
- Do not write back to Jira / Gitea (M5 is a read-only mapping).
- Do not support Cursor, Grok Build, or any other agent (Appendix A).

💡 **How this differs from Pitwall:** Pitwall infers state by parsing each app’s internal files, and only the desktop apps. This design uses **hook events as the source of truth for session state**, plus **task records the agent writes through the CLI**, so CLI agents are visible too, `needs_input` is an explicit signal, and we get tasks, intent, next step, and notes.

---

## 2. Architecture

```mermaid
flowchart LR
    subgraph Agents["Agents (Claude Code and Codex only)"]
        CC["Claude Code"]
        CX["Codex"]
    end
    SHIM["agentboard-hook<br/>(Rust, ~1ms, always exit 0)"]
    CLI["agentboard CLI<br/>claim / note / block / done"]
    LOG[("events.jsonl<br/>(hook, append-only)")]
    TASKS[("tasks.jsonl<br/>(CLI / UI, append-only)")]
    subgraph Core["agentboard-core (Rust library)"]
        READ["Read events<br/>offset + skip bad lines"]
        GIT["git resolve<br/>repo / worktree / branch"]
        TREAD["Read tasks<br/>tasks + claims"]
        FOLD["Fold → Session state machine"]
        ASSIGN["Assignment<br/>claim → branch → unassigned"]
    end
    FFI["UniFFI (M2)<br/>typed records + observer"]
    EXT["Jira / Gitea<br/>(read-only mapping, M5)"]
    subgraph UI["SwiftUI shell (M2)"]
        MB["MenuBarExtra"]
        WIN["Main window: task board"]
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
    EXT -. "read-only" .-> ASSIGN
    UI -. "open task / mark done" .-> TASKS
```

**Data-flow rules:**

- The shim only writes events safely to a file. It does not interpret them.
- The CLI only appends task ops to `tasks.jsonl` (under a file lock, so task ids do not collide).
- The core is a pure function: `fold(events) + fold(task_ops) + git → board snapshot`. Replaying both logs rebuilds state, which makes tests easy (🧪 all 47 tests are written that way).
- The UI only reads snapshots and gets pushes via a callback. UI writes (open a task, mark done) go through the same core API as the CLI.

**Data directory** (🧪 implemented in `agentboard-core/src/paths.rs`):

- `AGENTBOARD_HOME` wins if set (tests always use a temp dir and never touch real dirs).
- macOS: `~/Library/Application Support/AgentBoard/` (⚠️ this branch cannot be executed on Linux; it is compile-time only).
- Linux: `$XDG_DATA_HOME/agentboard/`, or `~/.local/share/agentboard/` if unset.
- In the directory: `events.jsonl` (hook), `tasks.jsonl` (CLI), `tasks.lock` (ephemeral lock file), `raw-events.jsonl` (M0 shell shim only).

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
- ⚠️ **Not found for either side:** whether the shell the agent uses to run commands (i.e. when it calls the `agentboard` CLI) has a variable that identifies the session. Claude can inject one via `CLAUDE_ENV_FILE` (§4.1); Codex currently has no such path, so the CLI falls back to cwd (§7.6). The M0 checklist has an item for this.

---

## 4. Hook shim design

### 4.1 Principles (🧪 = implemented and tested on the box)

1. **Never block, never fail.** Always exit 0. 🧪 The shim **prints `{}` and flushes on startup**, so stdout is already valid JSON even if it later panics, times out, or fails to write (✅ Codex `Stop` / `Interrupt` require JSON). Because we rely on `catch_unwind`, the release profile **does not** use `panic = "abort"` (unlike the first draft).
2. **Built-in watchdog.** 🧪 Exits 0 after 800ms (overridable with `AGENTBOARD_HOOK_WATCHDOG_MS` for tests). Claude does not enforce a timeout on `async:true` hooks (✅).
3. **Write one JSON line.** 🧪 A single `write`, `O_APPEND`, 8KB line cap (over-long text is shortened, then dropped), new files mode `0600`. 🧪 16 concurrent writers did not interleave (Linux ext4 / overlay; ⚠️ APFS not tested). No `flock` (the Rust 1.85 standard library still lacks it). 💡 A single ≤8KB append is practically atomic on a local filesystem.
4. **Do not store sensitive content.** 🧪 Do not store `tool_input` (only the first 300 characters of `tool_input.description`, used as the `needs_input` reason). Store the first 200 characters of `prompt`, and the **last** 600 characters of `last_assistant_message` (to extract `NEXT:`). `AGENTBOARD_NO_TEXT=1` drops even those.
5. **No recursion.** 🧪 If `AGENTBOARD_INTERNAL` is set, record nothing (the core must set this if it later calls an agent to summarize; see §6).
6. **Overridable data dir.** 🧪 `AGENTBOARD_HOME` wins; see §2.
7. **Hand the session key to the CLI (Claude only).** 🧪 On `SessionStart`, if `CLAUDE_ENV_FILE` is set, the shim appends `export AGENTBOARD_SESSION=claude:<session_id>` (ids with unusual characters are skipped, to avoid shell injection). This is the shim’s only side effect. ⚠️ Unverified; an async hook may be too late, so §4.4 makes `SessionStart` synchronous.
8. **Speed.** 🧪 Linux release: median ~0.7ms per call, worst ~1.3ms (200 runs, including process startup). ⚠️ Not measured on macOS.
9. Rust is better than shell: a shell plus `jq` forks several times per event, and the hook PATH may not include `jq`. M0 deliberately uses a shell (it records raw stdin; no `jq`). From M1 on, use Rust.

### 4.2 The shim program

Implemented in `/workspace/agent-board/crates/agentboard-hook/src/main.rs` (~100 lines). Normalization lives in the core as `schema::normalize()`, shared by the shim and the tests. Usage:

```
agentboard-hook --agent claude    # or --agent codex
```

One written line (schema v1, 🧪 `agentboard-core/src/schema.rs`):

```json
{"v":1,"ts_ms":1796289676174,"agent":"codex","event":"PermissionRequest","session_id":"thr_…","cwd":"/work/app-login",
 "turn_id":"t1","detail":{"tool_name":"Bash","tool_description":"Install browsers (needs network)"},"env":{"tmux_pane":"%3"}}
```

- Only the **raw event name** is stored. Normalizing to a kind (§5.1) happens at read time, so a fixed mapping table applies when an old log is replayed.
- Every field has `serde(default)`; unknown fields are ignored. A `v` newer than we know is still parsed for known fields (🧪 tested).
- `detail` currently has: `notification_type` `tool_name` `tool_description` `message` `prompt` `last_message` `reason` `source` `error` `permission_mode` `model` `session_title`.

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
- ⚠️ Duplicates are still possible: the same command registered at both the user layer and the project layer (✅ Codex docs say it will run twice). 💡 Do not dedup yet; watch for this in M0. If it happens, dedup on `(agent, session_id, event, turn_id, 1-second ts bucket)`.
- `env.tmux_pane`: ⚠️ unverified that hook child processes inherit the terminal environment (the M0 checklist looks at this).
- `PostToolUse` is frequent. It is only used to clear `needs_input` and bump the last-activity time.

### 4.4 Claude Code config (`~/.claude/settings.json`, for M1)

Format ✅ from the official hooks docs: event → matcher group → handler. `async:true` is only valid on `type:"command"` (✅). `SessionEnd` has a 1.5 second budget, so it is synchronous with `timeout: 2`. 💡 `SessionStart` is also synchronous with `timeout: 2`, so `CLAUDE_ENV_FILE` is written before the first command (the shim is ~1ms; sync is fine).

```json
{
  "hooks": {
    "SessionStart":       [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "UserPromptSubmit":   [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "PermissionRequest":  [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "PostToolUse":        [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "PostToolUseFailure": [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "Notification":       [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "Stop":               [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "StopFailure":        [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }],
    "SessionEnd":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-hook --agent claude" }] }]
  }
}
```

- ⚠️ I have not confirmed that every event accepts `async`. After installing, check with the `/hooks` menu.
- 💡 If an event rejects async, switch it to synchronous with `"timeout": 2`.
- ✅ User settings merge with project settings; they do not overwrite each other.
- M0 uses a different config (all synchronous, plus `PreToolUse`); see `/workspace/agent-board/m0/README.md`.

### 4.5 Codex config (`~/.codex/hooks.json`, for M1)

Format ✅ from the official docs. `Stop` must be synchronous (it requires JSON on stdout). `SessionEnd` is always synchronous. `Interrupt` timeout is capped at 3 seconds.

```json
{
  "description": "AgentBoard event logger",
  "hooks": {
    "SessionStart":     [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "PermissionRequest":[{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "PostToolUse":      [{ "hooks": [{ "type": "command", "async": true, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "Stop":             [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "Interrupt":        [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }],
    "SessionEnd":       [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-hook --agent codex" }] }]
  }
}
```

- ✅ The first time, review and trust the hooks in the Codex CLI `/hooks` UI. After that, **do not change the hook definition string** (a change requires re-trust). The shim binary can be updated, because trust is a hash of the hook definition, not of the binary. ⚠️ This is inferred from the wording of the docs, not tested (it is on the M0 checklist).
- ✅ Codex enables hooks by default (`[features].hooks`).
- ✅ Async hooks may finish out of order. 🧪 The core sorts by `ts_ms` before folding, and a `PostToolUse` that arrives while idle does not pull the state back to working (§5.3).
- ⚠️ Codex also has a legacy top-level `notify` (an external command at end of turn). This design does not use it, to avoid two overlapping mechanisms.

---
## 5. Unified events, session state machine, and the task layer

### 5.1 Event normalization (🧪 `Event::kind()` in `schema.rs`)

| Normalized kind | Claude | Codex |
|---|---|---|
| `session_start` | SessionStart | SessionStart |
| `prompt` | UserPromptSubmit | UserPromptSubmit |
| `blocked` | PermissionRequest; Notification of type `permission_prompt` / `elicitation_dialog` / `elicitation_url_dialog` / `agent_needs_input` | PermissionRequest |
| `tool_done` | PostToolUse / PostToolUseFailure | PostToolUse |
| `turn_end` | Stop | Stop |
| `turn_error` | StopFailure | (none, ⚠️ not found) |
| `interrupted` | (no event; stale rule + transcript fallback) | Interrupt |
| `idle_hint` | Notification of type `idle_prompt` | — |
| `session_end` | SessionEnd | SessionEnd |

Unknown events stay in the log and are ignored by fold, without error (🧪 `PreCompact`, `Notification(auth_success)`, etc. are ignored).

### 5.2 Session states

| State | Meaning | Entered on |
|---|---|---|
| `working` | The agent is running | `prompt`; `tool_done` (only from needs_input) |
| `needs_input` | **Blocked on you:** permission, question, or MCP form | `blocked` |
| `idle` | This turn ended, **waiting for your next prompt** | `session_start`, `turn_end`, `turn_error`, `interrupted`; `idle_hint` while working |
| `completed` | The session ended with nothing left unfinished | `session_end` and `!half_done` |
| `stale` | working or needs_input with no events for too long; maybe interrupted or the process died | Derived, not an event |

💡 Difference from the first draft: “you manually marked it done” moved to the **task** layer (`agentboard done`). Sessions themselves no longer have a manual-completed flag.

### 5.3 Derived rules (🧪 `session.rs`)

```rust
pub fn effective_state(s: &Session, now_ms: u64, cfg: &StateConfig, probe: &dyn Fn(&str) -> bool) -> SessionState {
    if s.ended {
        return if half_done(s) { Idle } else { Completed };
    }
    let quiet = now_ms - s.last_event_ms;
    match s.raw_state {
        // Claude Esc does not fire Stop: after 90s with no events, inspect the transcript tail
        Working if s.agent == Claude && quiet >= cfg.transcript_check_after_ms => {
            if probe(transcript_path) { Idle } else if quiet > cfg.stale_after_ms { Stale } else { Working }
        }
        Working | NeedsInput if quiet > cfg.stale_after_ms => Stale,   // default 10 minutes
        other => other,
    }
}

/// "Half-done": has a next step (other than NEXT: done), the last turn ended on a question,
/// or it was ended while working / needs_input
pub fn half_done(s: &Session) -> bool { … }
```

- 💡 **10-minute stale threshold:** Pitwall’s source uses 10 minutes (✅ `BoardRules.swift`). I kept it; it is configurable.
- ✅ **Claude blind spot:** pressing Esc does not fire `Stop`. Fallback (💡, from Pitwall): if working with no events for 90 seconds, read the last 64KB of `transcript_path`; if the last user / assistant message is `[Request interrupted by user…]`, go to `idle` (✅ string from Pitwall `ClaudeTranscript.swift`). This is the **only place we parse a transcript**. If it breaks, we just fall back to stale. 🧪 Tested with synthetic transcripts; ⚠️ the real transcript format is unverified.
- 🧪 **Events are sorted by `ts_ms` before folding** (stable file order on ties), because an async hook may be written out of occurrence order.
- 💡 **A `tool_done` while idle does not change state.** A late async `PostToolUse` will not pull a finished turn back to working. Cost: if another Stop hook continues the turn, the board may briefly show idle until the next event.
- 💡 **needs_input also becomes stale** (same as the first draft). Reason: pressing Esc on a permission dialog may emit no event, and without stale it would sit on “waiting on you” forever. Cost: a session that really is waiting on you also drops to “no activity” if you walk away for more than 10 minutes. I want your opinion (§13).
- **Leaving `needs_input`:** the next `tool_done`, `prompt`, `turn_end`, `turn_error`, or `interrupted`.
- `NEXT:` parsing: the last `NEXT:` / `Next:` / `下一步：` line, allowing Markdown bold and list markers (🧪).

### 5.4 Task layer (new, 🧪 `task.rs`)

A **task** is the unit of the board. A task may have many sessions (Claude and Codex mixed), or none.

| Field | Meaning |
|---|---|
| `id` | `AB-1`, `AB-2`, … (allocated under the lock; 🧪 8 parallel creates do not collide). 💡 When we map to Jira / Gitea later, store an external key separately; do not change this id |
| `title` | Task title |
| `status` | `open` → `blocked` ⇄ `open` → `done` (`reopen` returns to `open`) |
| `bindings[]` | Bound `(repo, branch)` pairs; see §5.5 |
| `activity[]` | Timeline of claim / note / block / unblock / done / reopen, including which session wrote each entry |

**Storage: append-only `tasks.jsonl`.** One operation per line:

```json
{"v":1,"ts_ms":1796289676163,"op":"claim","task":"AB-1","session":"claude:7f3a…","by":"agent",
 "repo_id":"/Users/benny/src/app/.git","worktree":"/Users/benny/src/app-login","branch":"feature/login"}
```

`op` values: `create` `claim` `release` `note` `block` `unblock` `done` `reopen`. Replaying the log yields tasks and the claim map — the same idea as `events.jsonl`.

- 💡 **Why not a JSON file or SQLite:** append-only never overwrites old data; several agents writing at once only need a short file lock; easy to debug (`tail -f`); tests can construct logs directly. Add a SQLite snapshot later if volume requires it (§7.1).
- Every write is taken under `tasks.lock` (`O_EXCL` create as a lock, standard library only; a lock older than 10 seconds is treated as leftover and removed).
- A duplicate create of the same id keeps the first; ops that refer to a missing task are ignored; bad lines are skipped and counted (🧪).

### 5.5 Session → task assignment (🧪 `board.rs`)

Priority order:

1. **Explicit claim.** The task this session last `claim`ed. Claiming another task replaces it; `release` drops it. A claim still wins even if the session sits on a branch bound to a different task (🧪 tested).
2. **Git branch / worktree.** The session cwd resolves to `(repo, branch)`. If that matches a binding on an **unfinished** task, the session goes there (if several tasks bind the same pair, the most recent binding wins).
   - `repo` is the absolute path from `git rev-parse --git-common-dir`, so every worktree of the same repo shares one repo id. `branch` is `git symbolic-ref --short HEAD` (works on a branch with no commits yet; a detached HEAD is treated as no branch).
   - **Where bindings come from:** when a session `claim`s on a non-default branch, that `(repo, branch)` is bound to the task; or you run `agentboard new --here` on a branch.
   - 💡 **Default branches (main, master, develop, dev, trunk) are not bound**, otherwise every session on main would collapse into one task.
   - 💡 After a task is `done`, its bindings no longer apply. A new session on that branch goes back to unassigned (already-claimed sessions stay under the finished task as history).
   - ⚠️ Branch is the branch **at the moment the board is computed**, not the branch the session started on. If the session switches branch mid-flight, it moves with it.
3. **Unassigned.** Everything else.

### 5.6 Notifications and the unassigned list (🧪)

- **Only these two cases notify** (`BoardSnapshot::notifications()`):
  1. A session that belongs to an **unfinished task** enters `needs_input`.
  2. A task is `block`ed by an agent.
- **Unassigned sessions never notify**, even if they are in needs_input (🧪 tested). Sessions under a completed task also do not notify.
- `new_notifications(prev, next)` returns only newly appeared notifications; recomputing the same state does not repeat them (🧪). The notification id (`needs-input:<session>`, `task-blocked:<task>`) is the `UNUserNotificationCenter` identifier, so duplicates can merge.
- The unassigned list is **collapsed by default** in both the CLI and the UI, showing only “unassigned: N sessions”. Expand with `agentboard list --all` or by opening it in the UI.

---

## 6. Intent / next-step fields (what Pitwall does not have)

Each session has three derived fields. Tasks also have notes the agent writes (§5.4 `activity`).

| Field | Sources, highest priority first |
|---|---|
| `title` | Claude `SessionStart.session_title` (✅ field) → first 80 characters of the first `prompt` → cwd folder name (🧪) |
| `intent` (what I was doing) | first 200 characters of the first `prompt` (🧪); 💡 manual override in M3 |
| `next_step` | last `NEXT:` line in the last `Stop` message (🧪) → empty; 💡 manual override in M3 |

**1) Task notes (new).** Agents call `agentboard note "<text>"` to record progress, findings, or a next step on the **task**. That outlives a session (sessions come and go; the task does not). 💡 The first draft’s `annotations.json` (manual intent / next edits) is deferred to M3, and should then become a new op in `tasks.jsonl`, not a separate file.

**2) `NEXT:` and the CLI convention.** Add this to `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md` (💡 draft; you decide whether to put it there):

```markdown
## AgentBoard
- Before starting work: `agentboard whoami`. If there is no task, `agentboard claim <task id>`,
  or `agentboard claim --new "one-line title"`.
- On an important finding or a change of direction: `agentboard note "<one sentence>"`.
- When stuck and you need a human: `agentboard block "<what you need>"`, then stop and ask.
- When the task is actually done: `agentboard done`.
- Before ending a turn, always finish with: NEXT: <one sentence, what to do next; if everything is done, write NEXT: done>
```

- The core takes the last `NEXT:` / `下一步：` line in `last_message`.
- ✅ `Stop.last_assistant_message` (Claude and Codex both have it) is designed for this; no need to parse the transcript.
- 🧪 `NEXT: done` means the session is not “half-done.”

**3) Optional auto-summary (M4, off by default).** After `Stop`, a background job may call a small model once to produce two sentences: “what we were doing, what’s next.”

- 💡 Set `AGENTBOARD_INTERNAL=1` to prevent recursion (see §4.1; 🧪 already implemented in the shim).
- 💡 Limit: at most once per session every N minutes, and only when `NEXT:` is missing.
- ⚠️ I have not looked up the exact `claude -p` or `codex exec` flags or billing. Check before implementing.
- 💡 Privacy: a summary sends conversation text to a model, so it must be explicit opt-in.

---
## 7. Rust core structure

### 7.1 Storage

💡 **MVP: two append-only logs — `events.jsonl` and `tasks.jsonl` — are the source of truth; replay them each time.** 🧪 The CLI currently replays both files in full on every run (tens of thousands of lines should be milliseconds; ⚠️ not measured on a large file).

- If replay gets slow, add SQLite later (`rusqlite`, bundled) for snapshots and the last-read offset.
- When a log grows too large, rotate: rename to `events.1.jsonl` once it exceeds 10MB. 🧪 The reader already reads `events.1.jsonl` then `events.jsonl`. ⚠️ **Rotation itself is not implemented** (several shims renaming at once is a race; 💡 I would have the app do it at startup, not the shim).

### 7.2 Workspace layout (🧪 already created: `/workspace/agent-board/`)

```
agent-board/
├── Cargo.toml                     # workspace; size-oriented release profile
├── README.md                      # build, test, CLI examples
├── m0/                            # M0 kit: shell shim + the checklist to run on your Mac
└── crates/
    ├── agentboard-core/           # core library (no UI; depends only on serde, serde_json)
    │   ├── src/
    │   │   ├── schema.rs          # Event v1, Kind, normalize(), truncation
    │   │   ├── reader.rs          # full-file read, Tailer (offset, partial line, shrink, bad-line count)
    │   │   ├── session.rs         # Session fold, effective_state, half_done, NEXT:, transcript interrupt probe
    │   │   ├── task.rs            # TaskOp, fold_tasks, TaskStore (lock + append)
    │   │   ├── board.rs           # build_board: assignment, unassigned, notifications
    │   │   ├── resolve.rs         # "which session am I" for the CLI
    │   │   ├── git.rs             # GitResolver (real git / a test table)
    │   │   ├── paths.rs           # AGENTBOARD_HOME, macOS / XDG defaults
    │   │   ├── error.rs           # BoardError (string fields only)
    │   │   └── lib.rs             # AgentBoard entry point (later maps to a UniFFI Object)
    │   └── tests/                 # state_machine.rs + fixtures/*.jsonl (synthetic)
    ├── agentboard-hook/           # shim (bin: agentboard-hook) + black-box tests
    └── agentboard-cli/            # CLI (bin: agentboard) + end-to-end tests (real git worktree)
```

- 💡 There is no `uniffi-bindgen/`, `swift/`, or `Makefile` yet (add them in M2). The core crate-type is currently only `lib`; M2 will also enable `staticlib` and `cdylib`.
- 💡 Git resolution lives in the core (the CLI and the app both use it), not in the shim (the shim must stay fast).

### 7.3 Key types (🧪 implemented, shaped for UniFFI later)

- Public types are **plain data**: `String`, `u64`, `bool`, `Option`, `Vec`, field-less enums. **No lifetimes, no `&mut self` on public methods**, so later UniFFI is just adding `#[derive(uniffi::Record)]` / `uniffi::Enum`.
- Main records: `SessionView` (key, agent, cwd, repo, worktree, branch, state, half_done, title, intent, next_step, blocked_reason, resume_command, task_id, assignment, notifiable, …), `TaskView` (id, title, status, rollup, bindings, activity, sessions), `BoardSnapshot` (tasks, unassigned, bad-line counts), `BoardNotification` (deliberately not named `Notification`, to avoid clashing with Swift Foundation).
- Main entry point `AgentBoard`: `open(dir)`, `snapshot(now)`, `create_task`, `claim`, `release`, `task_op`. All `&self`.
- Error type `BoardError`: `Io` / `NotFound` / `Invalid` / `Ambiguous`, strings only, so it maps cleanly onto a UniFFI error.
- ⚠️ `GitResolver` is a trait. `CommandGitResolver` caches with `RefCell` and is **not `Sync`**; when UniFFI needs it in M2, switch to `Mutex`.

### 7.4 File watching

- 🧪 **M1 only has a polling `Tailer`:** remember the offset, buffer a trailing partial line, rewind if the file shrinks, count bad lines, never panic.
- ⚠️ **FSEvents / `notify` is not wired yet.** It waits for the M2 app (the Linux box cannot verify FSEvents). The design is unchanged: watch the directory (not a single file), on any event read from the offset to EOF, plus a 2-second poll as a safety net, and a 20-second tick to recompute stale (Pitwall’s approach, ✅). Confirm the `notify` version and API on docs.rs before implementing (⚠️).

### 7.5 Resilience to format changes

- There is a `v` version; events newer than we know are still parsed for known fields (🧪).
- Every field has `serde(default)` (🧪).
- Lines that lack `session_id` or an event name, are not an object, or are bad JSON are counted as bad, skipped, and never panic (🧪 `agentboard list` shows the counts).
- 💡 `agentboard doctor` subcommand (not built yet): check that both agents’ config files have the hook installed, that the shim path exists, and that the log has been written to recently.

### 7.6 CLI contract (new, 🧪 `agentboard-cli`)

Commands for agents should be **short, predictable, and `--json`-able**.

| Command | Who | What it does |
|---|---|---|
| `agentboard list [--all]` | human / agent | Tasks and their sessions; unassigned is collapsed; `--all` includes completed tasks and unassigned details |
| `agentboard show <task>` | human / agent | Task details, session resume commands, activity |
| `agentboard new <title> [--here]` | human | Open a task; `--here` binds the current git branch (default branches are not bound) |
| `agentboard claim <task>` | agent | Current session claims a task; missing ids error (**never created silently**) |
| `agentboard claim --new <title>` | agent | Open a new task and claim it |
| `agentboard release` | agent | Drop the claim |
| `agentboard note <text>` | agent | Add a note on the current task |
| `agentboard block <reason>` | agent | Mark the task blocked (notifies) |
| `agentboard unblock` | agent / human | Clear blocked |
| `agentboard done` | agent / human | Complete the task |
| `agentboard reopen <task>` | human | Reopen |
| `agentboard whoami` | agent | Show the resolved session, how it was resolved, and the current task |

- Common flags: `--json`, `--session <agent:id>`, `--task <task>` (note / block / unblock / done can target a task directly; humans use this from a terminal).
- **“Current task”** = the task the current session is assigned to (claim or branch). If there is none, error and tell the caller to claim first.
- **How the session is resolved** (`resolve.rs`):
  1. `--session` (full key, session id, or a unique prefix).
  2. Env `AGENTBOARD_SESSION` (Claude: the shim sets this via `CLAUDE_ENV_FILE`; ⚠️ unverified).
  3. cwd: unfinished sessions in the same git worktree (or the same directory / a subdirectory if there is no git). Prefer working / needs_input, because an agent running the CLI is necessarily working. If exactly one matches, use it; if several, error and list candidates (🧪).
- 💡 **Codex can only use step 3.** Two Codex sessions in the same worktree require `--session`. This is currently the weakest link (§13 question 2).
- Exit codes: success 0; error 1 (`--json` writes `{"ok":false,"error":"…"}` to stdout); usage error 2. Human-facing text is still Traditional Chinese for now.
- `--json` field names are the core record field names (snake_case), so the UI and the CLI see the same data.

---

## 8. UniFFI interface (M2; not in the code yet)

### 8.1 Choice

| Option | Pros | Cons |
|---|---|---|
| **A. Pass everything as JSON strings** (TokenBar’s approach, source: [the hackmd post](https://hackmd.io/@Nyanako0129/tokenbar-rust-swift-ffi-en); they measured ~1.6ms for a ~90KB JSON round trip) | Simplest, no type plumbing, schema drift is less painful | Swift has to hand-write `Codable`; not type-safe |
| **B. Typed records + enums (recommended)** | UniFFI generates Swift structs / enums; less glue | You have to learn UniFFI’s type rules (no `&mut self`, objects must be `Send + Sync`, ✅ official docs) |

💡 **Prefer B, fall back to A if we get stuck.** Both can exist: `snapshot()` returns typed records, `snapshot_json()` is for debugging. 🧪 Option A’s JSON already exists: it is the output of `agentboard list --json` (the same serde types).

### 8.2 Rust side (proc-macro, ✅ API from the official UniFFI docs; ⚠️ details should be checked against 0.33)

M1 types are already shaped for this (§7.3). M2 only has to add derives and a thin wrapper:

```rust
// crates/agentboard-core/src/ffi.rs (M2)
uniffi::setup_scaffolding!();

// SessionState, TaskStatus, TaskRollup, Assignment, NotificationKind → #[derive(uniffi::Enum)]
// SessionView, TaskView, Binding, TaskNote, BoardSnapshot, BoardNotification → #[derive(uniffi::Record)]

/// Implemented on the Swift side; Rust calls it from a background thread
#[uniffi::export(with_foreign)]       // ✅ official: let a foreign language implement the trait
pub trait BoardObserver: Send + Sync {
    fn on_change(&self, snapshot: BoardSnapshot);
    fn on_notification(&self, n: BoardNotification);   // only when a notification newly appears; unassigned sessions never appear
}

#[derive(uniffi::Object)]
pub struct Board { inner: std::sync::Mutex<agentboard_core::AgentBoard> }

#[uniffi::export]
impl Board {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> std::sync::Arc<Self> { /* AgentBoard::open */ }

    pub fn start(&self, observer: std::sync::Arc<dyn BoardObserver>) { /* tailer + notify + 20s tick */ }
    pub fn snapshot(&self) -> BoardSnapshot { /* ... */ }
    pub fn snapshot_json(&self) -> String { /* debugging */ }

    pub fn create_task(&self, title: String) -> Result<String, BoardError> { /* ... */ }
    pub fn set_task_status(&self, task_id: String, op: TaskOpKind) -> Result<(), BoardError> { /* done / reopen / unblock */ }
    pub fn add_note(&self, task_id: String, text: String) -> Result<(), BoardError> { /* ... */ }
    pub fn assign_session(&self, session_key: String, task_id: Option<String>) -> Result<(), BoardError> { /* claim / release */ }
}
```

- Note: every method is `&self` (✅ UniFFI does not allow `&mut self`). Internally use `Mutex` / `RwLock`.
- Callbacks run on a Rust background thread; Swift must hop back to the main thread (below).
- 💡 `assign_session` lets you drag an unassigned session onto a task in the UI (writes a `claim` with `by:"user"`).

### 8.3 Swift-side sketch

```swift
import AgentBoardCore          // UniFFI-generated Swift + XCFramework

@Observable @MainActor
final class BoardModel {
    var snapshot: BoardSnapshot?
    private let board = Board(dataDir: appSupportPath())
    private var bridge: Bridge?

    func start() {
        let b = Bridge(self); bridge = b
        board.start(observer: b)
        snapshot = board.snapshot()
    }
    func markDone(_ id: String) { try? board.setTaskStatus(taskId: id, op: .done) }
}

// Rust background threads call methods on this class
final class Bridge: BoardObserver, @unchecked Sendable {
    weak var model: BoardModel?
    init(_ m: BoardModel) { model = m }

    func onChange(snapshot: BoardSnapshot) {
        Task { @MainActor in self.model?.snapshot = snapshot }
    }
    func onNotification(n: BoardNotification) {
        Notifier.shared.post(title: n.title, body: n.body, id: n.id)
    }
}
extension TaskView: Identifiable {}
```

- ⚠️ UniFFI-generated Swift argument labels and names (`onChange(snapshot:)`, `setTaskStatus(taskId:op:)`) are inferred from convention; treat the generated output as authoritative.

---

## 9. SwiftUI shell and build (M2–M3)

### 9.1 Interface

**Menu-bar popover** (`MenuBarExtra` + `.menuBarExtraStyle(.window)`):

1. Title bar: “⏳ 2 waiting · ⛔ 1 blocked · ▶ 3 working” (only sessions that belong to a task).
2. **Waiting on you:** tasks whose rollup is `needs_you` or `blocked`, showing `blocked_reason`, with buttons “copy resume command” and “open window.”
3. **Half-done:** unfinished tasks that have a `half_done` session or an agent note, showing the latest note and `next_step`.
4. **Working:** a short list.
5. **Unassigned (collapsed):** “Unassigned: N sessions”; expand to list them. They can be dragged onto a task (writes a claim). **No notifications.**
6. Footer: “Open board,” “New task,” “Settings,” “Quit.”

**Main window board:** one card = one **task**. Suggested columns: Waiting on you / Blocked / Working / Waiting for next / Done (matching `TaskRollup`). Expanding a card shows the sessions under it (Claude and Codex mixed), the activity timeline, and resume commands. A side column is the collapsed unassigned list.

**Notifications:** `UNUserNotificationCenter`.

- Request authorization: `requestAuthorization(options: [.alert, .sound])`.
- Post only on `on_notification` (§5.6: a task-backed session enters needs_input, or a task is blocked). Merge repeats with `identifier = BoardNotification.id`.
- Tapping a notification opens the window and selects that task (needs `UNUserNotificationCenterDelegate`).
- ⚠️ **Must run from a signed `.app`.** Search results say an ad-hoc signature (`codesign --force --deep --sign - AgentBoard.app`) is enough; running a bare binary fails or crashes. I have not tested this. Pitwall is also an ad-hoc-signed `.app` (✅ README).

**Keep it resident:** set `LSUIElement = true` in `Info.plist` (no Dock icon; 💡 standard practice, ⚠️ not re-verified this time). When a window opens, `NSApp.setActivationPolicy(.regular)`; when it closes, switch back to `.accessory`.

### 9.2 Build pipeline

```
Rust:  cargo build --release --target aarch64-apple-darwin -p agentboard-core
       cargo build --release --target x86_64-apple-darwin  -p agentboard-core
       lipo -create  the two libagentboard_core.a  →  universal
UniFFI: cargo run -p uniffi-bindgen generate \
          --library target/aarch64-apple-darwin/release/libagentboard_core.dylib \
          --language swift --out-dir swift/Generated          # ✅ library-mode command shape from the official docs
XCFramework: xcodebuild -create-xcframework -library universal.a -headers swift/Generated/include \
          -output swift/AgentBoardCoreFFI.xcframework
SwiftPM: a local package; binaryTarget points at the xcframework above + the UniFFI-generated .swift
App:   swift build -c release  →  Scripts/bundle-app.sh (into a .app, Info.plist, ad-hoc codesign)
```

- ✅ This pipeline matches [vergissmeinnicht](https://github.com/hnsstrk/vergissmeinnicht)’s `scripts/build-macos.sh` and the [UniFFISwiftFramework](https://github.com/apardee/UniFFISwiftFramework) template.
- ✅ Pitwall shows that “pure SwiftPM, no Xcode project, scripted into a `.app`” works (`Scripts/build-app.sh`).
- 💡 Bindgen needs `cdylib` to read metadata, and the app needs `staticlib` to link, so enable both crate types.
- ⚠️ `xcodebuild -create-xcframework` needs a full Xcode install; Command Line Tools alone may not be enough. A simpler path during development: skip the xcframework and use a SwiftPM system library target plus the UniFFI-generated modulemap to link the `.a`.
- 💡 To shrink `target/` (if disk matters): in `~/.cargo/config.toml` set `[profile.dev.package."*"] debug = false` and `[profile.dev] split-debuginfo = "unpacked"` (✅ from Samet Demir’s measurements).

**Makefile targets:** `make hook` (build the shim and copy it to `~/.agentboard/bin/`), `make core`, `make bindings`, `make xcframework`, `make app`, `make run`, `make test`, `make doctor`.

### 9.3 Minimum macOS version

💡 **Suggest macOS 14 (Sonoma).** `MenuBarExtra` needs macOS 13; the `@Observable` macro needs macOS 14 (⚠️ from memory; not re-verified this time). Pitwall requires macOS 26 (✅ `Package.swift`); this design does not need to be that new. **Please confirm which macOS you are on.**

---

## 10. Milestones (revised 2026-12-03)

| Milestone | Scope | Status |
|---|---|---|
| **M0 verify hooks** | Use the shell shim (`/workspace/agent-board/m0/`) on your Mac, install it into Claude Code and Codex, run a few real sessions, and follow the README checklist: especially `PermissionRequest` timing, the Codex trust flow, the `SessionEnd` budget, interrupt behaviour, `CLAUDE_ENV_FILE`, and whether the agent shell has a session variable | Kit is ready (🧪 shim tested on the box with fake data); **waiting on you to run it on a Mac**, about 1–2 hours |
| **M1 shim + core + tasks + CLI** | Rust shim, schema / reader / fold, task layer, assignment, notification rules, CLI (list / show / new / claim / note / block / unblock / done / reopen / whoami / release, `--json`), tests on synthetic fixtures | **First slice done on the box** (🧪 47 tests, clippy clean). Remaining: adjust from M0 results, build and try it on macOS, `doctor`, log rotation |
| **M2 menu bar + notifications** | UniFFI, `notify` / FSEvents watching, SwiftUI `MenuBarExtra`, `on_notification`, ad-hoc-signed `.app` | Not started; 💡 1–2 weekends (Swift is the biggest uncertainty) |
| **M3 main window** | Task-board window, drag-to-assign, manual intent / next-step edits, settings page with health | Not started; 1–2 weeks of evenings |
| **M4 extras** | Optional auto-summary, `doctor`, Backlog.md reading (if still needed) | Not started |
| **M5 read-only Jira / Gitea mapping** | Tasks get an external key (e.g. `PROJ-123`, `gitea:org/repo#45`); periodically pull title, status, and assignee read-only onto the card; **do not write back**; suggest a mapping when a branch name contains an issue key | Not started; ⚠️ APIs, auth, and company network limits have not been researched |

💡 Suggested first weekend: Saturday morning, run M0; afternoon, `cargo build --release` on the Mac, switch the shim to the Rust one, and walk through the CLI yourself; Sunday, start M2.

---

## 11. Risks

| Risk | Notes | Mitigation |
|---|---|---|
| **Hooks block the agent** | A stuck synchronous hook slows the agent. ✅ Claude does not enforce a timeout on async hooks | Shim has an 800ms watchdog, always exits 0, prefer `async:true`, set `SessionEnd` `timeout:2` |
| **Bad hook output is treated as a block** | ✅ Codex `Stop` / `Interrupt` require JSON on stdout | 🧪 The shim prints `{}` on startup; confirm in M0 |
| **Hook format or fields change** | Every vendor marks fields as evolving; ✅ Codex says the transcript format “is not a stable interface” | All fields Option, a `v` version, skip bad lines, `doctor`; the core does not depend on the transcript (interrupt detection is the one exception) |
| **Codex trust** | ✅ Non-managed hooks must be reviewed; a changed definition must be re-trusted | Keep the hook definition string fixed; only update the binary; README spells out the steps |
| **Claude interrupt has no event** | ✅ Esc does not fire `Stop` | Stale rule + transcript-tail fallback |
| **Gatekeeper / notifications** | An unsigned app is blocked; `UNUserNotificationCenter` needs a real `.app` bundle | For personal use: ad-hoc sign, allow once by hand; shipping needs an Apple Developer account and notarization (⚠️ cost and process not researched) |
| **Privacy** | The log contains prompt fragments, paths, and agent notes | 🧪 Store only truncated text, no `tool_input`, file mode `0600`, `AGENTBOARD_NO_TEXT=1` to disable text; nothing is uploaded |
| **Auto-summary recursion and cost** | The summarizer itself would fire hooks | `AGENTBOARD_INTERNAL=1`, opt-in, rate limit |
| **Learning curve** | No Swift or UniFFI experience | JSON fallback first, have an AI draft the SwiftUI skeleton, use Pitwall’s `PitwallCore` / `Pitwall` split as a template |
| **Logs grow without bound** | Append-only | Rotate at 10MB, keep 30 days, replay only 7 days at startup (⚠️ none of this is implemented yet) |
| **Agents ignore the CLI convention** | The new direction relies on agents calling claim / note / block themselves | Branch binding as a fallback; unassigned list is collapsed but visible; spell it out in `CLAUDE.md` / `AGENTS.md` (§6) |
| **CLI resolves the wrong session** | Codex has no known session environment variable (⚠️) | cwd is used only when unique, otherwise error and require `--session` (🧪); M0 inspects the agent shell environment |
| **Wrong branch assignment** | A session switches branch mid-flight; several tasks bind the same branch | Default branches are not bound, claim wins, most recent binding wins (🧪); the UI can reassign by hand |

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

Captured copies of the docs are in `research/` (`claude-hooks.md`, `codex-hooks.txt`, `cursor-hooks.md`) for comparison. (In the design folder: `/workspace/agent-board-design/research/`.)

On 2026-12-03 I also re-read `research/codex-hooks.txt` (async, trust, subagent session id, Interrupt) and `research/claude-hooks.md` (`CLAUDE_ENV_FILE`, SessionEnd budget), plus Pitwall’s `ClaudeTranscript.swift` (interrupt string).

---

## 13. Questions that need a decision

1. **Should needs_input become stale?** Today, 10 minutes with no events turns it into “no activity” (so Esc cannot leave it stuck forever). The cost is that a session that really is waiting on you also drops if you walk away for a while.
2. **Codex session identity.** Two Codex sessions in the same worktree require `--session` on the CLI. Is that acceptable, or should we require one agent per worktree? (M0 will look for a usable environment variable.)
3. **Should `claim` of an unknown key auto-create a task?** Today it errors; you need `claim --new`. After the Jira / Gitea mapping, auto-creating on `claim PROJ-123` may feel better.
4. **Is the default-branch list** (main, master, develop, dev, trunk) right for the company?
5. **Which macOS version are you on?** (This sets the minimum in §9.3.)
6. **Do you also use the Claude / Codex desktop app or IDE extension?** Whether hooks fire there needs a separate check.
7. **Jira / Gitea:** are they self-hosted? Are there API-token restrictions? (Only needed for M5.)

---

## Appendix A: Out of scope (Cursor, Grok Build)

The company only uses Claude Code and Codex. The following was verified on 2026-12-02 and is kept for reference; it is not on any milestone:

- **Cursor / Agents Window** (✅ docs): `~/.cursor/hooks.json` (`"version": 1`), camelCase events (`sessionStart` `beforeSubmitPrompt` `postToolUse` `stop` `sessionEnd`); the session field is `conversation_id`; `stop` has `status` (completed, aborted, error); **a malformed response blocks permission-class actions** (the shim would have to print `{"continue":true}`). ⚠️ No “waiting for permission” event was found, so `needs_input` cannot be detected reliably.
- **Grok Build TUI** (✅ docs): `~/.grok/hooks/*.json`, PascalCase, fields `sessionId` `hookEventName` `workspaceRoot`; default timeout 5 seconds; every hook process gets a `GROK_HOOK_EVENT` environment variable. **It also reads `.claude/settings.json`.** ⚠️ Unverified whether it reads the user-level file (if it does, a Claude hook might mix Grok events into the log; 🧪 the current shim only accepts `--agent claude|codex`, anything else is tagged `unknown`).
