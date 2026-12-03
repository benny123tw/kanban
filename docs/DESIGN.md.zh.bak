# AgentBoard 設計文件（暫名）

> **agent 優先的任務看板**：追蹤 Claude Code 與 Codex 的 session，掛在任務底下，回答「我做到一半的是什麼、誰在等我」。
> agent 自己用小 CLI 回報（claim、note、block、done）；你開任務；之後再唯讀對應 Jira 與 Gitea。
> Rust 核心 + 薄 SwiftUI 外殼（選單列 + 視窗），之後用 UniFFI 連接。
> 文件日期：2026-12-02 初版；**2026-12-03 改版**（任務層、CLI、範圍縮減、M0／M1 實作）。作者：Boba（給 Benny）。

## 0. 怎麼讀這份文件

標記圖例：

- ✅ **已查證**：我讀了官方文件或原始碼。來源在 §12。
- 🧪 **box 實測**：在 Linux box 上用**合成資料**跑過（`cargo test`、手動執行），**不是**真實 agent，也不是 macOS。
- ⚠️ **未查證**：沒實測，或只看到搜尋摘要，動工前要自己確認。
- 💡 **意見**：我的設計判斷，可以推翻。

查證範圍：Claude Code hooks 文件全文、Codex hooks 文件、UniFFI 官方文件（proc-macro、`with_foreign`、library mode）。**沒有在任何真實機器上安裝 hook，也沒跑過真的 Claude Code 或 Codex**，所有 hook 的實際行為都還沒實測（這就是 M0 要做的）。

### 0.1 2026-12-03 改版重點

1. **新增任務層（§5.4–5.6）。** 看板的主角從「session」改成「任務」。一個任務底下有多個 session（Claude 與 Codex 混合），依「明確 claim → git branch／worktree」歸類。
2. **agent 優先的 CLI 契約（§7.6）。** agent 自己呼叫 `agentboard claim／note／block／done`，你只要開任務（`agentboard new`）。
3. **未指派清單。** 沒有任務的 session 收合在「未指派」，**永遠不發通知**。
4. **範圍縮減：只支援 Claude Code 與 Codex。** 公司只用這兩個。Cursor、Grok Build 的查證結果移到附錄 A，不再列入里程碑。
5. **Jira／Gitea 唯讀對應**列為後期里程碑（M5），不寫回。
6. **M0 kit 與 M1 第一刀已在 box 上做出來**：`/workspace/agent-board/`（Cargo workspace、shim、核心、CLI、47 個測試）與 `/workspace/agent-board/m0/`（shell shim + 你要在 Mac 上照做的清單）。下文凡是寫「實作」的地方都指這份程式碼。

---

## 1. 目標

1. **回答「做到一半的是什麼」。** 切換 context 回來時，一眼看到每個未完成的**任務**、底下有哪些 session、當時在做什麼（intent）、下一步是什麼（next step）、agent 留了什麼註記。
2. **回答「誰在等我」。** 區分「agent 卡在權限或問題上」（needs_input）、「agent 自己說卡住了」（`block`）、「agent 做完一輪在等下一個 prompt」（idle）。
3. **主動通知，但只通知重要的。** 只有**屬於未完成任務**的 session 進入 needs_input，或任務被 `block` 時才通知。隨手開的 session 不吵你。
4. **agent 優先。** agent 自己 claim 任務、寫註記、宣告卡住或完成；你主要負責開任務和看板。
5. **小而原生。** 選單列加一個視窗，閒置時近乎零 CPU，成品小（Rust + SwiftUI；🧪 Linux release 版 shim 約 400KB、CLI 約 650KB，macOS 版沒量過）。

**非目標（v1）：**

- 不啟動或操控 agent。
- 不改 agent 的資料（只讀 hook 事件；唯一例外是 Claude 的 `CLAUDE_ENV_FILE`，見 §4.1）。
- 不做用量或費用統計。
- 不寫回 Jira／Gitea（M5 只做唯讀對應）。
- 不支援 Cursor、Grok Build 或其他 agent（附錄 A）。

💡 **跟 Pitwall 的差異：** Pitwall 靠解析各 app 的內部檔案推斷狀態，而且只讀桌面版。本設計用 **hooks 事件當 session 狀態的真相來源**，再加上 **agent 自己透過 CLI 寫的任務紀錄**，所以 CLI 版 agent 也看得到，也能得到明確的 needs_input 信號，並多了任務、intent、next step、註記。

---

## 2. 架構

```mermaid
flowchart LR
    subgraph Agents["Agents（只支援 Claude Code 與 Codex）"]
        CC["Claude Code"]
        CX["Codex"]
    end
    SHIM["agentboard-hook<br/>（Rust，約 1ms，永遠 exit 0）"]
    CLI["agentboard CLI<br/>claim / note / block / done"]
    LOG[("events.jsonl<br/>（hook 寫，append-only）")]
    TASKS[("tasks.jsonl<br/>（CLI／UI 寫，append-only）")]
    subgraph Core["agentboard-core（Rust 函式庫）"]
        READ["讀 events<br/>offset + 跳過壞行"]
        GIT["git 解析<br/>repo / worktree / branch"]
        TREAD["讀 tasks<br/>任務 + claim"]
        FOLD["Fold → Session 狀態機"]
        ASSIGN["任務指派<br/>claim → branch → 未指派"]
    end
    FFI["UniFFI（M2）<br/>typed records + observer"]
    EXT["Jira / Gitea<br/>（唯讀對應，M5）"]
    subgraph UI["SwiftUI 外殼（M2）"]
        MB["MenuBarExtra"]
        WIN["主視窗：任務看板"]
        UN["通知（只限有任務的 session）"]
    end
    CC -- "hook stdin JSON" --> SHIM
    CX -- "hook stdin JSON" --> SHIM
    CC -- "agent 執行指令" --> CLI
    CX -- "agent 執行指令" --> CLI
    SHIM -- "append 一行" --> LOG
    CLI -- "append（加鎖）" --> TASKS
    LOG --> READ --> FOLD --> ASSIGN
    TASKS --> TREAD --> ASSIGN
    GIT --> ASSIGN
    ASSIGN --> FFI --> MB
    FFI --> WIN
    FFI -- "on_notification" --> UN
    EXT -. "唯讀" .-> ASSIGN
    UI -. "開任務 / 標記完成" .-> TASKS
```

**資料流原則：**

- shim 只負責「把事件安全地寫進檔案」，不做任何判斷。
- CLI 只負責「把任務操作 append 進 `tasks.jsonl`」（拿檔案鎖，避免任務編號撞號）。
- 核心是純函式：`fold(events) + fold(task_ops) + git → 看板快照`。重播兩個 log 就能重建狀態，容易寫測試（🧪 47 個測試都是這樣寫的）。
- UI 只讀快照，並透過 callback 收推送。UI 的寫入（開任務、標記完成）走跟 CLI 一樣的核心 API。

**資料目錄**（🧪 實作在 `agentboard-core/src/paths.rs`）：

