<div align="center">

<img src="swift/Resources/AppIcon.png" alt="Kanban app icon" width="112">

# Kanban

A task board your coding agents keep up to date.

[![Latest release](https://img.shields.io/github/v/release/benny123tw/kanban?label=release)](https://github.com/benny123tw/kanban/releases/latest)
[![macOS 26](https://img.shields.io/badge/macOS-26-black?logo=apple)](docs/install.md)
[![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

**English** | [繁體中文](README.zh-TW.md) | [简体中文](README.zh-CN.md)

</div>

![The Kanban board in dark mode. Tasks that need an answer are listed at the top with their reasons. Below them are the columns Needs you, Blocked, Working, Waiting for next, and Done, and each card shows its Claude Code and Codex sessions.](docs/assets/board.png)

Kanban is a macOS app and a command-line tool, `kan`, for people who run several Claude Code and Codex sessions at once. Each task keeps its notes, sessions, and next step, so you can pick up work that another session left.

## Why Kanban

- **Agents update the board.** They run `kan` to claim a task, leave a note, report a blocker, and mark the task done. Hooks record whether each session is working, idle, or waiting for you.
- **What needs you comes first.** Permission requests and blocked tasks are at the top of the board and in the menu bar, with the reason. **Copy resume** gives you the command that reopens the session.
- **Notifications only for your tasks.** Kanban notifies you when a session on an unfinished task needs your input, or when a task is blocked. Sessions without a task never notify.
- **Plain files on your Mac.** Tasks and session activity are in two append-only logs, `tasks.jsonl` and `events.jsonl`, that you can `tail -f`. Kanban does not upload them.

## Install

You need an Apple silicon Mac with macOS 26.

```sh
brew install --cask benny123tw/tap/kanban
```

Homebrew asks once whether to trust the cask. macOS then blocks the first launch, because Kanban is not notarized. Choose **Done**, then **Open Anyway** in **System Settings › Privacy & Security**. The setup guide in the app installs `kan` and connects the agents you pick.

Kanban checks for updates once a day and installs them when you agree. The [install guide](docs/install.md) has the full steps, the DMG download, the build from source, and how to [upgrade](docs/install.md#upgrade), [roll back](docs/install.md#roll-back), or [uninstall](docs/install.md#uninstall).

## Quick start

1. Put `~/.kanban/bin` on your PATH with the line the setup guide shows. In Codex, trust the new hooks with `/hooks`.
2. Tell your agents to use the board. The setup guide's **Agent workflow** step shows the text it adds for Claude Code or Codex, and adds it once you confirm. Version 0.6.0 does not have this step yet. Until the next version, save [this file](crates/kanban-core/src/instructions/template.md) as `~/.claude/rules/kanban.md` for Claude Code, and add its text to `~/.codex/AGENTS.md` for Codex.
3. Create a task and give its ID to an agent, for example with "Work on KAN-1". The agent runs the other commands itself as it works. Use the ID that `kan new` prints in place of `KAN-1`:

   ```sh
   kan new "Fix login page redirect"                    # you create KAN-1
   kan claim KAN-1                                      # the agent's session works on it
   kan block --task KAN-1 "Need the staging API key"    # you get a notification
   kan done --task KAN-1                                # the agent finished the task
   ```

   Agents track work on the board only when you or the project's instructions ask for it.

After a claim on any branch except `main`, later sessions on that branch join the task without a claim. Run `kan` to see the board in your terminal.

## Learn more

- [Install, upgrade, roll back, and uninstall](docs/install.md), with the data directory and known limits
- [`kan` command reference](docs/cli.md), with how a session finds its task
- [App UI specification](docs/m2-app-ui.md), with every view and shortcut
- [Design](docs/DESIGN.md), with the hooks, session states, permission requests, and notification rules
- [All documents](docs/README.md), with the milestone plans and the project's history

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) covers the code layout, the build, and the tests. Report bugs in [GitHub Issues](https://github.com/benny123tw/kanban/issues).

## License

[MIT](LICENSE)
