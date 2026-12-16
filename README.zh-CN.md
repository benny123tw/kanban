<div align="center">

<img src="swift/Resources/AppIcon.png" alt="Kanban 应用图标" width="112">

# Kanban

由编程 Agent 自己维护的任务看板。

[![最新版本](https://img.shields.io/github/v/release/benny123tw/kanban?label=release)](https://github.com/benny123tw/kanban/releases/latest)
[![macOS 26](https://img.shields.io/badge/macOS-26-black?logo=apple)](docs/install.md)
[![MIT 许可证](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[English](README.md) | [繁體中文](README.zh-TW.md) | **简体中文**

</div>

![深色模式下的 Kanban 看板。顶部列出需要你处理的任务及原因，下方是 Needs you、Blocked、Working、Waiting for next 和 Done 五列，每张卡片都会标出对应的 Claude Code 和 Codex 会话。](docs/assets/board.png)

Kanban 是一款 macOS 应用，自带命令行工具 `kan`，适合同时运行多个 Claude Code 和 Codex 会话的人。每个任务都保存着自己的备注、会话和下一步，上一个会话没做完的工作，换个会话就能接着做。

## 为什么用 Kanban

- **看板由 Agent 更新。** Agent 通过 `kan` 认领任务、添加备注、说明卡在哪里，完成后再标记任务。Hook 负责记录每个会话是在运行、空闲，还是在等你。
- **需要你处理的事排在最前。** 权限请求和受阻的任务会显示在看板顶部和菜单栏里，并附上原因。点击 **Copy resume** 即可复制命令，回到对应的会话。
- **只有任务相关的通知。** 未完成任务的会话需要你输入，或者任务被标记为 Blocked 时，Kanban 才会通知你。没有归入任务的会话从不发送通知。
- **数据就是 Mac 上的纯文本文件。** 任务和会话活动分别保存在 `tasks.jsonl` 和 `events.jsonl` 中，这两个日志只追加、不改写，可以直接用 `tail -f` 查看。Kanban 不会上传它们。

## 安装

需要一台搭载 Apple 芯片、运行 macOS 26 的 Mac。

```sh
brew install --cask benny123tw/tap/kanban
```

Homebrew 会询问一次是否信任这个 cask。由于 Kanban 没有经过 Apple 公证，macOS 会阻止首次启动：先点“完成”（**Done**），再到“系统设置 › 隐私与安全性”里点“仍要打开”（**Open Anyway**）。之后，应用内的设置向导会安装 `kan`，并接入你选择的 Agent。

Kanban 每天自动检查一次更新，经你确认后才会安装。[安装指南](docs/install.md)里有完整步骤、DMG 下载和从源码构建的方法，以及如何[升级](docs/install.md#upgrade)、[回退版本](docs/install.md#roll-back)和[卸载](docs/install.md#uninstall)。`docs/` 下的文档目前只有英文版。

## 快速开始

1. 按设置向导给出的那一行，把 `~/.kanban/bin` 加入 PATH。如果使用 Codex，还需要在 `/hooks` 中信任新的 hook。
2. 让 Agent 使用看板。把下面几行加到 `~/.claude/CLAUDE.md` 和 `~/.codex/AGENTS.md`；也可以使用[完整约定](docs/DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have)，它还会要求 Agent 写明下一步。

   ```markdown
   - Track work with `kan`. Before you start, run `kan whoami`. If it shows no task, run `kan claim <id>` or `kan claim --new "<title>"`.
   - Run `kan note "<finding>"` as you learn things, and `kan block "<reason>"` when you need a human.
   - Run `kan done` when the task is finished.
   ```

3. 新建一个任务并启动 Agent。它在工作过程中会运行这些命令，其中的 `KAN-1` 请换成 `kan new` 输出的编号：

   ```sh
   kan new "Fix login page redirect"        # 你或 Agent 创建 KAN-1
   kan claim KAN-1                          # 当前会话认领任务
   kan note "The redirect is in the auth middleware"
   kan block "Need the staging API key"     # 你会收到通知
   kan done
   ```

在 `main` 以外的分支上认领任务后，后续在该分支上启动的会话会自动归入这个任务，无需再次认领。在终端里运行 `kan`，也可以查看看板。

## 更多文档

- [安装、升级、回退和卸载](docs/install.md)，包括数据目录和已知限制
- [`kan` 命令参考](docs/cli.md)，包括会话如何匹配任务
- [应用界面规范](docs/m2-app-ui.md)，包括每个界面和快捷键
- [设计文档](docs/DESIGN.md)，包括 hook、会话状态、权限请求和通知规则
- [全部文档](docs/README.md)，包括各里程碑的计划和项目历史

## 参与贡献

代码结构、构建和测试方法见 [CONTRIBUTING.md](CONTRIBUTING.md)。反馈问题请前往 [GitHub Issues](https://github.com/benny123tw/kanban/issues)。

## 许可证

[MIT](LICENSE)