- `AGENTBOARD_HOME` 有設就用它（測試一律用暫存目錄，絕不碰真實目錄）。
- macOS：`~/Library/Application Support/AgentBoard/`（⚠️ 這個分支在 Linux 上無法執行，只有編譯期分支）。
- Linux：`$XDG_DATA_HOME/agentboard/`，沒設就 `~/.local/share/agentboard/`。
- 目錄內：`events.jsonl`（hook 寫）、`tasks.jsonl`（CLI 寫）、`tasks.lock`（暫時的鎖檔）、`raw-events.jsonl`（只有 M0 shell shim 用）。

---
## 3. Hook 事件實況（已查證）

範圍只剩 Claude Code 與 Codex。Cursor、Grok Build 的查證結果移到附錄 A。

### 3.1 兩個 agent 的設定檔、事件、stdin 欄位、timeout

| | Claude Code | Codex |
|---|---|---|
| 設定檔 ✅ | `~/.claude/settings.json`（也可 `.claude/settings.json`、`.claude/settings.local.json`） | `~/.codex/hooks.json`（`$CODEX_HOME/hooks.json`；或 `config.toml` 的 `[hooks]`；專案 `.codex/hooks.json` 只在信任的專案載入） |
| 事件名風格 ✅ | PascalCase | PascalCase |
| 我們要用的事件 ✅ | `SessionStart` `UserPromptSubmit` `PermissionRequest` `PostToolUse` `PostToolUseFailure` `Notification` `Stop` `StopFailure` `SessionEnd` | `SessionStart` `UserPromptSubmit` `PermissionRequest` `PostToolUse` `Stop` `Interrupt` `SessionEnd` |
| session id 欄位 ✅ | `session_id` | `session_id`（**subagent 的 hook 用父 session 的 id**） |
| 共同欄位 ✅ | `session_id` `transcript_path` `cwd` `hook_event_name`；多數事件另有 `permission_mode` | `session_id` `transcript_path`(可為 null) `cwd` `hook_event_name` `model`；回合類事件多 `turn_id` |
| 預設 timeout ✅ | command 預設 **600 秒**；`SessionEnd` 共用 **1.5 秒**預算（per-hook `timeout` 可把預算拉高到 60，或用 `CLAUDE_CODE_SESSIONEND_HOOKS_TIMEOUT_MS`） | 預設 **600 秒**；`SessionEnd`／`Interrupt` 預設 **1 秒**、最多 3 秒；`SessionEnd` 一律同步執行 |
| 失敗時 ✅ | timeout 的 hook 輸出被丟棄，不阻塞（`PreToolUse` 除非設 `onFailure:"block"`） | `PreToolUse` 錯誤或逾時可能讓工具照跑；hook 失敗會被回報 |
| 背景執行 ✅ | `async: true`（只限 `type:"command"`），不強制 timeout | `async: true`；每個 session 最多 8 個同時跑，**完成順序不保證**；session 結束時未完成的會被取消 |
| 信任 ✅ | 無 | 非託管 hook 要在 `/hooks` 審核並信任，**定義改了要重新信任** |

### 3.2 各事件我們用到的欄位（已查證）

- **Claude `Notification`：** 另有 `message`、`title`(選填)、`notification_type`。
  - 類型有：`permission_prompt`（等了約 6 秒才發）、`idle_prompt`（回覆完約 60 秒後）、`elicitation_dialog`、`elicitation_url_dialog`、`agent_needs_input`、`agent_completed`、`auth_success` 等。
- **Claude `PermissionRequest`：** 在即將詢問權限時觸發，有 `tool_name`、`tool_input`（Bash 的 `tool_input.description` 是人類可讀說明）、`permission_suggestions`。這比 `Notification` 快，因為後者等了約 6 秒。
- **Claude `Stop`：** 有 `stop_hook_active`、`last_assistant_message`、`background_tasks[]`、`session_crons[]`。**使用者按 Esc 中斷時不會觸發 `Stop`**，API 錯誤改觸發 `StopFailure`（有 `error`、`error_details`）。
- **Claude `UserPromptSubmit`：** 有 `prompt`。**`SessionStart`：** 有 `source`（startup、resume、clear、compact、fork）、`model`、`session_title`(選填)；SessionStart hook 可以寫 **`CLAUDE_ENV_FILE`**，裡面的 `export` 會套用到之後 Claude 執行的 shell 指令（✅ 文件）。
- **Claude `SessionEnd`：** 有 `reason`（clear、resume、logout、prompt_input_exit、other）。
- **Codex `PermissionRequest`：** 有 `turn_id`、`tool_name`、`tool_input`（含 `tool_input.description`，可能為 null）。只在 Codex 即將詢問核准時觸發，不需要核准的指令不會觸發。**Codex 沒有 `Notification` 事件**，要靠這個判斷 needs_input。
- **Codex `Stop`：** 有 `turn_id`、`stop_hook_active`、`last_assistant_message`(可為 null)。**必須在 exit 0 時於 stdout 輸出 JSON**，純文字是無效的。
- **Codex `UserPromptSubmit`：** 有 `turn_id`、`prompt`。`Interrupt` 在使用者中斷**主執行緒**的回合時觸發（subagent 與閒置時不觸發），有 `turn_id`、`permission_mode`；輸出純文字無效。`SessionEnd` 的 `reason` 目前永遠是 `other`。
- **Codex 的限制：** 非託管的 hook 要在 CLI 的 `/hooks` 審核並信任，**hook 定義一變（hash 變）就會被跳過直到重新信任**。文件也說 transcript 格式「不是穩定介面」。
- ⚠️ **兩邊都沒查到**：agent 執行的 shell 指令（也就是 agent 呼叫 `agentboard` CLI 時）的環境裡，有沒有能辨識 session 的變數。Claude 可以用 `CLAUDE_ENV_FILE` 自己塞（§4.1），Codex 目前沒有辦法，CLI 退回用 cwd 判斷（§7.6）。M0 清單有一項就是查這個。

---
## 4. Hook shim 設計

### 4.1 原則（🧪 = 已實作並在 box 上測過）

