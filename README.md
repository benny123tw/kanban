# kanban (`kan`)

An agent-first task tracker that retains activity and context across Claude Code and Codex work. Agents write through the `kan` CLI (`claim`, `note`, `block`, `done`). The macOS app reads the same logs and shows a board, task detail, a sidebar, a command palette, settings, and notifications. Formerly "AgentBoard".

> M0 recorded real Claude Code and Codex CLI hook events on macOS with a shell shim. The Rust implementation is tested against synthetic fixtures. See the [M0 results](docs/m0/README.md#results) and the [M2 plan](docs/m2-plan.md).

## Contents

| Path | What it is |
|---|---|
| `crates/kanban-core` | Core library: event schema v1, log reader, session state machine, task layer (`tasks.jsonl`), assignment, notification rules |
| `crates/kanban-hook` | Hook shim (`kanban-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `KANBAN_INTERNAL` guard against recursion |
| `crates/kanban-cli` | `kan` CLI |
| `crates/kanban-ffi` | UniFFI adapter for board snapshots and task creation from an unassigned session |
| `crates/uniffi-bindgen` | Build-time Swift binding generator |
| `swift/` | Swift package, fixture tests, and signed macOS app build |
| [`docs/`](docs/README.md) | Product design, milestone plans, and the M0 hook validation kit |

## Build and test

The core, CLI, and hook crates support Rust 1.85. The FFI crate requires Rust 1.91. The Swift binding generator requires Rust 1.88. Use the toolchain pinned in `rust-toolchain.toml` for workspace builds. Tests require `git`.

```sh
cargo build --locked --release -p kanban-cli -p kanban-hook
```

Run the CI checks locally from the workspace root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests always set `KANBAN_HOME` to a temp directory. They never touch real data dirs, `~/.claude`, or `~/.codex`.

### macOS app

Build on Apple silicon with macOS 26, full Xcode, and Swift 6.3 or later. Use the Makefile to generate bindings and select the Rust archive for the Swift build configuration. Direct SwiftPM builds require generated bindings and a matching `KANBAN_RUST_PROFILE` (`debug` or `release`). The manifest defaults to the debug Rust archive.

```sh
make -C swift build test
make -C swift smoke
```

There are two app bundles, both ad-hoc signed:

- `make -C swift app` builds **Kanban Dev** (`swift/.build/Kanban Dev.app`, bundle ID `io.github.benny123tw.kanban.dev`) for development. It keeps its board, tools, and hooks in `~/Library/Application Support/kanban-dev`. It ignores `KANBAN_HOME` and `KANBAN_SETUP_HOME` and refuses a `--data-dir` inside the real data directory. Setup fails rather than write through a link that leads outside that folder. It never posts notifications, so it can run next to the installed app.
- `make -C swift release` builds **Kanban** (`swift/.build/Kanban.app`) with the permanent bundle ID. It uses the real data directory, tools, and hooks.
- `make -C swift dmg` builds Kanban and packages it, without signing it again, as `swift/.build/Kanban-<version>.dmg` with a link to `/Applications`.

The app takes its version from `version` in the workspace `Cargo.toml`, the same one `kan version` prints, and its build number from `KANBAN_BUILD_NUMBER` (default `0`). The smoke check builds both and the DMG, verifies each bundle and the version, and reads test logs through the `--snapshot` command. It also mounts the DMG, checks that it carries the install window layout, and runs the same checks on the app inside it. Building the DMG installs dmgbuild into `swift/.build` the first time, which needs Python 3.11 or later and network access.

`make -C swift run` opens Kanban Dev. Quit any running Kanban Dev before launching it with the sample logs.

```sh
make -C swift run DATA_DIR="$(pwd)/swift/Tests/KanbanBindingsTests/Fixtures"
```

Opening the app, or choosing **Open Board** (⌘O) from its menu bar icon, shows the board window and puts Kanban in the Dock and Cmd-Tab. Closing the window removes those entries and leaves the menu bar item, which shows what needs you. The board, open task detail, and menu bar follow changes to the logs automatically. **Refresh** (⌘R) requests an immediate reread. The [M2 app UI specification](docs/m2-app-ui.md) describes every view.

Omit `DATA_DIR` for a normal launch. An explicit `DATA_DIR` must point to an existing directory. To print a one-shot summary from the executable with a data directory from your shell, run `KANBAN_HOME=/absolute/path swift/.build/Kanban.app/Contents/MacOS/Kanban --snapshot`.

## Data directory

- `KANBAN_HOME` wins if set.
- macOS: `~/Library/Application Support/kanban/`.
- Linux: `$XDG_DATA_HOME/kanban/`, or `~/.local/share/kanban/` if unset.

Inside: `events.jsonl` (written by the hook) and `tasks.jsonl` (written by the CLI). Both are append-only; you can `tail -f` them.

## Install

Kanban runs on Apple silicon Macs with macOS 26. It is ad-hoc signed and requires the one-time Gatekeeper approval below if you download it in a browser. Use the DMG steps to install the latest stable tag. Starting with 0.2, Kanban checks for updates daily and offers to install them in the app. Each release has a DMG and its SHA-256. [GitHub Releases](https://github.com/benny123tw/kanban/releases)

1. Download the latest stable release into a new folder and check it. In the commands, `vX.Y.Z` is that tag. A release candidate carries the same file names as its stable release, so keep each release in its own folder. The commands work in zsh and fish.

   ```sh
   mkdir ~/Downloads/kanban-vX.Y.Z
   cd ~/Downloads/kanban-vX.Y.Z
   gh release download vX.Y.Z -R benny123tw/kanban -p 'Kanban-*.dmg*' && shasum -a 256 -c Kanban-*.dmg.sha256
   ```

   A browser download works too. Download both files into a new folder and run the same `shasum` line there.
2. Open the DMG, drag **Kanban** onto **Applications** in Finder, then eject the DMG. Use Finder rather than copying in Terminal: a Terminal copy from a quarantined DMG can make macOS run the app from a random temporary path (App Translocation).
3. Open `/Applications/Kanban.app`. A browser download is quarantined, so macOS blocks the app:
   1. In the dialog that says Kanban was not opened, choose **Done**, not **Move to Trash**.
   2. In **System Settings › Privacy & Security**, choose **Open Anyway** next to “Kanban” was blocked.
   3. In the warning that follows, choose **Open Anyway** (or **Open**) and confirm with your password or Touch ID.

   A new copy from a browser download can need this again, even of a version you approved before. A `gh release download` adds no quarantine, so the app should open directly.
4. On the first launch, the welcome intro plays first, then the setup guide opens in the board window. It installs `kan` and `kanban-hook` into `~/.kanban/bin`, merges Kanban's hooks into the agents you pick, and asks for notification permission. Each of those happens only when you click its button. For Codex, trust the new hooks with `/hooks`. Reopen the guide any time with **Kanban › Set Up Agents…**.
5. Put `~/.kanban/bin` on your PATH with the line the guide shows, so agents can run `kan`. Add the [agent convention](docs/DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have) to `CLAUDE.md` / `AGENTS.md`.

**Settings › General** shows the data directory, and **Settings › Agents & Tools** checks hooks, tools, and logs. The steps below use the default data directory, `~/Library/Application Support/kanban`; if Settings shows another, use that path instead.

### From source

Build the tools and install the hooks yourself. Name only the agents you use.

```sh
cargo build --locked --release -p kanban-cli -p kanban-hook
mkdir -p ~/.kanban/bin
cp target/release/kanban-hook target/release/kan ~/.kanban/bin/
~/.kanban/bin/kan hooks install --agent claude --agent codex --dry-run   # show what would change
~/.kanban/bin/kan hooks install --agent claude --agent codex
~/.kanban/bin/kan doctor                                                 # check hooks, tools, PATH, and logs
```

`kan hooks install` writes only the agents you name. In a terminal, run it without `--agent` to pick them from a list. When it changes an existing config, it first backs it up as `<file>.kanban-backup-YYYYMMDD-HHMMSS` next to `~/.claude/settings.json` or `~/.codex/hooks.json`. It merges the [Claude Code](docs/DESIGN.md#44-claude-code-config-claudesettingsjson-for-m1) or [Codex](docs/DESIGN.md#45-codex-config-codexhooksjson-for-m1) handlers next to your existing hooks, and leaves a file it cannot parse untouched. It reads `HOME`, `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` from its environment. Then put `~/.kanban/bin` on your PATH and, for Codex, trust the hooks with `/hooks`. Kanban has no record of tools copied by hand, so if they differ from the app's copies, it leaves them alone until you choose **Replace Tools**.

## Upgrade

1. Quit Kanban from its menu bar icon. Finish or pause agent sessions, so the logs stay still while you copy them.
2. Back up the tools and the data directory into a new folder named after the tag you are leaving. Change `v0.1.0` to that tag. Go on only if the line prints `backed up`.

   ```sh
   mkdir ~/kanban-backup-v0.1.0 && cp -Rp ~/.kanban/bin ~/kanban-backup-v0.1.0/bin && cp -Rp ~/Library/"Application Support"/kanban ~/kanban-backup-v0.1.0/data && echo backed up
   ```

3. To upgrade from 0.1 to 0.2, install the new DMG as in [Install](#install) and replace the app in Applications. From 0.2 onward, reopen Kanban after the backup and choose **Kanban › Check for Updates…** or use **Check for Updates…** in **Settings › General**. Read the release notes and click **Install Update**. Kanban installs the update and relaunches. If macOS asks for Documents access again, allow it so Kanban can read the Git branch for sessions in that folder.
4. When the tools in `~/.kanban/bin` differ from the new app's copies:
   - If both are still the pair Kanban last installed and the new app is newer (a higher version, or the same version with a higher build number), Kanban replaces them on its own. The Version row in **Settings › Agents & Tools** then says they were updated automatically, and from which version.
   - Otherwise, such as for tools copied by hand, Health shows **Replace Tools**, which overwrites both with the app's copies.
   - If neither tool is installed, use **Install** in **Kanban › Set Up Agents…**.
5. If the release notes say a hook definition changed, trust the updated hook in Codex with `/hooks`.

Replacing the tools leaves the agent configs and Codex's trust alone.

## Roll back

Kanban never replaces tools with an older build on its own, so a rollback puts the tools back by hand. The commands below stop without changing anything if the backup is missing or an earlier rollback left a `.newer` folder; move that folder away first.

1. Quit Kanban and stop agent sessions.
2. Download and verify the previous version's DMG as in [Install](#install). Replace the app in Applications and leave it closed while you restore the backup.
3. If the newer version's notes say it added a task operation, restore the data backup. Activity recorded after the backup is lost; the newer logs stay in `kanban.newer`.

   ```sh
   cd ~/Library/"Application Support" && test ! -e kanban.newer && cp -Rp ~/kanban-backup-v0.1.0/data kanban.restore && mv kanban kanban.newer && mv kanban.restore kanban && echo restored
   ```

4. Put back the previous tools: restore the backup, which keeps the newer tools in `~/.kanban/bin.newer`, or open the older app and choose **Replace Tools** in its Settings: **Settings › Health** up to 0.4, **Settings › Agents & Tools** after that.

   ```sh
   cd ~/.kanban && test ! -e bin.newer && cp -Rp ~/kanban-backup-v0.1.0/bin bin.restore && test -x bin.restore/kan -a -x bin.restore/kanban-hook && mv bin bin.newer && mv bin.restore bin && echo restored
   ```

5. Open Kanban, start an agent session, and check that it appears on the board. If the older app's Settings reports bad task lines, quit Kanban and restore the data backup as in step 3.

## Uninstall

1. Before quitting Kanban, note in **Settings › Agents & Tools** which agents are connected or need repair, and the config path of each, and in **Settings › General**, the data directory. Then quit Kanban.
2. Remove the hooks from those agents. Run it from a terminal whose `HOME`, `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` match those the setup guide used; the guide reads them from your login shell. Use the absolute path, since the tools are about to go.

   ```sh
   ~/.kanban/bin/kan hooks uninstall --agent claude --agent codex
   ~/.kanban/bin/kan hooks status
   ```

   In versions after 0.5.0, `kan` can find the configs itself, including those that only your login shell names. Run this instead of the first command. If it cannot check every config, it changes nothing and says what to do.

   ```sh
   ~/.kanban/bin/kan hooks uninstall --all
   ```

   `status` should say `not_connected` for each agent, at the same config paths Settings showed. Make sure that none of those files mentions `kanban-hook` any more before going on: a hook left behind would run a deleted program. Only Kanban's handlers are removed, and a config is backed up before it changes.
3. Move `/Applications/Kanban.app` to the Trash.
4. Delete Kanban's tools and only those. Leave the rest of `~/.kanban` alone.

   ```sh
   cd ~/.kanban/bin && rm -f kan kanban-hook .kanban-tools.json .kanban-tools.lock .kanban-tools.recovery.json \
       kan.kanban-tmp kanban-hook.kanban-tmp kan.kanban-previous kanban-hook.kanban-previous \
       .kanban-tools.json.kanban-tmp .kanban-tools.recovery.json.kanban-tmp
   ```

5. Remove `~/.kanban/bin` from your PATH, and the agent convention from `CLAUDE.md` / `AGENTS.md`. In zsh or bash, delete the line from `~/.zshrc` or `~/.bash_profile`. In fish, delete the `fish_add_path` line from `config.fish`. `fish_add_path` also stores the entry in `fish_user_paths`, usually as a universal variable; `set --show fish_user_paths` says which. For a universal one, run `set -U fish_user_paths (string match -v ~/.kanban/bin $fish_user_paths)`.
6. Kanban's preferences stay, so a reinstall skips the guide. To start fresh, run `defaults delete io.github.benny123tw.kanban`.

**Delete the logs (optional).** As a separate step, after backing it up, delete the data directory. If you pointed Kanban at a folder that holds other files, delete `tasks.jsonl`, `events.jsonl`, `events.1.jsonl`, and the `events.archive-*.jsonl` segments.

```sh
rm -rf ~/Library/"Application Support"/kanban
```

## CLI

Run `kan` without a command to list tasks. Use `kan --help` for all commands or
`kan <command> --help` for the options of a specific command.
Task and session commands accept `--json`. Help and version print plain text.

```
kan list [--all]            tasks and their sessions (unassigned collapsed; --all expands)
kan show <task>             details, agent recap, resume command, activity
kan new <title> [--here]    open a task (--here binds the current git branch)
kan claim <task>            current session claims a task
kan claim --new <title>     open a new task and claim it
kan release                 drop the claim
kan note <text>             add a note on the current task
kan block <reason>          mark the task blocked (notifies)
kan unblock / done          unblock / complete
kan reopen <task>           reopen
kan dismiss <session>...    hide unassigned sessions (--ended hides every ended one)
kan undismiss <session>...  return them to the unassigned list
kan whoami                  which session, which task
kan --version               print the CLI version (also -V or kan version)

Common flags: --json, --session <agent:id>, --task <task>
```

Clear finished tasks with `kan archive <task>` or `kan archive --all-done`. `kan archive --done-before 7d` archives the tasks finished more than 7 days ago. The app runs the same archive at launch and once a day, using the number of days in **Settings › General**, 7 by default. Find archived tasks with `kan list --archived` and restore them to Done with `kan unarchive <task>`.

Clear sessions you do not want to track with `kan dismiss <session>`, or `kan dismiss --ended` for every unassigned session that has ended. Dismissing deletes nothing, and a dismissed session stays hidden when it becomes active again. Find dismissed sessions with `kan list --all` and bring them back with `kan undismiss <session>`. Claiming a dismissed session also brings it back.

"Which session am I" is resolved in this order: `--session` → `KANBAN_SESSION` → the agent's own variable (`CLAUDE_CODE_SESSION_ID` for Claude Code, `CODEX_SESSION_ID` for Codex; both set by the agents in the shell they run commands in, ✅ verified in M0) → the only active session in the cwd worktree. If none or more than one, the CLI errors and lists candidates. `kan whoami` says which source was used (the `via` field with `--json`). `KANBAN_SESSION` is only an override you set yourself; the hook shim no longer exports it. If **both** agent variables are set (one agent started inside the other's shell), the CLI refuses to guess and asks for `--session`.

A Claude `/clear` starts a new session ID. It inherits the old session's claim at the time of the handoff when a single eligible end precedes the start by at most 60 seconds. For events in the same millisecond, the end must appear first in the log. If two starts in that millisecond qualify for the same end, both stay unmatched and you can `kan claim` again.

The hook records the worktree at both boundaries, so deleting a subdirectory later preserves the handoff. When either worktree is unavailable, including in older logs, the recorded directories must match. Releasing, reclaiming, or resuming the old session later leaves the inherited claim in place. The new session's own `claim` or `release` takes precedence.

Assignment: explicit claim → the session's (repo, branch) matches a task binding (`main` is the only default branch and is never bound) → unassigned. **Unassigned sessions never notify.**

## Permission requests

- A denied or dismissed Claude permission dialog resolves to `idle` through the transcript check after a few seconds. The next prompt clears old tool matches so a denied call can't capture a later approval, even if that request arrives before its `PreToolUse` hook.
- Codex approval requests use the turn ID. A request from a resumed turn opens `needs_input` even if it arrives before the prompt or session start. Requests for finished turns are ignored.

## Example (output from a real run on the box)

The release shim was fed a few synthetic events: a Claude and a Codex session in a `feature/login` worktree, plus a Claude session in `/tmp`.

```
$ kan new Fix login page redirect
created KAN-1: Fix login page redirect

$ cd ../app-login && kan whoami
session: claude:7f3a9c2e-demo (resolved via cwd)
task: (none, unassigned)

$ kan claim KAN-1
claude:7f3a9c2e-demo claimed KAN-1
(future sessions on branch feature/login will be assigned to KAN-1 automatically)

$ kan note redirect lives in the auth middleware, not the frontend
KAN-1 noted

# (the Codex session on the same branch received a PermissionRequest)
$ kan list
KAN-1    ⏳ needs you  Fix login page redirect  · just now
        └ codex  needs you  feature/login        Help write e2e tests  · just now
           ↳ PermissionRequest: Install browsers (needs network)
        └ claude working    feature/login        Fix the login page redirect bug  · just now
▸ unassigned: 1 session(s) (1 still open; --all to expand)

$ kan block --session claude:7f3a9c2e-demo need the staging API key
KAN-1 marked blocked

$ kan list --json     # notifications only include task_blocked and the Codex needs_input; the unassigned /tmp session is not listed

$ kan done --task KAN-1
KAN-1 marked done
```

## Known limits

- The app rotates `events.jsonl` at 10 MB. It keeps the previous file, `events.1.jsonl`, and compacts older generations into archive segments. A segment expires when its newest event is over 30 days old. `kan doctor` reports the archive count and size, and warns when `events.jsonl` reaches 20 MB.
- See the [M0 findings and open checks](docs/m0/README.md#remaining-checks) for desktop agent hook compatibility and other checks still open.
