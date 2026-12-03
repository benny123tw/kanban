# Synthetic fixtures

All of this is **synthetic data**; there is no real conversation. Payload fields follow the official hook-doc examples
(`/workspace/agent-board-design/research/`): Claude's `session_id`, `transcript_path`,
`cwd`, `permission_mode`, `hook_event_name`, and so on; Codex also has `turn_id` and `model`.

Format: one JSON object per line, `{"at": <seconds relative to start>, "agent": "claude"|"codex", "payload": <hook stdin JSON>}`.
Tests run that through `schema::normalize()` (the same function the shim uses) to produce events.

Some prompts and `NEXT:` lines are in Traditional Chinese so the parser and truncation tests cover non-ASCII text. Leave them as-is.