1. **永遠不阻塞、永遠不出錯。** 任何情況都 exit 0。🧪 shim **一啟動就先印 `{}` 並 flush**，之後不管 panic、逾時、寫檔失敗，stdout 都已經是合法 JSON（✅ Codex `Stop`／`Interrupt` 要求 JSON）。因為要靠 `catch_unwind`，release 設定**不用** `panic = "abort"`（跟初版不同）。
2. **自帶 watchdog。** 🧪 800ms 後自己 exit 0（可用 `AGENTBOARD_HOOK_WATCHDOG_MS` 調整，測試用）。因為 Claude 對 `async:true` 的 hook 不強制 timeout（✅）。
3. **只寫一行 JSON。** 🧪 單次 `write`、`O_APPEND`、行長上限 8KB（超過就依序縮短再丟掉長文字欄位）、新檔權限 `0600`。🧪 16 個並行程序同時寫沒有交錯（Linux ext4／overlay；⚠️ APFS 沒測）。不加 `flock`（標準庫在 Rust 1.85 還沒有），💡 一行 ≤ 8KB 的 append 在本機檔案系統上實務上不會交錯。
4. **不存敏感內容。** 🧪 不存 `tool_input`（只存 `tool_input.description` 前 300 字，當 needs_input 的理由）。`prompt` 只存前 200 字，`last_assistant_message` 只存**最後** 600 字（拿來抓 `NEXT:`）。`AGENTBOARD_NO_TEXT=1` 時連這些都不存。
5. **防遞迴。** 🧪 `AGENTBOARD_INTERNAL` 有設就不記錄（核心之後若呼叫 agent 做摘要要設它，見 §6）。
6. **資料目錄可覆寫。** 🧪 `AGENTBOARD_HOME` 優先，見 §2。
7. **把 session 鍵交給 CLI（只有 Claude）。** 🧪 `SessionStart` 且有 `CLAUDE_ENV_FILE` 時，shim 附加一行 `export AGENTBOARD_SESSION=claude:<session_id>`（session id 含奇怪字元就不寫，避免 shell 注入）。這是 shim 唯一的副作用。⚠️ 沒實測；而且 async hook 可能來不及寫，所以 §4.4 把 `SessionStart` 改成同步。
8. **速度。** 🧪 Linux release 版每次呼叫中位數約 0.7ms、最慢約 1.3ms（200 次，含程序啟動）。⚠️ macOS 沒量。
9. Rust 比 shell 好：shell 加 `jq` 每次要多 fork 幾次，且 hook 環境的 PATH 不一定有 `jq`。M0 刻意用 shell（只 `cat` 原文，不用 `jq`），M1 起用 Rust。

### 4.2 shim 程式

實作在 `/workspace/agent-board/crates/agentboard-hook/src/main.rs`（約 100 行），正規化邏輯放在核心的 `schema::normalize()`，shim 和測試共用同一個函式。用法：

```
agentboard-hook --agent claude    # 或 --agent codex
```

寫出的一行（schema v1，🧪 `agentboard-core/src/schema.rs`）：

```json
{"v":1,"ts_ms":1796289676174,"agent":"codex","event":"PermissionRequest","session_id":"thr_…","cwd":"/work/app-login",
 "turn_id":"t1","detail":{"tool_name":"Bash","tool_description":"Install browsers (needs network)"},"env":{"tmux_pane":"%3"}}
```

- 只存**原始事件名**，正規化成 kind（§5.1）是讀取時做的，所以改對應表之後重播舊 log 也會套用新規則。
- 所有欄位都有 `serde(default)`，未知欄位忽略；`v` 高於已知版本仍處理已知欄位（🧪 有測）。
- `detail` 目前的欄位：`notification_type` `tool_name` `tool_description` `message` `prompt` `last_message` `reason` `source` `error` `permission_mode` `model` `session_title`。

建置設定（Tauri 官方文件列的縮小設定，✅ 來自 v2.tauri.app/concept/size；💡 拿掉了 `panic = "abort"`，原因見 §4.1 第 1 點）：

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
```

### 4.3 去重與雜訊

- 範圍縮成 Claude + Codex 後，初版擔心的「Grok 讀 Claude 的 hook 造成重複」不存在了。
- ⚠️ 仍可能重複：同一個指令同時登記在使用者層與專案層（✅ Codex 文件說會跑兩次）。💡 先不去重，M0 觀察是否發生；真的有再用 `(agent, session_id, event, turn_id, ts 1 秒桶)` 去重。
- `env.tmux_pane`：⚠️ 沒確認 hook 子程序一定繼承終端機環境變數（M0 清單會看）。
- `PostToolUse` 很頻繁，只用來「清除 needs_input、更新活動時間」。

### 4.4 Claude Code 設定（`~/.claude/settings.json`，M1 用）

格式 ✅ 取自官方 hooks 文件：事件 → matcher group → handler。`async:true` 只能用在 `type:"command"`（✅）。`SessionEnd` 預算只有 1.5 秒，所以用同步加 `timeout: 2`。💡 `SessionStart` 改成同步加 `timeout: 2`，確保 `CLAUDE_ENV_FILE` 在第一個指令前寫好（shim 約 1ms，同步不痛）。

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

- ⚠️ 我沒逐一確認每個事件都接受 `async`，裝完用 `/hooks` 選單檢查。
- 💡 如果某個事件不接受 async，就改成同步加 `"timeout": 2`。
- ✅ 使用者設定檔會跟專案設定合併，不會互相覆蓋。
- M0 用的是另一份設定（全部同步、加 `PreToolUse`），見 `/workspace/agent-board/m0/README.md`。

### 4.5 Codex 設定（`~/.codex/hooks.json`，M1 用）

格式 ✅ 取自官方文件。`Stop` 要同步（它要求 stdout 是 JSON），`SessionEnd` 一律同步，`Interrupt` 的 timeout 上限 3 秒。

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

- ✅ 第一次要在 Codex CLI 的 `/hooks` 審核並信任。之後 **hook 定義字串不要改**（改了要重新信任）。shim 二進位可以更新，因為信任記的是 hook 定義的 hash，不是二進位。⚠️ 這點是我從文件字面推論的，沒實測（M0 清單有這項）。
- ✅ Codex 預設啟用 hooks（`[features].hooks`）。
- ✅ async 的 hook 完成順序不保證。🧪 核心依 `ts_ms` 排序再 fold，而且 idle 時收到的 `PostToolUse` 不會把狀態拉回 working（§5.3）。
- ⚠️ Codex 還有舊的頂層 `notify`（回合結束時呼叫外部指令）。本設計不用它，以免兩套機制重複。

---
## 5. 統一事件、Session 狀態機與任務層

### 5.1 事件正規化（🧪 `schema.rs` 的 `Event::kind()`）

| 正規化 kind | Claude | Codex |
|---|---|---|
| `session_start` | SessionStart | SessionStart |
| `prompt` | UserPromptSubmit | UserPromptSubmit |
| `blocked` | PermissionRequest；Notification 的 `permission_prompt`／`elicitation_dialog`／`elicitation_url_dialog`／`agent_needs_input` | PermissionRequest |
| `tool_done` | PostToolUse／PostToolUseFailure | PostToolUse |
| `turn_end` | Stop | Stop |
| `turn_error` | StopFailure | （無，⚠️ 沒查到） |
| `interrupted` | （無事件，靠 stale 規則與 transcript 補救） | Interrupt |
| `idle_hint` | Notification 的 `idle_prompt` | — |
| `session_end` | SessionEnd | SessionEnd |

未知事件保留在 log，fold 時忽略，不報錯（🧪 `PreCompact`、`Notification(auth_success)` 等都會被忽略）。

### 5.2 Session 狀態

| 狀態 | 意義 | 進入條件 |
|---|---|---|
| `working` | agent 正在跑 | `prompt`；`tool_done`（只在 needs_input 時） |
| `needs_input` | **卡在你身上**：權限、問題、MCP 表單 | `blocked` |
| `idle` | 這一輪結束，**等你下一個 prompt** | `session_start`、`turn_end`、`turn_error`、`interrupted`；working 時收到 `idle_hint` |
| `completed` | session 結束且沒有未完成事項 | `session_end` 且 `!half_done` |
| `stale` | working 或 needs_input 太久沒事件，可能被中斷或程序死了 | 衍生，不是事件 |

💡 跟初版的差異：「你手動標記完成」移到**任務**層級（`agentboard done`），session 本身不再有手動完成。

### 5.3 衍生規則（🧪 `session.rs`）

```rust
pub fn effective_state(s: &Session, now_ms: u64, cfg: &StateConfig, probe: &dyn Fn(&str) -> bool) -> SessionState {
    if s.ended {
        return if half_done(s) { Idle } else { Completed };
    }
    let quiet = now_ms - s.last_event_ms;
    match s.raw_state {
        // Claude 按 Esc 沒有 Stop：90 秒沒事件就看 transcript 尾端
        Working if s.agent == Claude && quiet >= cfg.transcript_check_after_ms => {
            if probe(transcript_path) { Idle } else if quiet > cfg.stale_after_ms { Stale } else { Working }
        }
        Working | NeedsInput if quiet > cfg.stale_after_ms => Stale,   // 預設 10 分鐘
        other => other,
    }
}

