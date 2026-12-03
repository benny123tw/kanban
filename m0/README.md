# M0: verify hooks on your own Mac

> **Status: M0 was run on 2026-12-03** (Claude Code 2.1.335, codex-cli 0.173.0, macOS 26.5.1). The results are in `docs/DESIGN.md` §14 and are already applied to the code. This kit and the checklist below stay in the repo for re-runs, most importantly for the items still open: the **Claude and Codex desktop apps** (do they read the same hook config and fire the same events?), Esc during a *running* Claude tool, Ctrl-D / Ctrl-C exits, and whether changing only the Codex shim binary needs re-trust.
>
> What M0 settled, in one line each: deny / Esc at a Claude permission dialog emits **no** event (the transcript gets `[Request interrupted by user for tool use]`); Codex emits `Interrupt` for deny / Esc; `/clear` starts a **new** Claude `session_id` (`SessionStart` source `clear`); `--resume` keeps the same id; Codex almost never emits `SessionStart`; `Stop` is not final (background subagents, `<task-notification>` prompts); `Notification(idle_prompt)` never appeared; both agents export their session id to the shell (`CLAUDE_CODE_SESSION_ID`, `CODEX_SESSION_ID`).

This folder is for **you** to run on a Mac. I (Grok Bot) only tested the shim itself on a Linux box with fake data. (That sentence described the kit as written; M0 itself has since been run on a Mac by Benny.)

Goal: spend 1–2 hours with real sessions confirming the events and fields in DESIGN §3, especially the items on the observation checklist below. The M1 Rust shim and state machine are built on these assumptions.

## Files

| File | Purpose |
|---|---|
| `kanban-m0-shim.sh` | POSIX shell shim: appends the hook's raw stdin plus a timestamp as one line to `$KANBAN_HOME/raw-events.jsonl`; always exits 0 and prints `{}` on stdout |

Each line looks like this (`raw` is the JSON the agent sent, unchanged):

```json
{"ts":"2026-12-03T09:19:38Z","epoch":1796289578,"agent":"claude","pid":250726,"env_names":"CLAUDE_ENV_FILE CLAUDE_PROJECT_DIR ","raw":{"session_id":"…","hook_event_name":"PermissionRequest", …}}
```

- `env_names`: **names** of environment variables the hook process can see (only `CLAUDE*`, `CODEX*`, `KANBAN*`, `TMUX_PANE`, `TERM_PROGRAM`). Values are not stored.
- If stdin is not valid JSON, that line is also broken (M0 deliberately does not try to fix it; the Rust core skips bad lines when reading). Use `jq -R 'fromjson?'` below so it does not stall.
- Nothing is recorded when `KANBAN_INTERNAL` is set.
- ⚠️ It stores full prompts and tool input (including `tool_input`). This is only for your machine; delete `raw-events.jsonl` when you are done verifying. The M1 Rust shim truncates and does not store `tool_input`.

## 1. Install the shim (you run this)

```sh
mkdir -p ~/.kanban/bin
cp kanban-m0-shim.sh ~/.kanban/bin/
chmod +x ~/.kanban/bin/kanban-m0-shim.sh

# Try it once yourself, without touching the real data dir
echo '{"session_id":"t","hook_event_name":"Stop","cwd":"/tmp"}' \
  | KANBAN_HOME=/tmp/kan-m0 ~/.kanban/bin/kanban-m0-shim.sh claude
cat /tmp/kan-m0/raw-events.jsonl
```

By default it writes to `~/Library/Application Support/kanban/raw-events.jsonl`.

## 2. Claude Code: `~/.claude/settings.json`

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

## 3. Codex: `~/.codex/hooks.json`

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

## 4. Reading the log

