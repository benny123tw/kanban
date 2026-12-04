# M2 plan for kanban

## Goal and scope

M2 delivers a local macOS 26 app that follows the same `events.jsonl` and `tasks.jsonl` logs as `kan`. An ad-hoc-signed `Kanban.app` provides a SwiftUI menu bar popover and one full window. Rust supplies typed UniFFI bindings, watches the logs through `notify` and FSEvents, and emits `on_notification` when an eligible task needs attention. Benny should be able to run `kan` in a terminal and see the resulting state in the app without reopening it. [Design §§7–10](DESIGN.md#7-rust-core-structure)

| View | M2 acceptance criteria |
| --- | --- |
| Board | One card per task in Needs you, Blocked, Working, Waiting for next, or Done. Rust supplies the rollup. Display stale, idle, and open tasks in Waiting for next and retain their status labels. Cards show ID, title, agent badges, session count, branch when known, and relative update time. |
| Needs you | Pin unfinished blocked tasks and tasks with a session needing input at the top of the window and popover. Show the block reason or permission text when available. Offer Open Task and Copy Resume Command when applicable. |
| Unassigned | Show a collapsed count by default. Expanding shows the sessions and offers a Create Task from Session action through Rust. Unassigned sessions generate no notifications. |
| Resume context | Show intent, latest task note, next step (`NEXT:` with the latest note as fallback), branch/worktree, and the task's sessions with agent, state, and last-active time. Copy the Rust-provided resume command. |
| Per-task timeline | Merge task operations, including notes, blocks, unblocks, claims, releases, done, and reopen, with session starts and ends or last activity. Use stable ordering for ties. |

M3 owns stored session-state transitions, drag-to-assign, manual intent and next-step edits, settings and health, `kan doctor`, and automatic log rotation. M2 reads logs that have already been rotated. Summarization, Jira/Gitea integration, syncing, running agents from the app, and public distribution are outside M2. The CLI remains the agent write interface. [Milestone table](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban)

## UniFFI interface

Use UniFFI `0.33.0` proc macros in a new `kanban-ffi` crate. This was still the latest published release on 2026-12-04. Rust declares the interface alongside the adapter with `setup_scaffolding!`, `Object`, `Record`, `Enum`, and `Error`. UDL would add a second declaration to maintain alongside these Rust types. The adapter maps owned values from the existing core records, keeping UniFFI dependencies out of `kanban-core`, `kanban-hook`, and `kanban-cli` and leaving the CLI JSON contract intact. Pin the library and bindgen to the same version in `Cargo.lock`. **UNVERIFIED** on this repo until the Swift import and callback smoke tests pass. [UniFFI proc macros](https://mozilla.github.io/uniffi-rs/latest/proc_macro/index.html), [UniFFI published versions](https://docs.rs/crate/uniffi/latest)

| Boundary type | M2 contract |
| --- | --- |
| `Board` object | `new(data_dir: Option<String>)` uses `Kanban::open_default()` when omitted. `data_dir()` returns the resolved path for display. `snapshot() -> Result<BoardSnapshot, BoardError>` reads a snapshot on demand before live mode and returns the latest published snapshot once live. `start(observer) -> Result<(), BoardError>` starts one subscription, with initial loading on the worker. `stop()` is idempotent and joins when called off the worker. Export methods with `&self`. |
| Action methods on `Board` | `create_task(title)` returns the new ID. `create_task_from_session(session_key, title)` delegates to the checked core action below. Swift invokes both actions off the main actor and surfaces typed errors. |
| Snapshot records | `BoardSnapshot { now_ms, tasks, unassigned, bad_event_lines, bad_task_lines }`, `TaskView`, `SessionView`, `Binding`, and `TaskNote` mirror the core read model. Preserve task IDs and session keys. `BoardNotification` carries `id`, `kind`, `task_id`, optional `session_key`, `title`, and `body`. Add `ResumeContext` and `TimelineEntry` records when their views land. PR 7 adds eligible notification IDs to the FFI snapshot using the existing core `BoardSnapshot::notifications()` projection. |
| Queries for detail | Implement `task_timeline(task_id)` and `resume_context(task_id)` in `kanban-core`. The FFI methods return `Result` and map the shared projections for Swift. Use the same projections for `kan show`'s human-readable detail and test them in Linux CI. In live mode, keep the needed projection inputs with the latest published snapshot so detail and selection share one revision. Swift reloads the selected detail on change and discards results for an older selection or revision. |
| Enums and errors | Map `SessionState`, `TaskStatus`, `TaskRollup`, `Assignment`, `TaskOpKind`, and `NotificationKind`. Add a `TimelineEntryKind` for timeline rows. Map core errors to `BoardError` with `Io`, `NotFound`, `Invalid`, and `Ambiguous` variants, add `Conflict` for a session already assigned, and use `Unavailable` before the first live snapshot. Use a `BoardIssue` record with a code and message for worker error callbacks. |

### Creating a task from an unassigned session

Add `Kanban::claim_as` with a `by: &str` parameter and keep `Kanban::claim` as the CLI entry point that supplies `"agent"`. Share the `ClaimTarget::New` operation builder with a checked `Kanban::create_task_from_session` action. The action writes `by = "user"` on both the create and claim operations in one `TaskStore::transact` call. Pass fresh session Git metadata through `set_git` on the claim so the existing rules bind a known non-default branch. [Claim and Git metadata](../crates/kanban-core/src/lib.rs), [Task store and bindings](../crates/kanban-core/src/task.rs)

Evaluate the full assignment against the ledger loaded under `tasks.lock`. Reuse board assignment rules for explicit claims, inherited `/clear` claims, and branch bindings. Read and fold the event logs and resolve fresh Git info for the target directory before acquiring the task lock. Check event file fingerprints around that read and again inside the transaction. If they changed, release the lock without writing and retry the preflight with a bounded retry budget. Return typed errors if the session disappeared, is already assigned, or the inputs keep changing. The task lock serializes task writers. Event hooks and Git worktree changes are independent, so the check uses the latest observed event and Git state. [Board assignment](../crates/kanban-core/src/board.rs)

### Shared detail projections

`TaskView.activity` currently omits release operations, and `TaskView.sessions` reports current assignment. The timeline projection must therefore replay task ops in log order to attribute a release to the previous explicit claim and include historical sessions referenced by that task's operations. A release with no attributable task stays unattributed. Use current session summaries plus those historical references, label an active session's final row Last Activity, and reserve full assignment history and intermediate session-state transitions for M3. Test same-millisecond ordering, reassignment, and release. [Task ledger](../crates/kanban-core/src/task.rs), [Board projection](../crates/kanban-core/src/board.rs)

### Callbacks and threading

```rust
#[uniffi::export(foreign)]
pub trait BoardObserver: Send + Sync {
    fn on_change(&self, revision: u64, snapshot: BoardSnapshot) -> Result<(), ObserverError>;
    fn on_notification(&self, notification: BoardNotification) -> Result<(), ObserverError>;
    fn on_error(&self, issue: BoardIssue) -> Result<(), ObserverError>;
}
```

Use `Arc<dyn BoardObserver>` and the UniFFI 0.33 `foreign` flag for the Swift-implemented callback. Export `ObserverError` as a UniFFI error and implement `From<uniffi::UnexpectedUniFFICallbackError>` so an unexpected Swift callback failure returns an error to the worker. Log callback failures without invoking `on_error` recursively. Whether UniFFI can carry a `BoardError` as a callback argument remains **UNVERIFIED**. The callback contract uses a `BoardIssue` record. [UniFFI 0.33 trait flags](https://raw.githubusercontent.com/mozilla/uniffi-rs/v0.33.0/uniffi_macros/src/export/attributes.rs), [UniFFI foreign call errors](https://mozilla.github.io/uniffi-rs/next/internals/foreign_calls.html)

- One Rust worker per running `Board` owns the watcher, file fingerprints, folding, git resolver, and notification comparisons. Assert `Board: Send + Sync`. The worker-owned resolver needs only `Send` and can keep its `RefCell`. Introduce `Mutex` and a `Sync` assertion only if the resolver is shared across threads. The FSEvents handler only marks data dirty and wakes the worker. Publish a fully built snapshot under a short lock, release it, then call `on_change` and any `on_notification` callbacks in that order from the worker. Report read errors via `on_error` and keep the last good snapshot for retry. [UniFFI object references](https://mozilla.github.io/uniffi-rs/latest/internals/object_references.html), [Current resolver](../crates/kanban-core/src/git.rs)
- Serialize start and stop and reject a duplicate start with a typed error. Install the watch before bootstrapping and reconcile again if a write arrives during that read. On stop, signal the worker and release locks before joining. If called from the worker, signal and return before attempting a join. Keep the subscription in its stopping state until the worker exits and drops the watcher and observer. `Board::drop` signals shutdown and returns immediately, so releasing it on the main actor cannot block on a join. The worker holds no strong reference back to `Board`. Swift callbacks enqueue values and return promptly, with no synchronous reentry into the board.
- Swift owns one `@MainActor @Observable` model for both scenes. Put the model and thread-safe bridge in a SwiftPM library target that `swift test` can import. The bridge sends owned callback values through a single ordered stream consumed on the main actor and holds no strong reference to the model. On quit, await `stop()` off the main actor and cancel the stream consumer. Use the initial `on_change` as the live baseline and discard callbacks from an obsolete subscription if the model restarts. Compile in Swift 6 mode and follow the generated signatures and `Sendable` conformances. If generated sources fail strict Swift 6 checks, use `swiftSettings: [.swiftLanguageMode(.v5)]` on `KanbanBindings` only. **UNVERIFIED** until PR 2 compiles the generated bindings and PR 6 exercises callback delivery and shutdown. [SwiftPM target settings](https://docs.swift.org/latest/documentation/packagedescription/target/), [Target-level Swift 5 example](https://docs.swift.org/main/documentation/swiftjavadocumentation/swiftpmplugin/)

## Watching the logs

Use `notify = "9"` only in `kanban-ffi`. The latest 9.x release as of 2026-12-04 is `9.0.0`, which requires Rust 1.91 and uses edition 2024. The workspace's Rust 1.96.0 toolchain supports both. The requirement allows compatible 9.x updates, and PR 6 records the exact resolved version in `Cargo.lock`. [Notify published versions](https://docs.rs/crate/notify/latest), [9.0.0 release notes](https://github.com/notify-rs/notify/releases/tag/notify-9.0.0), [9.0.0 workspace manifest](https://raw.githubusercontent.com/notify-rs/notify/notify-9.0.0/Cargo.toml)

Construct the watcher with `notify::recommended_watcher(handler)`, which passes `Config::default()` to `RecommendedWatcher::new(handler, config)`. Keep the default `macos_fsevent` feature and leave `macos_kqueue` disabled so `RecommendedWatcher` selects FSEvents on macOS. Notify 9 removed the legacy `fsevent-sys` feature alias. `Watcher::watch` still takes an explicit mode. Call `watch(data_dir, RecursiveMode::NonRecursive)` for the directory and its immediate children so replacement or creation of a log triggers a wake. All three logs sit directly in that directory. Register an absolute path because notify 9 preserves the registered root's path representation in events. Registering the same path again replaces its settings. [Notify 9.0.0 API and features](https://docs.rs/notify/9.0.0/notify/), [Watcher methods](https://docs.rs/notify/9.0.0/notify/trait.Watcher.html), [Notify 9 watcher source](https://docs.rs/notify/9.0.0/src/notify/lib.rs.html), [v8 to v9 migration guide](https://github.com/notify-rs/notify/blob/notify-9.0.0/docs/UPGRADING_V8_TO_V9.md)

Use the default event mask. Notify 9 adds `Config::with_event_kinds` for use with the explicit constructor. `Config` retains `Clone` and drops `Copy`. Check `Event::need_rescan()` before filtering paths or kinds, since a rescan can arrive without paths. FSEvents reports a changed stream root as a removal or rename-from event. Treat it as a directory change. Stream startup failures can return `ErrorKind::WatchStartFailed` and enter the same retry path as other watch failures. Native delivery in kanban remains **UNVERIFIED** until PR 6. [v8 to v9 migration guide](https://github.com/notify-rs/notify/blob/notify-9.0.0/docs/UPGRADING_V8_TO_V9.md)

The notify project ships `notify-debouncer-mini` and `notify-debouncer-full` 0.8.0 for notify 9. Mini coalesces changes per path and reports rescans as `DebouncedEventBatch::Rescan`. Full pairs renames and forwards the rescan flag with its events. Keep the worker's one 150 ms timer across all three logs. One wake is enough to check every fingerprint, so per-path batching and rename pairing add little to the full-refold design. [Mini debouncer API](https://docs.rs/notify-debouncer-mini/latest/notify_debouncer_mini/), [Full debouncer API](https://docs.rs/notify-debouncer-full/latest/notify_debouncer_full/), [v8 to v9 migration guide](https://github.com/notify-rs/notify/blob/notify-9.0.0/docs/UPGRADING_V8_TO_V9.md)

1. Debounce with one worker timer and a bounded wake queue. On the first dirty signal, schedule a check in 150 ms and coalesce further signals without moving the deadline. Treat paths for either active log, `events.1.jsonl`, directory changes, and ambiguous events as reasons to reconcile. A watcher error or rescan indication forces a full read. The worker also checks for file changes every two seconds and retries a missing or failed watch. An absent data directory yields an empty board until it appears.
2. On startup, each debounced wake, and each safety tick, stat `events.1.jsonl`, `events.jsonl`, and `tasks.jsonl`. Use device, inode, size, and modification time as the fingerprint and record missing files explicitly. When any fingerprint changes, reread and refold all three files from scratch, with `events.1.jsonl` before `events.jsonl`. Use the canonical core parsers and folds, including their handling of late events and same-millisecond `/clear` ordering. Recompute malformed-line counts on every full read. A partially written line may count as malformed until the next successful read sees the completed line. Live and on-demand reads use the same projection.
3. Recheck fingerprints after the full read. If they changed, keep the last good snapshot and schedule another pass. Handle append, truncation, same-size or larger replacement, deletion, and rename-and-create rotation using the same full replay. Automatic rotation remains in M3. Consider incremental tailing only if measurements on Benny's logs show replay is a bottleneck.
4. Keep the latest folded sessions and task ledger for time-based reprojection. Recompute age, stale state, and the Claude transcript fallback at least every 20 seconds. While a task-backed Claude session in `needs_input` is eligible for the transcript probe, also recheck on the two-second safety tick so a denial without a hook event clears promptly. Cache `Option<GitInfo>` per directory on the worker with a roughly 30-second TTL, refresh the cache on log changes, and refresh expired entries during reprojection so branch changes appear even when logs are quiet. Ignore changes to `now_ms` alone when deciding to publish. Swift can render relative times from timestamps.

## Repo layout and CLI build

| Location | Responsibility |
| --- | --- |
| `crates/kanban-core/` | Shared readers, rules, and projections. Remains a Rust library. |
| `crates/kanban-ffi/` | Swift-facing adapter and live worker. Build `rlib` for Rust tests, `staticlib` for the app, and `cdylib` as the library-mode bindgen input. Keep the native watcher in this crate. |
| `crates/uniffi-bindgen/` | Workspace command `uniffi-bindgen-swift` calling `uniffi::uniffi_bindgen_swift()` with UniFFI's `cli` feature. |
| `swift/` | `Package.swift`, the SwiftUI executable, a library target for the model and bridge, the generated Swift wrapper target `KanbanBindings`, tests, `Info.plist`, and build scripts. Keep generated Swift, headers, the XCFramework, and app output out of Git. |
| `swift/Makefile` | `bindings`, `build`, `test`, `app`, and `run`. |

Start with **arm64 only** and a macOS 26 deployment target in Rust (`MACOSX_DEPLOYMENT_TARGET=26.0`), SwiftPM (`.macOS(.v26)` with Swift tools 6.3), and the app plist. Use a local static XCFramework as the SwiftPM `.binaryTarget(path:)`. The XCFramework packages the archive, C header, and module map, while the SwiftPM target links it into `KanbanBindings`. A single build path for day-to-day development and packaging avoids maintaining a second set of manual linker paths. If Benny needs Intel later, combine the arm64 and x86_64 macOS archives with `lipo` before wrapping them, and build and test Swift for both architectures. [Apple's XCFramework guide](https://developer.apple.com/documentation/xcode/creating-a-multi-platform-binary-framework-bundle)

PR 2 makes `make -C swift app` and `make -C swift run` work from a clean checkout with full Xcode. The initial executable supplies the bundle launch target before the board UI lands.

1. Run `cargo build --locked -p kanban-ffi --target aarch64-apple-darwin` and generate bindings from the dev-profile `target/aarch64-apple-darwin/debug/libkanban_ffi.dylib`. This gives bindgen a library without release stripping or LTO. In `uniffi.toml`, set `module_name = "KanbanBindings"` under `[bindings.swift]` and leave `ffi_module_name` at its default, `KanbanBindingsFFI`. Run `cargo run --locked -p uniffi-bindgen --bin uniffi-bindgen-swift -- <dylib> <staging-dir> --swift-sources --headers --modulemap --xcframework --module-name KanbanBindingsFFI --modulemap-filename module.modulemap`. The CLI flag names the standalone Clang module map, so it must match the generated `import KanbanBindingsFFI`. Move the Swift wrapper into `KanbanBindings` and stage the header and module map together. PR 2 confirms generation and checks that the import, module map, and binary target agree. [UniFFI Swift bindgen](https://mozilla.github.io/uniffi-rs/latest/swift/uniffi-bindgen-swift.html), [UniFFI 0.33 module map generator](https://raw.githubusercontent.com/mozilla/uniffi-rs/v0.33.0/uniffi_bindgen/src/bindings/swift/mod.rs)
2. Use the dev `libkanban_ffi.a` for debug builds and Swift tests. For `make app`, build the release static archive with `cargo build --locked --release -p kanban-ffi --target aarch64-apple-darwin`. For each configuration, stage the matching archive with `xcodebuild -create-xcframework -library <libkanban_ffi.a> -headers <staged-headers> -output <KanbanBindingsFFI.xcframework>` at the relative path declared by `Package.swift`. Link the Apple system libraries or frameworks reported by Rust's `--print native-static-libs` in SwiftPM. Build the app with `swift build --package-path swift -c release` and use `--show-bin-path` with the same options to locate its executable.
3. Stage `Kanban.app/Contents/MacOS/Kanban`, `Contents/Info.plist`, and any `Contents/Resources` used by the app. Set `CFBundleExecutable`, a stable `CFBundleIdentifier`, `CFBundlePackageType=APPL`, version fields, `LSMinimumSystemVersion=26.0`, and `LSUIElement=true`. Set `NSDocumentsFolderUsageDescription` to explain that Kanban reads Git branch information for sessions in Documents. Sign the finished bundle with `codesign --force -s - path/to/Kanban.app`, then run `codesign --verify --strict path/to/Kanban.app`. `make -C swift run` launches the signed bundle with `open`. The Rust archive is linked into the executable. The bindgen `.dylib` is a build input. [Documents folder usage description](https://developer.apple.com/documentation/bundleresources/information-property-list/nsdocumentsfolderusagedescription)

For a fixture launch, quit any running instance and use `make -C swift run DATA_DIR="/absolute/path/to/fixtures"`. The Makefile passes that directory using `open path/to/Kanban.app --args --data-dir "$DATA_DIR"`. Swift passes the explicit path to `Board::new(Some(..))`. With no argument, `Board::new(None)` uses `Kanban::open_default()`, which honors an inherited `KANBAN_HOME` when the executable is run directly and otherwise uses the usual macOS default when the variable is absent. For `open` launches, pass the argument explicitly. In the board window, display the resolved data directory returned by Rust. PR 2 verifies the argument and direct-execution environment paths against temporary fixtures. PR 4 verifies the displayed path.

The clean arm64 link and signed launch are **UNVERIFIED** until PR 2. PR 7 verifies real notification delivery from that bundle. PR 8 checks the finished app on Benny's Mac.

### Menu bar, window, and notifications

Use `MenuBarExtra` with `.menuBarExtraStyle(.window)` for counts, pinned attention, half-done and working tasks, the collapsed unassigned panel, Open Board, New Task, and Quit. Use a single `Window("Kanban", id: "board")` with `.defaultLaunchBehavior(.suppressed)`. Open Board and notification taps call `openWindow(id: "board")` followed by `NSApp.activate()` to bring the window forward. A notification tap also selects its task by ID. The board owns the timeline and resume-context detail. Start with a fixed `LSUIElement=true` to keep the app resident without a Dock or app-switcher entry. Verify that menu-bar activation brings the full window forward and that closing it leaves the menu item available. If Benny wants a Dock entry when the window is open, evaluate the activation-policy switch from DESIGN §9.1 after that smoke test. [MenuBarExtra](https://developer.apple.com/documentation/swiftui/menubarextra), [Window launch behavior](https://developer.apple.com/documentation/swiftui/scene/defaultlaunchbehavior%28_%3A_%29), [Launch Services keys](https://developer.apple.com/library/archive/documentation/General/Reference/InfoPlistKeyReference/Articles/LaunchServicesKeys.html)

In Rust, call `new_notifications(Some(&previous), &next)` only after establishing the startup baseline. Repeated updates and app restarts should be quiet for already-present items, and a condition that clears and then returns should notify again. Only an unfinished task's session entering `needs_input` or a newly blocked task qualifies under the existing core rules. The popover still shows current attention when system alerts are disabled.

Request alert and sound authorization through `UNUserNotificationCenter` from the signed app. Install its delegate in `applicationWillFinishLaunching` via `NSApplicationDelegateAdaptor` so cold-launch responses can be routed once the window is ready. Return `[.banner, .sound]` from `willPresent` for foreground delivery. Use `BoardNotification.id` as the request identifier and include `task_id` in the payload for cold and warm launch routing. Reconcile the delivered notifications against Rust's current eligible IDs on the first snapshot and later updates. Remove those whose conditions cleared with `removeDeliveredNotifications(withIdentifiers:)`. Swift owns permission handling and navigation. Rust owns notification eligibility. Tests inject a fake delivery sink and never access `UNUserNotificationCenter`. Authorization, delivery, and click-through are **UNVERIFIED** until PR 7 tests the ad-hoc-signed bundle on macOS 26. [User Notifications](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter)

## Hook installation

Use a documented manual setup for M2. **Installing or editing global hooks requires Benny's explicit approval and must never run automatically** from an agent, build, app launch, or CI. Before installing hooks, exercise the CLI with `KANBAN_HOME` and the signed app with `--data-dir` pointed at the same temporary logs.

1. Benny builds `kan` and `kanban-hook` on macOS with `cargo build --locked --release -p kanban-cli -p kanban-hook`, then copies the two executables to `~/.kanban/bin/`. Put `kan` on the agent shell's PATH. Use a stable, shell-quoted path to `kanban-hook` in each hook definition.
2. Back up `~/.claude/settings.json` and `~/.codex/hooks.json` if they exist. Merge the handler groups from DESIGN §§4.4–4.5 under each file's `hooks` key, retaining existing matchers, handlers, and other settings. Add each kanban handler once and validate both JSON files before launching the agents. Keep the Codex `Stop` and `Interrupt` handlers synchronous so the shim's JSON response is available to Codex. [Claude hook configuration](https://code.claude.com/docs/en/hooks#configuration), [Codex hooks](https://developers.openai.com/codex/hooks)
3. Inspect the entries in Claude Code and review and trust the entries in Codex using `/hooks`. Run a harmless test session in each CLI, confirm that a hook appended a line, and confirm that the app follows a `kan claim` and a `kan note`. Test the two agent desktop apps separately and record what each actually emits. **UNVERIFIED** whether both desktop agents read these global configs and emit the same events, and whether a changed Codex definition or a binary-only update changes the observed trust state. [M0 findings](DESIGN.md#14-m0-results-real-sessions-macos-2651-2026-12-03)
4. To roll back, remove the specific kanban handler entries. Use the backups if there have been no subsequent configuration edits. The logs remain available for the CLI and desktop app.

## Testing and CI

- Keep the existing `Rust checks` job on Linux in `.github/workflows/ci.yml`. Continue `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked`. Test the FFI adapter and shared core projections against synthetic fixtures. Inject wake signals and a clock for worker tests. Check partial writes and recovered bad-line counts, simultaneous event/task writes, same-timestamp and out-of-order events, truncation, same-size or larger replacement, rotation without duplication, startup races, lost wake recovery, and stop/restart. Test notification eligibility, the startup baseline, and reentry after clearing a condition. Use temporary directories for fixtures.
- Add an always-run Linux `Mac changes` detector and a separate `Mac build and test` job on `macos-26` in the same workflow. Fetch the necessary history and use a hand-rolled `git diff --no-renames --name-only` to compare PR merge base to head on `pull_request`, and `before` to `after` on pushes to `main`. Use NUL-delimited output so names are matched literally. Set `mac_changed=true` for `swift/**`, `crates/kanban-ffi/**`, `crates/kanban-core/**`, `crates/uniffi-bindgen/**`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, or `.github/workflows/ci.yml`. Moves into or out of those paths count as additions or deletions. If history is unavailable, `before` is missing or all zeros, or the comparison fails, emit `mac_changed=true` and log the fallback. Emit `false` only after a successful comparison finds no matching paths. Gate the Mac job with `needs` and `if: needs.mac_changes.outputs.mac_changed == 'true'`.
- On the Mac runner, set `DEVELOPER_DIR=/Applications/Xcode_26.5.app/Contents/Developer` when present. Otherwise warn and use the runner's default Xcode. Log `xcodebuild -version`, `swift --version`, and the native Rust target. Use the existing PR cancellation behavior and a 15-minute job timeout. The documented image has Xcode 26.5 available and defaults to 26.6. The clean build on the runner is **UNVERIFIED** until PR 2. [macOS 26 runner software](https://github.com/actions/runner-images/blob/main/images/macos/macos-26-arm64-Readme.md#xcode)
- Budget a macOS minute as roughly **10×** a Linux minute for private-repo runner usage. Run `cargo test --locked -p kanban-ffi` on the Mac, regenerate bindings from the dev dylib, and run `swift build` and `swift test` in debug with the dev static archive. Use `Swatinem/rust-cache` pinned to a full commit SHA. Build release only for `make -C swift app` and its signature check. Docs-only changes skip the Mac job. Expect weekly Dependabot Cargo updates that touch `Cargo.lock` to run it. [Runner pricing](https://docs.github.com/en/billing/reference/actions-runner-pricing), [Rust cache](https://github.com/Swatinem/rust-cache)
- Keep workflow triggers intact so `Rust checks` can stay required and the Linux detector runs on every workflow invocation. A job-level `if` skip reports success for the Mac job. A workflow skip via top-level `paths` can leave a required check pending. Make the Mac check required only if it always reports. If a required Mac gate is needed, require an always-run Linux `Mac checks` job with `needs` on both the detector and the Mac job and `if: always()`. Require detector success and Mac success when `mac_changed` is true. When it is false, accept the expected Mac skip. A failed detector, a missing output, or an applicable Mac job that failed, was cancelled, or was unexpectedly skipped must fail the gate. Confirm the check name in branch protection before requiring it. [Required status checks](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks)
- Start with a Swift test that imports `KanbanBindings` and reads a Rust fixture snapshot. Add tests for callback delivery to the main actor, cancellation, and notification routing and removal with a fake delivery sink. In PR 6, add a native FSEvents integration test in `kanban-ffi` that uses notify 9's `RecommendedWatcher` to watch a temp directory non-recursively and asserts a native wake within a bounded timeout independently of the fallback poll. Run it through the Mac job's Cargo test command. Live agent smoke tests follow approved hook setup.

## PR sequence

Eight PRs build and test their own entry points and merge in order. PR 2 establishes the signed bundle and Mac CI for the initial FFI contract. PR 3 lands the checked Rust action before the first Swift UI in PR 4. The app offers Refresh until live updates land in PR 6.

| PR title | Scope | Acceptance criteria |
| --- | --- | --- |
| 1. `feat(ffi): expose typed board snapshots` | Add `kanban-ffi` and export the read-only snapshot contract. | Linux `Rust checks` passes, `Board` satisfies `Send + Sync`, and fixture snapshots match core and CLI behavior. Document the crate's dependency requirements separately if they exceed Rust 1.85. |
| 2. `build(swift): link bindings and assemble the app bundle` | Add the bindgen crate, Swift package and minimal executable, dev-library binding generation, XCFramework, Mac CI detector and job, `Info.plist`, ad-hoc signing, and `make app` and `make run`. Add the observer signatures for the bindings smoke test. | A clean arm64 checkout generates `import KanbanBindingsFFI`, links, builds a bundle, passes `codesign --verify --strict`, and launches. A Swift test imports `KanbanBindings` and reads a fixture snapshot. `--data-dir` and direct execution with `KANBAN_HOME` each read the expected fixture. The detector skips docs-only changes and triggers on Rust, lockfile, toolchain, and CI inputs in its path list. |
| 3. `feat(core): create a task from an unassigned session` | Add `claim_as`, the checked full-assignment core action, and its FFI entry point. | Rust tests cover explicit claims, `/clear` inheritance, branch assignment, missing sessions, concurrent task writers, and `by` on both ops. A known non-default branch is bound by the new claim. CLI claim behavior remains covered by the existing tests. |
| 4. `feat(app): show the board and needs-you views` | Add menu bar and single-window scenes, the shared model in a library target, Refresh, attention list, unassigned panel, and create actions. | Mixed fixtures populate all columns and attention rows. The resolved `--data-dir` is visible, the unassigned count starts collapsed, and creating a task from a session writes through Rust and is visible via `kan list` against the same fixture. |
| 5. `feat(app): show task timeline and resume context` | Add both projections in `kanban-core`, consume them in Swift and human-readable `kan show`, and add the board detail views. | Linux fixtures cover release, reassignment, equal timestamps, missing context, and the latest-note fallback. The CLI and app use the same timeline. Copy produces exactly the Rust-provided resume command. |
| 6. `feat(watch): stream board updates from the logs` | Add `notify = "9"` in `kanban-ffi`, lock the resolved version, and implement full refold on file changes, cached Git resolution, wake recovery, the worker lifecycle, and the Swift `on_change` bridge. | Append to either log and the view updates without Refresh. Mac CI exercises the non-recursive native FSEvents watch independently of the fallback. Tests cover rotation, racing writes, callback errors, and worker shutdown. Verify and declare the effective Rust minimum for `kanban-ffi` with the locked watcher dependencies. |
| 7. `feat(app): route task attention to macOS notifications` | Wire `on_notification` to system delivery, authorization, clearing delivered notifications, and task routing. | A fake sink receives one notification per new eligible condition and none on launch, repeats, or unassigned events. Clearing an eligible condition removes its delivered notification. Test real permission, foreground delivery, and cold and warm click-through with the signed bundle from PR 2. |
| 8. `docs(app): verify the finished bundle and document hook setup` | Run final smoke checks on the finished bundle and add the manual hook setup guide. | Verify the signature, fixture path, menu bar and window lifecycle, copy resume command, and notification click-through. Use a fixture session in a Git repo under `~/Documents` to check branch visibility on grant, graceful behavior on denial, and whether rebuilding and relaunching prompts again. Record the result. Builds and launches require no global configuration edits. |

## Decisions for Benny and risks

| Decision or risk | Proposed handling |
| --- | --- |
| Swift is the biggest unknown for a Rust, Go, and TypeScript developer | Keep Swift focused on presentation, navigation, clipboard, and notifications. Keep state, storage, and projections in Rust. Prove the toolchain and generated bindings before the UI. Have a different agent review agent-written Swift for isolation, ownership, and lifecycle. Benny can review one fixture-driven view at a time. |
| Apple silicon only or universal? | Start with arm64. Add x86_64 only if Benny needs an Intel Mac and can verify the built app there. |
| Should the full window appear in the Dock while it is open? | Start with a fixed menu-bar presence and test activation and reopen behavior. Benny can choose whether the Dock entry is worth adding the activation-policy switch. |
| Should existing blocked or waiting tasks notify at launch? | Start with a quiet baseline and surface existing attention in the popover. Benny can choose startup alerts if they would help. |
| System notification behavior and signing | PR 2 verifies signed launch. PR 7 verifies permission, delivery, and routing with that bundle. Notification behavior is **UNVERIFIED** with the proposed identity and ad-hoc signature. Benny chooses the permanent bundle ID before first install. |
| macOS privacy prompts (TCC) | macOS protects `~/Documents`. Kanban's `git -C <session cwd>` child can trigger a Documents prompt attributed to the app, and transcript reads can encounter privacy restrictions if the transcript is in a protected location. Denial can leave branch metadata unavailable. An ad-hoc rebuild that changes the code hash can invalidate an existing grant and prompt again. Include `NSDocumentsFolderUsageDescription` and verify grant, denial, and relaunch after rebuilding in PR 8. App-specific behavior is **UNVERIFIED**. [Apple's Documents access rules](https://developer.apple.com/documentation/bundleresources/information-property-list/nsdocumentsfolderusagedescription) |
| Would a stable `Kanban Dev` signing identity help? | If repeated prompts disrupt testing, consider a self-signed `Kanban Dev` certificate with a stable identity. Creating or trusting it in the Mac login keychain requires Benny's explicit approval. Ad-hoc signing with `codesign -s -` is the default and fallback. |
| Real hook coverage | The Rust shim and CLI have no recorded macOS smoke result in the README. Use a local build before global hook setup. Desktop-agent compatibility and real hook latency remain **UNVERIFIED**. Benny decides when to approve the setup and whether any desktop coverage gap should hold up M2. |
| Long logs and on-disk changes | Measure cold load and rebuild time against a representative log before optimizing. Keep the reader's fallback and test against rapid appends and externally rotated files. Performance on Benny's actual logs is **UNVERIFIED**. |
| Use the newest versions | Decided by Benny. M2 uses the latest usable releases, notify 9.x (`9.0.0` at review) and UniFFI `0.33.0`. |
| Rust version compatibility | The workspace pins Rust 1.96.0 and still advertises Rust 1.85 for `kanban-core`, `kanban-cli`, and `kanban-hook`. Keep desktop dependencies out of those crates. Notify 9.0.0 sets a Rust 1.91 floor for `kanban-ffi` in PR 6. The effective minimum for each new desktop crate, including transitive dependencies, remains **UNVERIFIED** until it lands. Verify and declare each minimum as its dependencies land or change. |

## Supersedes DESIGN.md

- §8.2. Keep the UniFFI adapter in `kanban-ffi`, use `foreign` for fallible observer methods, and make the `Board` data directory optional.
- §7.2. Build `staticlib` and `cdylib` artifacts from `kanban-ffi` and keep the core a regular Rust library.
- §9.1. Sign the finished bundle with plain ad-hoc `codesign -s -`, use a fixed `LSUIElement`, and activate the window explicitly.
- §9.2. Build arm64 `kanban-ffi` artifacts, generate bindings from the dev dylib, and make the XCFramework and signed bundle in PR 2. Defer `lipo` until a universal build is needed.

Update each affected section of [DESIGN.md](DESIGN.md) in the first implementation PR that lands the corresponding change.

## Toolchain on this Mac

Read-only checks on 2026-12-04. All five commands exited successfully. Output below is verbatim.

`xcodebuild -version`

```text
Xcode 26.5
Build version 17F42
```

`swift --version`

```text
swift-driver version: 1.148.6 Apple Swift version 6.3.2 (swiftlang-6.3.2.1.108 clang-2100.1.1.101)
Target: arm64-apple-macosx26.0
```

`xcode-select -p`

```text
/Applications/Xcode.app/Contents/Developer
```

`rustup target list --installed`

```text
aarch64-apple-darwin
```

`sw_vers`

```text
ProductName:		macOS
ProductVersion:		26.5.1
BuildVersion:		25F80
```

The selected full Xcode and native Rust target cover the proposed arm64 build. The `x86_64-apple-darwin` Rust target is missing and is needed only if Benny chooses a universal build. The repository pins Rust 1.96.0. The results establish tool availability, with the Rust build, Swift linking, FSEvents delivery, and signed app launch still **UNVERIFIED**.

## Review notes

Applied the five blocking items and all thirteen suggestions with the decisions above.

- Broadened Mac CI detection, added a native Rust test gate, and specified debug builds, caching, and Xcode selection.
- Moved signed packaging and fixture launches to PR 2, added the Documents privacy smoke test, and scoped PR 8 to final verification and hook documentation.
- Added a standalone core claim PR, shared detail projections, full log refolding, and worker-owned Git caching.
- Updated the build and callback contracts, worker shutdown, Swift test isolation, and notification delivery and routing.
- Applied Benny's decision to use the newest versions. The watcher now targets notify `9.0.0` with a Rust 1.91 minimum and v9 guidance for feature flags, event handling, and debouncers. UniFFI remains at the latest `0.33.0`. [Notify 9.0.0 release notes](https://github.com/notify-rs/notify/releases/tag/notify-9.0.0), [UniFFI published versions](https://docs.rs/crate/uniffi/latest)

Rejected or corrected review details after checking the repo and upstream documentation.

- Rejected the literal `--module-name KanbanBindings` flag. UniFFI 0.33 uses it to name the standalone Clang module map, which must be `KanbanBindingsFFI` to match the default generated import. [UniFFI module map generator](https://raw.githubusercontent.com/mozilla/uniffi-rs/v0.33.0/uniffi_bindgen/src/bindings/swift/mod.rs)
- Rejected the literal target-level `swiftLanguageModes: [.v5]` setting. That parameter is package-wide. The target-level fallback is `swiftSettings: [.swiftLanguageMode(.v5)]`. [SwiftPM package settings](https://docs.swift.org/latest/documentation/packagedescription/swiftversion/), [Target-level Swift 5 example](https://docs.swift.org/main/documentation/swiftjavadocumentation/swiftpmplugin/)
- Qualified the Documents prompt claim. Apple documents prompts for access without existing or implied consent. Whether the child process prompts again after a particular rebuild is **UNVERIFIED**. [Apple's Documents access rules](https://developer.apple.com/documentation/bundleresources/information-property-list/nsdocumentsfolderusagedescription)
- Kept the bare-executable notification crash claim **UNVERIFIED**. The repo's design records it as untested, and PR 7 exercises delivery from the signed bundle. [DESIGN §9.1](DESIGN.md#91-interface)