/// 「做到一半」：有下一步（但不是 NEXT: done）、最後一句是問句、或在 working／needs_input 時結束
pub fn half_done(s: &Session) -> bool { … }
```

- 💡 **10 分鐘的 stale 門檻**：Pitwall 的原始碼用 10 分鐘（✅ 見 `BoardRules.swift`），我沿用，可以調。
- ✅ **Claude 的盲點**：使用者按 Esc 中斷時不會觸發 `Stop`。補救（💡，借自 Pitwall）：working 超過 90 秒沒事件時，讀 `transcript_path` 尾端 64KB，最後一則 user／assistant 訊息如果是 `[Request interrupted by user…]` 就轉 `idle`（✅ 字串取自 Pitwall `ClaudeTranscript.swift`）。這是**唯一需要解析 transcript 的地方**，壞了只是退回 stale。🧪 用合成 transcript 測過；⚠️ 真實 transcript 格式沒驗證。
- 🧪 **事件依 `ts_ms` 排序後再 fold**（同時間保持檔案順序），因為 async hook 的寫入順序可能和發生順序不同。
- 💡 **idle 時收到 `tool_done` 不改狀態。** 晚到的 async `PostToolUse` 不會把已結束的回合拉回 working。代價：如果別的 Stop hook 讓回合繼續，看板會短暫顯示 idle，直到下一個事件。
- 💡 **needs_input 也會變 stale**（沿用初版）。理由：在權限對話框按 Esc 可能沒有任何事件，不轉 stale 會永遠卡在「等你」。代價：你離開 10 分鐘以上，真的在等你的 session 也會變成「沒動靜」。這點想聽你的意見（§13）。
- **離開 `needs_input` 的方式**：下一個 `tool_done`、`prompt`、`turn_end`、`turn_error`、`interrupted`。
- `NEXT:` 解析：最後一個 `NEXT:`／`Next:`／`下一步：` 行，容許 Markdown 粗體與清單符號（🧪）。

### 5.4 任務層（新，🧪 `task.rs`）

**任務**是看板的主角。一個任務底下可以有多個 session（Claude、Codex 混合），也可以沒有。

| 欄位 | 說明 |
|---|---|
| `id` | `AB-1`、`AB-2`…（在鎖內取號，🧪 8 個並行建立不撞號）。💡 之後對應 Jira／Gitea 時另存外部 key，不改這個 id |
| `title` | 任務標題 |
| `status` | `open` → `blocked` ⇄ `open` → `done`（`reopen` 回 `open`） |
| `bindings[]` | 綁定的 `(repo, branch)`，見 §5.5 |
| `activity[]` | claim／note／block／unblock／done／reopen 的時間軸，含是哪個 session 寫的 |

**儲存：`tasks.jsonl`，append-only。** 每行一個操作：

```json
{"v":1,"ts_ms":1796289676163,"op":"claim","task":"AB-1","session":"claude:7f3a…","by":"agent",
 "repo_id":"/Users/benny/src/app/.git","worktree":"/Users/benny/src/app-login","branch":"feature/login"}
```

`op` 有 `create` `claim` `release` `note` `block` `unblock` `done` `reopen`。重播即得任務與 claim 對照表，跟 `events.jsonl` 同一套思路。

- 💡 **為什麼不用 JSON 檔或 SQLite：** append-only 不會寫壞舊資料、多個 agent 同時寫只要一個短暫的檔案鎖、容易除錯（`tail -f`）、測試可以直接構造。量大了再加 SQLite 快照（§7.1）。
- 寫入一律在 `tasks.lock` 內（用 `O_EXCL` 建檔當鎖，標準庫即可；超過 10 秒的鎖視為殘留並清掉）。
- 重複建立同一個 id 以第一個為準；引用不存在任務的操作被忽略；壞行跳過並計數（🧪）。

### 5.5 session → 任務 指派規則（🧪 `board.rs`）

優先順序：

1. **明確 claim。** 這個 session 最後一次 `claim` 的任務。`claim` 另一個任務就覆蓋；`release` 取消。即使 session 在別的任務綁定的 branch 上，claim 仍然優先（🧪 有測）。
2. **git branch／worktree。** session 的 cwd 解析出 `(repo, branch)`，符合某個**未完成**任務的綁定就歸過去（同一組綁到多個任務時取最近綁定的）。
   - `repo` 用 `git rev-parse --git-common-dir` 的絕對路徑，所以同一個 repo 的所有 worktree 是同一個 repo；`branch` 用 `git symbolic-ref --short HEAD`（還沒有 commit 的分支也能用，detached HEAD 視為沒有 branch）。
   - **綁定怎麼來：** session 在非預設分支上 `claim` 時自動把那個 `(repo, branch)` 綁到任務；或你在 branch 上 `agentboard new --here`。
   - 💡 **預設分支（只有 main，Benny 確認）不綁定**，否則所有在 main 上的 session 都會被併進同一個任務。
   - 💡 任務 `done` 之後綁定失效，同 branch 的新 session 回到未指派（已 claim 的 session 仍掛在完成的任務下當歷史）。
   - ⚠️ branch 是**看板計算當下**的 branch，不是 session 當時的 branch。session 中途切 branch 會跟著移動。
3. **未指派。** 其他都歸這裡。

### 5.6 通知與未指派清單（🧪）

- **只有這兩種情況會通知**（`BoardSnapshot::notifications()`）：
  1. 屬於**未完成任務**的 session 進入 `needs_input`。
  2. 任務被 agent `block`。
- **未指派的 session 永遠不通知**，即使它在 needs_input（🧪 有測）。完成任務底下的 session 也不通知。
- `new_notifications(prev, next)` 只回傳新出現的通知，同一個狀態重算不會重複（🧪）；通知 id（`needs-input:<session>`、`task-blocked:<task>`）就是 `UNUserNotificationCenter` 的 identifier，方便合併。
- 未指派清單在 CLI 與 UI 都**預設收合**，只顯示「未指派：N 個 session」；`agentboard list --all` 或 UI 點開才展開。

---
## 6. Intent／Next step 欄位（Pitwall 沒有的部分）

每個 session 有三個衍生欄位；任務另外有 agent 寫的註記（§5.4 `activity`）。

| 欄位 | 來源，優先順序由高到低 |
|---|---|
| `title` | Claude `SessionStart` 的 `session_title`（✅ 欄位）→ 第一個 `prompt` 的前 80 字 → cwd 資料夾名（🧪） |
| `intent`（我在做什麼） | 第一個 `prompt` 的前 200 字（🧪）；💡 M3 再加手動覆寫 |
| `next_step`（下一步） | 最後一個 `Stop` 訊息裡的 `NEXT:` 行（🧪）→ 空；💡 M3 再加手動覆寫 |

**1) 任務註記（新）。** agent 用 `agentboard note "<文字>"` 把「目前進度、發現、下一步」寫在任務上，比 session 欄位更持久（session 會換，任務不會）。💡 初版的 `annotations.json`（手動編輯 intent／next）延後到 M3，屆時也改成寫進 `tasks.jsonl` 的新 op，不另開檔案。

**2) `NEXT:` 與 CLI 慣例。** 在 `~/.claude/CLAUDE.md` 和 `~/.codex/AGENTS.md` 加（💡 草稿，你決定要不要放）：

```markdown
## AgentBoard
- 開始做一件事之前：`agentboard whoami`；沒有任務就 `agentboard claim <任務 id>`，
  或 `agentboard claim --new "一句話標題"`。
