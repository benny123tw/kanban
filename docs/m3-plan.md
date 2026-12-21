# M3 plan for kanban

Claude drafted this plan, and Grok and Codex reviewed it against the code on 2026-12-09. Benny accepted every recommendation in the [decisions table](#decisions-for-benny) on 2026-12-09.

## Goal and scope

M3 makes the app usable day to day without dropping to `kan`. Benny can see what happened to a task ("needed input at 14:02"), correct its intent and next step by hand, assign a stray session by dragging it onto a task, finish or reopen a task from the app, and tell at a glance whether hooks, tools, and logs are healthy. Logs stop growing without a plan.

| In M3 | Source |
| --- | --- |
| Session state transitions in the timeline, `kan show`, and task detail | [DESIGN §10](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban), [§9.0](DESIGN.md#90-what-the-desktop-app-must-show-required) |
| Manual intent and next-step edits as ops in `tasks.jsonl` | DESIGN §10 |
| Mark Done and Reopen from task detail | Added in review: the app can create tasks but only `kan` can close them |
| Drag an unassigned session onto a task, plus a keyboard Assign action | DESIGN §10, §9.0 |
| One health report behind `kan doctor` and a Settings page | DESIGN §10, [§7.6](DESIGN.md#76-cli-contract--kanban-cli-binary-kan) |
| Sidebar views for Working, Waiting for next, and Done | [M2 app UI §12](m2-app-ui.md#12-deferred-to-m3) |
| Rotation of `events.jsonl` at 10 MB, keeping two generations, once PR 9's numbers allow ([D4](#decisions-for-benny)) | DESIGN §10, risks table |

Moved out of M3 and later shipped: the ⌘K command palette ([#36](https://github.com/benny123tw/kanban/issues/36)), the light theme ([#37](https://github.com/benny123tw/kanban/issues/37)), hiding or archiving tasks ([#38](https://github.com/benny123tw/kanban/issues/38)), more than two event log generations ([#39](https://github.com/benny123tw/kanban/issues/39)), interactive agent selection in `kan hooks install` ([#29](https://github.com/benny123tw/kanban/issues/29)), and named Codex hooks ([#32](https://github.com/benny123tw/kanban/issues/32)). The seven-day startup replay window is not planned. Grok and Codex both recommended cutting the palette and the light theme. The palette would compete with the board's Esc, J/K, and swipe handling ([BoardWindowView.swift](../swift/Sources/KanbanUI/BoardWindowView.swift)), and the light theme is not in DESIGN §10. Replaying only seven days would start the session fold mid-session and lose first prompts, `/clear` marks, and state.

## Facts that shape the plan

- Real volume on Benny's Mac: 365 events, 184 KB in about five hours (~500 bytes per event). 10 MB arrives in roughly one to two weeks.
- Before PR 10 nothing rotated. PR 10 replayed `events.1.jsonl` then `events.jsonl` and replaced the previous generation on each rotation. #39 adds compacted archives before both raw files in replay order ([DESIGN §7.1](DESIGN.md#71-storage)).
- The fold sees every event in order, and `Session.transitions` records each live state change. `task_timeline` projects them ([detail.rs](../crates/kanban-core/src/detail.rs), [session.rs](../crates/kanban-core/src/session.rs)).
- `claim_as` is core-only. It does not retry while the event log moves, stamp the claim after a `/clear`, or attach Git info. FFI `Board` exports include `create_task_from_session`, `assign_session`, `mark_done`, `archive`, and `archive_all_done` ([lib.rs](../crates/kanban-ffi/src/lib.rs)).
- An unknown `op` in `tasks.jsonl` counts as a bad line and is skipped ([task.rs](../crates/kanban-core/src/task.rs)). A new op kind is invisible to an older `kan`. The guide copies `kan` into `~/.kanban/bin` once, so an app update can leave an older `kan` there.
- Stale and transcript-inferred idle are computed at read time, not from events, so a replay cannot say when they began.
- `kanban-core`, `kanban-cli`, and `kanban-hook` stay on Rust 1.85 with std only. `kanban-ffi` is already on 1.91.

## PR sequence

| PR | Change | Acceptance |
| --- | --- | --- |
| 0. Kickoff check (no code) | Run the Claude and Codex desktop apps against the installed hooks and record what they emit. | Results recorded in this file. A gap goes to [D9](#decisions-for-benny). |
| 1. `feat(core): show session state transitions in the timeline` | Record a transition on `Session` when the folded state changes inside `apply_event`. Project transitions in `task_timeline`, then through `kan show`, FFI, and the app timeline. `SessionView` and the board snapshot stay unchanged, so live publishes do not grow. | Working → needs input → idle yields three rows at the event timestamps, in the same order in `kan show` and the app. A late event that does not change state adds no row. Stale and transcript idle add no row. Ties keep file order. Repeated approvals do not duplicate rows. `/clear` and resume behave as today. A detail-only change publishes even when the card is unchanged. |
| 2. `feat(core): add intent and next-step ops` | Add set and clear ops for task intent and next step, with `by`. Resolve the winning value onto the task so the resume panel, the popover's half-done row, and `kan show` agree. Add `kan` commands for them with `--task`. | Follows [D1](#decisions-for-benny) and [D2](#decisions-for-benny). An empty edit restores the derived value. Old ledgers replay unchanged. A concurrent `kan note` and edit lose no op. The behavior of an older `kan` on the new lines is recorded. |
| 3. `feat(app): edit intent and next step, finish and reopen tasks` | Edit controls in task detail. Done and Reopen use the existing ops. | A live refresh during editing keeps the draft. Edits appear in `kan show` with their source. |
| 4. `feat(ffi): assign an unassigned session to a task` | A checked FFI claim built like `create_task_from_session`: verify the session is still unassigned and the task unfinished, stamp after its last `/clear`, attach Git so a non-default branch binds, and keep Git lookup outside `tasks.lock`. | Follows [D3](#decisions-for-benny). A concurrent `kan claim` or a finished task returns a typed error and writes nothing. An ended session can be assigned (Benny, 2026-12-09), as `create_task_from_session` already allows. A moving event log returns `Unavailable`. |
| 5. `feat(app): drag a session onto a task` | Drag from Unassigned onto a card, plus an Assign action reachable by keyboard. | The session leaves Unassigned and appears on the card after the live refresh. |
| 6. `feat(core): report health and add kan doctor` | One core report: hook status per agent (reuse `hooks::status`), tool presence and executability, `kan` version against the app's bundled copy, last event per agent, bad-line counts, data dir. Shell PATH and the app's environment are reported separately. Built as a byte comparison with the app's copies, because every build carries the same version ([DESIGN §7.7](DESIGN.md#77-health-report-kan-doctor)). | Follows [D11](#decisions-for-benny). Config presence is not reported as Codex trust. A quiet log is not an error. Nothing here runs in the hook's path. |
| 7. `feat(app): add settings and health` | Settings shows the health report, notification authorization, the data dir, and Set Up Agents. Reachable from the popover footer and the app menu. Built as a separate window with Reinstall Tools for D11 ([DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 6). | Opens from menu-bar-only mode without a second subscription or a new notification request. I/O stays off the main actor. |
| 8. `feat(app): add working, waiting, and done views` | New `BoardSection` cases using `BoardProjection`'s existing groups. Built as filtered lists from the approved M2 mockup ([M2 app UI §4.6](m2-app-ui.md#46-status-lists-m3)); Done lists every done task, grouped by day. | Back and Forward restore them. Can land beside PR 1. |
| 9. Measure replay | Time cold load and live refold on synthetic logs of 10, 30, and 100 MB. | Numbers recorded here, feeding [D4](#decisions-for-benny). Done: see [Replay measurements](#replay-measurements-pr-9). |
| 10. `feat(core): rotate the event log` | One core rotator guarded by an `events.lock` in the `O_EXCL` style of `tasks.lock`, called from app startup and a periodic worker tick, never from the hook. `tasks.jsonl` never rotates: it holds IDs and claims. | Follows [D4](#decisions-for-benny). With a shim appending in a loop, crossing the threshold loses no line, tears no line, and posts no notification. Two rotators cannot drop a generation. Restarting mid-rename still shows one board. Replaying the retained files matches replaying their concatenation. Done: the live worker rotates when it reads the logs, at startup and normally every 2 seconds, instead of on a separate tick, and never waits for the lock. A renamed file is kept 10 minutes before the next rotation may drop it, for a stalled hook. A full read retries when a rotation lands between its two files. A pass that dropped history notifies only for sessions with a new event. `kan doctor` warns at 20 MB. What a dropped generation removes, including a running `/clear` successor's task, is listed in [DESIGN §7.1](DESIGN.md#71-storage). |
| 11. #33, conditional | Change how a Codex session that ends without `Stop` is classified, only if a captured `codex exec` log carries a discriminator. | Follows [D6](#decisions-for-benny). A real exec capture ends completed. Interrupt then end, an end while working without the marker, and Claude's end while working stay half-done. Done: no exec field in the hook payload, but Codex's rollout records `task_complete` or `turn_aborted` per `turn_id`, and 12 of 14 local exec runs did send `Stop`. Core reads that marker for a Codex session that ended mid-turn ([DESIGN §5.3](DESIGN.md#53-derived-rules--sessionrs)). |
| 12. Closeout | Repeat the M2 carry-over checks on the signed bundle: Codex click-through, Codex trust after a definition or binary change, Documents denial and rebuild, notifications denied, Claude Esc and Ctrl-D / Ctrl-C. Rerun the real-agent check. | Results recorded with Passed, Failed, or Not run. Done: see [Closeout results](#closeout-results-pr-12). |

### PR 0 results

Checked on 2026-12-09 against the hooks installed in M2.

- **Claude desktop app, Code session in a local folder: Passed.** This planning session ran in the desktop app (`CLAUDE_CODE_ENTRYPOINT=claude-desktop`) and logged `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Stop`, `PermissionRequest`, and `Notification` from `~/.claude/settings.json`. Hooks installed while the session ran took effect without a restart.
- **Claude desktop app, `SessionStart` and `SessionEnd` of a new session: Not run.** The session above began before the hooks existed. Two new sessions Benny opened, one without a project and one in this repository, left no transcript or event on this Mac, most likely because they were opened from another device over Remote Control.
- **Codex desktop app: Failed, outside Kanban's control.** The app lists Kanban's hooks as enabled under Settings › Hooks, but its bundled codex-cli 0.171.0-alpha.13.2 never ran them, in a thread without a project or in a project, even after a restart. A logging wrapper around `kanban-hook` saw Claude calls and no Codex calls. Retested on 2026-12-13 with Codex 26.1209, which bundles codex-cli 0.177.1 and runs app-server 0.177.4: a new thread in this repository answered a prompt, and `events.jsonl` gained Claude events and no Codex event. Checked again on 2026-12-21 with Codex 26.1215, which bundles codex-cli 0.179.0-alpha.5.1: Codex's own thread index lists four threads that the app's window started on that version, three of them after the app restarted on 2026-12-19, and the event log has no event from any of them. The same hooks ran for `codex exec` that evening. The log does have short Codex sessions in `/` that no terminal started. They probably come from Spot, the app's quick launcher, which runs an app-server of its own. Codex threads from the app's window stay off the board until a retest passes ([#41](https://github.com/benny123tw/kanban/issues/41)). PR 6 reports Codex hook status from the config, which cannot show this gap.

Each PR that changes FFI regenerates bindings and runs `make -C swift build test smoke`. CI runs locked tests for core, CLI, and the shim on Rust 1.85 separately from the workspace.

## Replay measurements (PR 9)

Measured on 2026-12-10 on an Apple M2 Pro (10 cores, 32 GB), macOS 26.5.1, in the release profile the app ships (`opt-level = "s"`, LTO). Memory figures are MiB of resident memory for the named process.

**Data.** [`examples/replay.rs`](../crates/kanban-core/examples/replay.rs) writes synthetic logs shaped like a real `events.jsonl`. The real log grows about 1 MB a day: about 2,200 lines a day, 494 bytes a line on average, and about 30 sessions a day, with tool events about 90% of the lines. The synthetic logs have:

- about 2,400 lines and 35 sessions per MB;
- Codex turn IDs;
- 3 tasks a day, each claiming 3 sessions after they start;
- most tasks older than two days done;
- a newest day that ends with two working sessions and one waiting on you;
- no timestamp after now.

So 10 MB is about ten days of use, 30 MB a month, and 100 MB three months. `--split` writes the older half to `events.1.jsonl`, as D4 A would.

```text
cargo run --release -p kanban-core --example replay -- 10 30 100
cargo run --release -p kanban-core --example replay -- --split 20
```

**Core replay.** Each figure is the median of 5 passes with the file cache warm. Cold reads from disk were not measured. Git is `NoGit` and the transcript probe always answers false, so these figures exclude Git, transcript reads, and the FFI.

- **Read logs** is `read_board_logs`: parse, session fold, and task fold.
- **Core refold** is a fingerprint, `read_board_logs`, and `project_board` after one appended line. The live worker also fingerprints again after the read, retries when a log changed meanwhile, and converts the snapshot through the FFI, so its pass costs somewhat more.
- **`kan list`** is the CLI end to end, timed with `/usr/bin/time -l`.

| Log | Lines | Sessions | Unassigned | Parse | Read logs | Project | Core refold | `kan list` | `kan list` peak |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10 MB | 24,649 | 360 | 252 | 24 ms | 32 ms | 1 ms | 33 ms | 0.03 s | 48 MiB |
| 20 MB, split | 48,149 | 690 | 483 | 47 ms | 62 ms | 1 ms | 63 ms | — | — |
| 30 MB | 71,485 | 1,050 | 735 | 73 ms | 94 ms | 2 ms | 96 ms | 0.10 s | 138 MiB |
| 100 MB | 232,663 | 3,390 | 2,373 | 233 ms | 314 ms | 5 ms | 322 ms | 0.35 s | 448 MiB |

Core replay is linear, at about 3 ms per MB. Projecting without a read takes under 10 ms on these logs, without Git or transcript reads. The CLI's peak is about 4.5 times the log size, because the reader holds the whole file and every parsed event before the fold.

**App.** The setup:

- The board window is open on a copy of each data set.
- For these runs the Working glyph's animation was paused in a local build, which was not committed, so replay is the only work. The idle cost of that animation is described below.
- Lines were appended for 30 seconds: one `PreToolUse` a second, or five a second for a burst. The busiest stretch of the real log has 6 events in one second and 33 in one minute.
- CPU is the app's CPU time over the window, as a share of one core.
- The worker debounces changes by 150 ms, so a burst refolds about once per refold time plus 150 ms.

| Data | Idle CPU | 1 event/s: CPU | 1 event/s: peak | 5 events/s: CPU | 5 events/s: peak |
| --- | --- | --- | --- | --- | --- |
| A few tasks | 0% | 2% | 102 MiB | — | — |
| 10 MB | 0% | 8% | 178 MiB | — | — |
| 20 MB, split (D4 A) | 0% | 12% | 233 MiB | 39% | 469 MiB |
| 100 MB | 0% | 46% | 743 MiB | 83% | 1,257 MiB |

**Idle CPU comes from the Working glyph.**

- Measured on a data set with no working task, with the board open and then closed:

  | Build | Board open | Board closed |
  | --- | --- | --- |
  | Shipped | 18.5% | 16.7% |
  | Glyph animation paused | 0.2% | 0.2% |

- So the `TimelineView(.animation)` in `StatusGlyph` costs about a fifth of a core at any log size. It keeps running after the board window closes.
- `sample` shows the main thread in SwiftUI layout and the Rust worker waiting.
- This is separate from replay, and needs its own fix.

**What this means for D4.**

- **Option A bounds replay.** Rotating at 10 MB and replaying `events.1.jsonl` plus `events.jsonl` keeps replay near 20 MB of events: about 63 ms per core refold. In the app that is 12% of a core and 233 MiB at one event a second, and 39% and 469 MiB during a five-a-second burst.
- **Without rotation** the log reaches 100 MB in about three months. The app then needs nearly half a core at one event a second and over a gigabyte during bursts.
- **`tasks.jsonl` is not rotated.** It grows by a few hundred bytes a task and does not drive these costs.
- **No database is needed for M3.** If burst cost matters after rotation, there are two cheaper steps:
  - fold only the appended tail, which the reader can already follow, and replay in full only after rotation;
  - debounce longer while a burst lasts.

  A database or snapshot matters only for keeping more history (#39).

## Closeout results (PR 12)

Checked on 2026-12-10 on macOS 26.5.1 with Xcode 26.5, Claude Code 2.1.340, and codex-cli 0.175.0, using the ad-hoc-signed bundle from `make -C swift app` at `1315c95` and the real home and data directory. Claude drove the app through computer use and the agents through terminal tabs. Benny answered the system prompts, pressed the agent keys, and watched and clicked the notifications. The hook files and tools were backed up first, and `~/.codex/hooks.json` and `~/.claude/settings.json` ended byte for byte as they began.

- **Codex trust after a binary change: Passed.** **Settings › Reinstall Tools** replaced `kan` and `kanban-hook` in `~/.kanban/bin` with the bundle's copies and left `hooks.json` alone. A `codex exec` run then logged `SessionStart`, `UserPromptSubmit`, `Stop`, and `SessionEnd` without a new trust prompt.
- **Codex trust after a definition change: Passed.** Quoting the `kanban-hook` path in the `UserPromptSubmit` handler, which runs the same command, made Codex skip that one handler while the other three ran. Restoring the original file brought all four back without a re-trust, so trust follows each handler's definition.
- **Documents denied, then rebuilt: Passed.** After `tccutil reset SystemPolicyDocumentsFolder`, the next launch asked for Documents access and Benny denied it. The app kept working, but its Git lookup failed for sessions under `~/Documents`. A task bound to a branch in a worktree there showed no sessions, while `kan list` in a terminal bound the same Codex session to it. A rebuilt bundle (a new ad-hoc signature) launched without asking again and still could not read the folder. A further reset and Allow restored the binding.
- **Notifications denied: Passed.** With notifications never asked, **Turn On…** showed the system prompt and Benny denied it. Settings then said Off in System Settings, and a claimed Codex session's approval moved its task to Needs you with no banner.
- **Codex notification click-through: Passed.** With notifications allowed in System Settings, the same approval posted "codex needs you (KAN-5)", and clicking it opened the task.
- **Claude Esc: Passed.** Esc while Claude was writing logged no `Stop`. After 90 seconds, the transcript check moved the session from working to idle.
- **Claude Ctrl-D and Ctrl-C: Passed.** Both exits logged `SessionEnd` with reason `prompt_input_exit`.
- **Real-agent check: Passed.** The setup guide found both tools installed and both agents connected. A Claude session in default permission mode claimed a task with `kan claim`; its next approval posted "claude needs you (KAN-5)", and clicking it opened the task. An approval in an unassigned Claude session posted nothing. A `codex exec` run in a branch worktree bound to its task by branch, and closing an interactive Codex session at an approval logged `Interrupt`, which took its task out of Needs you.
- **Found along the way:**
  - When the installed tools differ from the bundle, Health says to reinstall them from **Set Up Agents…**, but the guide only reports them as Installed. **Reinstall Tools** in Settings is what replaces them.
  - Health still says **Hooks, tools, and logs look right.** while Documents access is denied and Git lookups fail, because it does not check Git.
  - After notifications were turned on in System Settings, Settings kept showing **Off in System Settings** until **Check Again**. It also rereads when the app becomes active, which did not happen here because Kanban stayed in the background.
  - Closing the terminal tab of an interactive Codex session logged `Interrupt` but no `SessionEnd`.

## Risks

| Risk | Plan |
| --- | --- |
| New `TaskOpKind` and `TimelineEntryKind` cases | Old binaries skip the new ops as bad lines, and Swift switches are exhaustive. Ship app and `kan` together, and surface version skew in the health report (D11). |
| Rotation races | The shim opens the log per event and may write through a descriptor after a rename, which lands in the rotated file the reader still reads. The lock prevents two rotators from replacing `.1` with a tiny file. |
| History loss | Anything rotated away drops from sessions and timelines. That is a product decision (D4), not a side effect. Inheritance across `/clear` is derived from events, so a successor still running after its boundary was dropped returns to Unassigned until it is dragged back. |
| Drag semantics | A later claim does not move a session that inherited its task across `/clear`. The PR says so. |
| Settings lifecycle | Settings must not stop the live worker or reset notification routing. |

## Decisions for Benny

Recommendations come from the Claude, Grok, and Codex discussion. Where the reviewers disagreed, both positions are listed. Benny accepted every recommendation on 2026-12-09.

| # | Decision | Options | Recommendation |
| --- | --- | --- | --- |
| D1 | When a hand-edited next step meets a later agent `NEXT:` line | **A.** Latest wins: a later `Stop` with `NEXT:` replaces the edit, and a later edit wins again (Grok). **B.** Sticky: the edit holds until you clear it (Codex). | A. A sticky value goes stale silently while the agent keeps working. |
| D2 | Who may write intent and next step | **A.** Only you, from the app or `kan --task`. **B.** Agents too. | A. Agents already have `NEXT:` and `kan note`. |
| D3 | What a drag may do | **A.** Unassigned session onto an open task only, binding a non-default branch the way `kan claim` does. **B.** Also move assigned sessions between tasks. **C.** A without the branch binding. | A. |
| D4 | Log retention | **A.** Rotate at 10 MB, keep current plus `events.1.jsonl`, replay both: a few weeks of history. **B.** Numbered segments kept for 30 days. **C.** No rotation until PR 9's numbers say replay is slow. | Run PR 9 first. If replay stays fast, A. B adds reader, watcher, and fingerprint work for history you may not need. PR 9: with A, the app spends 12% of a core and 233 MiB at one event a second; without rotation, three months of use costs 46% and 743 MiB ([measurements](#replay-measurements-pr-9)). |
| D5 | Hiding finished tasks | **A.** Done is enough for M3. **B.** Add an append-only hide or archive op. Never delete lines. | A for M3, with Done and Reopen in the app (PR 3). [#38](https://github.com/benny123tw/kanban/issues/38) later shipped an append-only archive op. |
| D6 | #33 if no captured `codex exec` field tells exec apart from a killed session | **A.** Keep half-done. **B.** Accept a heuristic that may mark interrupted work completed. | A. |
| D7 | #32 (name Codex hooks with `statusMessage`) | **A.** Leave out of M3. **B.** Measure the status flash first, then decide. **C.** Do it, accepting the flash and a forced re-trust. | A for M3. [#32](https://github.com/benny123tw/kanban/issues/32) was later resolved as new installs only. Timing repairs also get the name because they already require re-trust. See [DESIGN §4.5](DESIGN.md#45-codex-config-codexhooksjson-for-m1). |
| D8 | Cut from M3 | ⌘K palette, light theme, #29 | Cut all three. The palette ([#36](https://github.com/benny123tw/kanban/issues/36)), the light theme ([#37](https://github.com/benny123tw/kanban/issues/37)), and interactive `kan hooks install` ([#29](https://github.com/benny123tw/kanban/issues/29)) later shipped. |
| D9 | Do the M2 carry-over checks gate M3? | **A.** Desktop apps at kickoff (Codex: DESIGN requires both apps), the rest at closeout, gating only on your call. **B.** Notes only, never gating (Grok). | A. Knowing early whether the desktop apps emit events can change PR 6. |
| D10 | Show "went stale" in the timeline | **A.** No: stale has no event time. **B.** Yes, at the computed time. | A. |
| D11 | When the installed `kan` is older than the app's | **A.** Health report warns and offers a one-click reinstall. **B.** The app replaces it silently at launch. | A. The guide promises nothing outside Kanban changes without confirmation. |
