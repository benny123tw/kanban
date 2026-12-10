# Release plan for kanban 0.1.0

Claude drafted this plan on 2026-12-10, after M3 closed, and Grok reviewed it against the code. Benny accepted every recommendation in the [decisions table](#decisions-for-benny) on 2026-12-10.

## Goal and scope

Benny installs Kanban from a DMG by dragging it into Applications, and upgrades it the same way without breaking his hooks, his data, or Codex's trust. The release is for Benny only, so it ships ad-hoc signed, without a Developer ID or notarization.

| In this release | Source |
| --- | --- |
| One version number for the app, `kan`, and `kanban-hook` | No single source today |
| A release build with the permanent bundle ID, packaged as a DMG with an Applications link | Benny, 2026-12-10 |
| A GitHub Release with the DMG, built when a `v*` tag is pushed | Benny, 2026-12-10 |
| Replace outdated tools in `~/.kanban/bin` after an upgrade | [#58](https://github.com/benny123tw/kanban/issues/58) |
| Idle CPU under 1% | [#54](https://github.com/benny123tw/kanban/issues/54), DESIGN §1 goal 6 |
| A development build that cannot be mistaken for the installed app | Found while planning |
| README install, upgrade, and uninstall steps | Missing today |

Not in this release: a Developer ID, notarization, automatic updates (Sparkle), a Homebrew cask, and an Intel build. They become worth doing when someone other than Benny installs Kanban. The other open issues ([#49](https://github.com/benny123tw/kanban/issues/49), [#59](https://github.com/benny123tw/kanban/issues/59)–[#62](https://github.com/benny123tw/kanban/issues/62)) can land before or after 0.1.0 and do not block it.

## Facts that shape the plan

- **Versions.** The version lives in two places that nothing keeps in step: `version = "0.1.0"` in the workspace `Cargo.toml`, shared by every crate and printed by `kan --version`, and `CFBundleShortVersionString` 0.1.0 with `CFBundleVersion` 1 in `swift/Info.plist`. There are no tags.
- **The bundle.** `make -C swift app` builds `swift/.build/Kanban.app` for the host architecture, ad-hoc signs the bundle and the two helpers in `Contents/Helpers` with `codesign -s -`, and verifies it ([bundle-app.sh](../swift/scripts/bundle-app.sh)). It copies only the executable, `Info.plist`, and the helpers, and there is no asset catalog or icon.
- **CI.** CI builds and smoke-tests this bundle on `macos-26` when Mac paths change, using Xcode 26.5 when `Xcode_26.5.app` is installed and the runner default otherwise ([ci.yml](../.github/workflows/ci.yml)). `make smoke` requires the ID `io.github.benny123tw.kanban` and an arm64 executable ([smoke-app.sh](../swift/scripts/smoke-app.sh)). CI runs with `contents: read` and `persist-credentials: false`.
- **Installed tools.** The setup guide copies the tools once and afterwards reports any existing file as Installed. Health and Settings compare `~/.kanban/bin` with the bundle byte for byte, and **Reinstall Tools** replaces both through `install_tools`, which stages and renames. Health's warning points at the guide instead ([#58](https://github.com/benny123tw/kanban/issues/58)). Two builds of the same version can differ in bytes, so a version comparison alone misses the usual case.
- **Codex trust.** Codex trusts each hook handler by its definition. Replacing the binary keeps trust; changing the command string drops that handler until the user re-trusts it (M3 closeout). So the installed command `$HOME/.kanban/bin/kanban-hook --agent <agent>` is a public interface.
- **Log compatibility.** Both logs carry `v: 1`. An event with unknown fields or a higher `v` still parses and folds, and an unknown event name is ignored ([schema.rs](../crates/kanban-core/src/schema.rs)). An unknown task `op` fails to parse, so an older `kan` drops that line, counts it as bad, and Health warns ([task.rs](../crates/kanban-core/src/task.rs)).
- **Two copies.** A development build and an installed app would share the bundle ID `io.github.benny123tw.kanban` and the data directory `~/Library/Application Support/kanban`. There is no single-instance guard, so both would watch the same logs and post every notification. Launch Services may also open or route a notification click to either copy. A second bundle ID separates Launch Services and privacy grants but still posts twice, because the data directory is shared.
- **Gatekeeper.** Downloads through a browser get the quarantine attribute, and Gatekeeper then blocks an app that is not notarized until the user allows it in System Settings › Privacy & Security. Whether `gh release download` sets quarantine is unverified.
- **Privacy grants across signatures.** In the closeout, a Documents denial survived a rebuild with a new ad-hoc signature. Whether an Allow survives one is untested.
- **Platform.** Benny's Mac is Apple silicon and the app requires macOS 26.

## PR sequence

| PR | Change | Acceptance |
| --- | --- | --- |
| 1. `build: derive the app version from the workspace` | `bundle-app.sh` writes `CFBundleShortVersionString` from the workspace version (`cargo metadata`), and `CFBundleVersion` from a build number passed in (CI run number, `0` locally). The About window and `kan --version` show the same version. A test fails if `swift/Info.plist` carries its own version. | `make -C swift app` then `defaults read` on the bundle shows the workspace version. Bumping `Cargo.toml` alone changes both. |
| 2. `perf(app): stop the working glyph from using CPU when idle` | [#54](https://github.com/benny123tw/kanban/issues/54) as written: find what keeps animating after the board closes, then animate only visible working glyphs. | The issue's done-when, measured the same way as M3 PR 9 and recorded in the PR. |
| 3. `feat(app): replace outdated tools after an upgrade` | [#58](https://github.com/benny123tw/kanban/issues/58). At launch, when either helper in `~/.kanban/bin` differs in bytes from the bundle's, follow [D1](#decisions-for-benny), using `install_tools`. Never execute `kanban-hook` to read its version, and never rewrite `hooks.json` or `settings.json`. Health's warning names the action that actually replaces the tools. | Installing a different build of the same version over an older one leaves matching tools and byte-identical `hooks.json` and `settings.json`, and a `codex exec` run still logs all its hooks. A bundle older than the installed `kan` replaces nothing. |
| 4. `build: separate development builds from the installed app` | Follows [D2](#decisions-for-benny). Adds `make -C swift release`, which builds Kanban with the permanent ID, and points `make smoke` at it. | The installed app and a development build can run at once without double notifications, and a notification click opens the copy that posted it. `make smoke` passes on the release build. |
| 5. `feat(app): add an app icon` | Only if [D3](#decisions-for-benny) says yes. Designed by Claude as an artifact first. `bundle-app.sh` installs an `.icns` into `Contents/Resources` and `Info.plist` names it in `CFBundleIconFile`. | Finder, the Dock, and the DMG show the icon. |
| 6. `build: package the app as a DMG` | `make -C swift dmg` builds the release target, then makes `Kanban-<version>.dmg` with `hdiutil`: the signed app copied as is (no second `codesign`), a link to `/Applications`, and no background image. CI builds the DMG on Mac changes and checks that it mounts and that the app inside passes `codesign --verify --strict`. | Mount, drag to Applications, open. The first launch from a locally built DMG shows no Gatekeeper prompt. |
| 7. `ci: publish a release when a version tag is pushed` | A `release.yml` workflow on `v*` tags, running on `macos-26` with the host release build (no Rust `--target`): fail unless the tag matches the workspace version, build and test as CI does, build the DMG, and create a GitHub Release with the DMG and generated notes. It asks only for `contents: write`, checks out with `persist-credentials: false`, and never pushes. A tag with a prerelease suffix makes a draft. | A test tag such as `v0.1.0-rc.1` produces a draft release whose DMG installs. |
| 8. `docs: add install, upgrade, and uninstall steps` | README: download with `gh release download` or the browser, drag to Applications, allow it once in Privacy & Security if Gatekeeper blocks it, and run the guide. Upgrade: quit, replace, reopen, and let PR 3 replace the tools. Uninstall: `kan hooks uninstall --agent claude --agent codex`, then delete the app, `~/.kanban`, and the data directory (`~/Library/Application Support/kanban`, or `KANBAN_HOME` when it is set). Records whether `gh release download` sets quarantine. | Each step followed once on Benny's Mac, with results recorded as Passed, Failed, or Not run. |
| 9. Release 0.1.0 | Publish `v0.1.0` and install it from the published DMG into `/Applications`. Allow Documents access, then upgrade over it from a newly signed release candidate DMG and record whether the grant remains. Rerun the M3 closeout's real-agent check on the installed copy. | Results recorded in this file. |

Dependencies:

| PR | Needs |
| --- | --- |
| 1, 2, 5 | Nothing |
| 3 | PR 1, because the downgrade guard compares the app's version with `kan --version` |
| 4 | Nothing; PR 6 must then package its release target |
| 6 | PRs 1 and 4 |
| 7 | PR 6 |
| 8 | PRs 3 and 6 |
| 9 | PRs 1, 3, 4, 6, 7, 8, and 5 if D3 is yes |

## Versioning

- Semantic versions, starting at 0.1.0. While the version is below 1.0, a minor bump marks a change Benny must act on, and a patch is everything else.
- **Minor bumps.** A new hook command string, and a new task `op`, because an older `kan` drops that line and Health reports it. Both get a README note.
- **Patches.** A new event field or event name, because older readers still fold the event or ignore it.
- **Tags.** The tag `vX.Y.Z` must equal the workspace version. `CFBundleVersion` is the CI run number for releases, so each published build sorts after the last.

## Risks

| Risk | Mitigation |
| --- | --- |
| An upgrade changes the hook command and Codex silently skips the changed handlers | Treat the command as a public interface (see Versioning). PR 3 never rewrites hook definitions. |
| Two copies of the app post duplicate notifications or open the wrong copy | PR 4 |
| Gatekeeper blocks a browser download | README step in PR 8; `gh release download` as the documented path if it avoids quarantine |
| A new ad-hoc signature at each release makes macOS forget a privacy grant | PR 9 tests an Allow across an upgrade. If it is lost, document the prompt in the README. |
| The release workflow can write to the repository | Only `release.yml` gets `contents: write`, with pinned actions, `persist-credentials: false`, no push, and only tag triggers |

## Decisions for Benny

| ID | Question | Options | Recommendation |
| --- | --- | --- | --- |
| D1 | When the bundled tools differ from `~/.kanban/bin` at launch | **A.** Replace both automatically unless `~/.kanban/bin/kan --version` is newer than the app, and show what changed in Settings. **B.** Show a banner with **Replace Tools** and replace nothing until clicked. | A. Kanban owns `~/.kanban/bin`, the guide already asked once, and stale tools drop newer task ops. Never downgrade automatically. |
| D2 | Development builds | **A.** `make -C swift app` builds "Kanban Dev" with ID `io.github.benny123tw.kanban.dev` and posts no notifications unless started with `--data-dir`, and `make -C swift release` builds the permanent ID. **B.** Keep one ID and document "quit one before opening the other". | A. Launch Services and privacy grants keep the two apart, and only one copy posts for the real data. Closeout checks run on the release build. |
| D3 | App icon in 0.1.0 | **A.** Yes, PR 5. **B.** Later. | A. The DMG and Dock show the generic icon without it, and it is small. |
| D4 | Architecture | **A.** Apple silicon only. **B.** Universal. | A. The only user is on Apple silicon, the smoke test already requires arm64, and universal doubles the Rust build. |
