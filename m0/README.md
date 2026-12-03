# M0：在你自己的 Mac 上驗證 hooks

這個資料夾給你**自己**在 Mac 上跑。我（Grok Bot）只在 Linux box 上用假資料測過 shim 本身，**沒有在任何機器上安裝過 hook，也沒有跑過真的 Claude Code 或 Codex**。

目標：花 1–2 小時，用真實 session 確認 DESIGN §3 的事件與欄位，特別是下面「觀察清單」那幾項。M1 的 Rust shim 與狀態機都建立在這些假設上。

## 檔案

| 檔案 | 用途 |
|---|---|
| `agentboard-m0-shim.sh` | POSIX shell shim：把 hook 的原始 stdin 加上時間戳，附加一行到 `$AGENTBOARD_HOME/raw-events.jsonl`；永遠 exit 0、stdout 印 `{}` |

每一行長這樣（`raw` 是 agent 送來的 JSON，原封不動）：

```json
{"ts":"2026-12-03T09:19:38Z","epoch":1796289578,"agent":"claude","pid":250726,"env_names":"CLAUDE_ENV_FILE CLAUDE_PROJECT_DIR ","raw":{"session_id":"…","hook_event_name":"PermissionRequest", …}}
```

- `env_names`：hook 程序看得到的環境變數**名稱**（只列 `CLAUDE*`、`CODEX*`、`AGENTBOARD*`、`TMUX_PANE`、`TERM_PROGRAM`），不記值。
- stdin 不是合法 JSON 時，那一行也會壞掉（M0 刻意不處理，Rust 核心讀檔時會跳過壞行）。用下面的 `jq -R 'fromjson?'` 讀就不會卡住。
- `AGENTBOARD_INTERNAL` 有設時不記錄。
- ⚠️ 它會記下完整的 prompt 與工具輸入（包含 `tool_input`），只在你自己的機器上，驗證完請刪掉 `raw-events.jsonl`。Rust shim（M1）會截斷並且不存 `tool_input`。

## 1. 安裝 shim（你自己執行）

```sh
mkdir -p ~/.agentboard/bin
cp agentboard-m0-shim.sh ~/.agentboard/bin/
chmod +x ~/.agentboard/bin/agentboard-m0-shim.sh

# 先自己試一次，不碰真實資料夾
echo '{"session_id":"t","hook_event_name":"Stop","cwd":"/tmp"}' \
  | AGENTBOARD_HOME=/tmp/ab-m0 ~/.agentboard/bin/agentboard-m0-shim.sh claude
cat /tmp/ab-m0/raw-events.jsonl
```

預設寫到 `~/Library/Application Support/AgentBoard/raw-events.jsonl`。

## 2. Claude Code：`~/.claude/settings.json`

把 `hooks` 合併進現有設定（已經有 `hooks` 的話，逐個事件加進去，不要整段覆蓋）。M0 刻意全部用**同步**（不加 `async`），這樣事件順序就是真實順序；shell shim 很快，不會拖慢。

```json
{
  "hooks": {
    "SessionStart":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "UserPromptSubmit":   [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "PreToolUse":         [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "PermissionRequest":  [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "PostToolUse":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "PostToolUseFailure": [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "Notification":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "Stop":               [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "StopFailure":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }],
    "SessionEnd":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh claude" }] }]
  }
}
```

裝完在 Claude Code 裡打 `/hooks` 確認每個事件都有出現。（`PreToolUse` 只在 M0 用來對照 `PermissionRequest` 的時機，M1 不需要。）

## 3. Codex：`~/.codex/hooks.json`

如果你有設 `CODEX_HOME`，檔案在 `$CODEX_HOME/hooks.json`。不要同時在 `config.toml` 的 `[hooks]` 再寫一份（Codex 會兩份都跑並警告）。

```json
{
  "description": "AgentBoard M0 raw logger",
  "hooks": {
    "SessionStart":      [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "UserPromptSubmit":  [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "PreToolUse":        [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "PostToolUse":       [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "Stop":              [{ "hooks": [{ "type": "command", "timeout": 5, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "Interrupt":         [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }],
    "SessionEnd":        [{ "hooks": [{ "type": "command", "timeout": 2, "command": "$HOME/.agentboard/bin/agentboard-m0-shim.sh codex" }] }]
  }
}
```

**信任步驟（一定要做）：** 非託管的 hook 要先審核才會跑（✅ 官方文件）。啟動 `codex` 後如果看到「hooks 需要審核」的警告，打 `/hooks`，逐一檢視並信任。Codex 是對「hook 定義」記 hash，**之後改了上面的 JSON 就要重新信任**，沒信任的會被跳過（不會報錯，只是不記）。`Interrupt` 與 `SessionEnd` 的 timeout 上限是 3 秒。