- 有重要發現或換方向：`agentboard note "<一句話>"`。
- 卡住需要人：`agentboard block "<需要什麼>"`，然後停下來問。
- 任務真的完成：`agentboard done`。
- 每次回合結束前，最後一行固定寫：NEXT: <一句話，下一步要做什麼；全部做完就寫 NEXT: done>
```

- 核心抓 `last_message` 裡最後一個 `NEXT:`／`下一步：` 行。
- ✅ `Stop` 事件的 `last_assistant_message`（Claude、Codex 都有）就是為這種用途設計的，不用解析 transcript。
- 🧪 `NEXT: done` 讓 session 不算「做到一半」。

**3) 自動摘要（選配，M4，預設關）。** `Stop` 後用背景程序呼叫一次小模型，產生兩句「在做什麼、下一步」。

- 💡 用 `AGENTBOARD_INTERNAL=1` 防遞迴（見 §4.1，🧪 shim 端已實作）。
- 💡 限制：每個 session 最多每 N 分鐘一次，且只在 `NEXT:` 缺席時執行。
- ⚠️ 我沒查 `claude -p` 或 `codex exec` 的確切參數與計費，動工前要查。
- 💡 隱私：摘要會把對話內容送給模型，要明確 opt-in。

---
## 7. Rust 核心結構

### 7.1 儲存選擇

💡 **MVP：`events.jsonl` + `tasks.jsonl` 兩個 append-only log 當唯一真相來源，每次重播。** 🧪 目前 CLI 每次執行都整檔重播（幾萬行應在毫秒級，⚠️ 沒用大檔量過）。

- 之後如果重播變慢，再加 SQLite（`rusqlite`，bundled），存快照與已讀 offset。
- log 太大時輪替：超過 10MB 就改名成 `events.1.jsonl`。🧪 讀取端已經會先讀 `events.1.jsonl` 再讀 `events.jsonl`；⚠️ **輪替本身還沒實作**（多個 shim 同時改名有競態，💡 打算交給 app 在啟動時做，而不是 shim）。

### 7.2 Workspace 佈局（🧪 已建立：`/workspace/agent-board/`）

```
agent-board/
├── Cargo.toml                     # workspace；release 縮小設定
├── README.md                      # 建置、測試、CLI 範例（繁中）
├── m0/                            # M0 kit：shell shim + 你在 Mac 上照做的清單
└── crates/
    ├── agentboard-core/           # 核心庫（無 UI；只依賴 serde、serde_json）
    │   ├── src/
    │   │   ├── schema.rs          # Event v1、Kind、normalize()、截斷
    │   │   ├── reader.rs          # 整檔讀取、Tailer（offset、殘行、截斷重讀、壞行計數）
    │   │   ├── session.rs         # Session fold、effective_state、half_done、NEXT:、transcript 中斷偵測
    │   │   ├── task.rs            # TaskOp、fold_tasks、TaskStore（鎖 + append）
    │   │   ├── board.rs           # build_board：指派、未指派、通知
    │   │   ├── resolve.rs         # CLI 的「我是哪個 session」
    │   │   ├── git.rs             # GitResolver（真的 git／測試用對照表）
    │   │   ├── paths.rs           # AGENTBOARD_HOME、macOS／XDG 預設
    │   │   ├── error.rs           # BoardError（只有字串欄位）
    │   │   └── lib.rs             # AgentBoard 入口（之後對應 UniFFI Object）
    │   └── tests/                 # state_machine.rs + fixtures/*.jsonl（合成）
    ├── agentboard-hook/           # shim（bin：agentboard-hook）+ 黑箱測試
    └── agentboard-cli/            # CLI（bin：agentboard）+ 端到端測試（真的 git worktree）
```

- 💡 還沒有 `uniffi-bindgen/`、`swift/`、`Makefile`（M2 再加）。核心 crate-type 目前只有 `lib`，M2 再開 `staticlib`、`cdylib`。
- 💡 git 解析放在核心（CLI 與 app 都用），不在 shim（shim 要快）。

### 7.3 關鍵型別（🧪 實作，為 UniFFI 預留）

- 對外型別都是**純資料**：`String`、`u64`、`bool`、`Option`、`Vec`、無資料 enum。**沒有 lifetime、沒有 `&mut self` 的公開方法**，之後只要補 `#[derive(uniffi::Record)]`／`uniffi::Enum`。
- 主要 record：`SessionView`（key、agent、cwd、repo、worktree、branch、state、half_done、title、intent、next_step、blocked_reason、resume_command、task_id、assignment、notifiable…）、`TaskView`（id、title、status、rollup、bindings、activity、sessions）、`BoardSnapshot`（tasks、unassigned、壞行數）、`BoardNotification`（刻意不叫 `Notification`，避免跟 Swift Foundation 撞名）。
- 主要入口 `AgentBoard`：`open(dir)`、`snapshot(now)`、`create_task`、`claim`、`release`、`task_op`。全部 `&self`。
- 錯誤 `BoardError`：`Io`／`NotFound`／`Invalid`／`Ambiguous`，只帶字串，好對應成 UniFFI error。
- ⚠️ `GitResolver` 是 trait，`CommandGitResolver` 內部用 `RefCell` 快取，**不是 `Sync`**；M2 要給 UniFFI 用時改成 `Mutex`。

### 7.4 檔案監看

- 🧪 **M1 只有輪詢式 `Tailer`**：記 offset、最後一行沒換行先暫存、檔案變短就從頭讀、壞行計數不 panic。
- ⚠️ **FSEvents／`notify` 還沒接**，留到 M2 的 app（Linux box 無法驗證 FSEvents）。設計不變：監看目錄（不是單一檔案）、事件來了就從 offset 讀到 EOF、另加每 2 秒輪詢保險、每 20 秒重算 stale（Pitwall 做法，✅）。`notify` 版本與 API 動工前看 docs.rs（⚠️）。

