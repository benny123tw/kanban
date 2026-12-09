# M0 hook validation

M0 checked which events and fields Claude Code and Codex CLI emit on macOS. Use the [rerun instructions](#rerun-the-validation) to repeat the observations with the shell shim. [Hook event design](../DESIGN.md#3-hook-events-as-documented-verified)

## Results

Benny ran M0 on 2026-12-03 with Claude Code 2.1.335 and codex-cli 0.173.0 on macOS 26.5.1. The raw log stays on the Mac. The [synthetic fixtures](../../crates/kanban-core/tests/fixtures/README.md) reproduce the event order and field names using invented IDs and prompts.

### Claude Code (✅ verified)

- Tool with approval: `PreToolUse` and `PermissionRequest` in the same second; `Notification(permission_prompt)` about 6 seconds later; after approval, `PostToolUse`.
- Tool denied by a settings deny rule: `PreToolUse`, then `PostToolUseFailure`. No `PermissionRequest`, no dialog.
- **Deny or Esc at the dialog emits no event.** The next event is the next `UserPromptSubmit`. Both actions add a user transcript entry `[Request interrupted by user for tool use]`, which the `needs_input` transcript check reads. [Design §5.3](../DESIGN.md#53-derived-rules--sessionrs)
- Esc while thinking or before a tool: no `Stop` (as documented).
- `/clear`: `SessionEnd` reason `clear` for the old id, then a **new** id with `SessionStart` source `clear` → [§5.5](../DESIGN.md#55-session--task-assignment--boardrs) claim continuity. `/exit`: reason `prompt_input_exit`. `--resume`: `SessionStart` source `resume`, **same** `session_id`.
- Every event carries `permission_mode` and `transcript_path`.
- `Notification(idle_prompt)` was **not observed** after ~4 minutes idle → not relied on.
- Background subagent: the main session emits `Stop` while the subagent still runs; later subagent events (tool events with an extra `agent_id`; tool name `SubagentHandback`) and a synthetic `UserPromptSubmit` (`<agent-message …>` / `<task-notification>`) follow, all with the parent `session_id` → `Stop` is not final. Backgrounded Bash: `PostToolUse` immediately, a `<task-notification>` prompt when done.
- Agent shell env has `CLAUDE_CODE_SESSION_ID` (equal to the hook `session_id`). Hook env has `CLAUDE_ENV_FILE` on `SessionStart` only, and `CLAUDE_PROJECT_DIR`.

### Codex (✅ verified)

- Hooks fire after trusting them in `/hooks`. Fields: `session_id`, `turn_id`, `model`, `permission_mode`, `transcript_path` (a rollout jsonl), `cwd`; `Stop` has `last_assistant_message`; `PermissionRequest.tool_input` is `{command, description}`.
- Codex first tries the command in its sandbox (`PreToolUse` / `PostToolUse`, the command fails), **then** sends `PermissionRequest` for the escalation; approval gives `PostToolUse`.
- **Deny at the dialog, Esc at the dialog and Esc during a running tool all emit `Interrupt` (with `turn_id`) and no `Stop`** → `Interrupt` → `idle`, no transcript needed.
- `SessionEnd`: reason is always `other`, no `turn_id`; several can arrive in the same second.
- **`SessionStart` fired only once in the whole run.** Sessions opened and closed without a prompt, and a resumed session, produced only `SessionEnd` → never depend on `SessionStart`; any event creates the session.
- Agent shell env has `CODEX_SESSION_ID` and `CODEX_THREAD_ID`; with `codex exec`, `CODEX_SESSION_ID` equals the hook `session_id` (and the thread id equals it).
- Parallel tool calls interleave `Pre` / `Post` events.

### What changed in the design because of M0

| Finding | Change |
|---|---|
| Deny / Esc at a Claude dialog emits nothing | Transcript-tail interrupt check also for `needs_input` ([§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| Codex `Interrupt` on deny / Esc | `Interrupt` → idle, no transcript ([§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| `/clear` makes a new `session_id` | Claim continuity across `/clear`: one-to-one pairing, ambiguous pairs left unmatched, claim read as of the handoff ([§5.5](../DESIGN.md#55-session--task-assignment--boardrs)) |
| Codex rarely emits `SessionStart`; resumed sessions can emit only `SessionEnd` | Any event creates a session. A prompt, a session start, or a request for a live turn can revive an ended session ([§5.1](../DESIGN.md#51-event-normalization--eventkind-in-schemars)) |
| `Stop` while a subagent still runs | Stop is non-final; `agent_id` tool events (not `SubagentStop`) and synthetic prompts revive ([§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| Codex `Interrupt` (sync) can be logged before a delayed `PermissionRequest` (async) of the same turn | Ended `turn_id`s are remembered; a late request for one is dropped ([§4.5](../DESIGN.md#45-codex-config-codexhooksjson-for-m1), [§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| Parallel tool calls interleave | An approval is paired with its tool call; another call finishing keeps `needs_input` ([§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| `idle_prompt` never seen | Ignored; the first design's rescue of a missed `Stop` is removed ([§5.3](../DESIGN.md#53-derived-rules--sessionrs)) |
| Session variables in both agent shells | New resolution step ([§7.6](../DESIGN.md#76-cli-contract--kanban-cli-binary-kan)); Codex is no longer the weakest link. Both set at once (nested agents) → `--session` required; the shim's `KANBAN_SESSION` export is removed ([§4.1](../DESIGN.md#41-principles---implemented-and-tested-on-the-box)) |
| Claude deny-rule path: `PostToolUseFailure` without `PermissionRequest` | Nothing to do: it is a `tool_done`, no `needs_input` ([§5.1](../DESIGN.md#51-event-normalization--eventkind-in-schemars)) |

### Corrections to the earlier design

- The first design said Codex has no session variable and that `needs_input` could be left sitting for a long time after Esc; both are false for Codex (variable exists; `Interrupt` fires). For Claude the dialog-denial case really emits nothing, which is why the transcript check was extended instead of relying on stale.
- The `SessionStart` event was treated as the normal way a session appears; for Codex that is wrong ([§5.1](../DESIGN.md#51-event-normalization--eventkind-in-schemars)).

### Remaining checks

The Rust shim and CLI passed a smoke test with real Claude Code and Codex CLI sessions on 2026-12-09. [M2 real-agent check](../m2-plan.md#hook-installation)

- Whether the Claude and Codex desktop apps read the same hook config and emit the same events.
- Esc during a running Claude tool and Ctrl-D / Ctrl-C exits.
- Codex trust after a hook definition change or a shim-only update.
- Whether Codex emits further tool events in the same turn after `Stop`. A tool event while idle is ignored unless it carries `agent_id`, so the board may briefly show idle in this case.

## Rerun the validation

### Files

| File | Purpose |
|---|---|
| [`kanban-m0-shim.sh`](kanban-m0-shim.sh) | POSIX shell shim: appends the hook's raw stdin plus a timestamp as one line to `$KANBAN_HOME/raw-events.jsonl`; always exits 0 and prints `{}` on stdout |

Each line looks like this (`raw` is the JSON the agent sent, unchanged):

```json
{"ts":"2026-12-03T09:19:38Z","epoch":1796289578,"agent":"claude","pid":250726,"env_names":"CLAUDE_ENV_FILE CLAUDE_PROJECT_DIR ","raw":{"session_id":"example","hook_event_name":"PermissionRequest"}}
```

- `env_names`: **names** of environment variables the hook process can see (only `CLAUDE*`, `CODEX*`, `KANBAN*`, `TMUX_PANE`, `TERM_PROGRAM`). Values are not stored.
- If stdin is not valid JSON, that line is also broken (M0 deliberately does not try to fix it; the Rust core skips bad lines when reading). Use `jq -R 'fromjson?'` below so it does not stall.
- Nothing is recorded when `KANBAN_INTERNAL` is set.
- ⚠️ It stores full prompts and tool input (including `tool_input`). This is only for your machine; delete `raw-events.jsonl` when you are done verifying. The M1 Rust shim truncates and does not store `tool_input`.

### 1. Install the shim

Run these commands from the repository root.

```sh
mkdir -p ~/.kanban/bin
cp docs/m0/kanban-m0-shim.sh ~/.kanban/bin/
chmod +x ~/.kanban/bin/kanban-m0-shim.sh

# Try it once yourself, without touching the real data dir
echo '{"session_id":"t","hook_event_name":"Stop","cwd":"/tmp"}' \
  | KANBAN_HOME=/tmp/kan-m0 ~/.kanban/bin/kanban-m0-shim.sh claude
cat /tmp/kan-m0/raw-events.jsonl
```

By default it writes to `~/Library/Application Support/kanban/raw-events.jsonl`.

### 2. Claude Code: `~/.claude/settings.json`

Merge `hooks` into your existing settings (if you already have `hooks`, add each event; do not overwrite the whole file). M0 is deliberately **synchronous** (no `async`) so event order is the real order. The shell shim is fast and should not slow things down.

```json
{
  "hooks": {
    "SessionStart":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "UserPromptSubmit":   [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "PreToolUse":         [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "PermissionRequest":  [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "PostToolUse":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "PostToolUseFailure": [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "Notification":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "Stop":               [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "StopFailure":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }],
    "SessionEnd":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh claude" }] }]
  }
}
```

After installing, type `/hooks` in Claude Code and confirm every event is listed. (`PreToolUse` is only in M0 so we can compare timing against `PermissionRequest`; M1 does not need it.)

### 3. Codex: `~/.codex/hooks.json`

If you set `CODEX_HOME`, the file is `$CODEX_HOME/hooks.json`. Do not also declare hooks under `[hooks]` in `config.toml` (Codex will run both and warn).

```json
{
  "description": "kanban M0 raw logger",
  "hooks": {
    "SessionStart":      [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "UserPromptSubmit":  [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "PreToolUse":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "PostToolUse":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "Stop":              [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "Interrupt":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }],
    "SessionEnd":        [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.kanban/bin/kanban-m0-shim.sh codex" }] }]
  }
}
```

**Trust step (required):** non-managed hooks must be reviewed before they run (✅ official docs). After starting `codex`, if you see a warning that hooks need review, type `/hooks`, inspect each one, and trust it. Codex hashes the hook **definition**. **If you later change the JSON above, you must re-trust**; untrusted hooks are skipped (no error, they just do not record). Timeout for `Interrupt` and `SessionEnd` is capped at 3 seconds.

### 4. Reading the log

```sh
LOG="$HOME/Library/Application Support/kanban/raw-events.jsonl"
# Live view: time, agent, event, session, notification type, tool
tail -f "$LOG" | jq -R -c 'fromjson? | [.ts, .agent, .raw.hook_event_name, (.raw.session_id // "" | .[0:8]), .raw.notification_type, .raw.tool_name] '
# List fields for one event type
jq -R -c 'fromjson? | select(.raw.hook_event_name=="PermissionRequest") | .raw | keys' "$LOG"
```

When the timestamp is only second-resolution, use line order (with synchronous hooks, that is occurrence order).

### 5. Observation checklist

For a follow-up run, start with the [remaining checks](#remaining-checks). Record the observed events and the agent and macOS versions.

**Claude Code**

- [ ] **PermissionRequest timing:** Ask it to run a Bash command that needs approval, wait 10 seconds, then approve. Does `PermissionRequest` get recorded when the dialog appears, and is `Notification(permission_prompt)` about 6 seconds later? After approval, is the next line a `PostToolUse`? If you **deny**, what event comes next?
- [ ] **Auto-approved tools** (already on the allow list): do they still fire `PermissionRequest`? (Expected: no.)
- [ ] **Esc interrupt:** Press Esc while a tool is running. Confirm there is **no** `Stop`. Then `tail -3` that session's `transcript_path` and check whether the last message is a user message `[Request interrupted by user…]`. Also press Esc on a **permission dialog** and note what is recorded next.
- [ ] **idle_prompt:** After a turn ends, leave it alone. Does `Notification(idle_prompt)` appear after about 60 seconds?
- [ ] **SessionEnd budget:** End with `/exit`, Ctrl-D, and `/clear` separately. Does each produce a `SessionEnd`? What is `reason`?
- [ ] **resume:** After `claude --resume <id>`, is `SessionStart.source` `resume`? Is `session_id` the **same as before, or new**?
- [ ] **CLAUDE_ENV_FILE:** Does the `SessionStart` line's `env_names` include `CLAUDE_ENV_FILE`? (The first M1 Rust shim used this to pass the session id to the `kan` CLI; see [hook shim design](../DESIGN.md#41-principles---implemented-and-tested-on-the-box) for the current behavior.)
- [ ] **Subagent:** Ask it to start a subagent (Task). Do tool events inside the subagent share the parent `session_id`?

**Codex**

- [ ] **Trust flow:** Is there a prompt on first launch? Do records start only after you trust in `/hooks`? If you **change only the shim file, not hooks.json**, do you have to re-trust? (DESIGN infers no; ⚠️ unverified.)
- [ ] **PermissionRequest:** Does a command that needs approval (e.g. network, or writing outside the sandbox) fire it? Are `turn_id` and `tool_input.description` present?
- [ ] **Interrupt:** Press Esc during a turn. Is there an `Interrupt`? Is there a `Stop` after that?
- [ ] **SessionEnd:** Do `/exit` and Ctrl-C each produce a `SessionEnd`? Is `reason` always `other`?
- [ ] **transcript_path:** `null`, or a path?

**Both**

- [ ] **Field-name comparison:** Pick one `Stop`, one `PermissionRequest`, and one `UserPromptSubmit` from each, list the fields with the `keys` command above, and record them. In particular, does Claude have `prompt_id`? Does Codex have `model` / `permission_mode`?
- [ ] **Environment variables:** Do `env_names` include `TMUX_PANE` or `TERM_PROGRAM`? Any `CODEX_*` variables?
- [ ] **Environment when the agent runs a command** (important for the CLI): on both sides, ask the agent to run `env | cut -d= -f1 | grep -iE 'claude|codex|kan'` and record the names. Check whether `CLAUDE_CODE_SESSION_ID` or `CODEX_SESSION_ID` matches the hook's session ID.
- [ ] **Desktop apps:** If you also use the Claude or Codex desktop app or IDE extension, open a session there. Do the hooks fire?

### 6. Removal

Delete the entries you added to `~/.claude/settings.json` and `~/.codex/hooks.json`, then:

```sh
rm ~/.kanban/bin/kanban-m0-shim.sh
rm "$HOME/Library/Application Support/kanban/raw-events.jsonl"
```
