# Install, upgrade, and uninstall Kanban

Kanban runs on Apple silicon Macs with macOS 26. The app is ad-hoc signed and not notarized, so macOS blocks its first launch until you [approve it](#approve-the-first-launch).

## Install with Homebrew

```sh
brew install --cask benny123tw/tap/kanban
```

Homebrew asks once whether to trust the cask. Answer `y`. It installs the latest stable release in Applications, with the quarantine flag that a browser download also gets. Go on with [Approve the first launch](#approve-the-first-launch).

If you already have Kanban from the DMG, Homebrew stops because the app exists. To let Homebrew take it over:

1. Update Kanban to the current version with **Kanban › Check for Updates…**. Homebrew does not compare versions here, so it would record the current version for an older app.
2. Adopt the app.

   ```sh
   brew install --cask --adopt benny123tw/tap/kanban
   ```

## Install from the DMG

Each release on [GitHub Releases](https://github.com/benny123tw/kanban/releases) has a DMG and its SHA-256.

1. Download the latest stable release into a new folder and check it. In the commands, `vX.Y.Z` is its tag. A release candidate carries the same file names as its stable release, so keep each release in its own folder. The commands work in zsh and fish.

   ```sh
   mkdir ~/Downloads/kanban-vX.Y.Z
   cd ~/Downloads/kanban-vX.Y.Z
   gh release download vX.Y.Z -R benny123tw/kanban -p 'Kanban-*.dmg*' && shasum -a 256 -c Kanban-*.dmg.sha256
   ```

   A browser download works too. Download both files into a new folder and run the same `shasum` command there.
2. Open the DMG, drag **Kanban** onto **Applications** in Finder, then eject the DMG. Use Finder rather than copying in Terminal. A Terminal copy from a quarantined DMG can make macOS run the app from a random temporary path (App Translocation).
3. Open Kanban, and [approve the first launch](#approve-the-first-launch) if macOS blocks it.

## Approve the first launch

macOS blocks an app that came from Homebrew or a browser download, because the download is quarantined. A `gh release download` adds no quarantine, so that app should open directly.

1. Open `/Applications/Kanban.app`.
2. In the dialog that says Kanban was not opened, choose **Done**, not **Move to Trash**.
3. In **System Settings › Privacy & Security**, choose **Open Anyway** next to the message that Kanban was blocked.
4. In the warning that follows, choose **Open Anyway** (or **Open**) and confirm with your password or Touch ID.

A new quarantined copy can need this again, even of a version you approved before.

## Set up your agents

1. On the first launch, the welcome intro plays first, then the setup guide opens in the board window. It installs `kan` and `kanban-hook` into `~/.kanban/bin`, merges Kanban's hooks into the agents you pick, offers to add the [agent instructions](#agent-instructions), and asks for notification permission. Each of those happens only when you click its button. Reopen the guide any time with **Kanban › Set Up Agents…**.
2. For Codex, trust the new hooks with `/hooks`. Codex skips a hook until you trust it.
3. Put `~/.kanban/bin` on your PATH with the line the guide shows, so agents can run `kan`.
4. If you skipped the guide's **Agent workflow** step, add the [agent instructions](#agent-instructions) later in **Settings › Agents & Tools** or with the command below. They tell agents when to claim a task, ask for help, and finish. Name only the agents you use. This needs a version after 0.6.0. Until then, save [this file](../crates/kanban-core/src/instructions/template.md) as `~/.claude/rules/kanban.md` for Claude Code, and add its text to `~/.codex/AGENTS.md` for Codex.

   ```sh
   ~/.kanban/bin/kan instructions install --agent claude --agent codex
   ```

**Settings › General** shows the data directory. **Settings › Agents & Tools** checks hooks, tools, and logs, and shows whether each agent has the instructions.

Opening the app, or choosing **Open Board** (⌘O) from its menu bar icon, shows the board window and puts Kanban in the Dock and Cmd-Tab. Closing the window removes those entries and leaves the menu bar item, which shows what needs you. The board, open task detail, and menu bar follow changes to the logs automatically. **Refresh** (⌘R) rereads them at once.

## Agent instructions

The hooks record what your agents do. The instructions tell the agents how to use the board themselves. [This is the text](../crates/kanban-core/src/instructions/template.md). Both agents get the same one, and it applies to all your projects. Adding it from the app or with `kan instructions` needs a version after 0.6.0. Until then, copy the raw file and add the text yourself:

- **Claude Code:** save it as `~/.claude/rules/kanban.md`, with nothing else in the file. After the upgrade, Kanban can adopt the file. If it reports a conflict, the text has changed since you copied it: delete the file, then let Kanban add it.
- **Codex:** add it to `~/.codex/AGENTS.md`. After the upgrade, delete your copy, then let Kanban add its block.

| Agent | Where Kanban puts it |
|---|---|
| Claude Code | A file of its own, `~/.claude/rules/kanban.md` |
| Codex | A block at the end of `~/.codex/AGENTS.md`, between `<!-- kanban:begin -->` and `<!-- kanban:end -->` |

`CLAUDE_CONFIG_DIR` and `CODEX_HOME` replace `~/.claude` and `~/.codex`.

The setup guide's **Agent workflow** step adds the text. **Settings › Agents & Tools** shows its state for each agent, and adds, updates, or removes it. Both show the exact change first, and both need the app's own `kan` in `~/.kanban/bin` before they add or update anything. You can do the same in a terminal:

```sh
~/.kanban/bin/kan instructions install --agent claude --agent codex --dry-run   # show the diff
~/.kanban/bin/kan instructions install --agent claude --agent codex
~/.kanban/bin/kan instructions status
```

Start a new agent session afterwards, so that the agent reads the text.

Kanban backs up an existing file before it changes it, as `<file>.kanban-backup-YYYYMMDD-HHMMSS` in the same folder. It makes no backup when an uninstall deletes a file that holds only Kanban's own text. It records each text it adds in `~/.kanban/instructions.json`, and later updates or removes only text that still matches the record. If you change the text, Kanban leaves your version alone.

The app and `kan` show a warning in these cases. They add the text anyway and never change the other file:

- **You already tell the agent to use `kan claim`,** for example because you pasted the text or an earlier version of it. Delete your copy, or the agent gets both.
- **Codex has an `AGENTS.override.md` with text in it.** Codex then does not read `AGENTS.md`, so it does not see Kanban's block.

If the file already has the text that Kanban would add, such as a `rules/kanban.md` that you saved yourself, Kanban leaves it alone, because it has no record of adding it. One line break more or less at the end of `rules/kanban.md` does not matter. Choose **Adopt Instructions** in the app, or add `--adopt`, to let Kanban update and remove it from then on. The [command reference](cli.md#tell-agents-how-to-use-the-board) lists every state.

### Let agents write to the board without asking (optional)

Agents may ask for your approval before they run `kan`. Kanban never changes an agent's permission settings, so add these rules yourself if you want them. The app shows the same rules to copy once the instructions are added, with your own path filled in. They allow only the commands that the instructions use to write to the board.

**Codex.** Its default `workspace-write` sandbox blocks writes to the board, so `claim`, `new`, `note`, `block`, `unblock`, and `done` need approval. `whoami` and `show` work without it. Add this to `~/.codex/rules/default.rules`, with your own home directory in `paths`, and restart Codex:

```python
host_executable(name = "kan", paths = ["/Users/you/.kanban/bin/kan"])
prefix_rule(pattern = ["kan", "claim"], decision = "allow")
prefix_rule(pattern = ["kan", "new"], decision = "allow")
prefix_rule(pattern = ["kan", "note"], decision = "allow")
prefix_rule(pattern = ["kan", "block"], decision = "allow")
prefix_rule(pattern = ["kan", "unblock"], decision = "allow")
prefix_rule(pattern = ["kan", "done"], decision = "allow")
```

Keep the `host_executable` line. Without it, the rules also allow any other program named `kan` that is run by its absolute path. A plain `kan` still runs whichever `kan` comes first on your PATH. To check the file, run this, which should print `"decision":"allow"`:

```sh
codex execpolicy check --resolve-host-executables --rules ~/.codex/rules/default.rules -- ~/.kanban/bin/kan claim KAN-1
```

OpenAI documents the [rules file](https://learn.chatgpt.com/docs/agent-configuration/rules) and [`host_executable`](https://github.com/openai/codex/blob/main/codex-rs/execpolicy/README.md).

**Claude Code.** Merge these [permission rules](https://code.claude.com/docs/en/permissions) into `~/.claude/settings.json`:

```json
{
  "permissions": {
    "allow": [
      "Bash(kan claim *)",
      "Bash(kan new *)",
      "Bash(kan note *)",
      "Bash(kan block *)",
      "Bash(kan unblock *)",
      "Bash(kan done *)"
    ]
  }
}
```

A rule matches the command as Claude writes it, so these do not cover `~/.kanban/bin/kan claim`. If Claude also asks about `kan whoami` and `kan show`, add a rule for each in the same form.

## Build from source

You can build the command-line tools and install the hooks yourself. [CONTRIBUTING.md](../CONTRIBUTING.md) covers the toolchain and the app build.

```sh
cargo build --locked --release -p kanban-cli -p kanban-hook
mkdir -p ~/.kanban/bin
cp target/release/kanban-hook target/release/kan ~/.kanban/bin/
~/.kanban/bin/kan hooks install --agent claude --agent codex --dry-run   # show what would change
~/.kanban/bin/kan hooks install --agent claude --agent codex
~/.kanban/bin/kan doctor                                                 # check hooks, tools, PATH, and logs
```

Then put `~/.kanban/bin` on your PATH, add the [agent instructions](#agent-instructions) and, for Codex, trust the hooks with `/hooks`.

`kan hooks install` writes only the agents you name, so name only the ones you use. In a terminal, run it without `--agent` to pick them from a list. It reads `HOME`, `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` from its environment.

When it changes an existing config, it first backs it up as `<file>.kanban-backup-YYYYMMDD-HHMMSS` next to `~/.claude/settings.json` or `~/.codex/hooks.json`. It merges the [Claude Code](DESIGN.md#44-claude-code-config-claudesettingsjson-for-m1) or [Codex](DESIGN.md#45-codex-config-codexhooksjson-for-m1) handlers next to your existing hooks, and leaves a file it cannot parse untouched.

Kanban has no record of tools copied by hand. If they differ from the app's copies, it leaves them alone until you choose **Replace Tools**.

## Upgrade

Kanban checks for updates once a day and offers to install them. `brew upgrade` leaves the app alone without `--greedy`, because it updates itself. Kanban 0.1 has no updater. To upgrade from it, replace step 3 below with [the new DMG](#install-from-the-dmg).

A backup lets you [roll back](#roll-back), so make one before you install an update. The commands on this page use the default data directory, `~/Library/Application Support/kanban`. If **Settings › General** shows another, use that path instead.

1. Quit Kanban from its menu bar icon. Finish or pause agent sessions, so the logs stay still while you copy them.
2. Back up the tools and the data directory into a new folder named after the version you are leaving. Change each `vX.Y.Z` to its tag. Go on only if the command prints `backed up`.

   ```sh
   mkdir ~/kanban-backup-vX.Y.Z && cp -Rp ~/.kanban/bin ~/kanban-backup-vX.Y.Z/bin && cp -Rp ~/Library/"Application Support"/kanban ~/kanban-backup-vX.Y.Z/data && echo backed up
   ```

3. Reopen Kanban and choose **Kanban › Check for Updates…**, or use **Check for Updates…** in **Settings › General**. Read the release notes and click **Install Update**. Kanban installs the update and relaunches. If macOS asks for Documents access again, allow it so Kanban can read the Git branch for sessions in that folder.
4. Check the Version row in **Settings › Agents & Tools** when the tools in `~/.kanban/bin` differ from the new app's copies:
   - If both are still the pair Kanban last installed and the new app is newer (a higher version, or the same version with a higher build number), Kanban replaces them on its own. The row then says they were updated automatically, and from which version.
   - Otherwise, such as for tools copied by hand, the pane shows **Replace Tools**, which overwrites both with the app's copies.
   - If neither tool is installed, use **Install** in **Kanban › Set Up Agents…**.
5. If the release notes say a hook definition changed, trust the updated hook in Codex with `/hooks`.
6. Run `kan instructions status`. If it says `update_available`, run `kan instructions install --agent <agent>` for that agent.

Replacing the tools leaves the agent configs, the agent instructions, and Codex's trust alone.

## Roll back

Kanban never replaces tools with an older build on its own, so a rollback puts the tools back by hand. In the commands, `vX.Y.Z` is the version you go back to, whose tag is in the name of your backup folder. The commands stop without changing anything if the backup is missing or an earlier rollback left a `.newer` folder. Move that folder away first.

1. Quit Kanban and stop agent sessions. `kan` 0.6.0 and earlier cannot manage the agent instructions. If you go back to one of those and want the instructions gone, run `~/.kanban/bin/kan instructions uninstall --all` now.
2. Download and check the previous version's DMG as in [Install from the DMG](#install-from-the-dmg). Replace the app in Applications and leave it closed while you restore the backup.
3. If the newer version's notes say it added a task operation, restore the data backup. Activity recorded after the backup is lost. The newer logs stay in `kanban.newer`.

   ```sh
   cd ~/Library/"Application Support" && test ! -e kanban.newer && cp -Rp ~/kanban-backup-vX.Y.Z/data kanban.restore && mv kanban kanban.newer && mv kanban.restore kanban && echo restored
   ```

4. Put back the previous tools. Restore the backup, which keeps the newer tools in `~/.kanban/bin.newer`, or open the older app and choose **Replace Tools** in its Settings. The button is in **Settings › Health** up to 0.4, and in **Settings › Agents & Tools** after that.

   ```sh
   cd ~/.kanban && test ! -e bin.newer && cp -Rp ~/kanban-backup-vX.Y.Z/bin bin.restore && test -x bin.restore/kan -a -x bin.restore/kanban-hook && mv bin bin.newer && mv bin.restore bin && echo restored
   ```

5. Open Kanban, start an agent session, and check that it appears on the board. If the older app's Settings reports bad task lines, quit Kanban and restore the data backup as in step 3.

## Uninstall

### With Homebrew

This command removes only the app. The hooks, agent instructions, tools, tasks, and preferences stay, and the hooks keep recording your sessions.

```sh
brew uninstall --cask kanban
```

> [!WARNING]
> `--zap` deletes your task data. Homebrew moves every task and all recorded activity in the default data directory to the Trash. To keep them, first copy `~/Library/Application Support/kanban` somewhere else.

To remove everything instead, check these first:

- **Configs in other places.** The zap finds hooks in the [configs that `--all` checks](#configs-that---all-checks). Remove the hooks from any other config yourself, while `kan` is still there.
- **`kan` 0.5.0 or earlier.** It does not know `--all`, so the zap stops. Choose **Replace Tools** in **Settings › Agents & Tools** first.
- **Homebrew before 7.0.10.** It removes the app before it checks the hooks, so if the check fails you can no longer open Kanban. Run `brew update` first.

Then add `--zap` while the cask is still installed:

```sh
brew uninstall --zap --cask kanban
```

1. Homebrew quits Kanban and runs `kan hooks uninstall --all`, which removes Kanban's hooks and [agent instructions](#agent-instructions). It backs up each file it changes, except one that it deletes because only Kanban's instructions were in it. Instructions that you changed stay, and `kan` prints their path. If it cannot check a file, the zap stops before it deletes the tools and data. `kan` says what to fix. Fix it and run the command again.
2. Homebrew removes the app and moves Kanban's tools, data, preferences, and caches to the Trash. It leaves everything else in `~/.kanban`, the config backups, and a data directory that `KANBAN_HOME` names.

If you already deleted `kan`, the zap skips the hooks and the instructions. Check your agent configs for `kanban-hook` and remove what you find. Then [delete the instructions by hand](#instructions-without-kan).

Afterwards, undo your PATH change and your permission rules, as in [step 5 below](#by-hand).

### By hand

1. Before quitting Kanban, note in **Settings › Agents & Tools** which agents are connected or need repair, and the config path of each, and in **Settings › General**, the data directory. Then quit Kanban.
2. Remove the hooks and the [agent instructions](#agent-instructions). For the hooks, `--all` covers the [configs listed below](#configs-that---all-checks). Remove the hooks from any other config as described there. For the instructions, it covers every file that Kanban added them to. Instructions that you changed stay, and `kan` prints their path. If `kan` cannot check a file, it changes nothing and says what to do. Use the absolute path, since the tools are about to go.

   ```sh
   ~/.kanban/bin/kan hooks uninstall --all
   ~/.kanban/bin/kan hooks status
   ```

   `kan` 0.5.0 and earlier has no `--all`, and no instructions to remove. Name the agents from step 1 instead:

   ```sh
   ~/.kanban/bin/kan hooks uninstall --agent claude --agent codex
   ```

   Run `status` and the `--agent` form from a terminal whose `HOME`, `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` match those the setup guide used. The guide reads them from your login shell.

   `status` should say `not_connected` for each agent, at the same config paths Settings showed. Make sure that none of those files mentions `kanban-hook` any more before you go on. A hook left behind would run a deleted program. Only Kanban's handlers and instructions are removed. A file is backed up before it changes, unless it is deleted because only Kanban's instructions were in it.
3. Move `/Applications/Kanban.app` to the Trash.
4. Delete Kanban's tools and only those. Leave the rest of `~/.kanban` alone.

   ```sh
   cd ~/.kanban/bin && rm -f kan kanban-hook .kanban-tools.json .kanban-tools.lock .kanban-tools.recovery.json \
       kan.kanban-tmp kanban-hook.kanban-tmp kan.kanban-previous kanban-hook.kanban-previous \
       .kanban-tools.json.kanban-tmp .kanban-tools.recovery.json.kanban-tmp
   ```

5. Remove `~/.kanban/bin` from your PATH. Also remove any [permission rules](#let-agents-write-to-the-board-without-asking-optional) that you added for `kan`, and any text about `kan` that you wrote or pasted in `CLAUDE.md` or `AGENTS.md` yourself. In zsh or bash, delete the line from `~/.zshrc` or `~/.bash_profile`. In fish, delete the `fish_add_path` line from `config.fish`. `fish_add_path` also stores the entry in `fish_user_paths`, usually as a universal variable. `set --show fish_user_paths` says which. For a universal one, run `set -U fish_user_paths (string match -v ~/.kanban/bin $fish_user_paths)`.
6. Kanban's preferences stay, so a reinstall skips the guide. To start fresh, run `defaults delete io.github.benny123tw.kanban`.

**Delete your tasks and logs (optional).** As a separate step, after backing it up, delete the data directory. If you pointed Kanban at a folder that holds other files, delete only `tasks.jsonl`, `events.jsonl`, `events.1.jsonl`, the `events.archive-*.jsonl` segments, and `seen.json`.

```sh
rm -rf ~/Library/"Application Support"/kanban
```

### Instructions without `kan`

If `kan` is gone, its record tells you what to remove. Open `~/.kanban/instructions.json`. If it does not exist, Kanban has no instructions on this Mac, and a `kanban.md` or a block that you find is your own.

Each entry names one file in `path`, also when you use `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Delete only Kanban's text there:

1. For `claude`, run `shasum -a 256` on the file. If the result equals the entry's `sha256`, or the `sha256` under `replacing` if the entry has one, the file is Kanban's, so delete it. If not, the file has changed since Kanban wrote it, so keep what is yours.
2. For `codex`, delete the block from `<!-- kanban:begin -->` to `<!-- kanban:end -->`, and keep anything that you wrote inside it. The rest of the file is yours.
3. Delete `~/.kanban/instructions.json`.

### Configs that `--all` checks

`kan hooks uninstall --all` finds the agent instructions through Kanban's own record. It looks for the hooks in each agent's config in three places:

- the default directory, `~/.claude` or `~/.codex`
- the directory that `CLAUDE_CONFIG_DIR` or `CODEX_HOME` names where you run `kan`
- the directory that the same variable names in your login shell

It cannot know about a directory that you set only for one project or used in the past. For each of those, run the matching command with your path before you delete `kan`:

```sh
CLAUDE_CONFIG_DIR=/path/to/claude ~/.kanban/bin/kan hooks uninstall --agent claude
```

```sh
CODEX_HOME=/path/to/codex ~/.kanban/bin/kan hooks uninstall --agent codex
```

## Data directory

Kanban keeps two logs. The hook writes `events.jsonl`, and `kan` and the app write `tasks.jsonl`. Both are append-only, so you can `tail -f` them. The app also keeps `seen.json`, which records what you have seen for **Catch Up**. Without that file, Catch Up starts over from the current time.

| Where | Directory |
|---|---|
| `KANBAN_HOME` is set | The directory it names |
| macOS | `~/Library/Application Support/kanban/` |
| Linux | `$XDG_DATA_HOME/kanban/`, or `~/.local/share/kanban/` if `XDG_DATA_HOME` is unset |

`kan` and `kanban-hook` also build on Linux. The app is for macOS only.

The app rotates `events.jsonl` at 10 MB. It keeps the previous file, `events.1.jsonl`, and compacts older generations into archive segments. A segment expires when its newest event is over 30 days old. Only the app rotates the file, so `kan doctor` reports the archive count and size, and warns when `events.jsonl` reaches 20 MB. `tasks.jsonl` is never rotated.

## Known limits

- The Codex desktop app did not run hooks on the build tested, so its sessions do not appear on the board. The [M0 findings and open checks](m0/README.md#remaining-checks) list what is known about the desktop agents and the other checks still open.
