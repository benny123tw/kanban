# Synthetic fixtures

All of this is **synthetic data**; there is no real conversation. Payload fields follow the official hook-doc examples
(`/workspace/agent-board-design/research/`): Claude's `session_id`, `transcript_path`,
`cwd`, `permission_mode`, `hook_event_name`, and so on; Codex also has `turn_id` and `model`.

Format: one JSON object per line, `{"at": <seconds relative to start>, "agent": "claude"|"codex", "payload": <hook stdin JSON>}`.
Tests run that through `schema::normalize()` (the same function the shim uses) to produce events.

Fixture text is in English. Non-ASCII coverage lives in the unit tests instead: `session.rs` checks the Chinese `下一步：` marker, and the truncation tests use multi-byte characters.

## Shapes taken from real sessions (M0)

`claude_permission_denied.jsonl`, `claude_transcript_denied.jsonl`, `claude_denied_by_rule.jsonl`, `codex_interrupt.jsonl`,
`claude_parallel_tools.jsonl` (interleaved `PreToolUse` / `PostToolUse` around an open approval)
and the `/clear`, subagent and no-`SessionStart` fixtures follow the event order and field names observed in real
Claude Code 2.1.x and Codex 0.173 sessions on 2026-12-03. See the [M0 results](../../../../docs/m0/README.md#results). IDs, paths and prompts are invented; no real
prompt text, token or secret is in this repository.
