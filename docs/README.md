# kanban documentation

| Document | What it covers |
|---|---|
| [Install, upgrade, and uninstall](install.md) | Homebrew and DMG install, agent setup, source build, upgrade, rollback, uninstall, data directory, and known limits |
| [`kan` command reference](cli.md) | Commands, and how a session and its task are found |
| [Roadmap](roadmap.md) | Proposed M4–M8 scope, from project handoffs and Jira / Gitea integration to delivery tracking, parallel work and optional AI summaries |
| [Design](DESIGN.md) | Product goals, architecture, hook and CLI contracts, and [milestone status](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban) |
| [M2 plan](m2-plan.md) | UniFFI and macOS app implementation, PR sequence, and acceptance criteria |
| [M2 app UI](m2-app-ui.md) | The app’s visual design, data mapping, and interactions, and what moved to M3 |
| [M0 hook validation](m0/README.md) | Claude Code and Codex CLI observations, open checks, and the kit for reruns |
| [M3 plan](m3-plan.md) | Day-to-day edits, health, rotation, and the recorded checks |
| [Release plan](release-plan.md) | The 0.1.0 DMG, development builds, install steps, and the Homebrew cask |

For what Kanban is and how to start, see the [repository README](../README.md). To build and test it, see [CONTRIBUTING.md](../CONTRIBUTING.md).

## Project history

Kanban was first named AgentBoard ([DESIGN §1.2](DESIGN.md#12-the-name-change-agentboard--kanban)). M0 recorded real Claude Code and Codex CLI hook events on macOS with a shell shim. The Rust implementation is tested against synthetic fixtures. See the [M0 results](m0/README.md#results) and the [M2 plan](m2-plan.md). The [milestone table](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban) has the status of every milestone.
