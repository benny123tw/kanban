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
| One health report behind `kan doctor` and a Settings page | DESIGN §10, [§7.6](DESIGN.md#76-cli-kan) |
| Sidebar views for Working, Waiting for next, and Done | [M2 app UI §12](m2-app-ui.md#12-deferred-to-m3) |
| Rotation of `events.jsonl` at 10 MB, keeping two generations, once PR 9's numbers allow ([D4](#decisions-for-benny)) | DESIGN §10, risks table |

Moved out of M3 and tracked as issues: the ⌘K command palette ([#36](https://github.com/benny123tw/kanban/issues/36)), the light theme ([#37](https://github.com/benny123tw/kanban/issues/37)), hiding or archiving tasks ([#38](https://github.com/benny123tw/kanban/issues/38)), more than two event log generations ([#39](https://github.com/benny123tw/kanban/issues/39)), interactive agent selection in `kan hooks install` ([#29](https://github.com/benny123tw/kanban/issues/29)), and named Codex hooks ([#32](https://github.com/benny123tw/kanban/issues/32)). The seven-day startup replay window is not planned. Grok and Codex both recommended cutting the palette and the light theme. The palette would compete with the board's Esc, J/K, and swipe handling ([BoardWindowView.swift](../swift/Sources/KanbanUI/BoardWindowView.swift)), and the light theme is not in DESIGN §10. Replaying only seven days would start the session fold mid-session and lose first prompts, `/clear` marks, and state.

## Facts that shape the plan

- Real volume on Benny's Mac: 365 events, 184 KB in about five hours (~500 bytes per event). 10 MB arrives in roughly one to two weeks.
- Startup replays every retained line. The reader reads `events.1.jsonl` then `events.jsonl` ([reader.rs](../crates/kanban-core/src/reader.rs)), and nothing rotates. Only those two names exist ([paths.rs](../crates/kanban-core/src/paths.rs)), so a second rotation replaces `events.1.jsonl`.
- The fold sees every event in order, but `Session` keeps only start and last event. `task_timeline` already takes the sessions ([detail.rs](../crates/kanban-core/src/detail.rs)).
- `claim_as` is core-only. FFI exposes only `create_task_from_session`, which retries while the event log moves and stamps the claim after a `/clear`. `claim_as` does neither and attaches no Git info, so a drop built on it would not bind the branch the way `kan claim` does.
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
| 10. `feat(core): rotate the event log` | One core rotator guarded by an `events.lock` in the `O_EXCL` style of `tasks.lock`, called from app startup and a periodic worker tick, never from the hook. `tasks.jsonl` never rotates: it holds IDs, claims, and `/clear` inheritance. | Follows [D4](#decisions-for-benny). With a shim appending in a loop, crossing the threshold loses no line, tears no line, and posts no notification. Two rotators cannot drop a generation. Restarting mid-rename still shows one board. Replaying the retained files matches replaying their concatenation. |
| 11. #33, conditional | Change how a Codex session that ends without `Stop` is classified, only if a captured `codex exec` log carries a discriminator. | Follows [D6](#decisions-for-benny). A real exec capture ends completed. Interrupt then end, an end while working without the marker, and Claude's end while working stay half-done. |
| 12. Closeout | Repeat the M2 carry-over checks on the signed bundle: Codex click-through, Codex trust after a definition or binary change, Documents denial and rebuild, notifications denied, Claude Esc and Ctrl-D / Ctrl-C. Rerun the real-agent check. | Results recorded with Passed, Failed, or Not run. |

### PR 0 results

Checked on 2026-12-09 against the hooks installed in M2.

- **Claude desktop app, Code session in a local folder: Passed.** This planning session ran in the desktop app (`CLAUDE_CODE_ENTRYPOINT=claude-desktop`) and logged `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Stop`, `PermissionRequest`, and `Notification` from `~/.claude/settings.json`. Hooks installed while the session ran took effect without a restart.
- **Claude desktop app, `SessionStart` and `SessionEnd` of a new session: Not run.** The session above began before the hooks existed. Two new sessions Benny opened, one without a project and one in this repository, left no transcript or event on this Mac, most likely because they were opened from another device over Remote Control.
- **Codex desktop app: Failed, outside Kanban's control.** The app lists Kanban's hooks as enabled under Settings › Hooks, but its bundled codex-cli 0.171.0-alpha.13.2 never ran them, in a thread without a project or in a project, even after a restart. A logging wrapper around `kanban-hook` saw Claude calls and no Codex calls. Codex sessions are visible only from the CLI until a retest passes ([#41](https://github.com/benny123tw/kanban/issues/41)). PR 6 reports Codex hook status from the config, which cannot show this gap.

Each PR that changes FFI regenerates bindings and runs `make -C swift build test smoke`. CI runs locked tests for core, CLI, and the shim on Rust 1.85 separately from the workspace.

## Replay measurements (PR 9)

Measured on 2026-12-10 on an Apple M2 Pro (10 cores, 32 GB), macOS 26.5.1, with the release profile the app ships (`opt-level = "s"`, LTO).

**Data.** [`examples/replay.rs`](../crates/kanban-core/examples/replay.rs) writes synthetic logs shaped like a real `events.jsonl`. The real log grows about 1 MB a day: about 2,200 lines a day, 494 bytes a line on average, and about 30 sessions a day. Tool events are about 90% of its lines. The synthetic logs have about 2,370 lines and 35 sessions per MB, 3 tasks a day that claim about a third of that day's sessions, and most older tasks done. So 10 MB is about ten days of use, 30 MB a month, and 100 MB three months.

```text
cargo run --release -p kanban-core --example replay -- 10 30 100
```

**Core.** Each figure is the median of 5 passes with the file cache warm. Git is `NoGit`. "Read logs" is `read_board_logs`: parse, session fold, and task fold. "Refold after append" is what the live worker does after a hook writes: fingerprint, read logs, and project. `kan list` is the CLI end to end, timed with `/usr/bin/time -l`.

| Log | Lines | Sessions | Unassigned | Parse | Read logs | Project | Refold after append | `kan list` | `kan list` peak memory |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10 MB | 23,669 | 350 | 242 | 20 ms | 31 ms | 1 ms | 31 ms | 0.03 s | 48 MB |
| 30 MB | 71,031 | 1,052 | 735 | 61 ms | 92 ms | 2 ms | 99 ms | 0.10 s | 138 MB |
| 100 MB | 236,650 | 3,477 | 2,433 | 204 ms | 311 ms | 6 ms | 328 ms | 0.35 s | 448 MB |

Replay is linear in log size, at about 3 ms per MB. The 20-second reprojection without a read stays under 10 ms. Peak memory is about 4.5 times the log size, because the reader holds the whole file and every parsed event before the fold.

**App.** The board window was open on the data set. Then one `PreToolUse` line was appended each second for 30 seconds. CPU is the app's CPU time over the window, as a share of one core. The busiest stretch of the real log has 6 events in one second and 33 in one minute. The worker debounces changes by 150 ms.

| Data | Idle CPU | CPU while appending 1 event/s | Memory idle | Peak memory while appending |
| --- | --- | --- | --- | --- |
| A few tasks | 27% | 26% | 102 MB | 102 MB |
| 10 MB | 33% | 34% | 154 MB | 170 MB |
| 100 MB | 37% | 74% | 241–370 MB | 709 MB |

- **Replay's share.** At 10 MB a change costs the app about 1% of a core. At 100 MB it costs about 40% of a core at one event a second, and close to a whole core while an agent writes several events a second.
- **Idle CPU is a separate problem.** About 20–30% of a core goes to SwiftUI redrawing the Working glyph's `TimelineView(.animation)`, at any log size. It keeps going with the board window closed and no working task. `sample` shows the main thread in layout and the Rust worker waiting.

**What this means for D4.**
- **Option A works.** Rotating at 10 MB and replaying `events.1.jsonl` plus `events.jsonl` caps replay at about 20 MB: about 60 ms a refold and about 100 MB peak.
- **Without rotation** the log reaches 100 MB in about three months, and every hook event then costs a third of a second of CPU and spikes memory to about 700 MB.
- **No database is needed** for M3. A database or snapshot, or an incremental fold over the tail the reader can already follow, matters only for keeping more history (#39).

## Risks

| Risk | Plan |
| --- | --- |
| New `TaskOpKind` and `TimelineEntryKind` cases | Old binaries skip the new ops as bad lines, and Swift switches are exhaustive. Ship app and `kan` together, and surface version skew in the health report (D11). |
| Rotation races | The shim opens the log per event and may write through a descriptor after a rename, which lands in the rotated file the reader still reads. The lock prevents two rotators from replacing `.1` with a tiny file. |
| History loss | Anything rotated away drops from sessions and timelines. That is a product decision (D4), not a side effect. |
| Drag semantics | A later claim does not move a session that inherited its task across `/clear`. The PR says so. |
| Settings lifecycle | Settings must not stop the live worker or reset notification routing. |

## Decisions for Benny

Recommendations come from the Claude, Grok, and Codex discussion. Where the reviewers disagreed, both positions are listed. Benny accepted every recommendation on 2026-12-09.

| # | Decision | Options | Recommendation |
| --- | --- | --- | --- |
| D1 | When a hand-edited next step meets a later agent `NEXT:` line | **A.** Latest wins: a later `Stop` with `NEXT:` replaces the edit, and a later edit wins again (Grok). **B.** Sticky: the edit holds until you clear it (Codex). | A. A sticky value goes stale silently while the agent keeps working. |
| D2 | Who may write intent and next step | **A.** Only you, from the app or `kan --task`. **B.** Agents too. | A. Agents already have `NEXT:` and `kan note`. |
| D3 | What a drag may do | **A.** Unassigned session onto an open task only, binding a non-default branch the way `kan claim` does. **B.** Also move assigned sessions between tasks. **C.** A without the branch binding. | A. |
| D4 | Log retention | **A.** Rotate at 10 MB, keep current plus `events.1.jsonl`, replay both: a few weeks of history. **B.** Numbered segments kept for 30 days. **C.** No rotation until PR 9's numbers say replay is slow. | Run PR 9 first. If replay stays fast, A. B adds reader, watcher, and fingerprint work for history you may not need. PR 9: A keeps replay near 60 ms and 100 MB peak; without rotation, three months of use reaches 330 ms a refold and 700 MB ([measurements](#replay-measurements-pr-9)). |
| D5 | Hiding finished tasks | **A.** Done is enough for M3. **B.** Add an append-only hide or archive op. Never delete lines. | A, with Done and Reopen in the app (PR 3). |
| D6 | #33 if no captured `codex exec` field tells exec apart from a killed session | **A.** Keep half-done. **B.** Accept a heuristic that may mark interrupted work completed. | A. |
| D7 | #32 (name Codex hooks with `statusMessage`) | **A.** Leave out of M3. **B.** Measure the status flash first, then decide. **C.** Do it, accepting the flash and a forced re-trust. | A. DESIGN keeps the Codex handler fixed because any change forces re-trust. |
| D8 | Cut from M3 | ⌘K palette, light theme, #29 | Cut all three. Revisit the palette after PRs 3–7, if the board still needs it. |
| D9 | Do the M2 carry-over checks gate M3? | **A.** Desktop apps at kickoff (Codex: DESIGN requires both apps), the rest at closeout, gating only on your call. **B.** Notes only, never gating (Grok). | A. Knowing early whether the desktop apps emit events can change PR 6. |
| D10 | Show "went stale" in the timeline | **A.** No: stale has no event time. **B.** Yes, at the computed time. | A. |
| D11 | When the installed `kan` is older than the app's | **A.** Health report warns and offers a one-click reinstall. **B.** The app replaces it silently at launch. | A. The guide promises nothing outside Kanban changes without confirmation. |