## 4. 看 log

```sh
LOG="$HOME/Library/Application Support/AgentBoard/raw-events.jsonl"
# 即時看：時間、agent、事件、session、通知類型、工具
tail -f "$LOG" | jq -R -c 'fromjson? | [.ts, .agent, .raw.hook_event_name, (.raw.session_id // "" | .[0:8]), .raw.notification_type, .raw.tool_name] '
# 看某一種事件的完整欄位
jq -R -c 'fromjson? | select(.raw.hook_event_name=="PermissionRequest") | .raw | keys' "$LOG"
```

秒級時間戳不夠細時，用行的先後順序判斷（同步 hook 下就是發生順序）。

## 5. 觀察清單（請把結果貼回來）

每項跑一次就好。打勾或寫下你看到的實際值。

**Claude Code**

- [ ] **PermissionRequest 時機**：叫它跑一個需要核准的 Bash 指令，等 10 秒再按核准。看 `PermissionRequest` 是不是在對話框出現時就記錄、`Notification(permission_prompt)` 是不是晚約 6 秒。核准後下一行是不是 `PostToolUse`？**拒絕**的話接下來是什麼事件？
- [ ] **自動核准的工具**（已在允許清單）會不會觸發 `PermissionRequest`？（預期不會）
- [ ] **Esc 中斷**：在工具執行中按 Esc。確認**沒有** `Stop`。然後 `tail -3` 該 session 的 `transcript_path`，看最後是不是 `[Request interrupted by user…]` 的 user 訊息。另外在**權限對話框**按 Esc，看接下來記到什麼。
- [ ] **idle_prompt**：一輪結束後放著不動，約 60 秒後有沒有 `Notification(idle_prompt)`？
- [ ] **SessionEnd 預算**：分別用 `/exit`、Ctrl-D、`/clear` 結束，每種都有 `SessionEnd` 嗎？`reason` 是什麼？
- [ ] **resume**：`claude --resume <id>` 後的 `SessionStart`，`source` 是 `resume` 嗎？`session_id` 跟原本**一樣還是新的**？
- [ ] **CLAUDE_ENV_FILE**：`SessionStart` 那行的 `env_names` 有沒有 `CLAUDE_ENV_FILE`？（M1 的 Rust shim 靠它把 session id 傳給 `agentboard` CLI）
- [ ] **Subagent**：叫它開一個 subagent（Task），subagent 裡的工具事件 `session_id` 跟主 session 一樣嗎？

**Codex**

- [ ] **信任流程**：第一次啟動有沒有提示？`/hooks` 信任後才開始記錄嗎？**只改 shim 檔案內容、不改 hooks.json**，還需要重新信任嗎？（DESIGN 推論不用，⚠️ 沒實測）
- [ ] **PermissionRequest**：需要核准的指令（例如需要網路或寫 sandbox 外）有觸發嗎？欄位有 `turn_id`、`tool_input.description` 嗎？
- [ ] **Interrupt**：回合進行中按 Esc，有沒有 `Interrupt`？之後還有 `Stop` 嗎？
- [ ] **SessionEnd**：`/exit` 與 Ctrl-C 各有沒有 `SessionEnd`？`reason` 是不是 `other`？
- [ ] **transcript_path**：是 `null` 還是路徑？

**兩邊共同**

- [ ] **欄位名比對**：各挑一個 `Stop`、`PermissionRequest`、`UserPromptSubmit`，用上面的 `keys` 指令列出欄位，貼給我。特別看 Claude 有沒有 `prompt_id`、Codex 有沒有 `model`／`permission_mode`。
- [ ] **環境變數**：`env_names` 有沒有 `TMUX_PANE`、`TERM_PROGRAM`？有沒有任何 `CODEX_*` 變數？
- [ ] **agent 執行指令時的環境**（給 CLI 用，很重要）：在兩邊各叫 agent 執行 `env | cut -d= -f1 | grep -iE 'claude|codex|agentboard'`，貼結果。我要知道 agent 跑的 shell 裡有沒有能辨識 session 的變數（Codex 目前完全沒查到）。
- [ ] **桌面版**：如果你們也用 Claude／Codex 的桌面 app 或 IDE 外掛，在那邊開一個 session，hooks 有沒有觸發？

## 6. 移除

把上面加進 `~/.claude/settings.json` 和 `~/.codex/hooks.json` 的項目刪掉，然後：

```sh
rm ~/.agentboard/bin/agentboard-m0-shim.sh
rm "$HOME/Library/Application Support/AgentBoard/raw-events.jsonl"
```
