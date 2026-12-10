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
| A draft GitHub Release with the DMG, built when a version tag is pushed, and published only after the downloaded DMG passes the release check | Benny, 2026-12-10 |
| README install, upgrade, rollback, and uninstall steps | Missing today |

Not in this release: a Developer ID, notarization, automatic updates (Sparkle), a Homebrew cask, and an Intel build. They become worth doing when someone other than Benny installs Kanban. The other open issues ([#49](https://github.com/benny123tw/kanban/issues/49), [#59](https://github.com/benny123tw/kanban/issues/59)–[#61](https://github.com/benny123tw/kanban/issues/61)) can land before or after 0.1.0 and do not block it.

## Facts that shape the plan

- **Versions.** Since PR 1, `bundle-app.sh` writes `CFBundleShortVersionString` from the `kanban-cli` package's version, which is the workspace version that `kan version` prints, and `CFBundleVersion` from `KANBAN_BUILD_NUMBER`. Apple requires both to be numeric, so the workspace version must be `X.Y.Z` and a prerelease suffix can live only in the tag. GitHub keeps the same `run_number` when a run is retried.
- **The bundle.** `make -C swift app` builds `swift/.build/Kanban.app` for the host architecture, ad-hoc signs the bundle and the two helpers in `Contents/Helpers` with `codesign -s -`, and verifies it ([bundle-app.sh](../swift/scripts/bundle-app.sh)). It copies only the executable, `Info.plist`, and the helpers, and there is no asset catalog or icon.
- **CI.** CI builds and smoke-tests this bundle on `macos-26` when Mac paths change, using Xcode 26.5 when `Xcode_26.5.app` is installed and the runner default otherwise ([ci.yml](../.github/workflows/ci.yml)). The path filter misses `crates/kanban-cli` and `crates/kanban-hook`, although both are bundled. `make smoke` requires the ID `io.github.benny123tw.kanban` and arm64 executables ([smoke-app.sh](../swift/scripts/smoke-app.sh)). CI runs with `contents: read` and `persist-credentials: false`. A job can still reach its token through `github.token`.
- **Installed tools.** The setup guide reports a tool as Installed when an executable non-directory sits at its path, so it never notices a stale one. Health and Settings compare `~/.kanban/bin` with the bundle byte for byte, and **Reinstall Tools** replaces both through `install_tools`. That function replaces each file separately: each rename is atomic, but a failure on the second leaves a mixed pair. It also follows a symlink when it reads the destination. Health's warning points at the guide instead of **Reinstall Tools** ([#58](https://github.com/benny123tw/kanban/issues/58)). Two builds of the same version can differ in bytes, and nothing records which files Kanban put there.
- **Setup and data locations.** The app reads the data directory from `--data-dir`, otherwise `KANBAN_HOME`, otherwise `~/Library/Application Support/kanban`. Setup, tool replacement, and hook installation use the real home unless `KANBAN_SETUP_HOME` is set. So a build opened on fixture data still installs into the real `~/.kanban/bin` and agent configs.
- **Codex trust.** Codex trusts each hook handler by its whole definition, not only the command. Replacing the binary kept trust. Changing the command string dropped that handler until it was re-trusted (M3 closeout). The installer can rewrite a handler to repair its timing, and Health reports configured hooks without knowing whether Codex trusts them. The closeout's `codex exec` runs exercised four of the seven configured Codex events; interactive approval and interrupt were covered separately.
- **Log compatibility.** Both logs carry `v: 1`. An event with a higher `v` still parses when its known fields keep their types. An unknown event name has no transition in an older reader, but it can still create a session, advance `last_event_ms`, and update metadata ([schema.rs](../crates/kanban-core/src/schema.rs), [session.rs](../crates/kanban-core/src/session.rs)). An older `kan` drops an unknown task `op` as a bad line and Health reports it. But that `kan` can still append ops based on a ledger that is missing the dropped line ([task.rs](../crates/kanban-core/src/task.rs)).
- **Two copies.** A development build and an installed app would share the bundle ID and the data directory. There is no single-instance guard, so both would watch the same logs and either could post a newly eligible notification. Each starts from a quiet baseline. Launch Services may open, or route a notification click to, either copy. A notification carries only a task ID, so a cold click opens the default data directory.
- **Gatekeeper.** A browser download gets the quarantine attribute, and Gatekeeper then blocks an app that is not notarized. The user has to try to open it, then choose **Open Anyway** in System Settings › Privacy & Security. Whether `gh release download` sets quarantine is unverified, and so is whether a replacement needs **Open Anyway** again.
- **Privacy grants across signatures.** In the closeout, a Documents **denial** survived a rebuild with a new ad-hoc signature. Whether an Allow survives one is untested.
- **Platform.** Benny's Mac is Apple silicon and the app requires macOS 26. UniFFI already builds with `--target aarch64-apple-darwin`; the helpers build for the host.

## PR sequence

| PR | Change | Acceptance |
| --- | --- | --- |
| 1. `build: derive the app version from the workspace` | `bundle-app.sh` writes both bundle versions, rejects a non-numeric version or build number, and smoke checks them; CI passes its run number. | Merged as [#65](https://github.com/benny123tw/kanban/pull/65) once CI passes. |
| 2. `perf(app): stop the working glyph from using CPU when idle` | [#54](https://github.com/benny123tw/kanban/issues/54) as written: find what keeps animating after the board closes, then animate only visible working glyphs. | The issue's done-when, measured the same way as M3 PR 9 and recorded in the PR. |
| 3. `build: isolate development builds` | Follows [D2](#decisions-for-benny). `make -C swift app` builds "Kanban Dev" with ID `io.github.benny123tw.kanban.dev`. By default it uses its own data directory (`~/Library/Application Support/kanban-dev`) and its own setup home, so setup, **Reinstall Tools**, and hook installs never touch the real `~/.kanban/bin`, `~/.claude/settings.json`, or `~/.codex/hooks.json`. It posts no system notifications. `make -C swift release` builds Kanban with the permanent ID, and `make smoke` checks the release build. The Mac CI path filter adds `crates/kanban-cli/**` and `crates/kanban-hook/**`. | **Dev stays out of real data:** with the real data, tools, and agent configs hashed before and after, a Dev build runs setup, **Reinstall Tools**, and a refresh, and nothing real changes. **Both copies run:** the installed app and Dev run at once, and only the installed app posts. **Smoke:** `make smoke` passes on the release build. |
| 4. `feat(app): replace outdated tools Kanban installed` | Follows [D1](#decisions-for-benny), for [#58](https://github.com/benny123tw/kanban/issues/58). Every install records the pair it wrote (version, build number, SHA-256 of each file) in `~/.kanban/bin/.kanban-tools.json`. At launch, if both files match that record and the bundle's pair differs and is not older, Kanban replaces them without asking and says so in Settings. Anything else gets a **Replace Tools** action and is left alone until it is used: an unrecorded pair, a symlink, a wrapper, a mixed pair, or a newer pair. Replacement stages both files, then renames them, under a lock shared with setup and **Reinstall Tools**. If a pair is left half-replaced, the next launch finishes or rolls it back. Health's warning names the action that replaces the tools. Hook definitions are never rewritten, and `kanban-hook` is never executed to read a version. | **Upgrade:** installing a different build over a recorded pair leaves a matching pair. Both agent configs are byte for byte unchanged, and fresh events arrive from Claude and from both `codex exec` and an interactive Codex session. **Unrecognized pair:** a hand-copied pair shows **Replace Tools** and stays untouched. **Older bundle:** a bundle older than the recorded pair replaces nothing. **Forced failure:** making the second rename fail leaves a working pair after the next launch. |
| 5. `feat(app): add an app icon` | Designed by Claude as an artifact first. `bundle-app.sh` installs an `.icns` into `Contents/Resources` and `Info.plist` names it in `CFBundleIconFile`. | Finder, the Dock, and the DMG show the icon. |
| 6. `build: package the app as a DMG` | `make -C swift dmg` builds the release target, then makes `Kanban-<version>.dmg` with `hdiutil`: the signed app copied as is, without signing it again, plus a link to `/Applications` and no background image. CI builds the DMG on Mac changes, mounts it, and runs the smoke check on the app inside the DMG. | Mount, drag to Applications, open. The app inside the DMG passes the same smoke check as the release build. |
| 7. `ci: build a draft release when a version tag is pushed` | A `release.yml` workflow on tags `vX.Y.Z` and `vX.Y.Z-rc.N`, on `macos-26` with the host release build. **Build job** (`contents: read`): fail unless the tag's `X.Y.Z` equals the workspace version, build and test as CI does, then build and smoke-check the DMG. Its build number combines `run_number` and `run_attempt` so a retry gets a new one. **Publish job** (`contents: write`, only this job): uploads that exact DMG to a **draft** release with `gh release create --verify-tag`, marked prerelease for `-rc.N`. Neither job pushes, and both check out with `persist-credentials: false`. A tag ruleset limits who can create or move version tags. | Tagging `v0.1.0-rc.1` on a reviewed `main` commit produces a draft prerelease whose DMG installs. |
| 8. `docs: add install, upgrade, rollback, and uninstall steps` | **Install:** download the draft's DMG with `gh release download` or a browser; if Gatekeeper blocks it, try to open it once and choose **Open Anyway** in Privacy & Security; drag to Applications; run the guide. **Upgrade:** quit, replace, reopen; PR 4 replaces the tools. **Rollback:** reinstall the previous DMG, and if the new version wrote task ops the old one does not know, restore the data directory from the backup taken before upgrading. **Uninstall:** quit Kanban; run `~/.kanban/bin/kan hooks uninstall --agent claude --agent codex` by absolute path with the same config overrides used to install; confirm both agent configs no longer contain Kanban's handlers; delete the app and `~/.kanban`. Deleting the data directory (`~/Library/Application Support/kanban`, or `KANBAN_HOME`, or a `--data-dir` in use) is a separate, optional step after a backup. Records whether `gh release download` sets quarantine. | Each step followed once on Benny's Mac against PR 7's draft DMG, with results recorded as Passed, Failed, or Not run. |
| 9. Release 0.1.0 | Before publishing, on Benny's Mac:<br>1. **Clean up.** Quit and remove any old `swift/.build/Kanban.app` that still has the permanent ID, keep Dev for development, and eject DMGs after installing.<br>2. **Install the earlier build.** Install `v0.1.0-rc.1` from its draft through a browser download, allow Documents access and notifications, and record the active hook definitions and Codex trust.<br>3. **Upgrade.** Tag `v0.1.0` and upgrade to its draft DMG, also downloaded, with a new signature.<br>4. **Verify the upgrade.** The Documents grant and the branch binding hold for a worktree under `~/Documents`, the tools are replaced, the hook definitions and trust are unchanged, and fresh events arrive from Claude and from both kinds of Codex session.<br>5. **Notifications.** Click a notification warm and cold, with Dev running.<br>6. **Idle CPU.** Idle CPU is under 1%.<br>7. **Logs.** 0.1.0 replays the existing `tasks.jsonl` and both retained event files.<br>Then publish that same draft without rebuilding. | Results recorded in this file. |

Dependencies:

| PR | Needs |
| --- | --- |
| 1, 2, 5 | Nothing |
| 3 | Nothing |
| 4 | PRs 1 and 3, so the replacement compares bundle versions and Dev cannot reach the real tools |
| 6 | PRs 1 and 3 |
| 7 | PR 6 |
| 8 | PRs 4 and 7 |
| 9 | PRs 1–4, 6–8, and 5 |

## Versioning

- **Semantic versions,** starting at 0.1.0. While the version is below 1.0, a minor bump marks a change Benny must act on, and a patch is everything else.
- **Minor bumps.** These get a README note:
  - **A changed hook handler definition.** Any field Codex hashes counts, not only the command. The note says to review it and re-trust it in Codex's `/hooks`.
  - **A new task `op`.** An older `kan` drops that line and can then append ops based on an incomplete ledger.
- **Patches.** A new event field or event name is a patch only after replaying a log with it through the previous release shows no change to existing sessions and tasks. Otherwise it is a minor bump.
- **Tags.** `vX.Y.Z` must equal the workspace version, and `vX.Y.Z-rc.N` is a prerelease of it. `CFBundleVersion` grows with every release build, including retries.

## Risks

| Risk | Mitigation |
| --- | --- |
| An upgrade changes a hook definition and Codex silently skips that handler | Treat whole handler definitions as a public interface (see Versioning). PR 4 never rewrites hooks, and PR 9 compares definitions and trust before and after. |
| A development build changes the real data, tools, or hooks | PR 3 isolates Dev by default and tests it with before and after hashes |
| A failed tool replacement leaves `kan` and `kanban-hook` from different builds | PR 4 stages both, locks, and recovers at the next launch |
| Two copies of the app post twice or open the wrong copy | PR 3: Dev posts nothing and has its own ID; PR 9 removes old copies with the permanent ID |
| Gatekeeper blocks a browser download | **Open Anyway** step in PR 8; PR 9 installs from browser downloads on purpose |
| A new ad-hoc signature at each release makes macOS forget a privacy grant | PR 9 tests an Allow across an upgrade. If it is lost, the README says so. |
| A release is published that was never installed | Releases are drafts until PR 9's checks pass on the downloaded DMG |
| The release workflow can write to the repository | Only the publish job gets `contents: write`; no push; tag ruleset; `--verify-tag` |
| A rollback runs an older `kan` over ops it does not know | README rollback step restores the matching data backup |

## Decisions for Benny

| ID | Question | Options | Decision |
| --- | --- | --- | --- |
| D1 | When the bundled tools differ from `~/.kanban/bin` at launch | **A.** Replace automatically only when both files match the record of the pair Kanban last installed and the bundle is not older. Anything else waits for **Replace Tools**. **B.** Always wait for **Replace Tools**. **C.** (first draft) Replace unless the installed `kan --version` is newer. | A, revised from C after the Codex review. C would overwrite wrappers, symlinks, and hand-built tools, and same-version builds have no order. |
| D2 | Development builds | **A.** "Kanban Dev" with ID `io.github.benny123tw.kanban.dev`, its own data directory and setup home by default, and no system notifications. `make release` builds the permanent ID. **B.** (first draft) Dev ID, but the real data directory, posting nothing unless started with `--data-dir`. **C.** Keep one ID and document "quit one before opening the other". | A, revised from B after the Codex review. B still let Dev rotate the real logs, write task ops, and overwrite the real tools and hooks. |
| D3 | App icon in 0.1.0 | **A.** Yes, PR 5. **B.** Later. | A. |
| D4 | Architecture | **A.** Apple silicon only. **B.** Universal. | A. The only user is on Apple silicon, the smoke test already requires arm64, and universal doubles the Rust build. |
