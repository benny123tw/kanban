<div align="center">

<img src="swift/Resources/AppIcon.png" alt="Kanban App 圖示" width="112">

# Kanban

讓 coding agent 自己更新的任務看板。

[![最新版本](https://img.shields.io/github/v/release/benny123tw/kanban?label=release)](https://github.com/benny123tw/kanban/releases/latest)
[![macOS 26](https://img.shields.io/badge/macOS-26-black?logo=apple)](docs/install.md)
[![MIT 授權](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[English](README.md) | **繁體中文** | [简体中文](README.zh-CN.md)

</div>

![深色模式的 Kanban 看板。最上方列出等你處理的任務和原因，下方依序是 Needs you、Blocked、Working、Waiting for next、Done 五欄，每張卡片都標出所屬的 Claude Code 與 Codex 工作階段。](docs/assets/board.png)

Kanban 是一款 macOS App，搭配命令列工具 `kan`，給同時開好幾個 Claude Code 和 Codex 工作階段的人使用。筆記、工作階段和下一步都記在任務上，換一個工作階段也能接著做。

## 為什麼用 Kanban

- **看板由 agent 更新。** Agent 會用 `kan` 認領任務、留筆記、回報卡在哪裡，做完再標記完成。Hook 則記錄每個工作階段正在執行、閒置，還是在等你。
- **需要你處理的排最前面。** 等待授權的請求和卡住的任務會連同原因，列在看板最上方和選單列裡。按 **Copy resume** 就能複製指令，回到那個工作階段。
- **只為你的任務發通知。** 未完成任務的工作階段在等你回應，或任務被標為 Blocked 時，Kanban 才會通知你。沒有歸到任務的工作階段一律不通知。
- **資料就是 Mac 上的純文字檔。** 任務和工作階段的活動記在 `tasks.jsonl` 和 `events.jsonl`，兩個檔案都只會往後附加，可以直接 `tail -f`。Kanban 不會上傳這些資料。

## 安裝

需要搭載 Apple 晶片、執行 macOS 26 的 Mac。

```sh
brew install --cask benny123tw/tap/kanban
```

Homebrew 會問一次要不要信任這個 cask。Kanban 沒有經過 Apple 公證，所以 macOS 會擋下第一次開啟：先按「完成」(**Done**)，再到「系統設定 › 隱私權與安全性」按「強制打開」(**Open Anyway**)。接著 App 裡的設定導覽會安裝 `kan`，並連接你選的 agent。

Kanban 每天會檢查一次更新，你同意後才會安裝。完整步驟、DMG 下載和從原始碼建置的方法都在[安裝指南](docs/install.md)，也包含如何[升級](docs/install.md#upgrade)、[退回舊版](docs/install.md#roll-back)和[解除安裝](docs/install.md#uninstall)。`docs/` 裡的文件目前只有英文版。

## 快速上手

1. 照設定導覽顯示的那一行，把 `~/.kanban/bin` 加進 PATH。使用 Codex 的話，再用 `/hooks` 信任新的 hook。
2. 告訴 agent 要使用看板。把下面幾行加進 `~/.claude/CLAUDE.md` 和 `~/.codex/AGENTS.md`。也可以改用[完整版的說明](docs/DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have)，它還會要求 agent 留下「下一步」。

   ```markdown
   - Track work with `kan`. Before you start, run `kan whoami`. If it shows no task, run `kan claim <id>` or `kan claim --new "<title>"`.
   - Run `kan note "<finding>"` as you learn things, and `kan block "<reason>"` when you need a human.
   - Run `kan done` when the task is finished.
   ```

3. 開一個任務，然後啟動 agent。它工作時會執行這些指令，其中的 `KAN-1` 請換成 `kan new` 顯示的編號：

   ```sh
   kan new "Fix login page redirect"        # 你或 agent 建立 KAN-1
   kan claim KAN-1                          # 由這個工作階段負責
   kan note "The redirect is in the auth middleware"
   kan block "Need the staging API key"     # 你會收到通知
   kan done
   ```

在 `main` 以外的分支認領任務後，之後在同一個分支開的工作階段會自動歸到這個任務，不必再認領。在終端機執行 `kan`，也能看到看板內容。

## 延伸閱讀

- [安裝、升級、退回舊版與解除安裝](docs/install.md)，包含資料目錄和已知限制
- [`kan` 指令參考](docs/cli.md)，包含工作階段如何對應到任務
- [App 介面規格](docs/m2-app-ui.md)，包含每個畫面和快速鍵
- [設計文件](docs/DESIGN.md)，包含 hook、工作階段狀態、授權請求和通知規則
- [所有文件](docs/README.md)，包含各里程碑的計畫和專案沿革

## 參與貢獻

程式碼結構、建置和測試方式請見 [CONTRIBUTING.md](CONTRIBUTING.md)。回報問題請到 [GitHub Issues](https://github.com/benny123tw/kanban/issues)。

## 授權

[MIT](LICENSE)
