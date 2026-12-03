# 合成 fixture

全部是**合成資料**，沒有任何真實對話。payload 的欄位照官方 hooks 文件的範例
（`/workspace/agent-board-design/research/`）：Claude 的 `session_id`、`transcript_path`、
`cwd`、`permission_mode`、`hook_event_name`…；Codex 另有 `turn_id`、`model`。

格式：每行 `{"at": <相對秒數>, "agent": "claude"|"codex", "payload": <hook stdin JSON>}`。
測試把它丟進 `schema::normalize()`（跟 shim 用的是同一個函式）轉成事件。