```sh
LOG="$HOME/Library/Application Support/kanban/raw-events.jsonl"
# Live view: time, agent, event, session, notification type, tool
tail -f "$LOG" | jq -R -c 'fromjson? | [.ts, .agent, .raw.hook_event_name, (.raw.session_id // "" | .[0:8]), .raw.notification_type, .raw.tool_name] '
# List fields for one event type
jq -R -c 'fromjson? | select(.raw.hook_event_name=="PermissionRequest") | .raw | keys' "$LOG"
```

When the timestamp is only second-resolution, use line order (with synchronous hooks, that is occurrence order).

## 5. Observation checklist (please paste the results back)

Run each item once. Tick it off or write down the values you actually saw.

**Claude Code**

- [ ] **PermissionRequest timing:** Ask it to run a Bash command that needs approval, wait 10 seconds, then approve. Does `PermissionRequest` get recorded when the dialog appears, and is `Notification(permission_prompt)` about 6 seconds later? After approval, is the next line a `PostToolUse`? If you **deny**, what event comes next?
- [ ] **Auto-approved tools** (already on the allow list): do they still fire `PermissionRequest`? (Expected: no.)
- [ ] **Esc interrupt:** Press Esc while a tool is running. Confirm there is **no** `Stop`. Then `tail -3` that session's `transcript_path` and check whether the last message is a user message `[Request interrupted by user…]`. Also press Esc on a **permission dialog** and note what is recorded next.
- [ ] **idle_prompt:** After a turn ends, leave it alone. Does `Notification(idle_prompt)` appear after about 60 seconds?
- [ ] **SessionEnd budget:** End with `/exit`, Ctrl-D, and `/clear` separately. Does each produce a `SessionEnd`? What is `reason`?
- [ ] **resume:** After `claude --resume <id>`, is `SessionStart.source` `resume`? Is `session_id` the **same as before, or new**?
- [ ] **CLAUDE_ENV_FILE:** Does the `SessionStart` line's `env_names` include `CLAUDE_ENV_FILE`? (The first M1 Rust shim used this to pass the session id to the `kan` CLI; it no longer does, see DESIGN §4.1.)
- [ ] **Subagent:** Ask it to start a subagent (Task). Do tool events inside the subagent share the parent `session_id`?

**Codex**

- [ ] **Trust flow:** Is there a prompt on first launch? Do records start only after you trust in `/hooks`? If you **change only the shim file, not hooks.json**, do you have to re-trust? (DESIGN infers no; ⚠️ unverified.)
- [ ] **PermissionRequest:** Does a command that needs approval (e.g. network, or writing outside the sandbox) fire it? Are `turn_id` and `tool_input.description` present?
- [ ] **Interrupt:** Press Esc during a turn. Is there an `Interrupt`? Is there a `Stop` after that?
- [ ] **SessionEnd:** Do `/exit` and Ctrl-C each produce a `SessionEnd`? Is `reason` always `other`?
- [ ] **transcript_path:** `null`, or a path?

**Both**

- [ ] **Field-name comparison:** Pick one `Stop`, one `PermissionRequest`, and one `UserPromptSubmit` from each, list the fields with the `keys` command above, and paste them. Especially: does Claude have `prompt_id`? Does Codex have `model` / `permission_mode`?
- [ ] **Environment variables:** Do `env_names` include `TMUX_PANE` or `TERM_PROGRAM`? Any `CODEX_*` variables?
- [ ] **Environment when the agent runs a command** (important for the CLI): on both sides, ask the agent to run `env | cut -d= -f1 | grep -iE 'claude|codex|kan'` and paste the result. I need to know whether the agent's shell has a variable that identifies the session (nothing of the kind has been found for Codex so far).
- [ ] **Desktop apps:** If you also use the Claude or Codex desktop app or IDE extension, open a session there. Do the hooks fire?

## 6. Removal

Delete the entries you added to `~/.claude/settings.json` and `~/.codex/hooks.json`, then:

```sh
rm ~/.kanban/bin/kanban-m0-shim.sh
rm "$HOME/Library/Application Support/kanban/raw-events.jsonl"
```