### 7.5 對格式變動的容錯

- 有 `v` 版本號；高於已知版本的事件仍處理已知欄位（🧪）。
- 所有欄位 `serde(default)`（🧪）。
- 缺 `session_id` 或事件名、不是物件、壞 JSON 的行都算壞行，跳過並計數（🧪 CLI `list` 會顯示壞行數）。
- 💡 `agentboard doctor` 子命令（還沒做）：檢查兩個 agent 的設定檔有沒有裝 hook、shim 路徑存不存在、log 最近有沒有寫入。

### 7.6 CLI 契約（新，🧪 `agentboard-cli`）

給 agent 用的指令要**短、可預期、能 `--json`**。

| 指令 | 誰用 | 作用 |
|---|---|---|
| `agentboard list [--all]` | 人／agent | 任務與底下的 session；未指派收合；`--all` 加上已完成與未指派明細 |
| `agentboard show <任務>` | 人／agent | 任務詳情、session 的 resume 指令、活動紀錄 |
| `agentboard new <標題> [--here]` | 人 | 開任務；`--here` 綁目前的 git branch（預設分支不綁） |
| `agentboard claim <任務>` | agent | 目前 session 認領任務；不存在就報錯（**不會偷偷建立**） |
| `agentboard claim --new <標題>` | agent | 開新任務並認領 |
| `agentboard release` | agent | 取消認領 |
| `agentboard note <文字>` | agent | 在目前任務加註記 |
| `agentboard block <理由>` | agent | 任務標成卡住（會通知） |
| `agentboard unblock` | agent／人 | 解除卡住 |
| `agentboard done` | agent／人 | 任務完成 |
| `agentboard reopen <任務>` | 人 | 重新打開 |
| `agentboard whoami` | agent | 顯示解析到的 session、怎麼判斷的、目前任務 |

- 共通選項：`--json`、`--session <agent:id>`、`--task <任務>`（note／block／unblock／done 直接指定任務，人從終端機用）。
- **「目前任務」** = 目前 session 被指派到的任務（claim 或 branch 都算）。沒有就報錯並提示先 claim。
- **session 怎麼判斷**（`resolve.rs`）：
  1. `--session`（完整鍵、session id 或唯一前綴）。
  2. 環境變數 `AGENTBOARD_SESSION`（Claude 由 shim 經 `CLAUDE_ENV_FILE` 設定，⚠️ 沒實測）。
  3. cwd：同一個 git worktree（不是 git 就同目錄或子目錄）裡還沒結束的 session。優先 working／needs_input，因為正在執行 CLI 的 agent 一定在 working。剛好一個就用它；多個就報錯並列出候選（🧪）。
- 💡 **Codex 只能靠第 3 步**，同一個 worktree 同時開兩個 Codex 時要 `--session`。這是目前最弱的一環（§13 問題 2）。
- 輸出：成功 exit 0；錯誤 exit 1（`--json` 時 stdout 是 `{"ok":false,"error":"…"}`）；用法錯誤 exit 2。人看的文字是繁中。
- `--json` 的欄位名就是核心 record 的欄位名（snake_case），之後 UI 與 CLI 看到的是同一份資料。

---
## 8. UniFFI 介面（M2，尚未加入程式碼）

### 8.1 選擇

