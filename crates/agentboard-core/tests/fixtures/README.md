# Synthetic fixtures

All of this is **synthetic data**; there is no real conversation. Payload fields follow the official hook-doc examples
(`/workspace/agent-board-design/research/`): Claude's `session_id`, `transcript_path`,
`cwd`, `permission_mode`, `hook_event_name`, and so on; Codex also has `turn_id` and `model`.

Format: one JSON object per line, `{"at": <seconds relative to start>, "agent": "claude"|"codex", "payload": <hook stdin JSON>}`.
Tests run that through `schema::normalize()` (the same function the shim uses) to produce events.

Fixture text is in English. Non-ASCII coverage lives in the unit tests instead: `session.rs` checks the Chinese `下一步：` marker, and the truncation tests use multi-byte characters.
