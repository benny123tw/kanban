# Release plan for kanban 0.1.0

Claude drafted this plan on 2026-12-10, after M3 closed. Grok reviewed the draft against the code, and Codex reviewed the merged plan. Benny accepted every recommendation in the [decisions table](#decisions-for-benny) on 2026-12-10, including the revised D1 and D2 that came out of the Codex review.

## Goal and scope

Benny installs Kanban from a DMG by dragging it into Applications, and upgrades it the same way without breaking his hooks, his data, or Codex's trust. The release is for Benny only, so it ships ad-hoc signed, without a Developer ID or notarization.

| In this release | Source |
| --- | --- |
| One version number for the app, `kan`, and `kanban-hook` | No single source before PR 1 |
| A development build that never touches the real data, tools, or hooks | Found while planning, revised after the Codex review |
| A release build with the permanent bundle ID, packaged as a DMG with an Applications link | Benny, 2026-12-10 |
| Health's stale-tools warning points at an action that replaces them, and upgrades replace tools Kanban installed | [#58](https://github.com/benny123tw/kanban/issues/58), [D1](#decisions-for-benny) |
| Idle CPU under 1% | [#54](https://github.com/benny123tw/kanban/issues/54), DESIGN §1 goal 6 |
| A GitHub Release with the DMG and notes from the commits since the previous tag, published when a version tag is pushed. For 0.1.0 the release check runs on a candidate, and the release is tagged on the same commit once it passes. Later releases need no candidate | Benny, 2026-12-10; published on push since 2026-12-12 ([D5](#decisions-for-benny)); candidates optional since 2026-12-21 ([D7](#decisions-for-benny)) |
| Install, upgrade, rollback, and uninstall steps | [Install guide](install.md), in the README up to 0.6.0 |

A Developer ID, notarization, and an Intel build remain deferred. The [Homebrew cask](#homebrew-cask), also deferred from 0.1.0, starts with 0.6.0. The other open issues ([#49](https://github.com/benny123tw/kanban/issues/49), [#59](https://github.com/benny123tw/kanban/issues/59)–[#61](https://github.com/benny123tw/kanban/issues/61)) can land before or after 0.1.0 and do not block it. [Automatic updates](#automatic-updates-in-02) are the first change for 0.2.

## Facts that shape the plan

- **Versions.** Since PR 1 ([#65](https://github.com/benny123tw/kanban/pull/65), merged), `bundle-app.sh` writes `CFBundleShortVersionString` from the `kanban-cli` package's version, which is the workspace version that `kan version` prints, and `CFBundleVersion` from `KANBAN_BUILD_NUMBER`. Apple requires both to be numeric, so the workspace version must be `X.Y.Z` and a prerelease suffix can live only in the tag. GitHub keeps the same `run_number` when a run is retried, and `bundle-app.sh` accepts only a nonnegative integer build number.
- **The bundle.** `make -C swift release` builds `swift/.build/Kanban.app` and `make -C swift app` builds `Kanban Dev.app`, both for the host architecture. The script ad-hoc signs the bundle and the two helpers in `Contents/Helpers` with `codesign -s -`, and verifies it ([bundle-app.sh](../swift/scripts/bundle-app.sh)). It copies the executable, `Info.plist`, and the helpers, and since PR 5 builds `AppIcon.icns` from a 1024 px PNG; there is no asset catalog.
- **CI.** CI builds and smoke-tests this bundle on `macos-26` when Mac paths change, using Xcode 26.5 when `Xcode_26.5.app` is installed and the runner default otherwise ([ci.yml](../.github/workflows/ci.yml)). `make smoke` requires the ID `io.github.benny123tw.kanban` and arm64 executables ([smoke-app.sh](../swift/scripts/smoke-app.sh)). CI runs with `contents: read` and `persist-credentials: false`. A job can still reach its token through `github.token`.
- **Installed tools.** [DESIGN §7.7](DESIGN.md#77-health-report-kan-doctor).
- **Setup and data locations.** The installed app reads the data directory from `--data-dir`, otherwise `KANBAN_HOME`, otherwise `~/Library/Application Support/kanban`. Its setup, tool replacement, and hook installation use the real home unless `KANBAN_SETUP_HOME` is set, and the setup guide reads `CLAUDE_CONFIG_DIR` and `CODEX_HOME` from the login shell. `kan hooks` reads them, and `HOME`, from its own environment. `kan hooks uninstall --all`, added after 0.5.0, also asks the login shell in the account record, as the guide does ([DESIGN §4.6](DESIGN.md#46-removing-every-hook-kan-hooks-uninstall---all)). The hook installer follows a symlink to a config file. Kanban Dev keeps its board, tools, and hooks under its own roots ([DESIGN §9.2](DESIGN.md#92-build-pipeline)).
- **Codex trust.** Codex trusts each hook handler by its whole definition, not only the command. Replacing the binary kept trust. Changing the command string made Codex skip that handler, and restoring the original definition brought it back without re-trusting (M3 closeout). The installer can rewrite a handler to repair its timing, and Health reports configured hooks without knowing whether Codex trusts them. The closeout's `codex exec` runs exercised four of the seven configured Codex events; interactive approval and interrupt were covered separately.
- **Log compatibility.** Both logs carry `v: 1`. An event with a higher `v` still parses when its known fields keep their types. An unknown event name has no transition in an older reader, but it can still create a session and update `last_event_ms`, `cwd`, and `transcript_path` ([schema.rs](../crates/kanban-core/src/schema.rs), [session.rs](../crates/kanban-core/src/session.rs)). An older `kan` drops an unknown task `op` as a bad line and Health reports it. But that `kan` can still append ops based on a ledger that is missing the dropped line ([task.rs](../crates/kanban-core/src/task.rs)).
- **Two copies.** Kanban Dev uses `io.github.benny123tw.kanban.dev` and roots under `~/Library/Application Support/kanban-dev` ([DESIGN §9.2](DESIGN.md#92-build-pipeline)). There is no single-instance guard.
- **Gatekeeper.** A browser download gets the quarantine attribute, and Gatekeeper then blocks an app that is not notarized. The user has to try to open it, then choose **Open Anyway** in System Settings › Privacy & Security. [PR 8 results](#pr-8-results): `gh release download` adds no quarantine, and each new copy from a browser download needed **Open Anyway** again.
- **Privacy grants across signatures.** In the closeout, a Documents **denial** survived a rebuild with a new ad-hoc signature. [PR 9 results](#pr-9-results): an Allow did not survive the upgrade from rc.2 to rc.4; macOS asked again, and allowing it brought the branch back.
- **Platform.** Benny's Mac is Apple silicon and the app requires macOS 26. UniFFI already builds with `--target aarch64-apple-darwin`; the helpers build for the host.

## Automatic updates in 0.2

Release bundles use Sparkle 2.10.1 to check once a day. Sparkle shows the git-cliff release notes and installs the update when the user clicks **Install Update**. Users can check from the Kanban menu or Settings. A scheduled update alert can open behind other windows, so the menu bar popover and Settings show a reminder with an **Install…** button that brings Sparkle’s alert forward. The reminder clears when the alert receives attention or the update session ends. Kanban Dev leaves the updater disabled.

The updater publishes reminder and check availability through a shared `UpdateStatus` model. Settings, the popover, and the app menu observe it directly so Sparkle callbacks can refresh those controls while they are open.

The feed is `https://github.com/benny123tw/kanban/releases/latest/download/appcast.xml`. GitHub's latest release excludes prereleases. Only stable releases publish an appcast and sign the DMG with the private key from `SPARKLE_PRIVATE_KEY`. The matching public key belongs in `swift/Info.plist` before the release candidate is built. The release workflow checks the signing tool version against `swift/Package.resolved` on both candidate and stable tags. When upgrading Sparkle, update the signing tool version and its SHA-256 together. The appcast compares builds using `CFBundleVersion` and shows the workspace version to users.

On macOS 26.5.1, Sparkle's headless CLI updated ad-hoc signed release-flavor bundles with the isolated identifier `io.github.benny123tw.kanban.sparkle-proto`. Both copies reported version 0.1.1, with build numbers 1 and 2. The CLI fetched the appcast and release-format DMG over loopback HTTP. With the wrong Ed25519 key, Sparkle returned signing error 4005 and the installed build stayed at 1. With the key embedded in both bundles, the CLI installed build 2 at build 1's path. `codesign --verify --strict --deep` validated the app, helpers, and embedded framework. `xattr` found no `com.apple.quarantine` on the updated bundle or its contents.

For these ad-hoc builds, the archive's EdDSA signature against the installed copy's public key establishes trust. Sparkle also checks that the replacement's code signature is valid and preserves the requirement for a signed bundle. The prototype exercised the install without launching either app. Gatekeeper behavior on the first launch after an update from Applications still needs the release-candidate walkthrough. [Sparkle update validator](https://github.com/sparkle-project/Sparkle/blob/2.10.1/Sparkle/SUUpdateValidator.m)

## Homebrew cask

From 0.6.0, `brew install --cask benny123tw/tap/kanban` installs the latest stable release ([#151](https://github.com/benny123tw/kanban/issues/151)). 0.6.0 is the first release whose `kan` has `hooks uninstall --all`, which the cask's zap needs.

The cask's source is [homebrew/kanban.rb](../homebrew/kanban.rb) in this repository, so a change to its zap is reviewed with the code that the zap depends on. After each stable release, the release workflow writes the whole file to `Casks/kanban.rb` in the public repository `benny123tw/homebrew-tap`. The next release overwrites a change made there.

### Why the cask looks as it does

- **An own tap,** not `homebrew/cask` ([D6](#decisions-for-benny)).
- **The quarantine flag stays.** Homebrew quarantines the app, so the first launch needs **Open Anyway**, as after a browser download. A `postflight` that clears the flag would skip Gatekeeper for everyone who installs from the tap. Homebrew has also removed its own `--no-quarantine` option.
- **No `binary` stanza.** The app installs `kan` in `~/.kanban/bin` and keeps it in step with itself, and the hooks run the tools there. A second `kan` from Homebrew could be another build.
- **`auto_updates true`.** Sparkle updates the app in place, so `brew upgrade` leaves it alone without `--greedy`.
- **`livecheck` reads only the short version.** By default, Homebrew joins the appcast's version and build number, such as `0.5.0,18001`, which never equals the cask's version.
- **`brew uninstall` removes only the app.** The tools, hooks, data, and preferences stay.

### What `brew uninstall --zap` does

Homebrew quits Kanban, runs the zap's script, removes the app, and then moves the zap's files to the Trash (read in the source of Homebrew 7.0.21).

1. **The script removes the hooks and the agent instructions.** It runs `~/.kanban/bin/kan hooks uninstall --all` ([DESIGN §4.6](DESIGN.md#46-removing-every-hook-kan-hooks-uninstall---all)). The agents' hooks run `~/.kanban/bin/kanban-hook`, so deleting the tools first would leave each agent running a missing program on every event.
2. **If the script fails, the zap stops.** The app, tools, and data stay, and `kan` says what to fix. Homebrew before 7.0.10 removes the app before it runs the script, so there only the tools and data stay. Fix it and run the zap again. A `kan` from 0.5.0 or earlier does not know `--all`, so the zap stops there too. Replace the tools in **Settings › Agents & Tools** first.
3. **If `kan` is already gone, the script does nothing.** The zap goes on, and the cask's caveats say what to remove by hand.

The zap then trashes these paths and nothing else:

| Path | What creates it |
| --- | --- |
| `~/Library/Application Support/kanban` | The default data directory. The zap leaves a directory that `KANBAN_HOME` names |
| Kanban's own files in `~/.kanban/bin` | [tools.rs](../crates/kanban-core/src/tools.rs). The list is the one in step 4 of [uninstalling by hand](install.md#by-hand), and CI compares the two. The folder and everything else under `~/.kanban` stay. `kan` deletes its record of the instructions, `~/.kanban/instructions.json`, with the last entry, so the cask does not list it |
| `~/Library/Preferences/io.github.benny123tw.kanban.plist` | The app's and Sparkle's `UserDefaults` |
| `~/Library/Caches/io.github.benny123tw.kanban` | Sparkle's downloads (`SPULocalCacheDirectory`) and the URL cache |
| `~/Library/HTTPStorages/io.github.benny123tw.kanban` and `io.github.benny123tw.kanban.binarycookies` next to it | macOS, for the `NSURLSession` that Sparkle downloads with |

The `~/Library` paths come from the app's code and the source of Sparkle 2.10.1, and all of them exist on a Mac that runs the released app. That Mac has no saved state, `WebKit`, `Cookies`, `Logs`, or `LaunchAgents` entry for Kanban, so the cask names none.

### How the cask is updated and checked

The `cask` job in [release.yml](../.github/workflows/release.yml) runs after the publish job, and only for a stable tag. [update-cask.sh](../.github/scripts/update-cask.sh) downloads the DMG from the URL in the cask, checks it against the published SHA-256, and commits the cask to the tap's default branch. It makes no commit if the tap already has the same cask or a newer version. If the tap changes between the read and the write, GitHub refuses the write. The job alone gets `HOMEBREW_TAP_TOKEN`. If it fails, the run is red but the release stays published.

CI has three checks:

- [test-update-cask.sh](../.github/scripts/test-update-cask.sh) runs the script against a stand-in `gh` and `curl` on every change.
- [check-cask.sh](../.github/scripts/check-cask.sh) runs in CI's **Mac app and cask** job with the real `brew` and the DMG just built. It runs the offline `brew audit --strict`, then installs, uninstalls, and zaps the cask. The zap cases are hooks in both default directories and in one that only the login shell names, the agent instructions, a config that does not parse, and a missing `kan`. The script writes to the real home directory, so it refuses to run anywhere but on a GitHub-hosted runner.
- [check-cask-style.sh](../.github/scripts/check-cask-style.sh) runs `brew style` in the **Cask style** job on Linux, for the same changes as the Mac jobs. It needs no Mac, and the Ruby gems that it installs first take about 30 seconds.

`brew audit --online` needs the published DMG and appcast, so it runs by hand after a release. CI does not open the app, so it covers neither **Open Anyway** nor quitting a running Kanban.

### Set up the tap once

Do this before you tag `v0.6.0`.

1. Create the public repository `benny123tw/homebrew-tap`. Select **Add a README file**, so that it has a default branch.
2. Create a [fine-grained personal access token](https://github.com/settings/personal-access-tokens/new). Under **Repository access**, choose **Only select repositories** and `homebrew-tap`. Under **Permissions**, give **Contents** the access **Read and write**. Note the day it expires.
3. Save the token as an Actions secret of `benny123tw/kanban`. The command asks for the value.

   ```sh
   gh secret set HOMEBREW_TAP_TOKEN -R benny123tw/kanban
   ```

After `v0.6.0` is published:

1. Run `brew install --cask benny123tw/tap/kanban`. On a Mac that has Kanban from the DMG, first update it to this version in the app, then add `--adopt`, or Homebrew stops because the app already exists. For a cask with `auto_updates`, `--adopt` does not compare versions, so it would record the new version and keep an older app.
2. Run `brew audit --cask --strict --online benny123tw/tap/kanban`.
3. Add the `brew` commands to the install and uninstall steps. Done after 0.6.0: the [README](../README.md#install) leads with the cask, and the [install guide](install.md) covers `--adopt` and `--zap`.

### If the cask job fails

The job's error names the cause.

| Error | Fix |
| --- | --- |
| The `HOMEBREW_TAP_TOKEN` secret is missing | Create the token and the secret as above |
| Cannot read the tap | The token has probably expired. Create a new one and replace the secret |
| GitHub refused the commit | Check that the tap exists and that the token has **Contents** read and write on it. If another release wrote the cask at the same moment, rerun the job |
| Cannot download the DMG, or it does not match its SHA-256 | Check the files of the GitHub release |
| Cannot read the version of the cask in the tap | Someone changed the file by hand. Restore its `version` line |

Then choose **Re-run failed jobs** on the release run. **Re-run all jobs** does not work, because the publish job refuses a release that is already published. Without a rerun, the next stable release updates the cask.

## PR sequence

| PR | Change | Acceptance |
| --- | --- | --- |
| 1. `build: derive the app version from the workspace` | `bundle-app.sh` writes both bundle versions, rejects a non-numeric version or build number, and smoke checks them; CI passes its run number. | Done: merged as [#65](https://github.com/benny123tw/kanban/pull/65). |
| 2. `perf(app): stop the working glyph from using CPU when idle` | [#54](https://github.com/benny123tw/kanban/issues/54) as written: find what keeps animating after the board closes, then animate only visible working glyphs. | The issue's done-when, measured the same way as M3 PR 9 and recorded in the PR. |
| 3. `build: isolate development builds` | Follows [D2](#decisions-for-benny). `make -C swift app` builds "Kanban Dev" with ID `io.github.benny123tw.kanban.dev`. Dev's data directory and setup home are fixed roots under `~/Library/Application Support/kanban-dev`. Dev ignores `KANBAN_HOME` and `KANBAN_SETUP_HOME`, and it accepts `--data-dir` only for a path outside the real data directory. Before opening a board or running setup, Dev resolves every destination through symlinks, including the data directory, `~/.kanban/bin`, and both agent configs, and refuses one that lands on a real file. Dev posts no system notifications. `make -C swift release` builds Kanban with the permanent ID, and `make smoke` checks the release build. The Mac CI path filter adds `crates/kanban-cli/**` and `crates/kanban-hook/**`. | **Dev stays out of real data.** Hash the real data, tools, and agent configs before and after. With fixture agent config directories seeded in Dev's setup home, Dev runs setup with hooks installed, **Reinstall Tools**, and a refresh, and nothing real changes. **Overrides and symlinks are refused.** `KANBAN_HOME`, `KANBAN_SETUP_HOME`, or `--data-dir` set to the real paths, and a symlink in Dev's setup home pointing at a real config, are each refused. **Both copies run.** The installed app and Dev run at once, and only the installed app posts. **Smoke.** `make smoke` passes on the release build. |
| 4. `feat(app): replace outdated tools Kanban installed` | Follows [D1](#decisions-for-benny), for [#58](https://github.com/benny123tw/kanban/issues/58). **The record.** Every install, from the guide, **Reinstall Tools**, or **Replace Tools**, records the pair it wrote in `~/.kanban/bin/.kanban-tools.json`: version, build number, and the SHA-256 of each file. **Matching.** A pair that matches the bundle byte for byte needs nothing. An empty `~/.kanban/bin` stays on the guide's user-confirmed **Install**. **Automatic replacement.** It happens at launch only when both files match the record and the bundle is newer: a higher version, or the same version with a higher build number. Settings says what changed. **Everything else waits for Replace Tools.** This covers an unrecorded pair, a symlink, a wrapper, a mixed pair, an equal build number, and an older bundle. The guide and Settings follow the same rule and show the same action. **Recovery.** Replacement writes a recovery record, stages both files, then renames them, all under a lock shared with setup and **Reinstall Tools**. The next launch uses that record to finish or roll back an interrupted replacement, and leaves an unrelated mixed pair to **Replace Tools**. **Unchanged.** Health's warning names the action that replaces the tools. Hook definitions are never rewritten, and `kanban-hook` is never executed to read a version. | **Upgrade.** Installing a newer build over a recorded pair leaves a matching pair and an updated record. Both agent configs stay byte for byte unchanged. Fresh events arrive from Claude and from Codex, including a `PermissionRequest` approval and an `Interrupt`. **Unrecognized pair.** A hand-copied pair shows **Replace Tools** in the guide and in Settings, and stays untouched until it is clicked. **Equal or older build.** An equal or older build replaces nothing. **Forced failure.** Failing the second rename, then relaunching, leaves both executables with the bundle's hashes and a matching record. A fresh event then arrives through the recovered hook. |
| 5. `feat(app): add an app icon` | Designed by Claude as an artifact first. `bundle-app.sh` installs an `.icns` into `Contents/Resources` and `Info.plist` names it in `CFBundleIconFile`. | Finder, the Dock, and the DMG show the icon. |
| 6. `build: package the app as a DMG` | `make -C swift dmg` builds the release target, then packages `Kanban-<version>.dmg` ([M2 app UI §2.7](m2-app-ui.md#27-dmg-install-window)). CI builds the DMG on Mac changes, mounts it, and runs the smoke check on the app inside the DMG. | Mount, drag to Applications, open. The app inside the DMG passes the same smoke check as the release build. |
| 7. `ci: build a draft release when a version tag is pushed` (publishes on push since [D5](#decisions-for-benny)) | A `release.yml` workflow on tags `vX.Y.Z` and `vX.Y.Z-rc.N`, on `macos-26` with the host release build. **Build job** (`contents: read`): fail unless the tag's `X.Y.Z` equals the workspace version, build and test as CI does, build and smoke-check the DMG with build number `run_number * 1000 + run_attempt`, and upload it with its SHA-256 as a workflow artifact. **Publish job** (`contents: write`, only this job): download that artifact, check its SHA-256, then create the release with `gh release create --draft --verify-tag`, adding `--prerelease` for `-rc.N`, or, when a draft for the tag already exists, replace its asset with `gh release upload --clobber`. Concurrency is one run per tag, newest wins. Neither job pushes, and both check out with `persist-credentials: false`. A tag ruleset limits who can create or move version tags. | Tagging `v0.1.0-rc.1` on a reviewed `main` commit produces a draft prerelease whose DMG and SHA-256 match the smoke-checked artifact. Rerunning only the publish job updates the same draft. (Since [D5](#decisions-for-benny), the release is published once its assets are in, and a rerun can update only a draft that an earlier run left. A newer run queued behind one that published is refused, so a fix needs a new tag.) |
| 8. `docs: add install, upgrade, rollback, and uninstall steps` | **Install.** Download the DMG with `gh release download` or a browser, drag Kanban to Applications, and eject the DMG. Then open `/Applications/Kanban.app`; if Gatekeeper blocks it, choose **Open Anyway** in Privacy & Security. Finally, run the guide. **Upgrade.** Quit Kanban, then back up the data directory and `~/.kanban/bin`, including `.kanban-tools.json`. Replace the app and reopen it; PR 4 replaces the tools. **Rollback.** Reinstall the previous DMG and restore the `~/.kanban/bin` backup, because D1 never downgrades. If the newer version wrote logs the old one cannot replay, restore the data directory backup too. Check that a fresh hook event arrives. **Uninstall.** Quit Kanban, and read the data directory from Settings. Run `~/.kanban/bin/kan hooks uninstall --agent claude --agent codex` by absolute path, with the same `HOME`, `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` the guide used, and confirm both agent configs no longer contain Kanban's handlers. Delete the app, `~/.kanban/bin/kan`, `~/.kanban/bin/kanban-hook`, and `.kanban-tools.json`, but nothing else under `~/.kanban`. **Delete the logs (optional).** As a separate step after a backup, delete the data directory that holds `events.jsonl`, `events.1.jsonl`, and `tasks.jsonl`. | Each step followed once on Benny's Mac with the rc draft, with results recorded as Passed, Failed, or Not run, in [PR 8 results](#pr-8-results). Records whether `gh release download` sets quarantine and whether each build needs **Open Anyway**. PR 9 repeats the walkthrough on a candidate before `v0.1.0` is tagged on its commit. |
| 9. Release 0.1.0 | Before publishing, on Benny's Mac:<br>1. **Clean up.** Quit and remove any old `swift/.build/Kanban.app` that still has the permanent ID, keep Dev for development, and eject DMGs after installing.<br>2. **Install the previous candidate.** Install `v0.1.0-rc.1`, cut from a `main` that includes PR 4, through a browser download. Run **Replace Tools** or the guide so `.kanban-tools.json` records the rc.1 pair, and check that it does. Allow Documents access and notifications. Record the active hook source paths, definitions, and Codex `/hooks` trust.<br>3. **Upgrade.** Tag the next candidate, `v0.1.0-rc.N`, on a `main` that includes D5's workflow, since a tag runs the workflow of its own commit, and confirm that its helpers' SHA-256 differ from rc.1's, so the upgrade really replaces them. Upgrade to its DMG, also downloaded through a browser, and record whether **Open Anyway** is needed again.<br>4. **Verify the upgrade.** The tools are replaced and the record is updated. Hook sources, definitions, and trust are unchanged. Fresh events arrive from Claude, from `codex exec`, and from an interactive Codex session with a `PermissionRequest` approval and an `Interrupt`.<br>5. **Documents.** The Documents grant survives and the branch binding holds for a worktree under `~/Documents`. If the grant is lost, re-granting must restore the binding and the README must say so. Otherwise, release is blocked.<br>6. **Notifications.** With Dev running, a warm click and a cold click each open the task in the installed app. Dev neither opens nor posts.<br>7. **Idle CPU.** Idle CPU is under 1%.<br>8. **Logs.** The candidate replays the existing `tasks.jsonl` and both retained event files to the same tasks and sessions as rc.1.<br>9. **Rollback.** Roll back to rc.1 with the README steps, then upgrade again.<br>Then tag `v0.1.0` on the candidate's commit. Its DMG is a new build of the same source, so install it once more and check that the app opens with the board and the tools are replaced. | Results recorded in [PR 9 results](#pr-9-results). |

Dependencies:

| PR | Needs |
| --- | --- |
| 1, 2, 5 | Nothing |
| 3 | Nothing |
| 4 | PRs 1 and 3, so the replacement compares bundle versions and Dev cannot reach the real tools |
| 6 | PRs 1 and 3 |
| 7 | PRs 4 and 6, so the first rc can test replacement |
| 8 | PRs 4 and 7 |
| 9 | PRs 1–8 |

## PR 8 results

Claude followed the README steps on Benny's Mac (macOS 26.5.1) on 2026-12-11, driving Finder, System Settings, and Kanban, with Benny answering the macOS dialogs. The starting install was a local build `0.1.0 (0)` from `make dmg`, with a recorded tool pair from an earlier build 0. The release was the `v0.1.0-rc.2` draft (build 2001).

| Step | Result |
| --- | --- |
| Back up tools and data | Passed: the README line printed `backed up` |
| Download through a browser | Passed: the DMG carried `com.apple.quarantine`, and `shasum -c` matched |
| Download with `gh release download` | Passed: only `com.apple.provenance`, no quarantine |
| Drag over the old app, eject | Passed: Finder asked to replace the older item |
| Gatekeeper | Passed, with a correction: the first launch showed a "not opened" dialog (**Done**), then **Open Anyway** in Privacy & Security and a confirmation. Every new copy from the browser download needed it again, including a reinstall of the same build. The README now says so |
| Tools on upgrade | Passed, twice: the recorded build 0 pair was replaced by build 2001 at launch, and Health's Version row said "updated automatically from Kanban 0.1.0 (build 0)" |
| Agent configs on upgrade and rollback | Passed: both files byte for byte unchanged |
| Fresh events after each upgrade | Passed: Claude events, and `codex exec` logged `SessionStart`, `UserPromptSubmit`, `Stop`, and `SessionEnd` |
| Roll back to build 0 and restore the tools backup | Passed: the pre-upgrade pair and record came back, and Health showed **Replace Tools** because that pair differs from the build 0 app's own copies, as it did before the upgrade. Health on the rolled-back app showed a Claude Code event "just now" through the restored hook; no Codex session was started on build 0 |
| Restore the data on rollback | Not run: rc.2 adds no task operation, so the README's condition was not met |
| Upgrade again after the rollback | Passed |
| Uninstall the hooks | Passed: `status` reported `not_connected` at the paths Settings showed, no `kanban-hook` remained, each config was backed up, and everything else in both configs was unchanged |
| Remove the app, tools, and preferences | Passed: the app moved to the Trash, `~/.kanban/bin` left empty with the rest of `~/.kanban` kept, and the optional `defaults delete` run |
| Remove the PATH entry | Not run: the reinstall needed the same line. `fish_user_paths` was universal, as the README assumes |
| Delete the logs | Not run: optional, and the logs were kept |
| Reinstall through the setup guide | Passed: with the preferences deleted, the guide opened on launch. Install, Install Hooks, Notifications already on. The Codex `hooks.json` was byte for byte the same as before the uninstall, and `codex exec` events arrived without a new `/hooks` trust |
| Stable release | Not run: there is no `v0.1.0` release until PR 9, which repeats the install, upgrade, and rollback on a candidate before tagging it |

Notes for PR 9:
- Opening the rolled-back build 0 brought up a macOS permission prompt that Benny allowed. Claude could not see its text; it may be the Documents prompt, which bears on PR 9 step 5. [PR 9 results](#pr-9-results) confirm that upgrades bring the Documents prompt back.
- A Terminal copy (`ditto`) from the quarantined DMG ran under App Translocation. Install by dragging in Finder.
- Whether an app from a `gh release download` launches without Gatekeeper was not tried; only its DMG's attributes were checked.

## PR 9 results

Claude ran the release check on Benny's Mac (macOS 26.5.1) on 2026-12-12, with Benny answering the macOS dialogs and driving the agents. The previous candidate was `v0.1.0-rc.2` (build 2001), installed in PR 8, rather than rc.1, which has no release. The upgrade candidate was `v0.1.0-rc.4` (build 4001), tagged on `ccc9fcd`, a `main` that includes D5's workflow.

| Step | Result |
| --- | --- |
| 1. Clean up | Passed: the old `swift/.build/Kanban.app` with the permanent ID went to the Trash, and no Kanban DMG was left mounted |
| 2. Previous candidate | Passed: `.kanban-tools.json` recorded the rc.2 pair (build 2001), and its SHA-256 matched the app's copies. Documents access and notifications were allowed in PR 8. The active hook sources were `~/.claude/settings.json`, with 10 Kanban hooks, and `~/.codex/hooks.json`, with 7. `kan doctor` found no problems, and the Codex `/hooks` trust was recorded |
| 3. Upgrade through a browser download | Passed: the DMG carried `com.apple.quarantine`, `shasum -c` matched, Benny installed it with Finder, and the first launch needed **Open Anyway** again |
| 3. Helpers differ from the previous candidate | Failed: rc.4's helpers are byte for byte the same as rc.2's, because no helper source changed between them. Benny chose to go on with rc.4 and rely on PR 8's replacement result |
| 4. Tools replaced on upgrade | Not run: rc.4's helpers are byte for byte the same as rc.2's, so there was nothing to replace and the record stayed at build 2001. PR 8 saw build 0 replaced by build 2001 |
| 4. Hooks unchanged | Passed: the same two sources stayed active and kept their SHA-256, and Codex `/hooks` showed the same trust as before |
| 4. Fresh events | Passed: Claude events; `codex exec` logged `SessionStart`, `UserPromptSubmit`, `Stop`, and `SessionEnd`; an interactive Codex session logged a `PermissionRequest` approval and an `Interrupt` |
| 5. Documents, branch display | Passed after re-granting: the upgrade brought back the Documents prompt, and once Benny allowed it the board showed the branch `main` for a session in `~/Documents`. The README's Upgrade step now says so |
| 5. Documents, branch binding | Passed: `kan new --here` on the feature branch `docs/pr9-results` bound a test task, and the board in rc.4 assigned that branch's sessions in `~/Documents` to it |
| 6. Notifications, warm click | Passed: with Dev running on fixture data, blocking a test task posted one notification, and clicking it opened the task in the installed app |
| 6. Notifications, cold click | Passed: with the notification left in Notification Center and the installed app quit, clicking it launched the installed app on the task. Dev neither opened nor posted |
| 7. Idle CPU | Passed: 0.0% in six samples 10 seconds apart |
| 8. Log replay of `tasks.jsonl` and `events.jsonl` | Passed: rc.4 showed the same tasks and task sessions as rc.2 with no bad lines. The only difference was a new ended Codex session from the check itself |
| 8. Log replay of `events.1.jsonl` | Not run: the log has not rotated yet, so the file does not exist |
| 9. Roll back to rc.2 | Passed: Claude quit Kanban, mounted the rc.2 DMG from `gh release download`, which has no quarantine, copied the app over the installed one with `ditto` rather than Finder, and ran the README's tools restore, which printed `restored`. rc.2 opened without a Documents prompt and showed the board, Health with no problems, the branch `main`, and fresh Claude events |
| 9. Restore the data on rollback | Not run: rc.4 adds no task operation, so the README's condition was not met |
| 9. Upgrade again | Passed: rc.4 was installed the same way, and the Documents prompt came back. After Benny allowed it, the board showed the branch `main` |
| Tag `v0.1.0` and install it | Passed: `v0.1.0` was tagged on `ccc9fcd` and published as the latest release (build 5001). After the README backup, Claude installed its DMG from `gh release download` over rc.4 with `ditto`. The app opened with the board, Benny allowed the Documents prompt again, and the board showed the branch `main`. `kan doctor` found no problems |
| Tools replaced by `v0.1.0` | Not run: its helpers are byte for byte the same as rc.2's and rc.4's, so the record stayed at build 2001 |

Notes:
- Each browser-downloaded build needed **Open Anyway**, as in PR 8.
- Each move to a newer build brought back the Documents prompt, including rc.4 a second time after it had been allowed once. Opening rc.2 again did not.
- The tools restore moved the pre-rollback tools directory to `~/.kanban/bin.newer`. The README's restore command stops while that folder exists, so it was moved to the Trash afterwards.
- The Documents note is in the README on `main`, which the release notes link to, not in the tested commit `ccc9fcd`. The app and DMG do not include the README.

## Versioning

- **Semantic versions,** starting at 0.1.0. While the version is below 1.0, a minor bump marks a change Benny must act on, and a patch is everything else.
- **Minor bumps.** These get a note in the [upgrade steps](install.md#upgrade):
  - **A changed hook handler definition.** Any field Codex hashes counts, not only the command. The note says to review it and re-trust it in Codex's `/hooks`.
  - **A new task `op`.** An older `kan` drops that line and can then append ops based on an incomplete ledger.
- **Patches.** A new event field or event name is a patch only when the previous release replays a log containing it to the same result: no new session, no change to any session's state, `last_event_ms`, `cwd`, `transcript_path`, or `tmux_pane`, the same tasks, and the same bad-line counts. Otherwise it is a minor bump.
- **Tags.** `vX.Y.Z` must equal the workspace version, and `vX.Y.Z-rc.N` is a prerelease of it. `CFBundleVersion` grows with every release build, including retries.

## Risks

| Risk | Mitigation |
| --- | --- |
| An upgrade changes a hook definition and Codex silently skips that handler | Treat whole handler definitions as a public interface (see Versioning). PR 4 never rewrites hooks. PR 9 compares sources, definitions, and trust before and after, and triggers `PermissionRequest` and `Interrupt`. |
| A development build changes the real data, tools, or hooks | PR 3 gives Dev fixed roots, refuses real destinations after resolving symlinks, and tests it with before and after hashes. Dev checks the links and overrides that exist when it starts or sets up. A path swapped between that check and the write, and a hard link to a real log, are out of scope: the guard is against mistakes, not another process racing Dev. Dev also never starts a login shell, since the user's startup files can write anywhere. |
| A failed tool replacement leaves `kan` and `kanban-hook` from different builds | PR 4 stages both, locks, and recovers at the next launch |
| Two copies of the app post twice or open the wrong copy | PR 3: Dev posts nothing and has its own ID; PR 9 removes old copies with the permanent ID |
| Gatekeeper blocks a browser download | **Open Anyway** step in PR 8; PR 9 installs from browser downloads on purpose |
| A new ad-hoc signature at each release makes macOS forget a privacy grant | PR 9 tests an Allow across an upgrade. A lost grant passes only if re-granting restores the binding and the README says so. |
| A release is published that was never installed | Candidates are prereleases, so nothing points people at them as the latest. PR 9's checks run on a candidate, and `v0.1.0` is tagged on that commit only after they pass. A broken release is fixed with a new tag, since the workflow never changes a published one. Candidates are optional since 2026-12-21, and a release without one takes this risk ([D7](#decisions-for-benny)) |
| The release workflow can write to the repository | Only the publish job gets `contents: write`; no push; tag ruleset; `--verify-tag` |
| The release workflow can write to the Homebrew tap | The token can write only the contents of `benny123tw/homebrew-tap`, and only the cask job gets it. The job runs only for a stable tag |
| A rollback leaves the newer tools active, or runs an older `kan` over ops it does not know | The [rollback steps](install.md#roll-back) restore the `~/.kanban/bin` backup and, when needed, the data backup |

## Decisions for Benny

| ID | Question | Options | Decision |
| --- | --- | --- | --- |
| D1 | When the bundled tools differ from `~/.kanban/bin` at launch | **A.** Replace automatically only when both files match the record of the pair Kanban last installed and the bundle is newer: a higher version, or the same version with a higher build number. Anything else waits for **Replace Tools**. **B.** Always wait for **Replace Tools**. **C.** (first draft) Replace unless the installed `kan --version` is newer. | A, revised from C after the Codex review. C would overwrite wrappers, symlinks, and hand-built tools. Same-version builds are ordered by build number, and an equal one waits. |
| D2 | Development builds | **A.** "Kanban Dev" with ID `io.github.benny123tw.kanban.dev`, fixed data and setup roots of its own that overrides and symlinks cannot redirect to real files, and no system notifications. `make release` builds the permanent ID. **B.** (first draft) Dev ID, but the real data directory, posting nothing unless started with `--data-dir`. **C.** Keep one ID and document "quit one before opening the other". | A, revised from B after the Codex review. B still let Dev rotate the real logs, write task ops, and overwrite the real tools and hooks. |
| D3 | App icon in 0.1.0 | **A.** Yes, PR 5. **B.** Later. | A. |
| D4 | Architecture | **A.** Apple silicon only. **B.** Universal. | A. The only user is on Apple silicon, the smoke test already requires arm64, and universal doubles the Rust build. |
| D5 | When a release becomes public, and where its notes come from (2026-12-12) | **A.** Publish when the tag is pushed, with notes from git-cliff over the conventional commit titles since the previous tag. **B.** Keep drafts that Benny publishes after the release check (the 2026-12-10 plan). **C.** changelogithub instead of git-cliff. | A. Benny found the drafts and their one-line notes too plain. C creates and edits the release itself with a token, so it would run in the job that can write and compete with the publish script; git-cliff only writes Markdown, in a job that reads. |
| D6 | Homebrew (2026-12-14) | **A.** An own tap, `benny123tw/homebrew-tap`. **B.** A Developer ID and notarization, then the official `homebrew/cask`. | A. `homebrew/cask` accepts only apps that pass Gatekeeper, and notarizing costs USD 99 a year. It also wants better-known projects than Kanban is now, so notarizing alone would not get Kanban in. If B follows, a `tap_migrations.json` in the tap moves existing installs. See [Homebrew cask](#homebrew-cask). |
| D7 | Whether a release needs a candidate first (2026-12-21) | **A.** Yes: the workflow refuses `vX.Y.Z` unless its commit has a `vX.Y.Z-rc.N` tag (the rule since 2026-12-12). **B.** No: a candidate is there for changes worth trying from a real DMG first. | B. Benny is the only user, and a candidate costs another release build and install each time. |