| 方案 | 優點 | 缺點 |
|---|---|---|
| **A. 全部回傳 JSON 字串**（TokenBar 的做法，來源：[hackmd 文章](https://hackmd.io/@Nyanako0129/tokenbar-rust-swift-ffi-en)；他測到最大約 90KB JSON 來回約 1.6ms） | 最簡單，不用管型別，不怕 schema 對不上 | Swift 端要手寫 `Codable`，型別不安全 |
| **B. 型別化 record + enum（推薦）** | UniFFI 自動產生 Swift struct／enum，少寫一堆膠水 | 要學 UniFFI 的型別規則（沒有 `&mut self`，物件要 `Send + Sync`，✅ 官方文件） |

💡 **推薦 B，但卡關時退到 A。** 兩者可以同時存在：`snapshot()` 回 typed records，`snapshot_json()` 當除錯用。🧪 A 方案的 JSON 其實已經有了：就是 `agentboard list --json` 的輸出（同一批 serde 型別）。

### 8.2 Rust 端（proc-macro，✅ API 取自 UniFFI 官方文件；⚠️ 細節以 0.33 為準）

M1 的型別已照這個形狀寫好（§7.3），M2 只要補 derive 與一層薄包裝：

```rust
// crates/agentboard-core/src/ffi.rs（M2）
uniffi::setup_scaffolding!();

// SessionState、TaskStatus、TaskRollup、Assignment、NotificationKind → #[derive(uniffi::Enum)]
// SessionView、TaskView、Binding、TaskNote、BoardSnapshot、BoardNotification → #[derive(uniffi::Record)]

/// Swift 端實作這個 protocol，Rust 在背景執行緒呼叫它
#[uniffi::export(with_foreign)]       // ✅ 官方：讓 trait 可由外語言實作
pub trait BoardObserver: Send + Sync {
    fn on_change(&self, snapshot: BoardSnapshot);
    fn on_notification(&self, n: BoardNotification);   // 只在「新出現」時呼叫一次；未指派的 session 永遠不會
}

#[derive(uniffi::Object)]
pub struct Board { inner: std::sync::Mutex<agentboard_core::AgentBoard> }

#[uniffi::export]
impl Board {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> std::sync::Arc<Self> { /* AgentBoard::open */ }

    pub fn start(&self, observer: std::sync::Arc<dyn BoardObserver>) { /* tailer + notify + 20 秒 tick */ }
    pub fn snapshot(&self) -> BoardSnapshot { /* ... */ }
    pub fn snapshot_json(&self) -> String { /* 除錯用 */ }

    pub fn create_task(&self, title: String) -> Result<String, BoardError> { /* ... */ }
    pub fn set_task_status(&self, task_id: String, op: TaskOpKind) -> Result<(), BoardError> { /* done / reopen / unblock */ }
    pub fn add_note(&self, task_id: String, text: String) -> Result<(), BoardError> { /* ... */ }
    pub fn assign_session(&self, session_key: String, task_id: Option<String>) -> Result<(), BoardError> { /* claim / release */ }
}
```

- 注意：所有方法都是 `&self`（✅ UniFFI 不允許 `&mut self`），內部用 `Mutex`／`RwLock`。
- callback 是從 Rust 的背景執行緒呼叫，Swift 端要自己切回主執行緒（下面）。
- 💡 `assign_session` 讓你在 UI 把未指派的 session 拖進任務（寫一筆 `claim`，`by:"user"`）。

### 8.3 Swift 端草稿

```swift
import AgentBoardCore          // UniFFI 產生的 Swift 檔 + XCFramework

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

// Rust 背景執行緒會呼叫這個類別的方法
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

- ⚠️ UniFFI 產生的 Swift 參數標籤與命名（`onChange(snapshot:)`、`setTaskStatus(taskId:op:)`）是我依慣例推的，以實際產出為準。

---
## 9. SwiftUI 外殼與建置（M2–M3）

### 9.1 介面

**選單列彈窗**（`MenuBarExtra` + `.menuBarExtraStyle(.window)`）：

1. 標題列：「⏳ 2 等你 · ⛔ 1 卡住 · ▶ 3 進行中」（只算有任務的 session）。
2. **等你**：rollup 是 `needs_you` 或 `blocked` 的任務，顯示 `blocked_reason`，按鈕有「複製 resume 指令」、「開視窗」。
3. **做到一半**：有 `half_done` session 或 agent 註記的未完成任務，顯示最後一則註記與 `next_step`。
4. **進行中**：簡短列表。
5. **未指派（收合）**：「未指派：N 個 session」，點開才列出；可以拖進任務（寫一筆 claim）。**不發通知。**
6. 底部：「開啟看板」「新任務」「設定」「結束」。

**主視窗看板**：一張卡片 = 一個**任務**。欄位建議 `等你` / `卡住` / `進行中` / `等下一步` / `完成`（對應 `TaskRollup`）。卡片展開看到底下的 session（Claude、Codex 混合）、活動時間軸、resume 指令。右側欄是收合的未指派清單。

**通知**：`UNUserNotificationCenter`。

- 請求授權：`requestAuthorization(options: [.alert, .sound])`。
- 只在 `on_notification` 時發（§5.6：有任務的 session 進入 needs_input，或任務被 block）。用 `identifier = BoardNotification.id` 合併重複通知。
- 點通知：開視窗並選到該任務（需要 `UNUserNotificationCenterDelegate`）。
- ⚠️ **必須從簽名的 `.app` 執行**。搜尋到的資料說 ad-hoc 簽名（`codesign --force --deep --sign - AgentBoard.app`）就夠，直接跑裸二進位會失敗或崩潰。我沒實測。Pitwall 也是 ad-hoc 簽名的 `.app`（✅ README）。

**常駐**：`Info.plist` 設 `LSUIElement = true`（不顯示 Dock 圖示，💡 這是標準做法，⚠️ 未重新查證）。開視窗時用 `NSApp.setActivationPolicy(.regular)`，關閉後切回 `.accessory`。

### 9.2 建置流程

```
Rust:  cargo build --release --target aarch64-apple-darwin -p agentboard-core
       cargo build --release --target x86_64-apple-darwin  -p agentboard-core
       lipo -create  兩個 libagentboard_core.a  →  universal
UniFFI: cargo run -p uniffi-bindgen generate \
          --library target/aarch64-apple-darwin/release/libagentboard_core.dylib \
          --language swift --out-dir swift/Generated          # ✅ library mode 指令形式取自官方文件
XCFramework: xcodebuild -create-xcframework -library universal.a -headers swift/Generated/include \
          -output swift/AgentBoardCoreFFI.xcframework
SwiftPM: 本地 package，binaryTarget 指向上面的 xcframework + UniFFI 產生的 .swift
App:   swift build -c release  →  Scripts/bundle-app.sh（放進 .app、Info.plist、ad-hoc codesign）
```

- ✅ 這個流程跟 [vergissmeinnicht](https://github.com/hnsstrk/vergissmeinnicht) 的 `scripts/build-macos.sh` 與 [UniFFISwiftFramework](https://github.com/apardee/UniFFISwiftFramework) 範本一致。
- ✅ Pitwall 證明「純 SwiftPM、不用 Xcode 專案、腳本打包成 `.app`」可行（`Scripts/build-app.sh`）。
- 💡 要用 `cdylib` 才能給 bindgen 讀 metadata，`staticlib` 才能連進 app，所以 crate-type 兩個都開。
- ⚠️ `xcodebuild -create-xcframework` 需要完整 Xcode，只裝 Command Line Tools 可能不夠。省事做法：開發期跳過 xcframework，直接用 SwiftPM 的 system library target 加 UniFFI 產生的 modulemap 連 `.a`。
- 💡 縮小 `target/` 的設定（你在意硬碟）：`~/.cargo/config.toml` 設 `[profile.dev.package."*"] debug = false` 與 `[profile.dev] split-debuginfo = "unpacked"`（✅ 來自 Samet Demir 實測文章）。

**Makefile 目標：** `make hook`（建 shim 並複製到 `~/.agentboard/bin/`）、`make core`、`make bindings`、`make xcframework`、`make app`、`make run`、`make test`、`make doctor`。

### 9.3 最低 macOS 版本

💡 **建議 macOS 14（Sonoma）。** `MenuBarExtra` 需要 macOS 13，`@Observable` 巨集需要 macOS 14（⚠️ 這是我的記憶，沒在這次重新查證）。Pitwall 要求 macOS 26（✅ `Package.swift`），本設計不需要那麼新。**先確認你現在用的 macOS 版本。**

---

## 10. 里程碑（2026-12-03 修訂）

| 里程碑 | 內容 | 狀態 |
|---|---|---|
| **M0 驗證 hooks** | 用 shell shim（`/workspace/agent-board/m0/`）在你的 Mac 上裝進 Claude Code 與 Codex，跑幾個真實 session，照 README 的清單確認事件順序與欄位，特別是 `PermissionRequest` 時機、Codex 信任流程、`SessionEnd` 預算、中斷行為、`CLAUDE_ENV_FILE`、agent shell 裡有沒有 session 變數 | kit 已備好（🧪 shim 在 box 上用假資料測過）；**等你在 Mac 上跑**，約 1–2 小時 |
| **M1 shim + 核心 + 任務 + CLI** | Rust shim、schema／reader／fold、任務層、指派、通知規則、CLI（list／show／new／claim／note／block／unblock／done／reopen／whoami／release，`--json`）、合成 fixture 測試 | **第一刀已在 box 完成**（🧪 47 個測試、clippy 乾淨）。剩：依 M0 結果修正、macOS 上建置與試用、`doctor`、log 輪替 |
| **M2 選單列 + 通知** | UniFFI、`notify`／FSEvents 監看、SwiftUI `MenuBarExtra`、`on_notification`、ad-hoc 簽名的 `.app` | 未開始；💡 1–2 個週末（Swift 是最大不確定性） |
| **M3 主視窗** | 任務看板視窗、拖曳指派、手動編輯 intent／next step、設定頁健康狀態 | 未開始；1–2 週（晚上） |
| **M4 擴充** | 選配自動摘要、`doctor`、Backlog.md 讀取（如果還需要） | 未開始 |
| **M5 Jira／Gitea 唯讀對應** | 任務多一個外部 key（例如 `PROJ-123`、`gitea:org/repo#45`）；定期唯讀拉標題、狀態、負責人顯示在卡片上；**不寫回**；branch 名含 issue key 時自動建議對應 | 未開始；⚠️ 兩邊的 API、認證、公司網路限制都還沒查 |

💡 第一個週末建議：週六上午跑 M0；下午在 Mac 上 `cargo build --release`、把 shim 換成 Rust 版、用 CLI 自己走一遍；週日開始 M2。

---

## 11. 風險

| 風險 | 說明 | 緩解 |
|---|---|---|
| **hooks 阻塞 agent** | 同步 hook 卡住會拖慢 agent。✅ Claude 對 async 的 hook 不強制 timeout | shim 自帶 800ms watchdog、永遠 exit 0、盡量用 `async:true`、`SessionEnd` 設 `timeout:2` |
| **hook 輸出格式不合被擋** | ✅ Codex `Stop`／`Interrupt` 要求 stdout 是 JSON | 🧪 shim 一啟動就印 `{}`；先在 M0 實測 |
| **hook 格式或欄位改變** | 各家文件都標示欄位會演進；✅ Codex 說 transcript 格式「不是穩定介面」 | 欄位全 Option、有 `v` 版本、壞行跳過、`doctor` 檢查；核心不依賴 transcript（只有中斷偵測例外） |
| **Codex 信任機制** | ✅ 非託管 hook 要審核，定義改了要重新信任 | hook 定義字串固定，只更新二進位；README 寫清楚步驟 |
| **Claude 中斷沒有事件** | ✅ 按 Esc 不觸發 `Stop` | stale 規則 + 讀 transcript 尾端的備援 |
| **Gatekeeper／通知** | 沒簽名的 app 被擋；`UNUserNotificationCenter` 需要正式的 `.app` bundle | 自用：ad-hoc 簽名，第一次手動允許；要散佈才需要 Apple Developer 帳號與 notarization（⚠️ 費用與流程沒查） |
| **隱私** | log 含 prompt 片段、路徑、agent 註記 | 🧪 只存截斷內容、不存 `tool_input`、檔案權限 `0600`、`AGENTBOARD_NO_TEXT=1` 可關閉；不上傳任何東西 |
| **自動摘要遞迴與費用** | 摘要程序本身觸發 hook | `AGENTBOARD_INTERNAL=1`、opt-in、頻率限制 |
| **學習曲線** | Swift 與 UniFFI 都沒經驗 | 先 JSON 方案、SwiftUI 骨架請 AI 產、以 Pitwall 的 `PitwallCore`／`Pitwall` 分層當範本 |
| **log 無限成長** | append-only | 10MB 輪替、保留 30 天、啟動只重播 7 天（⚠️ 都還沒實作）|
| **agent 不照規矩用 CLI** | 新方向靠 agent 自己 claim／note／block | branch 綁定當後備；未指派清單收合但看得到；`CLAUDE.md`／`AGENTS.md` 寫清楚（§6） |
| **CLI 認錯 session** | Codex 沒有已知的 session 環境變數（⚠️） | cwd 只在唯一時才採用，否則報錯要求 `--session`（🧪）；M0 查 agent shell 的環境 |
| **branch 指派錯誤** | session 中途切 branch、多個任務綁同一 branch | 預設分支不綁、claim 優先、取最近綁定（🧪）；UI 可手動改 |

---

## 12. 來源（2026-12-02 讀過的；Cursor／Grok 只供附錄 A）

- Claude Code hooks：https://code.claude.com/docs/en/hooks
- Codex hooks：https://learn.chatgpt.com/docs/hooks
- Grok Build hooks（TUI）：https://docs.grok.com/build/features/hooks
- Cursor／Agents Window hooks：<https://cursor.com/docs/hooks>（現在內容在 Grok Build 文件站）
- UniFFI：[proc-macro](https://mozilla.github.io/uniffi-rs/latest/proc_macro/index.html)、[interfaces 與 `with_foreign`](https://mozilla.github.io/uniffi-rs/latest/types/interfaces.html)、[library mode 產生綁定](https://mozilla.github.io/uniffi-rs/latest/tutorial/foreign_language_bindings.html)
- Pitwall（狀態規則、唯讀、`.app` 打包）：https://github.com/afadil/pitwall
- Rust 核心 + Swift 外殼實例：[TokenBar 文章](https://hackmd.io/@Nyanako0129/tokenbar-rust-swift-ffi-en)、[vergissmeinnicht](https://github.com/hnsstrk/vergissmeinnicht)、[UniFFISwiftFramework](https://github.com/apardee/UniFFISwiftFramework)
- 縮小成品／減少 `target/`：[Tauri App Size](https://v2.tauri.app/concept/size/)、[Samet Demir](https://sametdemir.com/programming/taming-rust-target-directory/)

原始抓取的文件副本在 `research/`（`claude-hooks.md`、`codex-hooks.txt`、`cursor-hooks.md`），方便對照。

2026-12-03 另外重讀了 `research/codex-hooks.txt`（async、信任、subagent session id、Interrupt）與 `research/claude-hooks.md`（`CLAUDE_ENV_FILE`、SessionEnd 預算），以及 Pitwall 的 `ClaudeTranscript.swift`（中斷字串）。

---

## 13. 需要你決定的問題

1. **needs_input 要不要變 stale？** 目前 10 分鐘沒事件就變「沒動靜」（防 Esc 後永遠卡住），代價是你離開久了，真的在等你的也會降級。
2. **Codex 的 session 辨識。** 同一個 worktree 同時開兩個 Codex 時 CLI 要 `--session`。可以接受嗎？還是規定一個 worktree 一個 agent？（M0 會查有沒有可用的環境變數）
3. **`claim` 不存在的 key 要不要自動建任務？** 目前報錯，要 `claim --new`。等 Jira／Gitea 對應後，`claim PROJ-123` 自動建可能比較順。
4. **預設分支清單**（main、master、develop、dev、trunk）對你們公司對嗎？
5. **你的 macOS 版本**（決定最低支援版本，§9.3）。
6. **你們也用 Claude／Codex 的桌面 app 或 IDE 外掛嗎？** 那邊 hooks 會不會觸發要另外驗證。
7. **Jira／Gitea**：是公司內部架設嗎？有沒有 API token 的限制？（M5 才需要）

---

## 附錄 A：已移出範圍（Cursor、Grok Build）

公司只用 Claude Code 與 Codex，以下是 2026-12-02 查證的結果，留著備查，不在任何里程碑內：

- **Cursor／Agents Window**（✅ 文件）：`~/.cursor/hooks.json`（`"version": 1`），camelCase 事件（`sessionStart` `beforeSubmitPrompt` `postToolUse` `stop` `sessionEnd`）；session 欄位是 `conversation_id`；`stop` 有 `status`（completed、aborted、error）；**格式錯誤的回應會擋住權限類動作**（要輸出 `{"continue":true}`）。⚠️ 沒找到「等待權限」事件，needs_input 無法可靠偵測。
- **Grok Build TUI**（✅ 文件）：`~/.grok/hooks/*.json`，PascalCase，欄位 `sessionId` `hookEventName` `workspaceRoot`；預設 timeout 5 秒；每個 hook 程序有 `GROK_HOOK_EVENT` 環境變數。**也會讀 `.claude/settings.json`**，⚠️ 沒確認讀不讀使用者層級檔（若讀，Claude 的 hook 可能讓 Grok 事件混進 log；🧪 目前 shim 只接受 `--agent claude|codex`，其他標成 `unknown`）。
