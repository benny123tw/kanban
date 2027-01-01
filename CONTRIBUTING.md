# Contributing to Kanban

Report a bug or propose a change in [GitHub Issues](https://github.com/benny123tw/kanban/issues). Commit messages and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org/), because the release notes are generated from them. [AGENTS.md](AGENTS.md) says when a code comment is worth adding, and design decisions go in [`docs/`](docs/README.md).

## Code layout

| Path | What it is |
|---|---|
| `crates/kanban-core` | Core library: event schema v1, log reader, session state machine, task layer (`tasks.jsonl`), assignment, notification rules, handoff, Catch Up, pull requests, and parallel-work warnings |
| `crates/kanban-issues` | Reads issues from Jira and Gitea, and pull requests with their checks and reviews from Gitea and GitHub, and keeps their tokens in the keychain. The only crate with network code |
| `crates/kanban-hook` | Hook shim (`kanban-hook --agent claude\|codex`): prints `{}` first, 800ms watchdog, always exits 0, truncates, `KANBAN_INTERNAL` guard against recursion |
| `crates/kanban-cli` | `kan` CLI |
| `crates/kanban-ffi` | UniFFI adapter between the core and the app |
| `crates/uniffi-bindgen` | Build-time Swift binding generator |
| `swift/` | Swift package, fixture tests, and signed macOS app build |
| `homebrew/` | Source of the Homebrew cask |
| [`docs/`](docs/README.md) | Product design, milestone plans, and the M0 hook validation kit |

## Build and test the Rust crates

The core, issues, CLI, and hook crates support Rust 1.85. The FFI crate requires Rust 1.91. The Swift binding generator requires Rust 1.88. Use the toolchain pinned in `rust-toolchain.toml` for workspace builds. Tests require `git`.

```sh
cargo build --locked --release -p kanban-cli -p kanban-hook
```

[Build from source](docs/install.md#build-from-source) says how to install these tools and their hooks.

Run the CI checks locally from the workspace root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests always set `KANBAN_HOME` to a temp directory. They never touch real data dirs, `~/.claude`, `~/.codex`, or your keychains. The issue tests use servers on the local machine and a keychain file in a temp directory. The tests read the synthetic logs in [`crates/kanban-core/tests/fixtures`](crates/kanban-core/tests/fixtures/README.md).

### Update the license notices

The app ships the license notices of the Rust crates and standard library it contains, in [`ThirdPartyNotices.txt`](swift/Resources/ThirdPartyNotices.txt). After you change a dependency or the Rust toolchain, run this on an Apple silicon Mac and commit the result:

```sh
python3 swift/scripts/rust-notices.py
```

The **Mac build and test** job in CI fails when the file is out of date. The file names crates without their versions, so most Dependabot updates pass as they are. An update fails only when it adds or removes a crate, or changes a license text or a copyright line. Read the difference in the job's log first, because a crate may have changed its license. Then check out the pull request with `gh pr checkout`, run the command, and push the commit to the same branch. Dependabot stops rebasing a branch that someone else has pushed to, so merge the pull request soon after.

The script uses each crate under MIT where the crate offers a choice. It stops when a crate has no license text it can use.

## Build the macOS app

Build on Apple silicon with macOS 26, full Xcode, and Swift 6.3 or later. Use the Makefile to generate bindings and select the Rust archive for the Swift build configuration. Direct SwiftPM builds require generated bindings and a matching `KANBAN_RUST_PROFILE` (`debug` or `release`). The manifest defaults to the debug Rust archive.

```sh
make -C swift build test
make -C swift smoke
```

There are two app bundles, both ad-hoc signed:

- `make -C swift app` builds **Kanban Dev** (`swift/.build/Kanban Dev.app`, bundle ID `io.github.benny123tw.kanban.dev`) for development. It keeps its board, tools, and hooks in `~/Library/Application Support/kanban-dev`. It ignores `KANBAN_HOME` and `KANBAN_SETUP_HOME` and refuses a `--data-dir` inside the real data directory. Setup fails rather than write through a link that leads outside that folder. It never posts notifications, so it can run next to the installed app.
- `make -C swift release` builds **Kanban** (`swift/.build/Kanban.app`) with the permanent bundle ID. It uses the real data directory, tools, and hooks.

`make -C swift dmg` builds Kanban and packages it, without signing it again, as `swift/.build/Kanban-<version>.dmg` with a link to `/Applications`. Building the DMG installs dmgbuild into `swift/.build` the first time, which needs Python 3.11 or later and network access.

The app takes its version from `version` in the workspace `Cargo.toml`, the same one `kan version` prints, and its build number from `KANBAN_BUILD_NUMBER` (default `0`).

`make -C swift smoke` builds both bundles and the DMG, verifies each bundle and the version, and reads test logs through the `--snapshot` command. It also mounts the DMG, checks that it carries the install window layout, and runs the same checks on the app inside it.

### Write a Swift test

The macOS runner in CI is slow and has few cores, and every test shares its main actor. So no test depends on the runner's speed, the length of a path, the time zone, or two times being different.

- **Wait for a state, never for a time.** `eventually` waits until its condition holds and has no limit of its own. The test or its suite carries `.endsHangs`, a time limit that only ends a hang and then names the test.
- **Hold what must not finish yet.** `Hold` keeps a read or a write waiting until the test lets it go on. The test or its suite also carries `.opensHolds`, because a time limit alone cannot wake what waits there.
- **Keep settings in `MemoryDefaults`.** `UserDefaults` hands its writes to a system service. One test covers the real storage.
- **Host a window only for what a model cannot show**, such as focus, keys, layout, and drawing. `update()` applies what has changed so far. Anything that takes time, such as a read or an animation, needs `eventually(in: window)`. Windows stay off screen, and the tests also pass without a window server.
- **Prove that nothing happens with a signal**, such as a count of the calls that arrived. Wait a short time only when there is no signal: a slow runner can then miss a bug, but it never fails a correct build.

### Run the app

`make -C swift run` opens Kanban Dev with its own board. Set `DATA_DIR` to open another directory, which must exist. Quit any running Kanban Dev first.

```sh
make -C swift run DATA_DIR="$(pwd)/swift/Tests/KanbanBindingsTests/Fixtures"
```

The [M2 app UI specification](docs/m2-app-ui.md) describes every view.

To print a one-shot summary from the release executable, with a data directory from your shell:

```sh
KANBAN_HOME=/absolute/path swift/.build/Kanban.app/Contents/MacOS/Kanban --snapshot
```

### Retake the README screenshot

[`sample-board.py`](swift/scripts/sample-board.py) writes a board with invented tasks and sessions into a new directory, with times relative to now. Sessions without new events turn stale after 10 minutes, so take the picture soon after you run it.

```sh
python3 swift/scripts/sample-board.py /tmp/kanban-sample
make -C swift run DATA_DIR=/tmp/kanban-sample
```

The sidebar shows the data directory, so use a path without your name in it. Use the dark appearance and a window about 1360 points wide, which fits all five columns. Save the picture as `docs/assets/board.png`, and delete the directory before you run the script again.
