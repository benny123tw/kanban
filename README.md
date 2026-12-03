# AgentBoard（M0 + M1 第一刀）

agent 優先的任務看板：追蹤 Claude Code 與 Codex 的 session，掛在任務底下。agent 自己用 `agentboard` CLI 回報（claim、note、block、done），你開任務、看板。設計見 `/workspace/agent-board-design/DESIGN.md`。

> 狀態：只在 Linux box 上用**合成資料**建置與測試過。**沒有在 macOS 上建置過，也沒有接過真的 Claude Code／Codex。** 先跑 `m0/`。

## 內容

| 路徑 | 內容 |
|---|---|
| `crates/agentboard-core` | 核心庫：事件 schema v1、讀檔／tailer、session 狀態機、任務層（`tasks.jsonl`）、指派、通知規則。無 UI，尚未加 UniFFI |
| `crates/agentboard-hook` | hook shim（`agentboard-hook --agent claude|codex`）：先印 `{}`、800ms watchdog、永遠 exit 0、截斷、`AGENTBOARD_INTERNAL` 防遞迴 |
| `crates/agentboard-cli` | `agentboard` CLI |
| `m0/` | M0：shell shim + 在你 Mac 上照做的驗證清單（**請先看 `m0/README.md`**） |

## 建置與測試

需要 Rust 1.85 以上與 `git`。

```sh
cargo build --release          # 產出 target/release/agentboard、agentboard-hook
cargo test                     # 47 個測試（core 30、hook 12、CLI 5）
cargo clippy --all-targets     # 應該沒有警告
```

測試一律用 `AGENTBOARD_HOME` 指到暫存目錄，不會碰真實資料夾，也不會碰 `~/.claude`、`~/.codex`。

## 資料目錄

- `AGENTBOARD_HOME` 有設就用它。
- macOS：`~/Library/Application Support/AgentBoard/`（⚠️ 沒在 macOS 跑過）。
- Linux：`$XDG_DATA_HOME/agentboard/`，沒設就 `~/.local/share/agentboard/`。

裡面有 `events.jsonl`（hook 寫）與 `tasks.jsonl`（CLI 寫），都是 append-only，可以直接 `tail -f`。

## 安裝 hook（等 M0 驗證完再做，你自己來）

```sh
mkdir -p ~/.agentboard/bin
cp target/release/agentboard-hook target/release/agentboard ~/.agentboard/bin/
```

設定片段見 DESIGN §4.4（Claude）與 §4.5（Codex，記得在 `/hooks` 信任）。要讓 agent 找得到 CLI，把 `~/.agentboard/bin` 加進 PATH，並把 DESIGN §6 的規則加到 `CLAUDE.md`／`AGENTS.md`。

## CLI

```
agentboard list [--all]            任務與底下的 session（未指派收合；--all 展開）
agentboard show <任務>             詳情、resume 指令、活動紀錄
agentboard new <標題> [--here]     開任務（--here 綁目前 git branch）
agentboard claim <任務>            目前 session 認領任務
agentboard claim --new <標題>      開新任務並認領
agentboard release                 取消認領
agentboard note <文字>             在目前任務加註記
agentboard block <理由>            任務卡住（會通知）
agentboard unblock / done          解除卡住 / 完成
agentboard reopen <任務>           重新打開
agentboard whoami                  我是哪個 session、哪個任務

共通：--json、--session <agent:id>、--task <任務>
```

「我是哪個 session」的判斷順序：`--session` → `AGENTBOARD_SESSION`（Claude 由 shim 經 `CLAUDE_ENV_FILE` 設定，⚠️ 未實測）→ cwd 所在 git worktree 裡唯一進行中的 session。找不到或不唯一就報錯並列出候選。

指派規則：明確 claim → session 的 (repo, branch) 符合任務綁定（只有 main 不綁）→ 未指派。**未指派的 session 永遠不通知。**

## 範例（在 box 上實際跑的輸出）

用 release 版 shim 餵了幾個合成事件：`feature/login` worktree 裡一個 Claude、一個 Codex，`/tmp` 一個 Claude。

```
$ agentboard new 登入頁 redirect 修正
已建立 AB-1：登入頁 redirect 修正

$ cd ../app-login && agentboard whoami
session：claude:7f3a9c2e-demo（由 cwd 判斷）
任務：（無，未指派）

$ agentboard claim AB-1
claude:7f3a9c2e-demo 已認領 AB-1
（branch feature/login 上之後的 session 會自動歸到 AB-1）

$ agentboard note redirect 在 auth middleware，不是前端
AB-1 已加註記

# （Codex session 在同一個 branch 收到 PermissionRequest）
$ agentboard list
AB-1    ⏳ 等你       登入頁 redirect 修正  · 剛剛
        └ codex  等你     feature/login        幫忙寫 e2e 測試  · 剛剛
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude 進行中    feature/login        修好登入頁的 redirect bug  · 剛剛
▸ 未指派：1 個 session（1 個還開著；--all 展開）

$ agentboard block --session claude:7f3a9c2e-demo 需要 staging 的 API key
AB-1 已標記卡住

$ agentboard list --json     # notifications 只有 task_blocked 與 codex 的 needs_input；/tmp 那個未指派的不在裡面

$ agentboard done --task AB-1
AB-1 已完成
```

## 已知限制

- 檔案監看只有輪詢式 `Tailer`；FSEvents／`notify` 留到 M2。
- log 輪替沒實作（讀取端已支援 `events.1.jsonl`）。
- 還沒有 `doctor`、UniFFI、SwiftUI。
- 真實 hook 行為、Claude transcript 格式、`CLAUDE_ENV_FILE`、Codex 信任流程都要靠 M0 在 Mac 上確認。
