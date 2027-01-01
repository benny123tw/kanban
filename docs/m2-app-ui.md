# M2 app UI specification

This document is the source of truth for how the M2 desktop app looks and behaves. It turns the approved mockups into requirements that any contributor, human or agent, can implement and review without the mockups. The [M2 plan](m2-plan.md) still owns scope, PR order, and the Rust and build work. Where this document is silent, follow the plan, then [DESIGN §9](DESIGN.md#9-desktop-app-swiftui-shell-and-build-m2m3).

The mockups live in a private Claude canvas (page “v3 Linear + Glass”, approved by Benny on 2026-12-06). They are a reference only. If a mockup and this document disagree, this document wins.

| Section | Used by |
| --- | --- |
| [Principles](#1-principles), [Tokens](#2-tokens), [Data mapping](#3-data-mapping) | Every app PR |
| [Board window](#4-board-window), [Menu bar popover](#5-menu-bar-popover), [Actions](#6-actions), [States](#7-states) | PR 4 |
| [Task detail](#9-task-detail-pr-5) | PR 5 |
| [Session page](#92-session-page) | [#160](https://github.com/benny123tw/kanban/issues/160) |
| [Notifications](#10-notifications-pr-7) | PR 7 |
| [Setup guide](#11-setup-guide-pr-8b) | PR 8b |
| [Deferred to M3](#12-deferred-to-m3) | Planning |

## 1. Principles

1. **Dense and quiet.** Both appearances use neutral surfaces, gray text, and hairline separators. The app follows the dense, keyboard-first style of tools like Linear without copying any product's branding, colors, or layout.
2. **Color only means status.** Color appears in 8 pt status glyphs, the blocked reason text, and the needs-you count. Nothing else is tinted. There are no colored chips, tinted cards, or colored section headers. The selected card's ring is the one exception. It uses the system accent, as the macOS focus ring does (§4.9). An issue's own status is always gray (§4.15). The detail's link to it has the system's link color, and values that could not be refreshed have a warning triangle in `needsYou`. A parallel-work warning's triangle is in `warning` (§4.18).
3. **Shape and word, never color alone.** Each status has its own glyph shape, and its name always appears next to it or in its column header.
4. **Keyboard first.** Frequent actions have shortcuts, and buttons show them.
5. **Glass only on floating layers.** The menu bar popover uses system Liquid Glass (§5) and the ⌘K palette uses regular glass (§4.7). The Settings sidebar is the floating Liquid Glass sidebar that macOS 26 draws for `NavigationSplitView`, and Kanban paints no glass of its own there (§4.8). The board, cards, and detail use solid surfaces.
6. **Avoid generated-UI habits.** No uppercase letter-spaced labels, no pill badges for counts, no left-border accent cards, no gradient washes, no emoji, and no filler subtitles.

## 2. Tokens

Put every value in one `Theme` file. Views refer to tokens by name and never use literal colors or sizes.

### 2.1 Color

The app resolves colors from the application-wide appearance (§4.8). Light uses a near-white content surface, a cooler gray sidebar and properties column, and dark primary buttons. Dark retains the original palette.

| Token | Dark | Light | Use |
| --- | --- | --- | --- |
| `sidebar` | `#0B0C0E` | `#F5F5F7` | Sidebar background |
| `window` | `#0F1012` | `#FBFBFC` | Main content background |
| `card` | `#141518` | `#FFFFFF` | Cards |
| `cardHover` | `#18191D` | `#F8F8FA` | Card under the pointer |
| `rowHover` | white 5% | black 5% | List rows and sidebar items under the pointer |
| `rowSelected` | white 7% | black 7% | Current sidebar item, and the selected palette row under Reduce Transparency |
| `rowMultiSelected` | `controlAccentColor` 16% | `controlAccentColor` 12% | Each row of a selection of several rows, on Catch Up and in the sidebar's session lists (§3.6) |
| `paletteRowSelected` | white 10% | black 10% | Selected palette row on glass |
| `paletteScrim` | `#050506` at 38% | black 20% | Dims the board window behind the palette (§4.7) |
| `popoverRowHover` | white 8% | black 8% | Popover row under the pointer |
| `groupBand` | white 2.5% | black 2.5% | Group header fill |
| `hairline` | white 6% | black 6% | Separators, toolbar and sidebar edges |
| `hairlineHighContrast` | white 12% | black 12% | Hairlines under Increase Contrast |
| `cardBorder` | white 7% | black 7% | Card border, 1 pt |
| `cardBorderStrong` | white 13% | black 13% | Hovered card and opaque palette borders |
| `cardSelectionRing` | `controlAccentColor` | `controlAccentColor` | Selected card ring, 2 pt (§4.9) |
| `cardSelectionRingBacking` | `inkTertiary` or clear | `inkTertiary` or clear | 1 pt line inside the ring where the accent is under 3:1 on `card` (§4.9) |
| `field` | white 4% | black 4% | Input field fill |
| `tile` | `#17181B` | `#EFEFF2` | Empty state tile |
| `markTile` | `#1F2024` | `#E7E7EC` | Board mark tile |
| `tileBorder` | white 8% | black 8% | Tile border |
| `properties` | `#0D0E10` | `#F5F5F7` | Task detail properties column |
| `swipeShade` | black 28% | black 12% | Shade over the page being revealed |
| `swipeShadow` | black 35% | black 16% | Shadow on the leading edge of a swiped page |
| `ink` | `#EDEDEF` | `#191A1F` | Titles and primary text |
| `inkBody` | `#D6D6DA` | `#303139` | Body text and secondary buttons |
| `inkNav` | `#B4B5BB` | `#494B54` | Inactive sidebar items |
| `inkSecondary` | `#A0A1A8` | `#565862` | Permission text and supporting copy |
| `inkTertiary` | `#808189` | `#676972` | IDs, times, counts, metadata, and muted body copy |
| `avatar` | `#26272C` | `#E6E7EC` | Agent avatar fill |
| `avatarInk` | `#C8C9CE` | `#42444D` | Agent avatar letter |
| `pickSelected` | `#17181C` | `#EBEBF0` | Setup agent card under the pointer or picked |
| `pickBorderSelected` | white 34% | black 34% | Picked setup agent card outline |
| `dropTarget` | `working` at 85% | `working` at 85% | Session drop target outline, dashed 1.5 pt |
| `progressTodo` | `#2A2B30` | `#D9DAE0` | Setup progress dots for upcoming steps |
| `notificationPreview` | `#28292E` at 72% | `#F0F0F4` at 72% | Setup notification preview fill |
| `claudeMark` | `#D97757` | `#D97757` | Claude brand mark |
| `rowDivider` | white 4% | black 4% | Attention and status list dividers |
| `timelineRule` | white 8% | black 8% | Task activity timeline connector |
| `cardShadow` | black 30% | black 8% | Task card shadow |
| `notificationShadow` | black 70% | black 18% | Setup notification preview shadow |
| `primaryTop` | `#F4F4F5` | `#27282F` | Primary button fill |
| `primaryHover` | `#FFFFFF` | `#33343C` | Hovered primary button fill |
| `primaryBottom` | `#DADADD` | `#15161B` | Pressed primary button fill |
| `primaryInk` | `#0B0C0E` | `#F7F7F8` | Primary button label |
| `primaryKeycapInk` | `#6E6F76` | `#C1C2CA` | Primary button shortcut text |
| `primaryBorder` | black 12% | black 12% | Primary button border |
| `secondaryFill` | white 4% | black 4% | Secondary button fill |
| `secondaryHover` | white 7% | black 7% | Hovered secondary button fill |
| `secondaryPressed` | white 2% | black 2% | Pressed secondary button fill |
| `secondaryBorder` | white 8% | black 8% | Secondary button border |
| `ghostHover` | white 6% | black 6% | Hovered ghost button fill |
| `ghostPressed` | white 4% | black 4% | Pressed ghost button fill |
| `keycapFill` | white 4% | black 4% | Keycap fill outside primary buttons |
| `keycapBorder` | white 10% | black 10% | Keycap border outside primary buttons |

| Status token | Dark | Light | Use |
| --- | --- | --- | --- |
| `needsYou` | `#F2994A` | `#9B4B12` | Needs-you glyph, count, and warning text |
| `blocked` | `#EB5757` | `#C23D3D` | Blocked glyph |
| `blockedText` | `#F08C84` | `#A82E2B` | Blocked reason and error text |
| `working` | `#4EA7FC` | `#2169BD` | Working glyph |
| `waiting` | `#808189` | `#676972` | Waiting-for-next glyph |
| `done` | `#63646A` | `#767781` | Done glyph |
| `success` | `#2FA866` | `#1D944F` | Setup checks and Copied, with a white check. Not a task status: Done stays gray |
| `warning` | `#E8B04B` | `#9A6700` | The triangle of a parallel-work warning (§4.18). Not a task status: the words beside it always say what it means |
| `link` | `linkColor` | `linkColor` | The key of the detail's issue, which opens it in the browser. Not a task status |

### 2.2 Status glyphs

| Status | Glyph | Size |
| --- | --- | --- |
| Needs you | Filled circle, `needsYou` | 8 pt |
| Blocked | Filled square with 2 pt corners, `blocked` | 8 pt |
| Working | Ring with a quarter gap, 2 pt stroke, `working`. Rotates once every 1.2 s, linear. Static under Reduce Motion | 9 pt |
| Waiting for next | Hollow ring, 1.5 pt stroke, `waiting` | 9 pt |
| Done | Filled circle, `done` | 8 pt |

Glyphs are decorative for VoiceOver. The status word must be in the accessible label of the row, card, or header that contains them.

### 2.3 Type

Use the system font (SF Pro) and SF Mono. Do not bundle Inter, which the mockups used only to approximate the look. Every number that changes uses `.monospacedDigit()`.

| Role | Size / weight |
| --- | --- |
| Detail title (PR 5) | 22 / semibold, tracking −0.4 |
| Toolbar title, card title, row title, sidebar item | 13 / medium |
| Supporting text, permission text | 12.5 / regular |
| Metadata, counts, times | 12 / regular |
| Small metadata | 11.5 / regular |
| Issue key on a card, issue status | 11.5 / medium, 11 / medium |
| Branch, paths, resume commands | SF Mono 11 |
| Shortcut keycap | 11 / regular |

Card titles wrap to at most two lines. Long titles in rows truncate at the tail.

### 2.4 Layout, radii, and motion

Use a 4 pt grid. Inner radius equals outer radius minus padding, with a 4 pt minimum. Pills and circles stay fully round.

| Element | Value |
| --- | --- |
| Sidebar width | 232 pt |
| Toolbar height | 48 pt |
| Sidebar item height | 28 pt, corner 6 |
| Board attention row | 40 pt, corner 6 |
| Needs-you list row | 44 pt, corner 6 |
| Column gap | 12 pt |
| Column minimum width | 200 pt; the board scrolls horizontally below that |
| Card | padding 10 × 12, internal gap 8, corner 8, stack gap 6 |
| Buttons | height 28 (24 in rows), corner 6 |
| Shortcut keycap | height 18, corner 4, 1 pt `keycapBorder`, `keycapFill`. On a primary button, use text only in `primaryKeycapInk` |
| Popover row | corner 10 inside 6 pt popover padding |
| Command palette | 640 pt wide, 104 pt below the window's top, corner 16 |
| Palette row | 38 pt for a task, 36 pt for an action, corner 10 inside 6 pt padding |

| Motion | Value |
| --- | --- |
| Hover fill or border | 120 ms ease-out |
| Disclosure chevron | 200 ms ease-in-out |
| Half-page scroll (⌃D, ⌃U) | 150 ms ease-out |
| Button press | moves 1 pt down |
| Setup check | the ring closes around the edge in 280 ms, the disc fills it from 180 ms and settles past its size, and the check is drawn from 280 ms, done at 540 ms |
| Copied | the icon shrinks away in 140 ms as a green check takes its place. The title switches at once |
| Refresh | the button’s own icon spins; label and width stay fixed. No spin for waits under 300 ms; once shown, at least one full turn |
| Reduce Motion | no rotation or movement; keep opacity changes |

### 2.5 Buttons

| Kind | Look | Where |
| --- | --- | --- |
| Primary | `primaryTop` fill (`primaryHover` on hover, `primaryBottom` pressed), 1 pt `primaryBorder`, label `primaryInk` | One per surface: New Task in the toolbar, Open Board in the popover |
| Secondary | `secondaryFill` (`secondaryHover` on hover, `secondaryPressed` pressed), 1 pt `secondaryBorder`, label `inkBody` | Refresh, Copy resume, Cancel |
| Ghost | Transparent at rest, `ghostHover` on hover, `ghostPressed` pressed | Assign, Dismiss, Restore, and Undo in lists, the `…` menu on a list's header, Quit |

Buttons that have a shortcut show it as a keycap after the label.

### 2.6 App icon

The icon is the sidebar's board mark on a graphite tile: three bars stepping down, the tallest lit in `needsYou` orange with a soft glow and the other two in white. It follows the macOS tile grid (an 824 px rounded square on a 1024 px canvas). One bold shape on a dark tile reads at Dock size and still matches the app; board layouts with many cards blurred at 32 px and below. Kanban Dev uses the same icon with the tallest bar in `working` blue, so the two copies differ in the Dock.

The tile has no light rim of its own. macOS 26 draws a light edge around every app icon, including Terminal and System Settings, and a rim in the artwork only added to it, so the icon looked outlined on dark windows such as Settings in dark mode ([#202](https://github.com/benny123tw/kanban/issues/202)). The system's edge stays, so the icon matches the other apps there. Drawing the bundle's image without the system's treatment would remove it too, but then the icon in Settings would have different corners, size, and shadow from the Dock and Finder.

`swift/Resources/AppIcon.svg` and `AppIcon-Dev.svg` are the sources. The PNG beside each is its 1024 px rendering, and `bundle-app.sh` builds `AppIcon.icns` from the PNG with `sips` and `iconutil`, so a build needs no SVG renderer. After changing an SVG, render it again at 1024 × 1024 with a transparent background, for example with headless Chrome: `--headless --default-background-color=00000000 --window-size=1024,1024 --screenshot=AppIcon.png AppIcon.svg`.

### 2.7 DMG install window

The release DMG opens as a 660 × 400 window with no toolbar, sidebar, or status bar. Kanban sits on the left and the Applications link on the right, both at 128 px with 13 px labels, under the line “Drag Kanban to Applications”. A dashed orange arrow curves from the app to the folder, a faint orange glow sits behind the app, and a footnote says to choose **Open Anyway** in Privacy & Security if macOS blocks the first launch. The volume icon is the app icon, so Finder shows the disk with Kanban's icon, including in the window's title bar where macOS shows one.

The background is light, `#F3F1EC`, because Finder draws the icon labels itself and keeps them black whenever the window has a background picture, in light and dark mode alike. A test with a dark background left both labels nearly invisible in both appearances, and Finder has no setting for the label color. The arrow uses a darker orange, `#D9762A`, so it holds up on the light ground.

`swift/Resources/DMGBackground.svg` is the source; the PNGs beside it are its 1x and 2x renderings, which dmgbuild combines into one HiDPI TIFF, so a build needs no SVG renderer. Render them again after changing the SVG, for example with headless Chrome at `--window-size=660,400` and `--force-device-scale-factor` 1 and 2. `swift/scripts/dmg-settings.py` holds the window layout, and the icon positions there must stay on the arrow's ends. `make smoke` reads the built `.DS_Store` back and checks the background picture, window bounds, icon size and positions, both background resolutions, and the volume icon against those settings.

`make-dmg.sh` builds the DMG with dmgbuild, which writes the layout into the volume's `.DS_Store` directly. Tools that script Finder through AppleScript, such as create-dmg, need a logged-in GUI session and an Automation grant, which the hosted release runner does not have. dmgbuild and its two dependencies are pinned by hash in `swift/scripts/dmgbuild-requirements.txt` and installed into a virtual environment under `swift/.build` on first use, which needs Python 3.11 or later and network access.

## 3. Data mapping

All values come from one `BoardSnapshot`. Projections are pure functions of the snapshot, so they can be unit-tested without the UI. Times are relative to `snapshot.now_ms`.

### 3.1 Columns

| Column | Tasks | Card label |
| --- | --- | --- |
| Needs you | `rollup == needs_you` | none |
| Blocked | `rollup == blocked` | none; the card shows `blocked_reason` |
| Working | `rollup == working` | none |
| Waiting for next | `rollup` is `idle`, `stale`, or `open` | `Idle`, `Stale`, or `Open` |
| Done | `rollup == done` | none |

Sort each column by `updated_ms`, newest first, with pinned tasks before the others (§3.8). Sort Done by `done_ms`, newest first, and show at most 10 cards followed by the text “N more”. Done cards render at 55% opacity.

### 3.2 Card

| Field | Source |
| --- | --- |
| ID | `task.id` in `inkTertiary` |
| Agents | Distinct `session.agent` values, in order of first session. Show a 18 pt avatar with one letter: `claude` → C (“Claude”), `codex` → X (“Codex”), anything else → its first letter, capitalized. Avatars overlap by 4 pt |
| Title | `task.title` |
| Blocked reason | `task.blocked_reason`, Blocked column only, `blockedText`, at most two lines |
| Warning | Only for a task with one: the most recent of `task.warnings`, below the blocked reason (§4.18) |
| Issue | Only for a linked task: the key and the issue's status, below the warning when present, else the blocked reason (§4.15) |
| Pull request | Only for a task with one: the number and one tag for the pull request that most needs you, below the issue, with “+N” for the others (§4.17) |
| Label | Waiting-for-next only, from §3.1 |
| Branch | `branch` of the session with the latest `last_event_ms` that has one; otherwise the latest binding’s branch; otherwise hidden |
| Sessions | “1 session”, “N sessions”, or “No sessions” |
| Updated | Relative time of `task.updated_ms` |
| Pinned, Snoozed | §3.8 |

### 3.3 Attention

The attention set is every unfinished task whose rollup is `needs_you` or `blocked` ([DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required)) and that is not snoozed (§3.8). Show `needs_you` tasks first, then `blocked`, each with pinned tasks first and then newest first.

| Field | Needs you | Blocked |
| --- | --- | --- |
| Glyph | Needs you | Blocked |
| Text | `blocked_reason` of the newest `needs_input` session, shown as written (for example `PermissionRequest: Bash`); fallback “Waiting for your input” | `task.blocked_reason`; fallback “Blocked” |
| Text color | `inkSecondary` | `blockedText` |
| Agent | That session’s agent | Agent of the newest session, if any |
| Resume command | That session’s `resume_command` only | `resume_command` of the newest session that has one |

Hide Copy resume when there is no resume command. A needs-you row never borrows another session’s command: it would resume the wrong conversation.

### 3.4 Counts

The toolbar and popover header count tasks by rollup: `needs_you`, `blocked`, and `working`, without the snoozed ones, which the sections below them leave out too. The sidebar's Working and Waiting for next count every row on their page, also the snoozed ones. Sessions without a task are never counted. The menu bar item shows the attention count (needs you plus blocked) and hides the number at zero.

### 3.5 Half-done (popover)

Unfinished tasks that are not snoozed, whose rollup is `idle`, `stale`, or `open`, with a half-done session or a resolved next step ([DESIGN §6](DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have)). The line is that next step. Pinned first, then newest first, at most 3.

### 3.6 Unassigned sessions

Rows show `session.title`, then “Agent · state · time” where state is one of working, needs input, idle, completed, or stale. Unassigned sessions are never counted in the header and never notify.

Clicking a row opens the session's page (§9.2). The whole row is the target except its own buttons, which do only what they say. The row whose session is open has the `rowSelected` fill, as the current item in the navigation does. While a row edits a new task's title, a click on it opens nothing. ⌘-click and ⇧-click select rows instead of opening them (below).

You can dismiss a session you do not want to track ([DESIGN §5.6](DESIGN.md#56-notifications-and-the-unassigned-list-), [#157](https://github.com/benny123tw/kanban/issues/157)). It leaves the Unassigned list and its count, here and in the popover, and nothing is deleted.

- Each row has a ghost **Dismiss** icon button (an `inkTertiary` ×) after **Assign**. It is always visible, so a row does not change on hover. The two buttons sit flush, and their own padding separates them, because the detail line needs the width in the 232 pt sidebar.
- **Dismiss N Ended Sessions** in the Unassigned header's menu (below) dismisses the ended sessions on screen when you choose it, not ones that end later, and leaves out one that has resumed since the last refresh.
- Neither asks for confirmation, because both can be undone. A notice such as “Dismissed 161 sessions” appears with an **Undo** button. Undo restores exactly the sessions that were hidden. A session that a task came to own in the meantime is skipped and not counted.

Actions for a whole list sit on the list's header, as in the sidebars of Finder and Mail ([#210](https://github.com/benny123tw/kanban/issues/210)). **Dismiss All Ended** used to be a ghost button above the first row. It read like a session titled “Dismiss All Ended”, it acted on the whole list from among the rows, and it scrolled away with them.

- The **Unassigned** and **Dismissed** headers end with a ghost `…` button after the count: the SF Symbol `ellipsis` in `inkTertiary`, 24 × 20 pt, the size of a row's **Dismiss** button and in line with it. It is always visible, for the same reason as **Dismiss**. VoiceOver reads it as “Unassigned actions” or “Dismissed actions”, and its help text says the same. The rest of the header still collapses and expands the list, and keeps its label and value.
- A right-click anywhere on the header opens the same menu.
- Unassigned's menu: **Dismiss N Ended Sessions**, or **Dismiss 1 Ended Session**, then a separator, then **Collapse Unassigned** or **Expand Unassigned**. N counts the ended sessions on screen, the ones the item dismisses. With none, the item is disabled and reads **No Ended Sessions**, so the menu says why it can't act.
- Dismissed's menu: **Restore All N Sessions**, or **Restore 1 Session**, then a separator, then **Collapse Dismissed** or **Expand Dismissed**. Restore All returns every dismissed session on screen to Unassigned. A session that a task claimed since the last refresh is skipped, because the claim already ended its dismissal. A session that joined a task through its branch in the meantime stays dismissed in the ledger, so Restore All returns and counts it, although it shows on the task and not in Unassigned.
- Each item counts only the sessions that no other write holds (§6), so a session that is being assigned is neither counted nor acted on. With none left, the item is disabled.
- The empty Unassigned header is disabled, and so are both of its menus. Otherwise **Expand Unassigned** would close the notice of the dismissal that emptied the list, and open the list once it fills again.
- Neither item asks first. Both can be undone, and each names how many sessions it acts on before you choose it. Restore All shows “Restored N sessions” with **Undo**, which dismisses exactly those sessions again and skips one that a task came to own in the meantime.
- Only **Dismiss** and **Dismiss N Ended Sessions** move the open session's page on (§9.2). Restore All and Undo leave the page where it is, also when the Undo of Restore All hides the open session again. Restore All only adds sessions to Unassigned. Undo corrects the lists without taking you away from the page you are reading.
- **Collapse** and **Expand** do what a click on the header does, with the same animation and the same scroll from under a pinned header (below). The menu lists them too, so the `…` button alone offers every action on the list, to the keyboard and to VoiceOver as well.
- The command palette offers **Dismiss Ended Sessions** under the same condition as the menu item (§4.7).

Filing a session can bind its feature branch to the task, and then the other sessions on that branch join too. When there are any without a task, the app asks first ([DESIGN §5.5](DESIGN.md#55-session--task-assignment--boardrs), [#191](https://github.com/benny123tw/kanban/issues/191)). This covers every way to file one: **New Task…** and the open tasks in an **Assign** menu, in the sidebar, the popover, and on the session's page, and a drop on a card.

- The title is “Include other sessions on “feature/login”?” and the text is “3 other sessions on this branch have no task. If you include all, later sessions on the branch join too.”
- **Only This Session** is the default button. **Include All 4** counts the session itself. **Cancel** writes nothing, and a title typed for **New Task…** stays in its field.
- The number can be higher than the sidebar suggests, because dismissed sessions on the branch would join too.
- The board window asks in an alert. A drop can land far from the sidebar, where a line of text would be missed, and page keys are off while it shows.
- The popover asks below its list instead. It closes when another window takes the keyboard, so an alert could take it away. Closing the popover, or the title field, cancels the question. When the popover closed before the question could show, the notice below the list says that nothing was assigned.
- There is one question at a time. The session stays reserved until the answer, so its row cannot start a second write.

#### Selecting several rows

Catch Up (§4.12) and the sidebar's Unassigned and Dismissed lists let you select several rows and act on them at once ([#208](https://github.com/benny123tw/kanban/issues/208)). Clearing out a long list no longer takes one click on each row's ×, and a few chosen sessions don't need **Dismiss N Ended Sessions**, which takes every ended one.

- A click opens the row, as before, and leaves that row alone selected. ⌘-click adds a row to the selection or takes it out, without opening anything. ⇧-click selects the rows from the anchor to the clicked row, in the order the list draws them. The anchor is the row of the last click or ⌘-click. A new ⇧-click from the same anchor replaces the range it made, and keeps the rows that ⌘-clicks added outside it, as in Finder.
- The sidebar keeps one selection, in one of its two lists. A ⇧-click range stays within that list, and a click in the other list starts a new selection there. A ⌘-click while a session's page is open starts from that session's row when the list draws it, so a click and then a ⌘-click select two rows, as in Finder.
- The sidebar's selection ends with the next page change, a cursor key, or a click on Catch Up. A click or a cursor key on Catch Up while the sidebar has a selection ends the sidebar's, and a ⌘-click or ⇧-click in the sidebar shrinks Catch Up's selection to its cursor row. So there is one selection that keys act on. Sessions that leave their list leave the selection, and a list that collapses ends it.
- Each row in a selection of several rows has the `rowMultiSelected` fill, the accent at 16% in dark and 12% in light, without a checkbox or a pill. The accent marks the selection, as it marks the cursor's ring, and is not a status color (§1). The open session's row keeps `rowSelected`, also when it is the one selected row. In a selection of several rows it gets the accent fill like the others, so the selection reads as one. A single row that a ⌘-click selected without opening it gets the accent fill too, because the sidebar has no cursor ring to show it.
- Esc first ends a selection that a ⌘-click or a ⇧-click made, in one press, and then does what it did before (§4.9). Return with several rows selected opens none of them and makes no sound. With one row that a ⌘-click selected, Return opens it.
- ⌫ or ⌘⌫ dismisses the selected sessions, with **Undo** and without asking, as **Dismiss** does, on any page while the sidebar holds the selection. In the Dismissed list it does nothing and makes no sound (§4.9).
- With nothing selected in the sidebar, ⌫ or ⌘⌫ on the page of an Unassigned session dismisses that session, however the page was opened: from the sidebar, Catch Up, the palette, a notification, or J and K on another page. The page then moves on to the next session, as it does after **Dismiss**, and nothing is selected there. So repeated presses work down Unassigned one session at a time, each with its own notice and **Undo**. The open session's row looks selected, so ⌫ acts on what the sidebar shows. On a page with nothing else to dismiss, such as a session of a task or a dismissed one, ⌫ does nothing and makes no sound.

A right-click on a row, or VO-⇧-M, opens the row's menu. On a selected row the menu acts on the whole selection. On any other row it acts on that row alone and leaves the selection as it was. The menu holds only the items that every row it acts on allows. The others are left out, not disabled, so the menu does not list what the selection can't do.

| Rows | Menu |
| --- | --- |
| One Unassigned session | **Open**, **Assign to Task** with the open tasks as a submenu, a separator, **Dismiss Session** |
| Several Unassigned sessions | **Dismiss N Sessions** |
| One Dismissed session | **Open**, **Restore Session** |
| Several Dismissed sessions | **Restore N Sessions** |

- **Dismiss N Sessions** and **Restore N Sessions** act like **Dismiss** and **Restore All**: no confirmation, the notice “Dismissed N sessions” or “Restored N sessions” with **Undo**, and one **Undo** for all of them. Only a dismissal moves the open session's page on. A restore and an **Undo** leave the page where it is.
- A session that another write holds, such as one being assigned, can't be dismissed or restored meanwhile, so the item is left out while one in the selection is held.
- **Assign to Task** is a submenu and so has no ellipsis. It lists the open tasks, as the row's **Assign** menu does. It leaves out **New Task…**, which needs the row's title field and stays with the **Assign** button. It is offered for one session only: a branch question (below) is about one session, and filing several sessions into one task at once is rare enough that the drag and the **Assign** menu cover it.
- While a row's title field names a new task, the row has no menu, as a click on it opens nothing. The menu's items would act on a session that the field is about to file.
- The popover's rows have no selection and no row menus. It is a quick glance, and the board window is where a list gets cleared out.

In the sidebar, the **Unassigned** and **Dismissed** headers stay at the top of the list while their rows scroll under them, so a long list still shows which list you are in and how many it holds ([#209](https://github.com/benny123tw/kanban/issues/209)). Scrolling into Dismissed brings its header up to push the Unassigned header out. The `…` menu is part of the header, so it stays in reach too.

- Both lists are sections of one `LazyVStack` that pins section headers, so the sidebar keeps the lazy building of #188 (§9.1).
- A pinned header has the solid `sidebar` fill, the sidebar's own background, so rows do not show through it. It is not glass, because it is not a floating layer.
- A `hairline` under the header shows only while rows are under it. A header in its own place has nothing under it to separate, and a line there would only add noise. A header counts as pinned when it is at the top of the scroll view, or partly above it while the next header pushes it out, but not at the top of the content, where the Unassigned header sits before the list scrolls. The checks allow half a point for rounding.
- Clicking a pinned header still collapses or expands its list. Collapsing Unassigned from under its pinned header scrolls the list to the top, where its header now is, instead of leaving the view somewhere in Dismissed. Collapsing Dismissed scrolls its header, which is then the last row, into view at the bottom. It scrolls to the header itself rather than to the end of the content, because the lazy stack's estimate of where the content ends can be far off. The estimate of where the header is can be off too: the lazy stack measures the rows that the scroll brings into view, and the content grows past the view again. With a legacy scroller, that left the header hundreds of points below the view in most test runs. So the list scrolls to the header again each time the content's height changes, until the header is at the bottom of the view, the user scrolls, or a list or a session opens. The popover's Unassigned header collapses the same list, so the sidebar scrolls only when the header was pinned at the moment of the collapse; a sidebar showing Dismissed stays where it is. The rows collapse with the header's disclosure animation, but the scroll jumps in one step, so the two do not fight; the tests collapse with that animation.
- When a session whose row is out of view opens, by a click, the palette, or J, K, or **Dismiss** on a session's page, the list scrolls until the whole row is in view below the pinned header. `scrollTo` alone puts a row that was above the view at the very top, under the header. So the open row carries an invisible mark that reaches one header's height above it, and the list scrolls to that mark too. The mark is a background with a custom layout that reports the row's height plus the header's and the 2 pt gap. A negative top padding or an alignment guide also places it there, but `scrollTo` then scrolls only as far as the row. The list waits for the mark until it is in view, the user scrolls, or either list opens or closes, so it never pulls the list away from where the user put it. A list shorter than a row and a header, as above a long notice, can never show the whole mark, so there only the user's scroll or a list opening or closing ends the wait. The list reads the user's scrolling from the scroll phase, which a trackpad and a mouse wheel set and a `scrollTo` leaves idle. A session outside the expanded lists, such as one a task owns, has no row and so no mark.
- A row the lazy stack has not built is placed by estimating the rows above it, so a far `scrollTo` can stop short of the row. The stack then measures the rows it did build, which can move the content again. The list therefore asks for the row again each time the content moves or changes height, until the row is built. Asking once left the row out of view in 9 to 14 of 55 jumps in a Dismissed list of 200, most of them from far below the row. Asking again landed all of them, with at most 7 more requests.

### 3.7 Relative time

| Age | Text |
| --- | --- |
| Under 10 s | now |
| Under 1 min | `12s` |
| Under 1 h | `3m` |
| Under 1 day | `2h` |
| Under 7 days | `3d` |
| Older | Short date, `Dec 4` |

Accessible labels spell the value out, for example “updated 12 seconds ago”.

### 3.8 Pinned and snoozed (M4)

[DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 8, has the rules.

**Pinned.** A filled pin (`pin.fill`, 9.5 pt, `inkTertiary`) follows the ID on a card and the title on a row. It is as quiet as the branch icon, because the place at the top already says that the task matters. Catch Up rows have no pin, because that page is in the order of its changes.

**Snoozed.** A small clock (`clock`, 9.5 pt) and the time, in `inkTertiary`. On a card it is a line of its own below the title. On a row under Needs you it takes the place of the age. In the other lists it takes the place of the branch, so the title keeps its width at the minimum window width. The time is as short as it can be, in the locale's format:

| The snooze ends | Text |
| --- | --- |
| Today | Until 3:20 PM |
| Tomorrow | Until tomorrow 9:00 AM |
| Within 6 days | Until Mon 9:00 AM |
| Later | Until Jul 20 at 2:20 PM, with the year from 365 days on |

**The Snooze menu** has **In 1 hour**, **In 3 hours**, **Tomorrow 9:00 AM**, and **Next week, Mon 9:00 AM**, then **Choose a Time…**. While the task is snoozed, **End Snooze** comes first, and the other items replace the time.

| Place | Control |
| --- | --- |
| Task detail | A pin button and **Snooze**, between **Copy handoff** and **Mark done** (§9) |
| Needs you strip and page | The menu, in place of the age while the pointer is on the row or the button has the focus. On a snoozed row the button is the time itself. So no row sets room aside for it, and the text keeps its width |
| Popover, Needs you | The same button, 20 pt high in the corner below the text, beside the line that is always short. It has the preset times only, because a calendar does not fit the popover |
| Command palette | §4.7 |

A hidden button cannot be found with VoiceOver, so the menu's times and **End Snooze** are also actions of the row. A change that fails for a task whose detail is closed shows in the notice of the Unassigned list, as assigning does.

**Choose a Time…** opens a popover at the button with a calendar of its own and a list of common times. It replaces the stock graphical `DatePicker`, which left the right half of the popover empty and marked the chosen day in the system blue ([#189](https://github.com/benny123tw/kanban/issues/189)). The popover keeps the system popover background. It is 464 pt wide with 16 pt padding, and holds, from the top:

- The title, “Snooze KAN-42 until”, in 13 / medium `ink`.
- 14 pt below the title, the calendar on the left, 210 pt wide, then a 1 pt `hairline` rule and the time column, which fills the rest. 16 pt separates each from the next.
- A `hairline` from edge to edge of the popover, then the footer. On its left, the end in the locale's format, such as “Sat, Dec 19 at 9:00 AM”, in 12.5 / medium `ink`, with the year from 365 days on, as in the snoozed time above. Below the end, how far away it is, such as “in 45 min”, “in 17 hours”, or “in 3 days”, in 11.5 `inkTertiary`. On the right, **Cancel** (ghost, with an `esc` keycap) and **Snooze** (primary, with `↩`).

The picker starts at tomorrow 9:00, the time of the Tomorrow item. The snooze ends when the chosen minute begins. When the end has passed, the second line of the footer reads “That time has passed” in `needsYou`, and **Snooze** is off. The picker's time follows the board clock, which can be one 10 s tick old, so a press of **Snooze** first reads the clock again and refuses a minute that passed since; the footer then shows the passed state. The first weekday, the month and day names, and 12- or 24-hour time follow the snooze calendar and locale, `BoardModel.snoozeTimes`, and never the machine's. `SnoozeChoice` holds the date math beside `SnoozeTimes`, so its tests run with a fixed calendar, locale, and time.

The calendar shows the month and year in 13 / medium `ink` and 24 pt buttons for the previous and next month. Previous is off in the current month, and next has no limit. Below are the locale's short weekday names in 11.5 `inkTertiary`, then the days: 7 columns of 28 pt cells with corner 6, 2 pt apart, with 12.5 pt digits in `inkBody`. The calendar always has 6 weeks, so the popover keeps its height from month to month. Days of other months are empty cells.

| Day | Look |
| --- | --- |
| Today | Semibold `ink`, with a 3 pt dot under the digit in the text color |
| Under the pointer | `popoverRowHover` fill |
| Chosen | `primaryTop` fill and semibold `primaryInk`, the neutral of the primary button. The system blue would color a day that has no status (§1) |
| Keyboard focus | A 2 pt ring in the system accent, 1 pt outside the chosen day, as macOS draws its focus ring. It shows only once the keyboard reaches the calendar, with an arrow or Tab. The popover opens without it, also when Return picked **Choose a Time…** in the menu, and a click on a day gives the calendar the keyboard without it, so a mouse user never sees a ring they did not ask for. No ring surrounds the whole calendar |
| Before today | `inkTertiary` at 45%, and cannot be chosen |

The time column has a “Time” label in 12 `inkTertiary` above a 28 pt field with the `field` fill, a 1 pt `cardBorderStrong` border, and corner 6. The field shows the chosen time in the locale's format and has a 2 pt ring in the system accent while it has the keyboard. A valid time sets the chosen time as it is typed, undone, or redone. The field reads “9”, “930”, “9:30”, “21:30”, and “9:30 pm” in every locale, and also the locale's own text, such as “晚上9:30”. Other text leaves the last valid time in force, and the field shows that time again when it loses the keyboard. A time the chosen day skips, such as 2:30 on the day the clocks go from 2:00 to 3:00, becomes 3:00, the time the snooze would end, so the field, the checkmark, and the footer agree; choosing another day keeps 3:00.

Below the field are 8:00, 9:00, 12:00, 14:00, and 18:00, in the locale's format, as 28 pt rows with corner 6 and the day's hover fill. The row equal to the chosen time, typed or picked, is `ink` medium with a checkmark at the right. While today is chosen, a time that has passed is off.

| Key | In the popover |
| --- | --- |
| Left, Right | Moves the chosen day back or forward a day |
| Up, Down | Moves the chosen day back or forward a week |
| Tab | Moves from the calendar to the time field, the time rows, **Cancel**, and **Snooze** |
| Return | Snoozes, also while the time field has the keyboard |
| Esc | Closes the popover |

An arrow that leaves the month shows the next or previous month. An arrow that would go before today stops at today. The month buttons are left out of the Tab loop, because the arrows already cross months. Without Full Keyboard Access, macOS leaves all buttons out of the Tab loop, so Tab then moves only between the calendar and the time field.

VoiceOver reads each day's full date, such as “Saturday, December 19, 2026”, adds “today” to today, and reads the chosen day as selected. The days are not in the Tab loop, so the calendar is read as the month with the chosen day's full date as its value, and an arrow announces the new day. Days before today are not enabled. The time row of the chosen time reads as selected.

## 4. Board window

`Window("Kanban", id: "board")` with `.defaultLaunchBehavior(.suppressed)`. Default size 1280 × 800, minimum 960 × 600. A user launch and a reopen while running present it. While it is open, Kanban appears in the Dock and Cmd-Tab; closing it returns the app to the menu bar only.

The content extends under the hidden title bar. The sidebar reserves space above the app mark for the window controls.

### 4.1 Sidebar

From top to bottom:

1. App mark (20 pt rounded square with three bars) and “Kanban”.
2. Navigation: **Board** (⌥⌘1) and **Needs you** (⌥⌘2) with its count in `needsYou`. The current item uses `rowSelected` and `ink`.
3. **Unassigned** disclosure with the session count, collapsed at launch. Expanded, it lists §3.6 rows, each with a ghost **Assign** menu (**New Task…**, then the open tasks; see DESIGN §9.0), followed by “Unassigned sessions never notify.” It is disabled at zero. Each row also has **Dismiss**. The header's `…` menu and context menu dismiss the ended sessions, and collapse or expand the list (§3.6). Click a row to open the session's page, or drag it onto a card that is not Done to assign it. The list scrolls to the row of a session that opens out of view, as when J, K, or **Dismiss** on the page moves to one, and the header stays at the top while its rows scroll (§3.6). Below it, a **Dismissed** disclosure appears only when there are dismissed sessions, also when Unassigned is empty. It is collapsed at launch and shows its count. Its rows have the title in `inkSecondary`, the same detail line, and a ghost **Restore** button, and open the session's page too. Its header's menu has **Restore All** (§3.6). Only these two lists scroll: navigation above it and the footer below it stay in the window.
4. Footer pinned to the bottom: the resolved data directory from `Board.data_dir()` in SF Mono 10.5, `inkTertiary`, selectable. When the snapshot skipped lines, add “N log lines skipped” above it.

M2 has no other sidebar items. See [§12](#12-deferred-to-m3). M3 adds the status lists in §4.6, and M4 adds **Catch Up** below them (§4.12) and the **Projects** section between Catch Up and Unassigned (§4.13). Holding ⌘ shows the section shortcuts beside their labels (§4.10).

### 4.2 Toolbar

On the leading edge, **Back** and **Forward** as ghost icon buttons (‹ ›, see §9.1). Then the title of the current view and a subtitle in `inkTertiary` (“N open tasks” or “Agents waiting on you”). The board's title is the project or repository it shows, or “All projects” (§4.13). The trailing edge holds the key hints when available (§4.9), then **Refresh** (secondary, ⌘R) and **New Task** (primary, ⌘N). When the window is too narrow to show every hint on one line, the toolbar shows none of them, so nothing wraps or is cut off. Refresh and New Task always show their keycaps. Back and Forward show theirs on a held ⌘ (§4.10).

### 4.3 Board view

1. **Needs you** section: a 32 pt group header with the needs-you glyph, “Needs you”, and the attention count, on a `groupBand` fill. Then one 40 pt row per attention task: glyph, ID, title, attention text (fills the remaining width and truncates), agent avatar, relative time, and **Copy resume**. Clicking the row opens that task’s detail (§9). §3.8 has the pin and the Snooze menu. When the set is empty but the board has tasks, show one row: “Nothing needs you.” When there are no tasks at all, hide the section: it would only repeat the empty Needs you column (§7, No tasks).
2. **Columns**: five columns in §3.1 order. Each header has the glyph, column name, and count. Cards stack below. An empty column shows “No tasks” in `inkTertiary`.

Clicking a card selects it and opens its detail (§9). Closing the detail or going Back returns to the board with that card selected. The keyboard moves the same selection (§4.9). The selected card has a 2 pt ring in the system accent.

### 4.4 Needs you view

The attention set as a full-height list in two groups, **Needs input** and **Blocked**, each with a group header like §4.3. Rows are 44 pt with the same fields as the board’s attention rows. A footer line reads: “These are the tasks that send notifications. A row leaves once the agent gets its answer or the task is unblocked.” With nothing to show: “All clear. You will get a notification when an agent asks.”

Needs you lists every project's tasks whatever the board shows. Each row has a tag with its project before the time (§4.13).

Below them, a **Snoozed** group lists every snoozed task whatever its state, the first to end first, with the same fields and the time instead of the age (§3.8). Its header has no glyph, because the rows have different states, and the sidebar's count leaves them out. It shows also when the rest is all clear. The keyboard cursor goes through it like the other groups.

## 5. Menu bar popover

`MenuBarExtra` with `.menuBarExtraStyle(.window)`. The label is a template image of three bars plus the attention count from §3.4.

Leave the popover background to the system so macOS 26 draws its Liquid Glass material and handles Reduce Transparency. Do not paint an opaque background or a custom blur. The glass follows the application-wide appearance (§4.8). Rows inside use `popoverRowHover` on hover.

Width 376 pt. Sections, top to bottom, separated by hairlines:

1. **Header**: “Kanban” and the three counts from §3.4 as glyph plus number.
2. **Needs you**: every attention task, at most 5, then “N more on the board”. Pinned tasks come first in the whole section (§3.8). Each row has the glyph, title, attention text, a line with ID · agent · time, and **Copy resume**. Clicking a row opens the board on that task’s detail.
3. **Half-done**: §3.5 rows with a hollow glyph, title, “Next: …”, and ID · label · time.
4. **Working**: at most 5 single-line rows with the working glyph, title, and time, without the snoozed ones.
5. **Unassigned**: collapsed disclosure with the count. The header has the `…` menu and the context menu of the sidebar's Unassigned header (§3.6). Expanded rows show the title, agent, a ghost **Assign** menu (**New Task…**, then the open tasks), and **Dismiss**. Clicking a row opens the board on that session's page (§9.2). Drag-to-assign and the Dismissed list are sidebar-only.
6. **Footer**: **Open Board** (primary, ⌘O), **New Task** (secondary, ⌘N), then **Settings** (gear, ⌘,) and **Quit** (ghost).

Sections with no rows are omitted, except Needs you, which shows “Nothing needs you.” The popover sizes to its sections, and they scroll only when the popover would exceed the screen height.

Show the Unassigned notice outside the scrolling session list so it stays visible even after the list empties. The board sidebar follows the same rule. The notice is either an error in `blockedText`, or the result of a dismissal or a restore in `inkSecondary` with **Undo** (§3.6). There is one at a time, and both surfaces show the same one. In the board window, a notice for an action taken on Catch Up shows over the bottom of that page while it is on screen, instead of in the sidebar (§4.12).

Open Board, New Task, and row clicks present the board: set the regular activation policy, call `openWindow(id: "board")`, and then `NSApp.activate(ignoringOtherApps: true)`. The cooperative `NSApp.activate()` can leave the board behind the previous app right after the switch from the accessory policy.

Presenting a window then closes the popover, because macOS leaves it open over the app's own windows ([#190](https://github.com/benny123tw/kanban/issues/190)). This covers Open Board, New Task, Settings, the row clicks, “N more on the board”, and the same commands by shortcut, including the command palette's. An action that you finish in the popover leaves it open, because you often do several in a row: Copy resume, Snooze, Assign, Dismiss, the Unassigned header's menu, Undo, and expanding Unassigned. The header's menu is an `NSMenu`, as the **Assign** and **Snooze** menus are. It doesn't take the keyboard from the popover, so the popover stays open while it shows.

The popover closes through SwiftUI's `dismiss` action. On macOS 26.5.1, a scratch app that closed the popover's `NSWindow` instead needed two clicks on the icon to open it again.

## 6. Actions

All Rust calls run off the main actor. Errors surface as text near the control that triggered them; there are no alerts. An action that reads a text field uses the text that the field shows, also right after ⌘Z or ⇧⌘Z ([DESIGN §9.1](DESIGN.md#91-interface)).

| Action | Behavior |
| --- | --- |
| Refresh (⌘R) | Forces a new read alongside automatic updates. The button is disabled while the read runs. It also reads the linked issues again, and does not wait for their servers (§4.15) |
| Link Issue…, Unlink, Refresh Issue, Open in Jira or Gitea, Copy Link | §4.15 |
| Add Pull Request…, Not About This Task, Refresh Pull Request, Open in Gitea or GitHub, Copy Address | §4.17 |
| Open a session | Clicking a row in the sidebar's Unassigned or Dismissed list, or in the popover's Unassigned list, shows the session's page (§9.2) over the page on screen. In the sidebar, ⌘-click and ⇧-click select rows instead (§3.6) |
| Copy resume | Puts the exact `resume_command` string on the pasteboard. The icon turns into a green check and the label into “Copied” for 1.5 s, with the button width locked |
| Copy handoff | Puts the open task's handoff text on the pasteboard, with the same check and “Copied” as Copy resume. [DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 5, has the text's rules |
| Create task from session | **New Task…** in the row’s ghost **Assign** menu, ahead of the open tasks. The row’s title becomes a text field prefilled with `session.title` and selected. Return calls `create_task_from_session(session_key, title, choice)`, which can ask about the branch first (§3.6); Escape cancels; an empty title disables Return. On success, refresh and select the new card. On `Conflict`, show “Already assigned to KAN-n” and refresh. On `NotFound`, show “This session no longer exists” and refresh. Otherwise show the error message. The message stays below the list, even when the list is now empty, until dismissed or the disclosure is toggled. **New Task…** on the session's page opens the same field there, and success shows the new task in place of the page (§9.2) |
| Assign to a task | An open task in a row's **Assign** menu or the session page's, or a drop on its card, calls `assign_session(session_key, task_id, choice)`, which can ask about the branch first (§3.6). On success, refresh and select the card unless a detail is open. If the open page is that session's, show the task in its place (§9.2). An error shows in the notice below the list |
| Dismiss, Dismiss N Ended Sessions, Restore, Restore All, Undo, and the row menus' Dismiss and Restore | Call `dismiss_sessions`, `dismiss_ended_sessions`, or `undismiss_sessions` with the rows' session keys, then refresh. The call returns the keys it changed; Undo passes those back. The sessions are reserved from the click until the refresh, as they are for create and assign, so one session never has two writes racing: its **Assign** menu and drag are off meanwhile, and a session that is being assigned is left out of a bulk dismissal. An error shows in the notice below the list. Each of these actions replaces the previous notice. When **Dismiss** or **Dismiss N Ended Sessions** takes the open session off the list, its page moves on to the next one (§9.2). Restore All and Undo leave the page where it is (§3.6) |
| New Task (⌘N) | Opens a sheet on the board window with a title field, **Create** (primary), and **Cancel**. Create calls `create_task(title)`, which writes `by = "user"`. On success, refresh and select the new card. Both create actions first check that an explicit data directory still exists, so a mistyped `--data-dir` is never created. “On success, refresh” means a read that starts after the write: a read already running is followed by one more. From the popover, New Task opens the board window first |
| Pin, Snooze, End Snooze | Call `pin`, `unpin`, `snooze`, or `unsnooze`, then refresh (§3.8). An error shows in the detail when it is open on that task, and otherwise in the notice below the Unassigned list |
| Open Board (⌘O) | Opens and activates the board window |
| Mark All as Seen, Mark as Seen | Marks the rows of **Catch Up** that are on screen, or the rows a row menu acts on (§4.12). An error shows above the rows |
| Quit | Terminates the app once the task writes in flight finish, after at most 10 seconds (below) |

**Quitting waits for task writes** ([#142](https://github.com/benny123tw/kanban/issues/142)). Every write the app makes to `tasks.jsonl` goes through one path in `BoardModel`: both create actions, assign, dismiss and its undo, pin and snooze, the detail's edits, **Done**, **Reopen**, **Archive**, **Unarchive**, **Archive all**, linking and unlinking an issue, and the automatic archive (§4.8). What you have seen (§4.12) takes the same path to `seen.json`. Quitting waits until every write on that path has finished, or for at most 10 seconds, then stops the live worker. Within the same limit it also waits for the reminders of snoozed tasks (below).

- `tasks.lock` is a file that only its writer removes. A process that exits mid-write leaves the file behind. Every other writer, `kan` and the hooks included, then waits for the file. A writer gives up after 3 seconds, and the file counts as leftover only once it is 10 seconds old ([DESIGN §5.4](DESIGN.md#54-task-layer-new--taskrs)).
- Quitting waits at most 10 seconds, the age at which other writers treat `tasks.lock` as leftover. The app reads that age from kanban-core's `LOCK_STALE_AFTER` through `lock_stale_after_ms`, so the two cannot drift apart.
- A write holds the lock only while it reads `tasks.jsonl` and appends, which takes milliseconds. It waits at most 3 seconds for a lock that another process holds. A write still running after 10 seconds is almost always stuck before it takes the lock, in a file system that does not answer. Quitting then leaves no lock behind. In the rare case that the write holds the lock when quitting goes ahead, the lock it leaves delays other writers by at most 10 seconds.
- A write to `seen.json` takes no lock, but a write that is cut off can leave `seen.json.kanban-tmp` behind. The next one removes it.
- Once quitting begins, no new write starts. An action that would write returns without writing and without an error, because the window closes a moment later. Create and assign return the outcome `quitting`, and the New Task sheet stays as it is.
- macOS shows a reminder while Kanban is not running only if it has the request (§10). After a pin, a snooze, or a write from the detail, quitting therefore waits until the board was read again, and until macOS has confirmed the requests that follow from it. **Done** and **End Snooze** take the request back before Kanban quits too, but macOS has no confirmation for that.
- A refresh of the linked issues saves to `issues.json` under `issues.lock`. Quitting ends the refresh and waits for a save in progress, but not for a server.
- Other reads take no lock, so quitting does not wait for them. The live worker rotates the event log under `events.lock`. Quitting stops the worker, and the stop waits for a rotation in progress.
- A crash or a forced quit can still cut a write off and leave the last line of `tasks.jsonl` incomplete. Readers skip that line and count it as a bad line. The next write starts on a new line, so the cut line never joins a new op.

## 7. States

| State | Behavior |
| --- | --- |
| First read | Read the snapshot at launch. If it takes longer than 300 ms, show the layout with empty columns and no spinner |
| Read failure | Board: replace the content with “Couldn’t read Kanban logs”, the error message, and **Try again**. Popover: the same as one row |
| Skipped log lines | Sidebar footer note from §4.1. The board still renders |
| No tasks | Hide the Needs you section. Keep the five column headers dimmed: glyphs at 50% opacity, names in `inkTertiary`, and counts (0) in `inkTertiary` as usual. Use colors rather than opacity for the text, so it stays at or above `inkTertiary` (§8). Below them, fill the remaining height and center one block, about 48 pt padding above and 96 pt below, with about 14 pt between groups: a 36 pt rounded tile (9 pt radius, `tile` fill, `tileBorder` inner hairline) holding the board mark as an `inkTertiary` outline drawn inside each bar so the bars stay apart, hidden from VoiceOver; the header “No tasks yet” (14 pt semibold, `ink`); “Create a task for the work you hand to an agent. Its sessions, branch, and questions show up here.” (13 pt, `inkSecondary`, at most 380 pt wide); one row with a secondary **New Task** button (⌘N hint, same action as the toolbar’s), “or run” in `inkTertiary`, and the selectable chip `kan new "Fix the login redirect"` (SF Mono 12, card fill, hairline); and “Agent sessions that start without a task appear under Unassigned in the sidebar.” (12 pt, `inkTertiary`, at most 380 pt wide). The block does not scroll vertically; the 960 × 600 minimum leaves room for it. While the first read loads, show neither the block nor the Needs you text |
| Pending action | Disable the control. Show a spinner only after 300 ms |

## 8. Accessibility

- Cards and rows are buttons. Their label reads ID, title, status, agents, session count, and age, for example “KAN-19, Task timeline projection in core, Working, Claude and Codex, 3 sessions, updated 12 seconds ago”. After the status come “pinned” and “snoozed until Mon 9:00 AM” when they apply. A board card also reads its issue, for example “Jira issue AUTH-123, In Progress”, and has an **Open AUTH-123 in Jira** action (§4.15).
- A Catch Up row reads its ID or agent, title, status, each of its lines, and the age of the change, for example “KAN-19, Task timeline projection in core, Needs you, Claude is waiting: Install browsers, 2 more changes, changed 3 hours ago”.
- Icon-only and repeated buttons carry a specific label, for example “Copy resume command for KAN-18” or “Dismiss Review PR 154”.
- A session's row is a group. Its first element is the button that opens the page, whose label reads title, agent, state, and age, for example “Review PR 154, Codex, idle, active 5 minutes ago”. The row's own buttons follow. The open session's button reads as selected, and so does the button of each row in a selection (§3.6).
- Every selected Catch Up row reads as selected, not only the cursor's row. The row menus of Catch Up and the sidebar's session lists are SwiftUI context menus, so VO-⇧-M opens them. ⇧J and ⇧K select several Catch Up rows from the keyboard. Under Full Keyboard Access, Tab reaches a session row's own buttons as before, and the menus add no stops.
- Everything is reachable with the keyboard. Focus rings use the system style. The board's cards and the list pages' rows also have a keyboard cursor, which VoiceOver reads as selected (§4.9).
- The held-⌘ badges are hidden from accessibility because VoiceOver already announces shortcuts. Under Reduce Motion the badges appear and disappear instantly (§4.10).
- Each shortcut recorder in Settings (§4.11) is a button labeled with its action, such as “New Task shortcut”. Its value spells out the binding, such as “Shift Command T”. Board, list, task, and session keys read “J”, “Slash”, “Question mark”, or “G G” for the double tap. A cleared binding reads “None”, and a recorder that is recording reads “Recording”. VoiceOver announces the start of a recording, each refusal with its reason and whether Replace is available, and each result, such as “New Task set to Shift Command T.” **Clear** and **Reset** are actions on the recorder, because the row hides those buttons until the pointer or keyboard focus reaches it. They and **Replace** carry labels that name the action. Under Full Keyboard Access, Tab and Shift-Tab reach the field and its buttons, and Tab also ends a recording. A recording field has a 2 pt ring in the system accent.
- The five ink tiers, `blockedText`, `needsYou`, and `link` meet 4.5:1 on `window` and `card` in both appearances. Status glyphs meet 3:1 on `card`. The dark `done` glyph is `#63646A` at 3.10:1, up from the original `#5C5D63` at 2.78:1. It keeps a small margin over 3:1 and stays the quietest glyph. The selection ring or its backing meets 3:1 on `card` for every system accent in both appearances. A test process cannot set the system accent, so the test runs the backing rule on each accent's `controlAccentColor` as measured on macOS 26.5.
- Respect Reduce Motion (§2.4), Reduce Transparency (see §5, §4.7, and §4.8), and Increase Contrast (use `hairlineHighContrast`).

## 9. Task detail (PR 5)

PR 5 adds this view when a card or an attention row is opened. It replaces the board columns and leaves the sidebar in place. The detail read returns the task view, resume context, and timeline together. Live mode reads the board revision on screen, and pull mode reads the logs. A refresh reloads the open detail. In live mode it does so even when the revision has not changed, because the recap comes from the agents' own files. A load for an earlier selection that finishes late is discarded.

On a fresh open, a J / K move, or a return to a history page without a cached detail, the page immediately shows the snapshot’s title, status, next step, intent, sessions, and available properties. Activity has a quiet “Loading activity…” line below its usual heading. The read fills in Activity, and the recap when there is one, in the same scroll view, so the sections above the recap stay in place. A restored page uses the detail saved in history when available. Both the snapshot and cached views keep detail actions disabled until the current visit has read the task. This keeps a slow read from showing an empty page or letting an action use stale information.

The board window keeps keyboard focus at its root so replacing or closing the detail preserves keyboard navigation. While the title field for a session's new task is open, on its sidebar row or its page, the root leaves the keyboard to that field (§4.9).

- **Header**: the toolbar keeps **Refresh** and **New Task**, and its title becomes the breadcrumb that names the page under the detail, such as “Board › KAN-n” or “Needs you › KAN-n”. Clicking the page's name closes the detail. With the focus gate open (§4.9), the trailing hints show `esc` close, `J` `K` next task, and `?` keys. Pressing `/` opens the command palette and `?` opens Keyboard Shortcuts. ⌃D and ⌃U scroll the main column half a page down and up, and leave the properties column where it is (§4.9). A detail opens over the page it was opened from, which the sidebar keeps selected. Escape and the breadcrumb return straight to that page, however many tasks J / K went through, and J / K open the next and previous task in the same board column, stopping at the ends. They walk the board column also when the detail was opened from a list (§4.9, List pages). The board and the detail are separate reads; when the detail puts the task in a different column, the board is read again so the column J / K follow matches the status shown. J / K move only when the two agree: otherwise they wait for a board read, then move only if the user is still on the same detail (no page change, other task, or close in between, even returning to the same task) and the two now agree; otherwise the key is dropped. Refreshes alone do not cancel a waiting key. If a refresh can no longer read the open task, the old detail is replaced by a failure view with Try again. Creating a task with ⌘N closes the detail so the new card shows selected on the board.
- **Back and forward**: see §9.1.
- **Main column** (max 980 pt including 32 × 48 padding):
  - Title (22 semibold).
  - **Mark done** for unfinished tasks. A done task has **Reopen** and **Archive**. An archived task has **Reopen** and **Unarchive**, and its Status reads “Archived”. Reopen clears the archive and returns the task to Open. Unarchive returns it to the Done list. These actions require the current detail to be loaded and the editor to be closed. The activity timeline records “archived” and “unarchived”. The Done sheet is in §4.18.
  - A pin icon button and **Snooze** stand before **Mark done**, under the same conditions (§3.8). The pin is filled while the task is pinned, and its tooltip reads “Pin to the top” or “Unpin”. A done task has neither. The button always reads **Snooze**, because the properties say until when, and the four buttons already fill the row at the minimum window width.
  - **Copy handoff** comes before them for every task (§6). It also waits for the current detail, but an open editor does not disable it, because copying changes nothing.
  - The buttons sit to the right of the title. When that would leave the title less than 160 pt, as at the minimum window width, they move below it. A session's page follows the same rule (§9.2).
  - **Next step** panel on `card`: “Next step · from Claude’s last turn, 12s ago” or “Next step · from the latest note, 5m ago”, then the step at 15 medium. The age is from the turn or note that wrote the step, never from later session activity such as a `SessionEnd`. Without one: “No next step recorded yet.” in `inkTertiary`.
  - **Intent**, omitted when there is none.
  - **Recap**, omitted when there is none: “Recap · from Claude, 2h ago” or “Recap · Codex thread title, 3d ago”, then the text in the Intent style (13.5, `inkBody`, at most 560 pt wide, selectable). Without a time, the heading has no age. The recap is read-only, and only the detail read has it ([DESIGN §6](DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have)).
  - **Sessions · N**: rows of status glyph, agent, state, last active, the resume command in SF Mono (truncated in the middle), and **Copy**, which copies exactly the Rust `resume_command`. A session without a command shows “No resume command” and no button. “No sessions yet.” when empty.
  - **Activity**: the timeline newest first, with a 1 pt rule, a marker per entry (session: hollow circle; note: filled light dot; block: red square; done: gray dot; other ops: small gray square), “Who did what”, optional text, and the time on the trailing edge (today `14:02`, this week `Fri`, older `Dec 3`). Who: “You” for `by = "user"` or an op without a session, “Kanban” for `by = "auto"` (the automatic archive, §4.8), the agent for agent ops, and “Claude 7f3a” (agent and the first four characters of the session ID) for session rows. Text: notes, block reasons, and the session title on a session’s start row. An ended session always has an end row at its `SessionEnd` time (a late hook does not move it), after its start row even when both share a timestamp. Rows with the same timestamp read newest first like the rest of the list, so “ended” sits above “started”.
- **Properties column** (300 pt, `properties`): the **Issue** section (§4.15) and a hairline, then Status, Snoozed (until when, §3.8), Blocked (when blocked), Branch, Worktree (home as `~`, or Worktrees when a warning names another folder, §4.18), Agents, Latest note with “Agent · 6m”, Updated, and Created (“Thu 14:20 by you”). Rows without a value are omitted. When notifications are off or were never allowed, Snoozed adds “Notifications are off, so look for it in Catch Up.” in small `inkTertiary`. Catch Up lists every snooze that ended, and Needs you only a task that waits for you. There is no dialog, and snoozing never asks macOS for the permission: Settings does (§10).

### 9.1 Back and forward

The board window keeps a history of the pages it showed, including the board, the sidebar lists, each task detail, and each session's page. A session's page behaves as a task detail does in this section, except where §9.2 says otherwise. Opening a task, switching sections, and closing the detail with Escape or the Board breadcrumb each add a page. Reopening the page on screen adds nothing. J / K add no page: they change the task within one visit to the detail, the way arrow keys change the selection in Finder while ⌘[ returns to the previous folder. So one Back from a detail returns to where it was opened from, however many tasks J / K went through, and Forward returns to the task the visit ended on. J / K also keep the forward pages, and each task they open starts at the top. The board's cursor keys add no page either (§4.9). Opening a task from the board selects its card before the board is recorded, so Back returns to the board with that card selected. Opening one from a list page selects its row the same way, when the list draws it, and otherwise leaves the list with nothing selected. That holds whatever opened the task, including the palette, the popover, and a notification. A session has no card, so the board is recorded with nothing selected. J and K leave the recorded page alone: after them, Back returns with the task that was opened, while Esc and the breadcrumb return with the task on screen (§4.9). Going back or forward restores the page as it was left: its section, selected card or row, and the offsets of its scroll views (the board and its columns, the Needs you list, and both detail columns). The board and Needs you keep their offsets across pages, while a task opened anew starts at the top. The history holds the newest 50 pages, and a new page drops the forward ones.

| Input | Behavior |
| --- | --- |
| ⌘[ / ⌘] | **Go › Back** and **Go › Forward** in the menu bar, as in Finder. Disabled with nothing to go to and while the New Task sheet is open |
| Toolbar ‹ › | Square ghost icon buttons at the leading edge of the toolbar, disabled with nothing to go to. Their help reads “Back (⌘[)” and “Forward (⌘])”, and VoiceOver names the destination, for example “Back to Needs you”. The shortcuts stay on the Go menu only |
| Mouse side buttons | The back and forward side buttons (AppKit `buttonNumber` 3 and 4, counting the left button as 0) anywhere in the board window, as in Finder. Ignored while the New Task sheet, the command palette, or Keyboard Shortcuts is open, like swipes |
| Swipe between pages | Follows System Settings: scrolling sideways with one finger on a Magic Mouse or two on a trackpad, or swiping with two fingers on a Magic Mouse or three on a trackpad. The app reads the setting from AppKit and never counts fingers itself |

Direct navigation swaps pages immediately, including opening a task and closing it with Escape or the Board breadcrumb. A direct click jumps to its destination. Opening a task from the palette leaves only the palette’s fade. Only steps through history animate. Forward slides the incoming page in from the right over the stationary previous page. Back slides the outgoing page off to the right, revealing the stationary destination. The 200 ms transition follows the swipe direction so the detail feels like a layer over the board. With Reduce Motion, Back and Forward use a 120 ms cross-fade, and direct navigation is still instant. J / K replace the task immediately so key repeat can move through the column without queuing animations.

The covered page cannot receive clicks or scrolls during a turn. A cross-fade accepts page input once the destination is fully visible. Swipes wait for the turn to finish. Explicit Back or Forward can move history again immediately. The new destination fades in over the existing layers so a moving page can keep its position as it fades from view.

A scroll swipe moves with the fingers. The lower page stays still under a shade, like a page of a book under the one being turned: going back slides the current page off to the right over the previous page, which lightens as it is uncovered; going forward slides the next page in from the right over the current one, which darkens. The lower page does not move because a detail is a layer over the board, and closing it returns to the same board. When the lower page trailed the swipe at 30% of the width, as in Safari, the board looked pulled along like a drawer ([#82](https://github.com/benny123tw/kanban/issues/82)). Releasing short of the threshold slides the page back, and swiping toward a page that does not exist stretches with resistance and springs back. AppKit animates the release; the pages swap without animation once it finishes, because the revealed page is already in place. The revealed page draws from the history: the board as it is now, or the detail that was on screen when the page was left, until that detail loads again. Discrete swipes change the page at once.

A swipe only starts on a sideways movement, decided once the touch has moved about 6 pt so the first noisy samples of a vertical flick do not count, and vertical scrolling inside the detail is unaffected. A touch that lifts before that, or a wheel without phases, never starts a swipe. The board's columns scroll sideways when they are wider than the window. There a scroll swipe works as in Safari ([#207](https://github.com/benny123tw/kanban/issues/207)). Sideways scrolls move the columns until they reach their edge, and a new gesture that starts at that edge turns the page. Back needs the columns at their left edge, and forward needs them at their right edge. The movement up to the 6 pt decision picks the gesture's direction. So at the right edge, a scroll back toward the left edge still moves the columns, and a swipe that starts at one edge cannot turn the page the other way. The swipe starts from a move in that direction, because AppKit's tracker starts from that move and can lock onto its direction. The edge is read when the touch begins. The movement before the decision already scrolls the columns, so a gesture that brings them to their edge keeps scrolling and never turns into a swipe partway through. Before the decision, a move toward the edge the columns are at does not reach them, as in Safari. Once the swipe starts it takes the rest of the gesture, so the columns would not see the gesture end and could stay stretched past their edge. Discrete swipes never scroll anything, so they turn the page on the board wherever the columns are. Once a swipe ends, the rest of that gesture, including its momentum, is dropped so it cannot scroll the page it revealed. A new gesture waits until the previous swipe finishes animating. If another input changes the page during a swipe (⌥⌘1 / ⌥⌘2, the Go menu, or the sidebar), the swipe stops and does not commit. Escape and J / K do not change the page until the swipe finishes, including its release animation.

The swipe is a direct manipulation, so it follows the fingers under Reduce Motion too.

A swipe moves a whole page every frame, so a frame must not lay anything out again. Through 0.13 the swipe's progress was state of the window's root view. Every frame rendered the root again, and SwiftUI measured the whole window again, down to each row of both pages. The pages also moved with `offset`, which places every view in a page again. In `swipeBetweenTaskDetailsBenchmark`, a frame between two details with 12 sessions took 32 ms, and 42 ms with 30 sessions, so the swipe ran at 30 frames a second or fewer on a fast Mac. Now `PageSwipe` holds the progress, and only `SwipeMotion`, a modifier on each moving page, reads it. That modifier moves the page with `visualEffect`, which changes where the page is drawn but not its layout. A frame takes about 1 ms in the same benchmark. The root reads whether a swipe is running only when a key arrives, so a swipe that starts or ends renders the pages and the toolbar, which hides its key hints, but not the rest of the window. An earlier benchmark found that `visualEffect` did not help, but the root still rendered on every frame then.

The first frame of a swipe builds the revealed page, and Back builds the page it turns to. In the benchmark, with a detail of 12 sessions, the first frame takes about 60 ms and Back about 65 ms, and with 30 sessions both take about 115 ms. Once the swipe could move pages without laying them out, the first frame still took about 160 ms with 12 sessions and Back about 125 ms, a committed swipe took about 140 ms, and the release of a cancelled swipe about 50 ms. Three changes brought these down. A detail's title placed its actions with `ViewThatFits`, which built the actions twice, once beside the title and once under it, and measured them again for every size its parents asked about. That more than doubled the time to build a detail, so `DetailTitle` now uses a layout of its own that makes the same choice with one copy. A committed swipe also built the page it had revealed a second time. Now the revealed page takes the identity of the page it lands on, so the commit keeps its views, and a commit takes about 30 ms, mostly to drop the page it left. Other navigation during a swipe takes the next navigation number too, so the page a swipe lands on is marked, or another page could take over the revealed page's views and state. A page records its scroll offset, the Activity row at its top, and on the board which ways the columns let a swipe start, when it appears. A revealed page appears while it may not record, so it records them again when its swipe commits and it becomes the current page. A list page that returns from the history moves its selection to a row it still has, and a page built with that selection does not scroll to it, so the page a swipe lands on does not either. The toolbar hides its key hints at zero opacity during a swipe instead of removing them, so the release does not build them again, and a release takes about 15 ms, mostly to drop the revealed page. What remains is the page itself. Removing whole sections or the window around the page changes little, and each session row adds about 2.5 ms, most of it in its Copy button's label. A lower cost needs fewer views on the page, or a page built before the swipe starts, which keeps hidden pages up to date between swipes.

Building a page lays out every row of an eager stack. With about 380 Activity rows, a swipe from that detail once ran at about 5 frames a second, and a lazy stack fixed it. So the detail's Activity is a `LazyVStack`, and the editors above it stay in the eager stack so an open edit keeps its field. Other lists in pages, such as the board's columns and the detail's Sessions, are still eager. A lazy Sessions list would build only the rows on screen, which helps only with more sessions than fit there. A lazy stack estimates the heights of rows it has not drawn, so a saved offset can land on another row once the page is rebuilt. The detail therefore also saves the Activity row at its top edge and how far into it the edge was, and once that row is drawn again, scrolls to its measured place. A row is named by its event's time and its place among events with the same time, because claiming an older session adds earlier events that shift every position after them. It does not use `scrollTargetLayout()` for this, because on macOS 26 that makes a saved offset count from the top of the Activity instead of the page.

The benchmark is skipped unless `KANBAN_BENCH` is set. After `make build-tests`, run `KANBAN_BENCH=1 KANBAN_RUST_PROFILE=debug swift test --skip-build --scratch-path .build/debug-swiftpm --filter swipeBetweenTaskDetailsBenchmark` in `swift/`. `KANBAN_BENCH_SESSIONS` and `KANBAN_BENCH_TIMELINE` set the size of each detail, and `KANBAN_BENCH_ROUNDS` how many times each measurement runs. It times cancelled swipes, swipes committed each way, and steps with the mouse's side buttons, which animate as Back does. Next to each wall time it reports the main thread's CPU time, which other work on a busy machine inflates less. SwiftUI's own work takes almost all the time, so a debug build gives about the same numbers as an optimized one.

The Unassigned and Dismissed lists in the sidebar and the Unassigned list in the popover are lazy stacks too ([#188](https://github.com/benny123tw/kanban/issues/188)). In the sidebar the two lists are sections of one lazy stack, so their headers can stay at the top (§3.6). Each row has its own Assign menu, buttons, and drag source, so an eager stack built them all whenever the list opened: about 0.3 s with 185 sessions and 0.65 s with 370, with the window not responding meanwhile. A lazy stack builds what is in view, and opening takes about the same time at any length. A row keeps its state while it is out of view, but its views are built again when it scrolls back, and `onAppear` runs again. So the **New Task…** field takes the session's title when its state is created, not when it appears, and a title typed into it is still there after scrolling. The field takes the keyboard only when it first opens: AppKit takes the keyboard away before the row leaves, so the field can't tell whether it still had it, and taking it on every return could pull it from another field. Click the field to go on typing. `scrollTo` still reaches a row that has not been drawn.

The popover sizes its scrolling area to its content, up to the room on screen. A lazy stack refines its estimated height over dozens of passes, and each change redrew the whole popover, which cost about as much as the eager rows had. So the popover stores the content height only up to the screen's height: above it, the frame can't change and a new estimate redraws nothing.

J / K stay out of the history for two reasons. A history entry per task would turn Back into a slow K, and 50 presses would push the board out of the history, leaving only Escape to reach it. The other options were rejected too: making K pop the page J pushed makes the same key go forward or back depending on the path, and folding a run of J / K into one entry on leaving still leaves the history deep while reading.

The history lives in `BoardModel` rather than a `NavigationStack`, for three reasons: the popover opens tasks through the same model, `NavigationStack` would bring the system toolbar into the custom title area, and on macOS it provides none of these inputs. SwiftUI has no API for page swipes or the mouse's side buttons, so a local event monitor on the board window handles them.

### 9.2 Session page

A session's page answers what the session was about, so the user can assign it, make a task from it, or dismiss it ([#160](https://github.com/benny123tw/kanban/issues/160)). Clicking the session's row opens it: in the sidebar's Unassigned and Dismissed lists, and in the popover's Unassigned list. It opens over the page on screen and takes over the content area as a task detail does, with the same layout, history (§9.1), and keys (§4.9). The board has no card for a session, so returning to the board from one leaves nothing selected there. Catch Up lists sessions as rows, so it selects the session's row.

The page reads `session_detail`, or `session_detail_at` in live mode. Until the read lands, it shows the snapshot's record of the session, with “Loading activity…” in place of the activity. A session that is no longer in the log shows the failure view with **Try again**. `BoardModel` has one open detail, a task or a session, so loading, refreshing, and history work the same way for both.

- **Header**: the breadcrumb names the session as Activity does, such as “Board › Claude 7f3a”. The trailing hints show `esc` close, `J` `K` next session, and `?` keys.
- **J and K** walk the sidebar list that holds the session, Unassigned or Dismissed, in the order drawn and also while it is collapsed. They stop at the ends. They do nothing once a task has the session.
- **Main column**:
  - The session's title, with the actions beside it.
  - **Next step**, only when there is one, in the task detail's panel. It is read-only, because an edited next step belongs to a task.
  - **First prompt**: the session's first prompt, or “No prompt recorded.” in `inkTertiary`.
  - **Recap**, omitted when there is none, as on a task.
  - **Resume**: the whole command in SF Mono and **Copy resume**. Omitted for a session without a command.
  - **Activity**: the session's own rows in the task detail's timeline.
- **Properties column**: Status, Agent, Folder, Repo, Branch, Worktree (only when it is not the folder), Started, and Last active. Rows without a value are omitted.

| Action | What the page does |
| --- | --- |
| **Assign** | The row's menu. **New Task…** opens a title field under the title, with the keys of the row's field (§6). On success, the task's detail takes the page's place |
| **Dismiss** | Moves on to the next session in Unassigned: the one that took its place, or the one above at the end of the list. Closes the page when none is left. The notice offers **Undo** (§3.6) |
| **Restore**, for a dismissed session | Stays on the page, which then offers **Dismiss** |
| **Open KAN-n**, once a task has the session | Takes the place of the other actions and opens the task |

- The task's detail, or the next session, takes the page's place without adding a page to the history. Back from it therefore goes to where the session was opened from, never to a page for a session that has moved. Closing the page after the last dismissal adds a page, as Escape does, so Back shows that session with **Restore**. The same replacement happens when the user assigns or dismisses the open session from its sidebar row or with **Dismiss N Ended Sessions**.
- None of this happens once the user has left the page while the write was running, even if they came back to it. Whatever they opened stays.
- When something else assigns the session, such as an agent running `kan claim`, the page stays and offers **Open KAN-n**. Replacing it would take away what the user is reading.
- The actions are disabled while the title field is open and while a write for the session is in flight.
- Errors show in the notice below the sidebar's lists (§5), as they do for the rows. The sidebar is always on screen beside the page, and one place means an error is never shown twice.

## 10. Notifications (PR 7)

The app posts a macOS notification when a task needs Benny after the app started watching. It adds no UI of its own. The menu bar count, the popover, and the board stay the complete view of attention, and they still work when notifications are turned off in System Settings.

**When one is posted.** Rust decides eligibility (`BoardSnapshot::notifications()`), and Swift only delivers. A notification is posted when an unfinished task becomes blocked, or when one of its sessions starts waiting for input. Unassigned sessions never notify. Startup is quiet: conditions that were already present when the first snapshot arrived, including ones that arose while the app was closed, show only in the count, popover, and board. A later update that leaves a condition in place posts nothing more. A condition that clears and returns posts again.

| Kind | Title | Body |
| --- | --- | --- |
| Task blocked | “KAN-n is blocked” | The block reason, or the task title |
| Session needs input | “claude needs you (KAN-n)” | The session’s blocked reason, or the task title |
| Snooze ended (M4) | “Reminder: KAN-n” | The task title |

A snoozed task posts nothing else until its time. macOS itself shows the reminder at that time, from a request that the app scheduled ([DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 8).

The copy comes from Rust, so the CLI and the app use the same wording. Each notification plays the default sound and shows as a banner even when Kanban is frontmost.

**Identity and withdrawal.** The request identifier is the Rust notification ID (`task-blocked:KAN-n`, `needs-input:<session key>`), so a returning condition replaces its earlier notification instead of stacking. Every snapshot carries the IDs that are still eligible. When a condition clears (the task is unblocked or done, or the agent gets its input), the app withdraws the delivered notification from Notification Center. The first snapshot also withdraws notifications left from a previous run whose conditions cleared while the app was closed, and keeps those that still apply without posting them again.

A reminder has the ID `reminder:KAN-n` and is not one of these conditions, so nothing above withdraws it. It stays when the snooze ends, because it arrives then. It goes when the task is done or snoozed again, also when that happened while Kanban was not running. Snoozing a task withdraws the other notifications of that task.

**Clicking.** A click presents the board through the same path as Open Board (§5) and opens the task’s detail. It adds a page to the history (§9.1), so Back returns to the page that was on screen before. A click that launches the app waits until the board window can open and the model exists, then does the same. If the task no longer exists, the detail shows its failure view.

**Permission.** The app no longer asks at launch. It reads the current authorization instead. If notifications are allowed (including provisional), held and new notifications are posted. If they are denied, held ones are dropped, and later ones are still submitted so they appear once notifications are turned on in System Settings. If Benny has not been asked yet, the app holds new notifications until the setup guide's Notifications step (§11), or Turn On… in Settings (M3, [DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required) item 6), asks. macOS silently drops requests added while the first prompt is unanswered, and Rust reports each condition only once, so holding is required. Withdrawals remove held notifications whose conditions cleared, which keeps the hold bounded. Reminders are not held. They are scheduled whenever the permission is read and is on, also when it was turned on later. Declining changes nothing else: the count, popover, and board keep showing attention, and the app does not ask again. Only those two buttons ask, and only while Benny was never asked.

**Testing.** Delivery goes through a sink protocol. Tests use a fake sink and never touch `UNUserNotificationCenter`, because the test runner is not an app bundle.

## 11. Setup guide (PR 8b)

A full-window guide connects Kanban to the agents. It installs the command-line tools, merges Kanban's hooks into the agents Benny picks, offers to add the [agent instructions](DESIGN.md#61-agent-instructions-kan-instructions), and asks for notification permission. The approved mockup is canvas page “v4 Setup guide” (2026-12-08). The Rust installer behind it is `kanban-core::hooks`, shared with `kan hooks` ([m2-plan, Hook installation](m2-plan.md#hook-installation)).

**When it shows.** The board window shows the guide in place of the board on the first launch, after the [welcome intro](#111-welcome-intro). UserDefaults key `setupState` is `none` (absent), `deferred`, or `completed`. Set Up Later sets `deferred`, and Open Board on Done sets `completed`. Neither shows the guide again automatically. **Kanban › Set Up Agents…** (after About in the app menu) always opens the guide at Welcome, with every status read again. While the guide shows, the window has no sidebar or toolbar, the guide is not a history page, and Go › Back and Forward are disabled.

**Layout.** One step at a time in a 560 pt column. Every step starts at the same height, where a 520 pt step would be centered and at least 24 pt below the header, so titles don't jump between steps.
- **Header**, 48 pt: progress dots centered (current 18 × 6 pt in ink, past 6 pt in tertiary ink, later 6 pt in `progressTodo`), and Set Up Later as a ghost button on the right on every step but Done.
- **Footer**, 64 pt, under a hairline: Back (secondary) on the left on every step but Welcome and Done; on the right, the step's skip action (ghost) and its primary button with ⏎. Buttons are 32 pt.
- Titles are 24 pt semibold, with leads at 14 pt in secondary ink.

| Step | Content | Primary | Skip |
| --- | --- | --- | --- |
| Welcome | App mark, “Set up Kanban”, the four steps, “Nothing outside Kanban changes until you confirm it on the step that changes it.” | Continue | |
| 1 Command-line tools | `~/.kanban/bin` with `kan` and `kanban-hook` and their state: Not installed, Installed, or Differs from the app. “Put kan on your PATH” with the line for the login shell and Copy, and the PATH check result | Install when neither tool is there; Replace Tools when a tool is not the app's copy or only one is there; then Continue | Skip |
| 2 Agents | One card per agent: checkbox, mark, name, config path, note | Continue (disabled with nothing picked) | Skip for Now (goes to Agent workflow) |
| 2 Review | One card per picked agent: state, Adds, Keeps, Backup; Show what Kanban adds | Install Hooks, then Continue | |
| 3 Agent workflow (optional) | One card per agent: checkbox, mark, name, file path, state. A picked card shows the change. | Add, Update, or Adopt Instructions, or Apply Changes for a mix (disabled with nothing picked); Continue when nothing can change or something was just added | Skip, while there is something to decide |
| 4 Notifications | A sample banner and the current state | Turn On Notifications while not asked, else Continue | Not Now |
| Done | “You're set”, a summary row per item, and how to reopen the guide | Open Board | |

**Tools.** The app bundle carries both binaries in `Contents/Helpers`, each signed ad hoc. Install copies them into `~/.kanban/bin` (mode 755), then checks the login shell (the shell from the user record, run as `<shell> -lc 'command -v kan'` with a 3 s timeout).
- The PATH line follows that shell:
  - fish: `fish_add_path ~/.kanban/bin` in `~/.config/fish/config.fish`
  - zsh: `export PATH="$HOME/.kanban/bin:$PATH"` in `~/.zshrc`
  - bash: the same line in `~/.bash_profile`
- The result line:
  - “Found kan on the PATH of your login shell”, with a check.
  - Not on the PATH yet, with an orange dot.
  - “Couldn't check your login shell”, with a gray ring, on a timeout.
- Coming back to the step reads the tools and checks the PATH again, so it offers Install or Replace Tools when the tools changed since. A result that already passed stays until the new one says otherwise, or until the tools are no longer installed. The primary button does only what it said when it was drawn, so a press on Continue never replaces tools that the new reading finds to differ.

**Agents.** Cards for Claude Code and Codex always show. The note and whether the card can be picked come from the installer's state:

| State | Note | Card |
| --- | --- | --- |
| `not_connected` | Found | Picked by default |
| `partial` | Partly connected | Picked by default |
| `connected` | Connected | Checked and disabled |
| `not_found` (no config directory) | Not installed | Disabled |
| `invalid` (unreadable or malformed config) | Can't read the file, in red | Disabled |

The config path is `$CLAUDE_CONFIG_DIR` or `~/.claude` for Claude Code, and `$CODEX_HOME` or `~/.codex` for Codex. An app opened from Finder does not inherit the shell's environment, so the app reads those two variables from the same login-shell probe and uses them only when they are absolute paths.

**Review.** Each card's header shows a state:
- Before installing: Ready, with a gray ring.
- After installing:
  - Claude Code shows Connected, with a check.
  - Codex shows Needs trust, with an orange dot and the `/hooks` callout. Codex runs hooks only after Benny trusts them there.
  - An agent that failed shows Not changed, with a red square, the installer's error, Show in Finder, and Try Again.
- Adds counts the events, and names any whose timing is fixed.
- Keeps counts the other handlers left in place.
- Backup is none when the file is new, or after an install that found nothing to change. Before installing it shows the name pattern `<file>.kanban-backup-YYYYMMDD-HHMMSS`, because Rust stamps the name when it writes. After installing it shows the actual path.

Show what Kanban adds discloses the exact JSON per agent. When some agents fail, the primary becomes “Continue Without <agents>”. Nothing is written until Install Hooks, and only to picked agents.

**Agent workflow.** The step comes after the hooks on every path, also when they were skipped or were already connected ([#158](https://github.com/benny123tw/kanban/issues/158)). It is independent of the agents picked for the hooks, and nothing is picked in advance, because the text applies to every project. Nothing is written until the primary button, and only for picked agents.
- A picked card shows where a link leads, that the text applies to all projects, what changes, the backup, and the exact text. A new file shows the text, and an existing one shows the diff. The text scrolls in a 220 pt box, with added and removed lines tinted in `success` and `blocked` at 12%.
- The guide applies the change that the card shows, by its token (DESIGN §6.1). A file that changed since gets an error and a fresh preview, and stays picked for another try. An agent that worked keeps its result when the other one fails.
- The checkbox says whether the change is picked. Without a change, it is checked when the agent has the text. The label says what is installed.
- The states are in §4.8. Text that Kanban may not touch shows the reason from `kanban-core` and **Check Again**, and cannot be picked. Text that the user added and that equals Kanban's can be adopted.
- Warnings show on the card and block nothing.
- Without this app's `kan` and `kanban-hook` in `~/.kanban/bin`, the step explains that and can only be left. The text tells agents to run `kan`, and a later Homebrew zap needs a `kan` that can remove it. When an agent already has the text, the primary is Continue.
- After adding, the step says that only new sessions read the text, and can show the [permission rules](install.md#let-agents-write-to-the-board-without-asking-optional) to copy. They stay collapsed, because they are optional. A test compares them with the install guide.

**Notifications.** Turn On Notifications asks macOS (alert and sound), then shows “Notifications are on.” with a check, or an Off card with Open System Settings (`x-apple.systempreferences:com.apple.Notifications-Settings.extension`). When permission was already decided, the step shows that state and the primary is Continue.

**Done summary.** One row each for command-line tools, Claude Code, Codex, Agent workflow, and Notifications. Each row has a mark and a note:
- A check means done.
- An orange dot means something is left to do, such as “Trust the hooks with /hooks” or “Not loaded by Codex”.
- A short gray dash means skipped or not changed.

A 48 pt check sits above the title, where Welcome has the app mark.

**Checks.** A green disc with a white check marks what worked. Text switches at once and only the mark moves, because crossfading words looked like late text.
- A check draws itself (§2.4) only when its result arrives while the step is on screen: an install, a hook, instructions, a PATH check, or permission Benny just gave. Anything already done when the step appears, on reopening the guide or after Back, shows its finished check.
- `kanban-hook` starts 80 ms after `kan`.
- Waiting shows a gray ring. Work in progress, a retry included, turns a green arc on that ring once it has taken 300 ms. The error callout on Review dims at the same point. It keeps its place, so a quick retry does not make the card jump.
- Only the large check on Done has a halo. The rows under it are already settled.
- Failures keep the red square and things left to do keep the orange dot. Neither gets a check or any motion.
- The checkboxes on Agents and Agent workflow are `ink` with a `primaryInk` check, because picking an agent is a choice and nothing has happened yet. Green always means something worked. They draw the same way when picked.
- Under Reduce Motion, checks fade in whole over 120 ms and there is no halo.

**Agent marks.** Claude Code and Codex are identified by their marks, drawn bare at 20 pt on Agents and Agent workflow, and 14 pt on Review and in Settings.
- The shapes come from Simple Icons v16.40.0 (CC0): the Claude mark, and the OpenAI mark for Codex.
- They are kept as SVG strings in code and loaded as template images, so no resource bundle is needed.
- Claude uses its brand clay `#D97757` (`Theme.claudeMark`). Codex uses ink, because OpenAI's brand is black and white.
- The trademarks belong to Anthropic and OpenAI. The marks only identify which agent a setting applies to.

**Testing.** `SetupModel` takes a `SetupService` protocol, and tests use a fake. The live service honors `KANBAN_SETUP_HOME`, for manual checks against a scratch home. With it set, the service skips reading `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, so a manual check never sees the real configs. Kanban Dev also stops setup when any file that the guide writes or reads, the instructions included, leads out of its sandbox.

### 11.1 Welcome intro

The first time Kanban opens, about ten seconds of animation with music greet Benny before the guide. The approved mockup is canvas page “v6 Welcome intro” (2026-12-15, the On click ending), and the decisions are recorded in [#148](https://github.com/benny123tw/kanban/issues/148).

**When it plays.** Only when `setupState` is absent or `none` and the UserDefaults key `introPlayed` is not set.
- `introPlayed` is set when the welcome screen is ready or the intro is skipped. `setupState` alone is not enough, because it is written only when setup ends: quitting halfway through the guide would play the intro again.
- Quitting before the welcome screen plays it again from the start. Closing the window stops the music, and reopening it starts over. Closing it on the welcome screen fades the music, and the screen is still there on reopening.
- Upgrades, **Kanban › Set Up Agents…**, and Settings never play it.

**What happens.** The times are the music's, at 96 bpm.

| Time | Picture | Music |
| --- | --- | --- |
| 0 to 2.5 s | A low light rises; Working, Needs you, and Done fade in one after another | Pad |
| 2.5, 3.75, 5.0 s | A sample card drops into each column, whose edge flashes its color | Marimba F♯, A, D |
| 7.5 s | The cards fade, and the columns fold into the three bars of the board mark, in their colors | Strike, piano, harp run |
| 8.33, 8.54, 8.75 s | “Welcome”, “to”, “Kanban” appear, and one bar glows with each | Last three harp notes |
| 8.95 s | “Know when your agents need you.” | |
| 9.2 s | Get Started appears, Set Up Later replaces Skip, and the screen waits | Tail, to 17.5 s |
| Get Started + 1.3 s | The bars shrink into the guide's app mark and turn to its ink, and the guide's Welcome step assembles around them | |

- **Waits for Get Started.** The screen never moves on by itself, so nobody loses the welcome by looking away. The guide's own first button says Continue, so the same label does not appear twice in a row.
- **Skip** or Esc goes to the welcome screen, not into the guide, and fades the music out.
- **Sound plays, with no mute button.** It plays once and follows the Mac's volume keys.
- **Reduce Motion:** nothing moves or scales, and everything still appears on the same beats.
- **Layout.** The stage is 1280 × 800, centered, and scales down for smaller windows but never up. The real guide sits underneath, and the bars end on the bounds its app mark reports, so they land on it at any window size.
- **Colors** are the theme's, so the intro follows the light appearance, which the mockup does not show. The Done bar uses tertiary ink, because `done` is too faint for a solid bar.

**Music.** “Dawn” ships as a rendered file, `swift/Resources/Intro.m4a`. The app never runs Walzer. The score is `swift/Resources/Intro.music.js`, and a change to its cue times must also change the animation's.
- The animation follows the player's position, so it stays on the beat when the audio starts late. If the file is missing, fails, or stops advancing, a clock takes over and the intro runs silently. It never blocks setup.
- The recording contains MIT-licensed sounds, so the bundle carries `ThirdPartyNotices.txt`. It holds the notices that apply to the recording, Sparkle's license, and the licenses of the Rust crates and standard library in the app, `kan`, and `kanban-hook`. It leaves out Walzer's full notices file, which mostly covers packages Kanban does not ship. [`rust-notices.py`](../swift/scripts/rust-notices.py) writes the Rust section ([Contributing](../CONTRIBUTING.md#update-the-license-notices)).

**Replay, for testing.** There is no menu item. macOS lets launch arguments override saved defaults for one run. Quit Kanban first, because it stays in the menu bar:

```bash
open -b io.github.benny123tw.kanban --args -setupState none -introPlayed NO
```

Kanban Dev takes the same arguments with `io.github.benny123tw.kanban.dev`.

### 4.6 Status lists (M3)

M3 adds **Working** (⌥⌘3), **Waiting for next** (⌥⌘4), and **Done** (⌥⌘5) below Needs you in the sidebar, each with its count in `inkTertiary` when it is not zero, like Needs you. Each opens a list with the Needs you layout: a `groupBand` header per group, then 44 pt rows, and a footnote in `inkTertiary`.

| View | Toolbar subtitle | Groups | Footnote |
| --- | --- | --- | --- |
| Working | At least one session running | One, newest activity first | Newest activity first. A session with no events for 10 minutes is stale, and a task moves to Waiting for next once none of its sessions is working. |
| Waiting for next | Your move | Idle, Stale, Open, each newest first; empty groups are hidden | Idle: a session is open and waiting for its next prompt. Stale: no events for 10 minutes. Open: no session running. |
| Done | Finished tasks, newest first | Today, Yesterday, Last 7 days, Older, by the local day the task was done, on the live clock | A done task no longer binds its branch, so new sessions on that branch are not assigned to it. |

A row shows the status glyph, the id, the title, a note, the branch (SF Mono 10.5, middle-truncated, 150 pt), agent avatars, the session count, and the age. Unfinished rows have **Copy resume** when a session has a resume command. The note is the next step as “Next: …”, or “Note: …” when core fell back to the newest note, otherwise the intent when it differs from the title. A done row shows only that intent, with its title in `inkBody`. Done lists all unarchived done tasks, including the column's overflow, and J and K in a done task's detail walk that list. VoiceOver reads a done row's age as “finished”. Opening a row works like Needs you: the detail opens over the list, and Esc, the breadcrumb, and Back return to it (§9). Choosing any sidebar item closes an open detail, so Board shows the board; Back brings the detail again. The keyboard moves a selection on each list (§4.9). The empty states are “No agent is working on a task right now.”, “Nothing is waiting for its next step.”, and “No finished tasks yet. Use Mark done in a task, or run kan done.”

When any tasks are archived, Done ends with a quiet “N archived” line. **Show** reveals dimmed rows below the done groups, newest archive first. **Hide** collapses them. Each row opens the archived task's detail and Back returns to Done. When only archived tasks remain, the section reads “No done tasks on the board.” Archived tasks stay out of board columns, counts and overflow, the popover, the menu bar badge, and notifications.

**Archive All Done…** in the Done header asks “Archive 14 done tasks? You can unarchive them later.” using the number of unarchived Done tasks. If that count changes before the write, the app refreshes the list so you can confirm the new count.

### 4.7 Command palette (0.2)

**Go › Command Palette…** (⌘K) opens a palette 104 pt below the top of the board window, 640 pt wide and centered. ⌘K again closes it. The item is disabled while the setup guide, the New Task sheet, or a detail edit is open. From Settings or the popover, ⌘K first brings the board window forward ([#36](https://github.com/benny123tw/kanban/issues/36)).

On every page of the board window, `/` opens the same palette while the focus gate in §4.9 is open. The pages are the board, the four list pages, a task's detail ([#145](https://github.com/benny123tw/kanban/issues/145)), and a session's page. On a session's page the palette offers no task action and no **Copy resume command**, because the task last selected on the board is not on screen.

The layout follows the v3 mockup, as decided on 2026-12-14 in [#127](https://github.com/benny123tw/kanban/issues/127).

**Surface.** The palette is the board window's only glass layer (§1, principle 5): `glassEffect(.regular)` with a 16 pt corner. Under Reduce Transparency it is an opaque `card` with a `cardBorderStrong` hairline. A `paletteScrim` covers the rest of the window and dims the board. A click on the scrim closes the palette. The scrim fades with the palette. The palette fades in and grows from 97% scale over 120 ms. With Reduce Motion it only fades.

The board dims because it is out of reach while the palette is open. The board ignores its keys, swipes, and side buttons then (see below), and 0.2's undimmed board looked as if it still took them. The mockup dims the board with black at 38%, which dark mode uses. Light mode uses 20%, because 38% black turns the light `window` color `#FBFBFC` into a mid gray, about `#9C9C9C`.

**Search row.** A 54 pt row holds a magnifier in `inkSecondary`, the field, and an `esc` keycap on the right. The field reads “Jump to a task or run an action…” in 15 pt. VoiceOver reads the field as “Search tasks and actions” and the palette as a group named “Command palette”.

**List.** Below a hairline, the results appear in two sections, **Tasks** and then **Actions**. Each section starts with a 26 pt header in 11.5 pt medium `inkSecondary`, and the Actions header has 2 pt more above it. A section with no match is hidden, header included. Rows have 10 pt corners inside the list's 6 pt padding. The selected row uses `paletteRowSelected` on glass and `rowSelected` under Reduce Transparency. A hovered row uses `rowHover`.

- A task row is 38 pt. It shows the status glyph, the ID in 12 pt `inkTertiary` with monospaced digits, the title in 13.5 pt `ink`, and the status name on the right in `inkTertiary`. The status name is the board's column name (§2.2): Needs you, Blocked, Working, Waiting for next, or Done. A linked task shows its issue's key and status there instead, because the glyph already shows the task's own status (§4.15). The ID column is 48 pt wide, or as wide as the longest ID in the list, so the titles line up and no ID is cut off. VoiceOver reads the row as the title, the ID, the status, and the issue. A row with a resume command also has a **Copy resume command** action for VoiceOver.
- An action row is 36 pt. It shows the title in 13.5 pt `ink` and, on the right, a keycap with the action's binding from the keymap (§4.11). **Copy resume command** shows no ⌘Return keycap, because ⌘Return acts on the selected task row and not on this action.

The list is at most 389 pt tall: the padding, both headers, and eight and a half task rows. The cut-off row shows that the list scrolls. With the inset, the search row, the 38 pt footer, and two hairlines, the tallest palette ends 13 pt above the bottom of the 960 × 600 minimum window. The mockup's 420 pt list would run 18 pt past it. With no results, one line reads “No tasks or actions match “query”.” in 13 pt `inkSecondary`. A query too long for the line is cut off with an ellipsis before the closing quote, so a long pasted query can't wrap the message and push the palette past the window.

**Footer.** A 38 pt bar below a hairline shows key hints in 11.5 pt `inkTertiary`: `↑` `↓` move, `↩` open, and `⌘` `↩` copy resume command. Return is drawn as `↩`, as in the toolbar hints and Keyboard Shortcuts, where the mockup has `↵`. While the selected row has no resume command to copy, the last hint is at 50% opacity, as a disabled button is. The arrows always move, and the footer leaves out the default ⌃J and ⌃K. When `palette.up` or `palette.down` has a binding other than its default, the footer adds that binding as its own hint, “move up” or “move down”. A cleared binding adds nothing. The footer is hidden from VoiceOver, like the toolbar hints.

| Section | Entries, in this order | When |
| --- | --- | --- |
| Tasks | Every unfinished task in board order (§3.1), pinned ones first whatever their state, then every unarchived done task, newest first (§3.1) | The first 5 for an empty query. Every match for any other query, including the Done column's overflow |
| Actions | **Mark done** for an unfinished task, **Reopen** and **Archive** for a done task, or **Reopen** and **Unarchive** for an archived task | Only while the open detail can act (§9) and no edit is open |
| Actions | **Copy handoff** | Only while the open detail can act (§9). An open edit does not remove it |
| Actions | **Copy resume command** | When the palette opens over a task with a resume command: the open detail's task, or the card selected on the board |
| Actions | **Pin** or **Unpin**, **End snooze** while the task is snoozed, **Snooze for 1 hour**, **Snooze until tomorrow**, **Snooze until next week** | For the same task as **Copy resume command**, when it is unfinished and no edit is open |
| Actions | **Open AUTH-123 in Jira** and **Unlink AUTH-123 from KAN-35** for a linked task, or **Link KAN-33 to acme/web#52** and **Don’t suggest acme/web#52 for KAN-33** for one whose branch names an issue, then **Link Issue…** | For the same task as **Copy resume command**. While an edit is open, only the first |
| Actions | **Open acme/web#482 in Gitea** (or **in GitHub**) for each of the task's pull requests, the one that most needs you first, then **Add Pull Request…** while Gitea or GitHub is connected (§4.17) | For the same task as **Copy resume command**. While an edit is open, only the first ones |
| Actions | **Mark All as Seen** | While Catch Up is on screen and has rows (§4.12) |
| Actions | **Dismiss Ended Sessions** | While Unassigned has an ended session that no other write holds, the rule of the header menu's item (§3.6) |
| Actions | **New Task** (⌘N), **Refresh** (⌘R), **Keyboard Shortcuts** | Always |
| Actions | **Back** (⌘[), **Forward** (⌘]) | When there is a page to go to |
| Actions | **Go to** each sidebar section (⌥⌘1 to ⌥⌘6) | Every section except the one on screen. With a detail open, every section, because Go to the section under the detail closes the detail |
| Actions | **Add P to Favorites** or **Remove P from Favorites** for each project | Only for a query (§4.13) |

Tasks come first because the palette is mostly for jumping to a task, as its placeholder says. 0.2 listed commands first.

An empty query lists at most 5 tasks. Unfinished tasks take the rows first, in the order above, so without a pin a task that needs you comes first. When fewer than 5 tasks are unfinished, the newest done tasks fill the rest. With 5 or more unfinished tasks, no done task is listed, and the unfinished tasks past the fifth need a query. Any other query searches every unfinished task and every unarchived done task.

The cap keeps the actions in view when the palette opens. The list holds about eight and a half task rows with both headers, so 5 task rows leave the Actions header and 3 to 4 action rows in view. **Mark done**, **Reopen**, **Archive**, **Copy handoff**, and **Copy resume command** have no toolbar button, so the palette must show them without a scroll. A task has at most three of them at once, because a done task has no resume command. The pin and the snoozes come after them, because the detail has buttons for both. Done tasks fill free rows so that the Tasks section is not empty when every task is done. The cap is `BoardModel.paletteTaskLimit`, separate from the Done column's 10.

The task the palette opens over gets no exception to the cap. When its row falls past the first 5, an empty query leaves the row out. Over a detail, the row would only open the task already on screen. On the board, Return opens the selected card without the palette (§4.9). The task's actions, **Copy resume command** included, stay in Actions. A query finds the row, and ⌘Return on it copies what that action copies.

Two more sections come before Tasks, **Show on the board** and **Branches**, and list only matches of a query (§4.13). The selection starts on the row with the best tier below, whatever its section, and on a task when a task ties for it. So `api` starts on the repository api rather than a task whose title only has the letters in order, `12` starts on KAN-12 rather than the branch issue-12, and an empty query starts on the first task.

Matching ignores case and surrounding whitespace, and looks at the title, the task ID, and the saved key and title of the task's issue. The tiers, best first, are an exact ID (`kan-12` or `12` finds KAN-12) or issue key, a title prefix, a word in the title or the issue key that starts with the query, a substring of the title, the ID, or the issue's key or title, and the query's characters in order. Each section ranks its own matches. Within a tier, entries keep the order above. Tasks stay above actions whatever their tiers. Entries that match nothing are dropped. An empty query, or one of only whitespace, shows every entry except the tasks past the first 5.

The search field keeps the keyboard, so bare J and K type into the query. Up and Down move the selection and stop at the ends. Tab and Shift-Tab move down and up and keep focus in the palette. While the search field has focus, ⌃J and ⌃N move down, and ⌃K and ⌃P move up. Holding these chords repeats the move. Control must be the only modifier, apart from Caps Lock. Section headers are not rows, so every move skips them, and Down on the last task selects the first action. When the palette opens and after each change to the query, the first task is selected when any task matches, or else the first row. A new query scrolls the list to its top and then brings that task into view, so Return opens a task even when projects or branches match too. A row that the user selects stays selected wherever a live update moves it. When a live update takes that row out of the list, for example by pushing its task past the first 5 or by archiving it, nothing is selected. Return and ⌘Return then do nothing, the copy hint dims, and the next move selects the first row. Moving the selection to another row would let Return open, or ⌘Return copy, a task the user never chose. Keeping the row past the cap would not cover a task that left the board, so one rule covers both. A move scrolls the selected row into view, and a section's first row scrolls with its header as one view, so the header and the row show together.

In an offscreen macOS 26.5.1 test, AppKit's field editor interpreted ⌃J as `noop:`, ⌃K as `deleteToEndOfParagraph:`, ⌃N as `moveDown:`, and ⌃P as `moveUp:`. In the one-line field, ⌃K deleted from the caret to the end of the query, and ⌃N and ⌃P moved the caret to the end and start. An `.onKeyPress` handler directly on the focused search field consumes the four chords before AppKit can change the text or move the caret, even with no results. Giving up ⌃K's delete-to-end binding is a small cost in a one-line query. Other fields keep their Cocoa bindings.

Return runs the selected entry, and a click runs the clicked one. The palette closes before the action runs. ⌘Return on a task row with a resume command copies that command and closes the palette. The command follows the rule of the **Copy resume** buttons: a task that needs you takes only the waiting session's command (§3.3), a done task has none, and any other task takes the newest session's. On an action row, or a task row without a resume command, ⌘Return does nothing. **Copy resume command** in Actions copies the same way for the task the palette opened over. Over a task detail, that action and ⌘Return on the task's own row read the task from the detail once this visit has read it, because in pull mode the detail read can find sessions the board's snapshot has not seen yet. Until then they read the snapshot, as the detail's actions wait for the read (§9). Other task rows always read the snapshot. Both copies go through the pasteboard helper that every **Copy resume** button uses. ⌘Return is a fixed key, not a keymap action (§4.11). Return can't be recorded, and a palette binding needs ⌃, so a ⌘Return action would be the only one the recorder could never set.

Esc closes only the palette and leaves an open detail in place. While the palette is open, the board's Esc, J, and K, swipes, and the mouse side buttons do nothing. Another shortcut that changes the page (⌥⌘1 to ⌥⌘6, ⌘[, ⌘]) or the board's project (⌘0 to ⌘9), or opens the New Task sheet, also closes the palette. Keyboard focus then returns to the board root, as it does after the New Task sheet. When the title field for a session's new task is open, focus returns to that field instead (§4.9).

The search field takes the keyboard when the palette opens, however it opens, and again whenever the board window becomes active. Typing, ↑, ↓, Return, and Esc therefore work at once, also after a return from another app. Each opening is a new palette with an empty query, also when it opens during the previous palette's 120 ms fade-out. §4.9 gives the rule for both overlays and the Esc fallback on the board root.

Opening a task from the palette works like clicking its card: the task's detail opens over the page the palette was opened on, and Esc and Back return to that page.

All palette behavior lives in one table, one ranking function, and one action switch: `BoardModel.paletteEntries`, `PaletteSearch`, and `BoardModel.perform(_:)`. The table marks the tasks past the first 5 as `searchOnly`, and `PaletteSearch` leaves those out for an empty query. The table builds done rows from each `TaskView`, not from a `TaskCard`, because the palette rebuilds the table on every keystroke. `PaletteResults` groups the ranked entries into sections and moves the selection. A new action is one entry and one case, and Swift tests cover the table, the ranking, the sections, and the selection without a window. `BoardModel` copies through a function that tests replace with a recorder, because a sandboxed test run may not reach the pasteboard service. `PaletteWindowTests` hosts the palette in an offscreen window at the minimum size. It checks the width, the top inset, and the fit, also with a long unmatched query. It sends ↓, ↑, Return, and ⌘Return to the search field, and checks that each selected row stays in view, with its section's header when it is the first row. It also checks that Return and ⌘Return run nothing after a refresh takes the selected row out of the list. It also hosts the whole board window to check the keyboard rule in §4.9 for the palette and Keyboard Shortcuts. It reopens each overlay during its fade-out, and it has the window resign and regain key status while no view holds the keyboard. Then it checks that the overlay holds the keyboard, and that an Esc pressed before an overlay takes the keyboard closes it without closing the detail underneath. The dropped focus request after ⌘K or `/` appears only in a live key window, so these tests do not cover it (§4.9).

### 4.8 Settings

Settings is one window laid out like macOS System Settings ([#128](https://github.com/benny123tw/kanban/issues/128), approved on 2026-12-14). The popover's gear, **Kanban › Settings…**, and ⌘, open it. It opens at 700 × 600 pt, resizes down to 620 × 420 pt, and shows the pane that was last shown, across launches. Settings reads the health report, the notification permission, and the event log's size when it opens, on **Check Again**, and whenever the app becomes active ([DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 6). SwiftUI keeps a closed window's views alive, so Settings also reads the event log's size each time its window comes back on screen.

**Window.** A `NavigationSplitView` holds a 215 pt sidebar and the selected pane. The sidebar's minimum and maximum widths are both 215 pt, so it can't be dragged, and a narrower width saved by an earlier window comes back at 215 pt. `navigationSplitViewColumnWidth` must be the sidebar's outermost modifier. Under `.toolbar(removing: .sidebarToggle)` the split view never sees the width and falls back to a 140 pt sidebar, which cut off **Search Settings** and the status line. macOS 26 draws the sidebar as floating Liquid Glass, so Reduce Transparency and Increase Contrast follow the system. The sidebar has no toggle and can't collapse, as in System Settings. The title bar shows the pane's title, or **Search** while results show.

Back and forward buttons sit in the toolbar. They move through the panes visited in this window while Kanban runs, and they are disabled at either end. Picking a pane after going back drops the panes ahead. They have no keyboard shortcuts.

**Sidebar.** **Agents & Tools** comes first, as a status item: the app icon, the title, and a line from the last health check. A gap follows, then **General** and **Shortcuts**, each with an SF Symbol (`gearshape` and `command`) on a gray tile, **Projects** with `square.grid.2x2` on an indigo tile (§4.13), and **Issues & Pull Requests** with `ticket` on a green tile (§4.14). VoiceOver reads the status item as one element, such as “Agents & Tools, Tools need an update”.

| Last check | Sidebar line | Title of the status card |
| --- | --- | --- |
| None yet | Checking… | Checking hooks, tools, and logs… |
| Could not run | Check failed | The health check could not run |
| The tools wait for **Replace Tools** | Tools need an update | The installed tools don’t match this app |
| Warnings | 1 problem, or 3 problems | The first warning |
| No warnings | 2 agents connected, 1 agent connected, or No agents connected | Everything is connected, or No agents are connected |

The rows with a problem (check failed, tools waiting, warnings) show the sidebar line in `needsYou` and an orange dot on the app icon in both places. A check that is running keeps the last result on screen until it returns.

**Panes.** Each pane is a grouped `Form` with the system's colors and button styles. A pane has bold section headings, which VoiceOver reads as headers. Each row puts a label, with an optional secondary line, on the left and its control on the right. **Replace Tools** is the only prominent button.

**General**

- The update card shows the app icon and the version. The title says “Kanban 0.4.0 is up to date” only after a check in this session reached the feed and Sparkle reported this app as the newest version. It says “Kanban 0.4.1 is available” after a scheduled check found that version. Below the title, “Last checked 2h ago” gives the time of the last check that reached the feed. A check that fails changes neither line, because Sparkle's `lastUpdateCheckDate` also moves when the feed can't be reached. Sparkle also reports no update when the newest version needs another macOS or Mac, and then the title is the version alone. **Check for Updates…** becomes **Install…** while an update waits. Kanban Dev has no updater, so its card shows its name and version only.
- **Appearance** shows three window thumbnails: **Auto**, **Light**, and **Dark**. The chosen one has a ring in the system accent. The choice applies to the entire app immediately, including windows, sheets, menus, alerts, and glass. **Auto** (default, stored as `system`) follows macOS by clearing the application appearance override. **Light** sets Aqua and **Dark** sets Dark Aqua. The app stores the choice in its own defaults domain, so Kanban and Kanban Dev each remember their selection.
- **Notifications** shows the permission under “Notify when a session needs you”. **Turn On…** appears only when Kanban never asked. Otherwise the button is **Open System Settings…**.
- **Tasks** has **Archive done tasks** ([#135](https://github.com/benny123tw/kanban/issues/135)), a pop-up menu with **Off**, **1 day**, **7 days**, and **30 days**. The default is **7 days**. The line under the label reads “Archives tasks finished more than 7 days ago. You can unarchive them later.” with the chosen number of days, or “Done tasks stay until you archive them.” when the setting is **Off**. The app stores the number of days under `autoArchiveDays` in its own defaults domain, with 0 for **Off**.
- **Data** shows the data folder in monospace, truncated in the middle, with **Show in Finder**. The **Event log** row shows the total size of `events.jsonl`, `events.1.jsonl`, and every compaction archive ([#39](https://github.com/benny123tw/kanban/issues/39)), with the line “Older events are compacted and kept for 30 days.” With no events it reads **None**. The FFI's `event_log_bytes` lists the data folder and counts a file as an archive only when kanban-core's `is_archive_name` accepts it, so a lookalike such as `events.archive-backup.jsonl` adds nothing. The row shows no size unless the data folder is an absolute path to a folder it can list. A relative `--data-dir`, or the empty path left by a launch error, would otherwise measure the app's working directory. It runs apart from the health report, so the row can be read again without a full check.

**Automatic archive.** While **Archive done tasks** has a number of days, the app runs an archive pass when it launches and when the setting changes. After each pass it waits 24 hours and runs the next. The wait uses the continuous clock, which keeps counting while the Mac sleeps. **Off** cancels the wait, and no pass runs. A change to another number also cancels the wait and starts a new pass at once.

- A pass archives every done task that is not archived and whose `done_ms` is more than N days before now. A task finished exactly N days ago waits for the next pass. The clock is `done_ms`, never `updated_ms`, so a note added after the task was finished does not delay the archive.
- A task that was unarchived after its latest `done` op stays on the board. The pass archives it again only after a later `done`, usually after **Reopen**. The order of the ops in `tasks.jsonl` decides “after”.
- The Board holds the current number of days. A pass reads it once, right after it takes `tasks.lock`, and uses the setting that is current at that moment. Cancelling the wait in Swift cannot stop a pass that is already waiting for the lock inside kanban-core, so a change made while the pass waits applies to that pass. After a change to **Off**, it writes nothing. After a change to a longer threshold, it archives only the tasks that the new threshold covers. A change made after the pass took the lock applies from the next pass, so each pass acts as if it ran before that change.
- A pass that starts while an earlier pass runs, such as after a change to the setting, waits for the earlier pass to end before it waits for `tasks.lock`. kanban-core waits 3 seconds for the lock, so two passes that waited at the same time could both give up while another process held the lock.
- A pass is a task write, so quitting waits for a pass in flight, and no new pass starts after quit begins (§6).
- The pass appends the existing `archive` op with `by: "auto"` and no session, for every eligible task in one `tasks.jsonl` transaction. The task's activity names the actor **Kanban** (§9).
- On the first launch after an upgrade, the default of 7 days archives every task finished more than 7 days ago in one pass.
- A pass that fails shows no error. The next pass tries again. A pass never creates the data folder. When the folder is missing, `TaskStore::transact_existing` cannot take `tasks.lock`, and the pass archives nothing.
- `kan archive --done-before 7d` archives the same tasks from a terminal, with `by: "user"` ([DESIGN §7.6](DESIGN.md#76-cli-contract--kanban-cli-binary-kan)).
- A done task with an open pull request stays, whatever the number of days, and one whose pull requests are all merged or closed counts its days from the last of them (M6, [DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs)). The hold needs that pull request's host connected, ends when the server can't find the pull request, and lasts 30 days past the last read, or past the task's done time for one never read. Its detail says so below the status in 11.5 pt `inkTertiary`, as the snooze's notice does: “Kept on the board while #482 is open.” When the read after the last good one failed, it adds that read's age: “Kept on the board while #490 is open (last checked 3 days ago).” The line shows only while the setting has a number of days.

**Shortcuts.** The keymap editor (§4.11) starts with the hint “Click a shortcut to record a new one. Esc cancels, Delete clears.” Each group heading carries a scope note in secondary ink:

| Heading | Note |
| --- | --- |
| Global | From any app |
| Commands | While Kanban is active |
| Board and lists | Single keys on the board and the list pages |
| Board | Single keys while the board has focus |
| Lists | Single keys on the list pages |
| Every page | On the board, the lists, and in a task or session |
| Task or session | While a task or session is open |
| Command palette | While the palette is open |

The last card, “Reset all shortcuts”, has **Reset All…**. It asks before it restores every default.

**Agents & Tools**

- The status card shows the title from the table above, “Checked 2m ago”, and **Check Again**. When the check could not run, the card shows the error. When the tools wait for Replace Tools, the next row explains **Replace Tools** and lists the tools it could not replace. The card then lists the remaining warnings and the notes, each with its glyph.
- **Agents** has one row per agent in the health report. Each row shows a glyph, the name, the config path, and the hook state with the last event. A blue dot means connected, a hollow circle means not set up, and an orange dot means the hooks need work. The last row, **Set Up Agents…**, opens the setup guide and is disabled while the guide is busy.
- **Agent workflow** has one row per agent: mark, name, file path, state, and one button, **Add…**, **Update…**, **Adopt…**, or **Details…**. The button opens a 540 × 380 pt sheet, which fits over the smallest Settings window, with the preview of the [setup guide](#11-setup-guide-pr-8b) and the actions that fit. **Details…** shows the text that is in the file. **Remove…** asks first, and says what goes and whether there is a backup. If the file or its place changed by the time the user confirms, nothing is removed and the sheet shows the new state. After a removal, the sheet shows only the result, with the backup's path, and **Done**. It offers no new change until it is opened again from the row, because Return would otherwise add the text back right after removing it. A removal that failed says why, and keeps the text and **Remove…**. Removing works without this app's tools; adding, updating, and adopting do not.

  | State | When | Color |
  | --- | --- | --- |
  | Not set up on this Mac | The agent has no config directory. No button | secondary |
  | Not added | | secondary |
  | Added | | secondary |
  | Update available | This app has a newer text | secondary |
  | Edited by you | Kanban added the text and you changed it | secondary |
  | Added by you | Text that equals Kanban's, which Kanban did not add. It can be adopted | secondary |
  | Not loaded | Added, but Codex reads `AGENTS.override.md` instead | `needsYou` |
  | Needs review | Kanban cannot tell which text or file is its own | `needsYou` |
  | Can't read | The file or Kanban's record | `needsYou` |

  The instructions are optional, so no state changes the status card or the sidebar item.
- **Command-line tools** lists `kan`, `kanban-hook`, PATH, Logs, and Version as a label and a value. A tool that is missing, not executable, or not this app's copy, bad log lines, and a Version that waits for Replace Tools show in `needsYou`.

**Search.** The **Search Settings** field in the sidebar finds setting rows by label and shortcuts by name or key, ignoring case and accents. A query replaces the pane with results grouped by pane in sidebar order, and no sidebar item stays selected. A shortcut result shows its keys. Choosing a result clears the search, opens the pane, and scrolls the row to the middle. With no match, the pane says “No settings match “query”.” Search lists only the rows that a pane shows at that moment. **Replace Tools** appears only while it is offered, agent and tool rows appear only after a report, and **Linked tasks** of a server only while it is connected. Settings reads which servers are connected when it opens, so the search finds their rows before the Issues & Pull Requests pane was open. “Agent workflow for Codex” is also found by “instructions” and by its state. The update row is found by its button's words, so it is **Install** while an update waits and **Check for Updates** otherwise. Each ⌘Z in the field takes back one step of typing and ⇧⌘Z puts it back, and the results follow the text the field shows ([DESIGN §9.1](DESIGN.md#91-interface)). Esc clears the query and leaves the keyboard in the field. ↓ moves the keyboard to the sidebar and opens its first pane. Each time Settings opens, the sidebar holds the keyboard.

### 4.9 Keyboard cursor on the board

The board's selected card is also its keyboard cursor. The keys below are the defaults on the board page while no detail is open. The palette, Keyboard Shortcuts, and half-page actions work on every page: the board, the list pages, a task detail, and a session's page. A session's page takes the same keys as a task detail, so “the detail” below means either. The list pages also have a cursor of their own ([List pages](#list-pages) below). Every page handles and displays the effective bindings from §4.11, which Settings can change.

| Key | Behavior |
| --- | --- |
| J or Down | Selects the next card in the column. Stops at the last card |
| K or Up | Selects the previous card in the column. Stops at the first card |
| L or Right | Selects the card in the same row of the next column to the right that has cards, or that column's last card when it is shorter. Stops at the last such column |
| H or Left | The same as L, to the left |
| `gg` or `G` (Shift-g) | Selects the first or last drawn card in the column |
| Return or `o` | Opens the selected card, as a click does |
| `/` | Opens the command palette (§4.7) |
| `?` | Opens Keyboard Shortcuts |
| ⌃D or ⌃U | Scrolls the board half a page down or up. In a task detail, scrolls the main column. Leaves the selection where it is |

The keys move only among the cards the board draws. The Done column's overflow is out of reach, unlike J and K in the detail (§9), which walk the whole Done list. When the selection is not a drawn card, or nothing is selected, movement starts at the first card of the first column that has cards. `gg` and `G` then select the first or last card of that column. Return and `o` require a drawn selection. Direction and `G` keys repeat when held. `gg` needs two separate presses within one second, matching Vim's default `timeoutlen`. Any other key clears the pending `g` and acts normally, so a stray `g` cannot turn a later press into a jump.

Each move scrolls the card into view without animation. The board scrolls vertically, and the columns scroll sideways when they are wider than the window. The board also scrolls to a card that becomes selected in other ways while the board is on screen, such as the card a New Task creates. `ScrollViewProxy.scrollTo` moves only the innermost scroll view that holds its target, and the cards sit in the columns' horizontal scroll view inside the board's vertical one. The cards therefore get scroll IDs apart from their attention rows, and the board places an invisible marker level with the selected card for its vertical scroll view to scroll to.

⌃D and ⌃U move the view by half its visible height and stop at the top and bottom of the content. At an end, or when the content fits, they do nothing. The scroll takes 150 ms with ease-out, and jumps under Reduce Motion. The keys repeat when held. A press that arrives while the previous ⌃D or ⌃U scroll is still animating continues from where that scroll is headed, so each press moves a full half page. The animation ends when the scroll view's phase leaves animating. That happens when the scroll lands, when the user scrolls, and when another scroll, such as the board's scroll to the cursor, stops it short. After that, a press starts from where the view is. SwiftUI runs an animation's completion before the scroll lands, so the completion cannot mark the end. The model keeps the presses in order, and the scroll view applies the ones added since its last update one at a time. Presses that arrive between two updates of the view therefore each count, and each stops at an end on its own. For example, ⌃U then ⌃D at the top moves down half a page.

⌃D and ⌃U leave the selection where it is. The cursor lives in a grid of columns, so a vertical half page has no single card to land on, and the next J or K scrolls the cursor's card back into view. The board scrolls to the selection only when the selection changes, so it does not pull a ⌃D scroll back.

The keys move the same `ScrollPosition` that history restores (§9.1). Back and Forward therefore return to a ⌃D offset as they do to a mouse scroll, and the detail's Activity still returns to the row at its top edge.

The cursor is `BoardModel.selectedTaskID`, the selection that a click sets, that the board draws, and that history saves and restores (§9.1). A separate cursor would have to stay in step with all three. A move sets the selection directly and adds no history page, as J and K do in the detail, so Back returns to the previous page rather than to the previous card.

A card is selected only after the user asked for one ([#206](https://github.com/benny123tw/kanban/issues/206)). The table lists every event that changes the selection:

| Event | Selection afterwards |
| --- | --- |
| The board window opens or closes. Opening includes launch and the pages coming back after the setup guide or a failed read | None. The page under an open detail keeps its task |
| A page is chosen from the sidebar, with ⌥⌘1–⌥⌘6, or with Go to in the palette. The sidebar and the ⌥⌘ keys also choose the page already on screen, while the palette offers that page only when a detail covers it | None on that page |
| The first move key with nothing selected | The first card of the first column with cards. `gg` and `G` select the first or last card of that column |
| A click on a card | That card |
| Esc, the breadcrumb, or Back out of a detail, whatever opened it: the board, a list, the palette, the menu bar popover, or a notification | The task's card. A session has no card, so nothing |
| New Task, from any page | Board, with the new card selected. A board that was already on screen scrolls to the card |
| A session filed into a new task, from the sidebar or the menu bar popover | Board, with the new card selected |
| A session assigned to a task while no detail is open, also from the menu bar popover | Board, with the task's card selected |
| Esc with nothing else to close | None, also when no ring was visible. The next move starts again from the first card |
| Back and Forward between pages | What history saved with the page (§9.1) |

A session filed or assigned from its own page is different: the task's detail takes that page's place (§9.2). Filing from the popover while the board window is closed selects the card on a board that is not on screen, and the window clears it when it opens.

A ring that is there before the user moved or clicked reads as if the app picked a task for them. Finder, Linear, and GitHub's J and K lists also show no selection on a fresh page. Returning from a detail is different: the user was just looking at that task, and its ring shows where they were, so J, K, or Return go on from there. The return counts whatever opened the detail, because the task on screen is what the user saw last, whether a card, a notification, or the palette opened it. A task can open before the window shows it, from the popover or a notification, so the window clears the selection only of a page that is on screen, never of the page under an open detail. It clears on closing as well as on opening, because a window that opens again learns that it is visible only after it is on screen, and until then it could draw the old ring.

While a detail is open, the page under it selects the task or session on screen. J and K in the detail move that selection too, so Esc and the breadcrumb come back to the task the user ended on. Back returns to the page as history saved it, which has the task that was opened (§9.1). When the board does not draw the task's card, as for a task in the Done column's overflow, the board shows no ring and moves start at the first card, as with nothing selected. Esc clears such a selection too. Otherwise the ring could appear later without the user doing anything, as when the overflow shrinks and the card is drawn.

Esc closes, in order, the palette, Keyboard Shortcuts, an open edit, and the detail, and only then clears the selection. The title field for a session's new task keeps its own Esc. With nothing to close and nothing selected, Esc does nothing and makes no sound (Keys with nothing to do, below).

The selected card has a 2 pt `cardSelectionRing` in the system accent, so the cursor follows the accent chosen in System Settings, as the macOS keyboard focus ring does. A click selects the same way, so a clicked card gets the same ring. In 0.3.0-rc.1 the selection was a 1 pt neutral border at 20%. On a light card it measured 1.61:1, against 1.35:1 for a hovered card's border, so the cursor was hard to find. With the default accent the ring measures 4.02:1 on a light card and 4.55:1 on a dark card.

Some accents are too light to stand out from a light card on their own: Yellow measures 1.56:1, Green 2.43:1, Orange 2.57:1, and Graphite 2.88:1. Where the accent is under 3:1 on `card`, a 1 pt `inkTertiary` line runs just inside the ring, and that line measures 5.47:1. Every accent clears 3:1 on a dark card, so dark cards never get the line. The line is not drawn for every accent, because with Blue it turns the focus ring into a heavier double outline. `cardSelectionRingBacking` makes this choice when its color is resolved, from the same accent the ring is drawn with, so the two stay in step when the accent changes.

The ring and its backing are drawn inside the card's edge, over its border. They move neither the layout nor the text, and the columns' scroll views cannot clip them. They are drawn after the 55% opacity of Done cards, so a selected Done card keeps a full-strength ring. The `dropTarget` outline is dashed, so it stays distinct from the solid ring whatever the accent, even when the selected card sits next to the drop target. While a dragged session is over the selected card, the `dropTarget` outline replaces the ring, so the two never show on the same card. Increase Contrast keeps the ring.

The page bindings act only while all of these hold. By default, half-page scrolling requires Control alone. Caps Lock may be on. With Shift, Option, Command, or Fn added, the default half-page chords leave the event to the system and other shortcuts. A text field keeps ⌃D and ⌃U, so in the palette's search field or a detail edit ⌃D still deletes forward.

- The board window's root holds keyboard focus. The root's key handlers also see keys typed into a field inside the window, so focus on the root itself is required.
- The board, a list page, a task detail, or a session's page is on screen. A failed board read replaces it with Try again (§7) while the last board stays loaded, and the keys do nothing then.
- No swipe is running.
- No detail edit is open.
- The command palette, the New Task sheet, and Keyboard Shortcuts are closed.
- The title field for a session's new task (§6, Create task from session) is closed, on its sidebar row and on its page.

The trailing toolbar shows `j` `k` move, `↩` open, and `?` keys on the board and the list pages, and the detail hints in §9 and §9.2. Both rows use the same focus gate as the keys and follow the effective bindings. The board's Return hint stays available as a fixed alias, and the toolbar also shows an override for Open selected card. When a changed binding splits a hint, each part takes its action's name in lowercase, such as “move down”. They disappear when focus leaves the root or something else takes the keyboard, so a loss of keyboard control is visible. Opening or closing tasks, moving between them, and refreshing leave the hints available while the root retains focus. The held-⌘ badges have their own window-level gate (§4.10).

The root takes the keyboard back after many events, such as a task opened from a notification or the popover. While the title field for a session's new task is open, on its sidebar row or its page, the root skips these hand-backs, and Esc, J, and K in the detail also leave their keys to the field. Once the field closes, the root takes the keyboard back. When an overlay was opened over the title field, the field takes the keyboard back after the last overlay closes, with its text selected as on any focus. Setting the root's focus state to false would also take the keyboard from the field, so the root skips the hand-back entirely.

While the palette or Keyboard Shortcuts is open, that overlay holds the keyboard, not the root. The overlay asks for it when it opens, and again whenever the board window becomes active, such as after a switch to another app and back. The root keeps the keyboard until that request takes effect, so the root's Esc closes an open overlay first. Its Esc for the detail and edits is unchanged. The root's other keys stay inactive under the overlay. Two SwiftUI behaviors shape how the overlays ask:

- In a key window, SwiftUI drops the search field's focus request when the request is made in the update that ⌘K or `/` started. The palette therefore asks one turn after it appears, as the detail's edit field does. The Keyboard Shortcuts sheet is not a text field, and it takes the keyboard in its appear handler.
- A closing overlay fades out over 120 ms. When the overlay opens again during the fade, such as with ⌘K right after Esc, SwiftUI brings back the fading view with its old state, such as the palette's query, and does not run its appear handler again, so the overlay does not take the keyboard. Each opening is therefore a new overlay view, with the model's opening count as its identity.

**Keyboard Shortcuts** opens with `?` on any page, or with the always-available palette action. It uses the palette's 640 pt width and 16 pt corners, centered horizontally, but sits 80 pt below the top of the window instead of the palette's 104 pt. With both global hotkeys bound, the sheet is 508 pt tall: at 80 pt it ends 12 pt above the bottom of the 600 pt minimum window, and at 104 pt it would run 12 pt past. A changed binding splits its shared row into one row per action, so the sheet can still outgrow the window: with both hotkeys and a rebound palette move key it is 556 pt tall. The sheet then stops 12 pt above the bottom of the window, and its groups scroll below the title. A scroll view takes all the height it is offered, so the sheet uses one only when the groups don't fit. `PaletteWindowTests` checks both cases. The panel fades over 120 ms, also under Reduce Motion. An opaque `card` fill and a `cardBorderStrong` hairline keep the palette the window's only glass layer (§1). The sheet uses the palette's keycaps and groups the available bindings in three grid rows: Board and lists beside Anywhere in the window, Task or session beside Command palette, then Selected rows beside Anywhere on your Mac. Anywhere in the window sits beside the longest group, so its rows for the project keys add no height while the keys are the defaults. Board and lists shows the board's keys. Its one row that the lists lack, Move between columns, needs columns. A separate Lists group would add rows to a sheet that, with both global hotkeys bound, already nearly fills the smallest window. Selected rows has two rows: Extend selection, with ⇧J, ⇧K, ⇧↓, and ⇧↑, and Dismiss selected sessions, with ⌫ and ⌘⌫ (§3.6, §4.12). It sits in the last grid row, beside the global hotkeys, which take at most two rows, so the sheet stays 508 pt tall whether zero, one, or two hotkeys are bound. The last group lists the bound global hotkeys (§4.11), and the sheet leaves it out when neither is bound. Each group reads the effective bindings from the keymap (§4.11) and leaves out cleared actions. Related actions share a row while their keys are the defaults. When any binding in that row changes, each bound action gets its own row. Fixed aliases remain visible. A row of keys on consecutive digits with the same modifiers shows one keycap for the range: **Go to section** reads ⌥⌘1–6, and **Go to All projects / a favorite** reads ⌘0–9. Rebinding one of the project keys splits that row into ten, and the sheet then scrolls.

The sheet takes keyboard focus while open, under the same rule as the palette above. Esc or the effective Toggle keyboard shortcuts binding, `?` by default, dismisses only the sheet, leaving the detail underneath in place. A click outside, a change of page (including ⌥⌘1–⌥⌘6 and ⌘[ / ⌘]) or of the board's project (⌘0–⌘9), or opening the palette with ⌘K or the New Task sheet with ⌘N also dismisses it. Page keys, swipes, and mouse side buttons are inactive while it covers the page. When the last overlay closes, focus returns as it does after dismissing the palette.

All four phases of the keyboard navigation design are complete. Count prefixes such as `3j`, single-key mutations, and undo were deferred ([#100](https://github.com/benny123tw/kanban/issues/100)). The list pages got their cursor in [#147](https://github.com/benny123tw/kanban/issues/147).

#### List pages

Needs you, Working, Waiting for next, Done, and Catch Up each keep a selected row, which the keyboard moves. A row is a task, or on Catch Up also a session. Catch Up can also select several rows (§4.12). The list keys are the board's actions with the list scope added (§4.11), so a rebinding applies on both, apart from the two that extend a selection.

| Key | Behavior on a list page |
| --- | --- |
| J or Down, K or Up | Selects the next or previous row of the whole page, in the order the rows are drawn. Group headers are not rows, so the selection crosses from Needs input to Blocked and to Snoozed, from Idle to Stale to Open, from one day group to the next, and into the archived rows while Done shows them. Stops at the first and last row |
| `gg` or `G` | Selects the first or last row |
| ⇧J or ⇧Down, ⇧K or ⇧Up | On Catch Up, moves the selection as J and K do and selects the rows from the anchor to it (§4.12). Elsewhere, moves as J and K do |
| Return or `o` | Opens the selected row, as a click does. With several rows selected, opens none |
| Esc | Leaves only the cursor's row selected when several are, and otherwise clears the selection |
| ⌫ or ⌘⌫ | On Catch Up, dismisses the selected sessions (§3.6). Does nothing when a task is among them. On an Unassigned session's page, dismisses that session and moves on to the next |
| ⌃D or ⌃U | Scrolls the list half a page down or up, and leaves the selection where it is |
| `/`, `?` | Opens the command palette or Keyboard Shortcuts |

With no row selected, the first move selects the first row and does not move past it, and `G` selects the last row, as on the board. Return needs a selection. H, L, Left, and Right do nothing on a list, which has no columns. A row is selected only after the user asked for one, by the board's rules (§4.9): none when the window opens or the page is chosen, the row of the task or session on screen when a detail closes and the list draws that row, and none after Esc.

`BoardModel` keeps one list selection, for the list on screen or under the open detail, apart from the board's `selectedTaskID`. It is a `RowSelection`: the cursor's row and the place it was last drawn at, and on Catch Up the other selected rows and the anchor of a range. The sidebar's session lists use the same type for their selection, without a cursor. History saves it with the page, as it saves the board's card, so Back and Forward return a list with the row it had when it was left. A selection kept for each list across pages, the way the lists keep their scroll offsets, would show on Back the row of the latest visit, which may not be the visit Back returns to, and the board already restores the visit's own card. A click or Return selects the row it opens before the detail opens. A refresh can take the selected task off its page, as when an agent gets its answer and the row leaves Needs you. The row that is then drawn at the same place takes the selection. That holds under an open detail too: opening a Catch Up row marks it read, so it leaves the list, and Esc returns with the row in its place selected. A page that history brings back does the same with the place its row had when the page was left. Past the end of the list, the last row takes it, and an empty list has no selection. Hiding the archived rows on Done works the same way. The selection keeps the place its row was last drawn at for this. The order comes from one pure function, `BoardProjection.listOrder`, which follows the groups each list draws, so tests check it without a window.

The selected row has the selected card's 2 pt `cardSelectionRing` and its backing, drawn inside the row. An archived row is dimmed to 75%, and its ring stays at full strength. The backing follows the rule for `card`. List rows sit on `window`, a shade darker than `card`, and the ring's contrast there has not been measured. VoiceOver reads the selected row as selected, as it does the selected card. Each move scrolls the row into view without animation. The list scrolls only when the selection changes, so a ⌃D scroll stays where it went.

⌃D and ⌃U leave the selection, as on the board. The request in #147 was for a half page that also moves the selection, as on the board. The board leaves its selection in place, so the lists do the same, and the same key does the same thing on every page. The next J or K scrolls the selection back into view.

A detail opened from a list opens over that list. The sidebar keeps the list selected, the breadcrumb reads “Needs you › KAN-n”, and Esc and the breadcrumb close the detail and return to the list with the row of the task on screen selected, when the list draws it. Esc, the breadcrumb, and Back all return to the page the user came from, never to a board the user did not visit. J and K in that detail still walk the task's board column (§9), as they do from the board. A list's order can change under the open detail, as Needs you does once the agent gets its answer, so the board column is the steadier sequence.

The list scope overlaps only itself, so it adds no conflict with the board's defaults. The shared actions keep their `board.*` IDs, so saved keymaps keep working. `list.extendDown` and `list.extendUp` act on the lists only (§4.11).

Archive All Done… and Show or Hide on Done are buttons. Tab passes the board root to focus navigation (below), so Full Keyboard Access reaches them. The list keys add no archive keys.

#### Keys with nothing to do

AppKit plays the alert sound when a key runs off the end of a window's responder chain. Few apps make a sound for a key they have no use for, so the sound reads as an error. Kanban ends each chain with a responder of its own, `UnusedKeys`, which takes the key. A key that nothing uses therefore does nothing and makes no sound in any window, sheet, popover, or alert, whether it is pressed once or held. Keys with ⌘ are the one exception (below).

`AppDelegate` starts `UnusedKeys`, which adds itself to the end of a window's chain each time a window becomes key, because AppKit sends keys only to the key window. In the running app the chain of the board and Settings windows goes on to the app and its delegate, and a popover's goes on to the window it belongs to. A sheet, an alert, and the menu bar window each end their own chain, so one responder at the end of the app's chain would miss them.

`UnusedKeys` comes last, so it takes no key from anything that uses it. Menu items, Tab focus navigation, text views, and default and Cancel buttons all act first. The board window's root passes on every key it has no action for. Before this, the root took those keys itself, which left every other window and a held Esc with the sound, and kept an App Shortcut set in System Settings to a ⌥ key from running while the root held the keyboard.

- **Keys with ⌘ still play the alert sound when nothing uses them**, as in Finder and other standard Mac apps. ⌘ keys are where Mac apps put their commands, so the sound tells the user that the command they reached for does not exist here. A key that adds ⌃ or ⌥ to ⌘, such as ⌃⌘X, counts as a ⌘ key. ⌃ and ⌥ keys have no such standard meaning outside text ([#146](https://github.com/benny123tw/kanban/issues/146)).
- **⌘⌫** is no exception to that rule but a key of the board window. It dismisses the selected sessions as ⌫ does. No menu item uses it, and Finder's Move to Trash makes it the Mac's key for removing selected items, so the root takes it, also when it has nothing to dismiss: with no session selected and no Unassigned session's page open, or with a task among the selected rows (§3.6).
- **Esc** in the board window closes the palette, Keyboard Shortcuts, an open edit, or the detail, or else clears the selection, in that order. When a press has nothing to close or clear, the root asks the window to cancel, and AppKit then leaves full screen when the window fills the screen ([#205](https://github.com/benny123tw/kanban/issues/205)). In Split View it does not, and the request ends at `UnusedKeys`. Only the press does any of this. The root takes its repeats, so a held Esc closes one thing and does not go on to leave full screen.
- **Under an opening overlay**, the root holds the keyboard until the overlay takes it, one turn later. A key typed in that turn is dropped and does not reach the palette's query. Once Keyboard Shortcuts holds the keyboard, it takes every key without ⌘ itself, so that Tab does not leave the sheet.

An armed shortcut recorder takes every key except Tab and plays no sound. It shows the reason a key is refused below the row, and VoiceOver announces it (§4.11). The Settings search field takes ↓, which moves the keyboard to the sidebar, and Esc in an empty field (§4.8, Search).

Two places never pass an unused Esc on to the end of the chain, so they take it themselves:

- SwiftUI's focused view, which holds the keyboard while the board window's root has focus, plays the alert sound itself. The root therefore ignores no Esc while it has focus. AppKit gives ⌃Esc to the focused view before the root's key handlers, so the window's key monitor takes Esc with ⌃ or ⌥.
- The menu bar window is a panel, which answers an Esc by closing. It has no close button, so AppKit plays the alert sound instead. The popover takes Esc as a key equivalent and does nothing with it. AppKit offers a key equivalent before the view with the keyboard gets the key, so the popover leaves Esc alone while a field is edited, and Esc still cancels a new task's title.

A text view hands on a key that it has no use for, such as ⌃X, as the command `noop:`, without the event. `UnusedKeys` then reads the app's current event to tell whether ⌘ was down.

`AlertSoundTests` counts what runs past `UnusedKeys` on the board, a task detail, and list pages, under both overlays, with nothing in the board window holding the keyboard, and in the palette's search field, the Settings sidebar and search field, the popover, the intro, the setup guide, and the snooze time picker. It also checks that a ⌘ key is counted there, that the board claims no key as a key equivalent, that ⌃ and ⌥ chords bound in Settings still act, that Tab reaches an open edit, and that the edit still gets typing, ⌥ characters, and ⌃A. `IssuesSettingsWindowTests` checks the issue server sheet during a save, when Cancel is off.

For the popover, `AlertSoundTests` uses a panel without a close button, as the menu bar window is. A test's window does not reproduce the board: SwiftUI gives its focused view the keyboard only in the running app. Check changes to the board's Esc in Kanban Dev, with and without full screen.

### 4.10 Shortcut badges

Hold ⌘ alone for 400 ms in the key board window to show badges. The delay prevents a flash during quick shortcuts such as ⌘C, ⌘K, and ⌘N. Releasing ⌘, pressing any other key, adding another modifier, losing the key window, or opening the command palette, New Task sheet, Keyboard Shortcuts, or setup guide starts hiding the badges immediately and cancels a pending show. If ⌘ is still down after any of these interruptions, release and press it again to start a new hold.

The sidebar badges label **Board**, **Needs you**, **Working**, **Waiting for next**, **Done**, and **Catch Up** with ⌥⌘1 through ⌥⌘6, including the selected item. In the Projects section, **All projects** shows ⌘0 and the favorites ⌘1 down to ⌘3, the most the section lists (§4.13). The toolbar badges label **Back** (⌘[) and **Forward** (⌘]). **Refresh** and **New Task** already show ⌘R and ⌘N in their labels, so they get no second badge. The command palette has no opening button, and **Archive All Done…** and **Mark All as Seen** have no shortcut. Badges are scoped to the board window because the menu bar popover's shortcuts are local to its buttons.

Badges reuse the palette's `Keycap` and overlay the controls to prevent layout shift. Sidebar badges sit near the trailing edge, clear of the labels and counts. History badges sit below their chevrons. Disabled buttons dim the badge with the rest of the button. Badges fade in and out over 120 ms using `Theme.Motion.hover`. With Reduce Motion they switch instantly.

The badges show the effective bindings from the keymap (§4.11), so a rebinding in Settings changes them without a relaunch, and a cleared binding shows no badge. The keys above are the defaults.

An armed recorder in Settings never shows badges, with no code for that case. Recording works only while the Settings window is key. The board window's monitor ignores modifier changes while the board window isn't key, and the board window hides its badges when it loses key status.

SwiftUI has no modifier-only key event. The board's local AppKit monitor (`PageNavigationReader`, §9.1) observes `flagsChanged` and sees `keyDown` before the menu or focused view handles it. Both events pass through unchanged so menu shortcuts, key handling in fields, and system handling of modifiers still work. A cancellable task waits on the hold's monotonic deadline, and key-window notifications synchronize the modifier state when focus changes.

### 4.11 Customizable shortcuts

People can change, clear, or reset a shortcut that collides with another app or with their habits ([#104](https://github.com/benny123tw/kanban/issues/104)). Settings lists every action in the keymap.

**The table.** `KeyAction` lists each action with a stable ID such as `app.newTask`, a set of scopes, a title, a default binding, and a fixed flag. `Keymap` holds the effective binding of each action, which is the default unless an override is stored. Every place that shows or handles one of these keys reads the effective binding:

- the Go menu and the Settings menu item
- the sidebar, the toolbar, and the empty board's **New Task** button
- the popover's buttons
- help text and the held-⌘ badges (§4.10)
- the palette's action keycaps and its footer's move hints (§4.7)
- the board and detail toolbar hints and every group in Keyboard Shortcuts (§4.9)
- the global hotkeys that Kanban registers with macOS

A cleared action has no key equivalent and shows no keycap or badge. Views get the keymap from the SwiftUI environment, and the menus read it from the app.

| Scope | Where it acts | Rule |
| --- | --- | --- |
| `global` | Every app, through a system-wide hotkey | Needs ⌘, ⌥, or ⌃ |
| `app` | Menu commands and window controls | Needs ⌘ |
| `board`, `list`, `detail` | Behind the focus gate in §4.9: the board, the five list pages, and a task's detail or a session's page | May use bare keys, never ⌘ |
| `palette` | The palette's search field | ⌃, optionally with ⇧, never ⌥ |

Page keys leave ⌘ to the menus. AppKit offers a ⌘ key to the menu bar before the board sees it, and matches a menu item by the character the key types with Shift as well as by the chord. A board key such as ⇧⌘1 would therefore be lost to New Task bound to ⌘! on a layout where `!` is unshifted. Every `app` action and every menu item in `KeyChord.usedByMenu` needs ⌘. The Window menu items without ⌘ need Fn, and the board drops keys pressed with Fn. A board or detail key without ⌘ can't reach a menu, so the recorder needs no check against the menus' effective keys. None of the defaults uses ⌘.

Bindings in overlapping scopes can't share a chord. For conflicts, `global` and `app` overlap every scope. The other scopes overlap only themselves. A shared action has one ID and every page scope it works in, such as `board`, `list`, and `detail`, so its binding must be available on each of those pages. An action exclusive to the board can use the same binding as one exclusive to the detail. `list.extendDown` and `list.extendUp` are the only actions on the lists alone. Move left and Move right, which act on the board only, could take ⇧J and ⇧K, and an action shared with the lists can't.

| Action ID | Scopes | Default |
| --- | --- | --- |
| `global.showBoard` | global | ⌃⌥⌘K |
| `global.commandPalette` | global | None |
| `board.cursorDown` | board, list | `j` |
| `board.cursorUp` | board, list | `k` |
| `board.cursorLeft` | board | `h` |
| `board.cursorRight` | board | `l` |
| `board.first` | board, list | `gg` |
| `board.last` | board, list | ⇧G |
| `board.open` | board, list | `o` |
| `board.palette` | board, list, detail | `/` |
| `board.shortcuts` | board, list, detail | `?` |
| `board.halfPageDown` | board, list, detail | ⌃D |
| `board.halfPageUp` | board, list, detail | ⌃U |
| `board.nextProject` | board, list, detail | ⌃Tab |
| `board.previousProject` | board, list, detail | ⌃⇧Tab |
| `list.extendDown` | list | ⇧J |
| `list.extendUp` | list | ⇧K |
| `detail.next` | detail | `j` |
| `detail.previous` | detail | `k` |
| `palette.down` | palette | ⌃J |
| `palette.up` | palette | ⌃K |

**Fixed keys.** Arrows, Return, Esc, Tab and Shift-Tab, ⌫ and ⌘⌫, the palette's ⌃N, ⌃P, and ⌘Return, text editing keys, Settings (⌘,), and the popover's Open Board (⌘O) never change. Settings and Open Board are table entries with the fixed flag, so the conflict check still counts them. The other fixed keys are handled in code. Arrows and Return still work when their corresponding board or palette actions are cleared. They act wherever those actions do: Up, Down, and Return on the board and the list pages, and Left and Right on the board only. On a list page, ⇧Up and ⇧Down extend the selection as `list.extendUp` and `list.extendDown` do. On the board they move as Up and Down do. ⌫ and ⌘⌫ dismiss the selected sessions (§3.6). The recorder takes Delete to clear a binding, so Delete can't be recorded, and Dismiss is a fixed key rather than a table entry. The palette's ⌃N and ⌃P still move selection.

**Chords.** A chord is a base character and explicit modifiers. The base character is what the key types without Shift, so `G` is `g` with Shift. Caps Lock never takes part. In the board and detail, the typed character identifies slash and question mark on either a shifted or an unshifted layout. Slash normalizes to bare `/`, and question mark normalizes to `/` with Shift. Extra shortcut modifiers prevent this punctuation translation. The shortcuts sheet uses the same binding to dismiss itself.

A binding is a chord or a double tap of a bare chord. Only `board.first` defaults to a double tap. Its trigger chord participates in conflicts. With the default `gg`, two separate presses within one second complete the sequence, and a held repeat does not complete it. The window's AppKit key observer clears a pending tap on any key-down outside the effective prefix, including a key that a menu consumes.

The recorder reads a key the way that key's handler will. An `app` row reads the base character from the layout's Command table (`NSEvent.characters(byApplyingModifiers: .command)`), which leaves out Shift and Caps Lock. On layouts such as Russian, that table should give the Latin letter that ⌘ shortcuts use. No non-US layout has been checked yet. Default bindings keep SwiftUI's automatic shortcut localization, which moves ⌘[ and ⌘] on layouts such as German. A recorded binding uses `.custom` localization, because it already comes from the user's layout.

A board, list, task detail, or palette row reads the character the key types, as their handlers do. The recorder and the handlers share one conversion, `ShortcutPress.chord(in:)`. It drops keypad keys and keys pressed with Fn, so the recorder refuses those, as in “1 on the keypad can’t be used as a shortcut.” and “B with Fn can’t be used as a shortcut.” On the board, the lists, and in a task or session, `?` therefore records as ⇧/ on any layout, and the board matches it by the typed `?`. A bare key is valid there, so `n` records as `n` with no modifiers. A palette row needs ⌃, optionally with ⇧, and refuses anything else with “Palette shortcuts need Control, and may add Shift.”

Only keys that type a visible character can be recorded. Arrows, Return, Space, and function keys are refused by name, such as “↓ can’t be used as a shortcut.” Esc cancels the recording, Tab ends it, and Delete clears the binding, so none of the three can be recorded. **Next project** and **Previous project** record ⌃Tab and ⌃⇧Tab instead of ending (§4.13). The Command table turns arrows and other function keys into control characters, so for those keys the recorder keeps the character that AppKit reports.

**Refusals.** The recorder refuses a chord in these cases, checked in this order:

1. macOS reserves it: ⌘Q, ⌘W, ⌘H, ⌥⌘H, ⌘M, ⌘Tab, ⌘Space, ⌘\`, ⌥⌘Esc, ⌃⌘Q, ⌃⌘F, ⇧⌘3, ⇧⌘4, and ⇧⌘5. People can change macOS shortcuts, so this list can't be complete. ⌘, is the fixed Settings entry instead.
2. A menu item outside the keymap uses it: Undo ⌘Z, Redo ⇧⌘Z, Cut ⌘X, Copy ⌘C, Paste ⌘V, Select All ⌘A, Emoji & Symbols ⌃⌘Space, Close All ⌥⌘W, Minimize All ⌥⌘M, the hidden Toggle Sidebar ⌥⌘S, and Help ⌘?.
3. It breaks its scope's rule.
4. Its key can't be recorded.
5. A fixed key uses it in a scope that the action's scope overlaps. The palette keeps ⌃N and ⌃P and the standard Cocoa control editing chords, so a global binding can't take them either. The `palette.up` default is the exception for ⌃K. Clearing or moving that binding gives ⌃K back to Cocoa. On the board, the lists, and in a task or session, the fixed keys are arrows, Return, Esc, and Tab. None of them can be recorded, so this step never applies there.
6. Another action in an overlapping scope uses it. The message names each owner. **Replace** moves the chord and clears the other action in one write when there is one editable owner. A double tap counts by its trigger. While `board.first` is `gg`, a bare `g` for another board action would break the sequence, so the message names First card. **Replace** then clears First card. Task detail actions don't overlap the board, so they may use a bare `g`.

The menu list comes from a scratch SwiftUI app with Kanban's scenes, on macOS 26.5.1: a `.window` `MenuBarExtra`, the Settings `Window`, the board `Window` with a hidden title bar, and the same `.commands`. With both windows open and the board window key, the app opened each menu and submenu with `popUp`, and printed every key equivalent, hidden and alternate items included. AppKit adds the Window menu's Close, Close All, Minimize All, Fill, Center, and Move & Resize items only when that menu opens, so a walk of the closed menus misses them. Fill (fn⌃F), Center (fn⌃C), Return to Previous Size (fn⌃R), and View › Enter Full Screen (fn F) have no ⌘, so they can't collide with an `app` chord. A new menu item with a key equivalent needs an entry in `KeyChord.usedByMenu`.

AppKit matches a menu item against the character the key types with Shift, and it treats the Shift that typing takes as part of that character. Help's ⌘? therefore takes ⇧⌘/ on a US layout and ⇧⌘, on a French one. `KeyChord.usedByMenu` keeps each item in that form, and the recorder checks two forms of each chord: the chord itself, and the character the key types with Shift (`charactersIgnoringModifiers`), paired with the other modifiers. Stored bindings have no typed character, so the check at load time sees only the chord.

Some chords can't be checked:

- The Services submenu holds shortcuts from other apps, such as ⇧⌘L for Search With Google. Each Mac has its own, and people can change them, so the list leaves them out. A service is enabled only for a selection it accepts, and its chord may then win over a binding.
- macOS assigns ⇧⌘3, ⇧⌘4, and ⇧⌘5 by key position. The reserved list compares characters, so on layouts whose number row needs Shift, those chords may pass the check.

**Storage.** The `keyBindings` key holds overrides only, in the app's own defaults domain. Kanban and Kanban Dev therefore keep separate bindings, and new defaults in later versions still apply.

```
keyBindings = {
    version = 1;
    bindings = {
        "app.newTask" = { key = t; modifiers = (shift, command); };
        "app.refresh" = none;
        "board.cursorDown" = { key = n; modifiers = (); };
        "palette.up" = none;
    };
}
```

- A missing entry means the default applies. `none` means the user cleared the binding. The property list uses an integer for `version` and an array of modifier names, including an empty array for bare keys. A stored binding is a single chord, and removing a `board.first` override restores the double tap.
- Binding an action back to its default removes its entry. With no entries left, the key is removed.
- Entries that this version doesn't edit, such as unknown IDs, are written back unchanged.
- A value that can't be read, or a newer version, reads as the defaults. The next change writes a version 1 value.
- An override that breaks a rule falls back to its default with no message. So do overrides that share a chord with each other, all together, so the result doesn't depend on the order of the stored entries.
- A stored override keeps its chord over a default, and that default resolves to unbound. A new default must never take a chord the user already bound. For example, a user who bound ⌃⌥⌘K to New Task before Show board had it as its default keeps that binding, and Show board starts out unbound. The row shows **Reset**, which refuses with “⌃⌥⌘K is used by New Task.” and offers **Replace**. The unbound default isn't written, also not when another change writes the map, so it is never stored as `none`. It stays unbound while the override holds its chord, and takes its default back the next time the keymap is read with the chord free. Only a clear the user makes is stored as `none`, also a clear on a row that a stored binding left unbound. A default restored by a fallback yields the same way.

**Settings.** The Shortcuts pane (§4.8) groups the actions by their scopes under eight headings, each in table order:

| Heading | Actions |
| --- | --- |
| Global | The `global` actions |
| Commands | The `app` actions |
| Board and lists | `board.cursorDown`, `board.cursorUp`, `board.first`, `board.last`, and `board.open` |
| Board | Actions only on the board: `board.cursorLeft` and `board.cursorRight` |
| Lists | Actions only on the list pages: `list.extendDown` and `list.extendUp` |
| Every page | `board.palette`, `board.shortcuts`, `board.halfPageDown`, `board.halfPageUp`, `board.nextProject`, and `board.previousProject` |
| Task or session | Actions only in a task's detail and a session's page: `detail.next` and `detail.previous` |
| Command palette | The `palette` actions |

The Board and lists, Task or session, and Command palette headings match the shortcuts sheet (§4.9). The sheet shows the Lists actions under Selected rows, next to the fixed keys that dismiss. The sheet shows the shared actions in both page groups. Settings lists each action once, because one binding serves every page in its scopes, and the heading says which pages those are.

An editable row shows its binding in a recorder field, or **Record** when it has none. **Clear** appears when the row has a binding, and **Reset** when the binding differs from the default. Both show only while the pointer is over the row or keyboard focus is in it, so Full Keyboard Access reaches them with Tab. VoiceOver reaches them as actions on the recorder field instead. Open command palette has no default, so **Clear** does what **Reset** would and the row has no **Reset**. Board, list, task, and session keys show as the sheet shows them: `j`, `gg`, `G`, and `?`. A key that types nothing visible shows its name, so a refusal reads “Space can’t be used as a shortcut.” A fixed row shows its keycap. **Reset All…** asks, then restores every default. A change applies immediately in the menu bar, the board window, and the popover.

- Click the field to record, and click it again to cancel. Only one row records at a time.
- The next chord is bound, or the row says why it can't be. A row that refused a chord keeps recording, so the next chord can try again.
- Esc cancels. Delete or Forward Delete clears.
- Tab and Shift-Tab end the recording and move focus. The refusal stays on screen after the recording ends, so Tab can reach **Replace**.
- The recording also ends when focus leaves the field, when a click lands outside the field, when the Settings window stops being key, or when Settings closes. A click that arms the field doesn't move keyboard focus to it, so without the click check, a click into another control, such as the selectable data directory, would leave the field recording, and ⌘C there would be recorded instead of copying.
- **Reset** binds the default. When another action holds the default, the row shows the conflict with **Replace**.
- First card shows `gg` while it has its default. Recording a chord there replaces the double tap with that single chord, a bare `g` included. **Clear** removes it, and **Reset** restores `gg`. The recorder captures single chords only, so no other action can get a double tap.

`ShortcutRecorder` is the recorder as a state machine with no view or keymap inside. Events go in: arm, press with the keymap's verdict, reset, replace, clear, cancel, and disarm. Outcomes come out: armed, captured, replaced, cleared, cancelled, and refused. The view applies each outcome to the keymap and announces it (§8).

**Recording before the menu.** While a row records, a local `NSEvent` monitor on that row's field takes each key-down in the Settings window and returns nil, so a bare key reaches neither the field nor the window. A second monitor watches mouse-downs in the same window and ends the recording when one lands outside the field. Local monitors run before AppKit dispatches the event, so the menu bar and the window's key equivalents never see a recorded chord. ⌘K therefore records instead of opening the palette. In the scratch app, a posted ⌘K reached the monitor, and the Go menu's action didn't run. Chords that macOS takes first, such as ⌘Tab, never reach the app.

**Live menus.** SwiftUI writes a command's key equivalent only when that menu updates, for example when it opens. Key equivalent dispatch doesn't update the menu. In the scratch app, after a rebinding from ⌘K to ⇧⌘T, ⌘K still ran the command, ⇧⌘T didn't, and the menu item kept ⌘K. After each change, `KanbanApp` therefore calls `menuNeedsUpdate(_:)` on the delegate of every main-menu submenu, on the next turn of the main queue, and SwiftUI writes the new key equivalents itself. A call in the same turn as the change still read the old binding. The app never sets `NSMenuItem.keyEquivalent` directly. Button shortcuts in the board window and the popover need no help. A Swift test hosts `PopoverView` and checks that ⌘N stops working and ⇧⌘T starts after a rebinding, and that neither works after **Clear**.

#### Global hotkeys

#104 left global hotkeys out. [#122](https://github.com/benny123tw/kanban/issues/122) adds two, which work while another app is active, while the board window is closed, and while Kanban runs from the menu bar only.

- **Show board** (`global.showBoard`, ⌃⌥⌘K) brings Kanban forward and opens or raises the board window. It calls `BoardPresenter.present()`, the same path as the popover's **Open Board**, including the switch from `.accessory`.
- **Open command palette** (`global.commandPalette`, no default) does the same, then opens the palette over the board. When **Go › Command Palette…** is disabled (§4.7), it only brings the board forward. A second press leaves an open palette open, unlike ⌘K, which toggles it.

The defaults were decided on 2026-12-14. ⌃⌥⌘K is the palette's ⌘K with Control and Option added. Clearing it stores `none` in `keyBindings`, as for any other action. A user who already stored ⌃⌥⌘K for another action keeps it, and Show board starts out unbound (see Storage above).

**Registration.** Kanban registers each bound global action with Carbon's `RegisterEventHotKey` and handles `kEventHotKeyPressed` on the event dispatcher target. Carbon hotkeys need no Accessibility or Input Monitoring permission and no new dependency. A `CGEventTap` would need one of those permissions, and an `NSEvent` global monitor can't stop the key from reaching the frontmost app. The registration follows the keymap live. A changed binding unregisters the old chord and registers the new one, and a cleared binding unregisters it. Each update releases every changed or cleared chord before it registers any, so a chord that moves from one global action to the other, as **Reset All** can do, is free when it registers again. Kanban doesn't unregister on quit, because macOS releases a process's hotkeys when it exits.

Carbon registers a key code, but the keymap stores a character. A global row reads a key from the layout's Command table, as an `app` row does. Registration looks for the main key that types the stored character with ⌘ on the current layout, through `UCKeyTranslate`. The recorder refuses keypad keys, because the stored character would register the main key instead. The row then reads “⌃⌥⌘1 on the keypad can’t be used as a shortcut.” The lookup skips keypad keys for the same reason. Key codes don't put the main keys first: on Brazilian ABNT2, keypad `/` is key 75 and the main `/` key is 94. A dead key counts as the character it shows, so `^` on ABC – AZERTY registers its key instead of reading as missing. A keyboard layout change can move the character to another key, so Kanban registers every binding again when the selected input source changes.

**Scope rules.** A global chord needs ⌘, ⌥, or ⌃. Shift alone is refused with “Global shortcuts need Command, Option, or Control.” The reserved and menu refusals apply as for `app` actions. On macOS 26.5.1, an unsandboxed test process registered ⌥K and ⌥⇧K without an error, so Option alone is allowed. Whether such a hotkey fires was not checked.

macOS takes a registered chord before any app sees it, Kanban included. A global binding therefore overlaps every scope:

- With `app`, Kanban's own menu command would never run. ⌘K for Show board reads “⌘K is used by Command Palette.” with **Replace**.
- With `board` and `detail`, bare keys can't collide, because a global chord needs a modifier. Page chords with ⌃ or ⌥ can, such as ⌃U for half a page up.
- With `palette`, ⌃ chords can collide, such as ⌃J. The palette's fixed keys refuse a global binding too, so ⌃N, ⌃P, and Cocoa editing chords such as ⌃A and ⌃D stay with text fields in Kanban and in every other app.

These checks compare characters, which can miss a shared key. A global chord registers the key that types its character with ⌘. The board, task detail, and palette read a key without its modifiers, Shift aside. On a layout such as Dvorak – QWERTY ⌘ the two tables differ: global ⌃C registers the key that the palette reads as ⌃J. A second check therefore reads the global chord's key as a page key on the current layout, and compares the result with the board, task detail, and palette bindings and the palette's fixed keys.

- When recording, a match refuses the chord with “⌃C uses the same key as Move selection down on this keyboard layout.”, or “… as a fixed key …”. **Replace** isn't offered, because the two chords differ.
- Registration repeats the check whenever it runs, so a layout change or a new page or palette binding can turn up a match for a saved global chord. Kanban then leaves the hotkey unregistered, so the page or palette key keeps working, and the row shows the same message. The binding stays saved, and the hotkey registers again once the match goes away.
- `app` chords need ⌘, and menus read the same Command table, so they share no key with a global chord of another character.

The check covers the selected layout only. A global chord saved on one layout is checked again when the layout changes, not for every installed layout in advance. Recording a page or palette chord doesn't run the check, so a new page binding that a global chord's key already reads as takes priority, and the global row shows the conflict. Shortcuts of other apps are compared by neither characters nor keys.

**When macOS refuses a chord.** The binding stays saved, and the row shows why below its title until the binding changes or registration succeeds. VoiceOver hears the same reason after the capture announcement.

| Result | Row |
| --- | --- |
| `eventHotKeyExistsErr` | “⌃⌥⌘K is used by another app.” |
| No key on the current layout types the character | “⌃⌥⌘Ö isn’t on the current keyboard layout.” |
| The key reads as a page or palette key (Kanban doesn't register it) | “⌃C uses the same key as Move selection down on this keyboard layout.” |
| Any other error | “macOS refused ⌃⌥⌘K (error -50).” with the status |

Kanban registers with `kEventHotKeyExclusive`. In a test on macOS 26.5.1, a second exclusive registration of a chord failed with `eventHotKeyExistsErr`, from another process or the same one. An exclusive registration succeeded after another process had registered the chord without that option. CarbonEvents.h says that the earlier registrant then stops getting the chord while Kanban holds it. Kanban therefore detects only apps that register exclusively. macOS shortcuts set in System Settings aren't detected either, and `KeyChord.reservedBySystem` lists only some of them.

Kanban tries a refused chord again at these times:

- when any binding changes, including **Replace**, **Clear**, and **Reset All**
- when Kanban becomes active
- when the Shortcuts pane opens in Settings, so the rows show the current result
- when the keyboard layout changes, which registers every binding again

Nothing polls. If the other app releases the chord while Kanban stays in the background, the hotkey starts working the next time Kanban becomes active.

**Recording.** While a row records, Kanban unregisters its own hotkeys and registers them again when the recording ends. Otherwise ⌃⌥⌘K would bring the board forward and end the recording, instead of reading “⌃⌥⌘K is used by Show board.” The suspension is separate from the registered set, so nothing in the retry list above registers a hotkey during a recording. A layout change in that time waits for the recording to end, when registration reads the layout that is selected then. A capture ends the recording before VoiceOver hears the result, so the announcement can say whether macOS took the chord. Hotkeys of other apps still take their chords before Settings sees them.

**Kanban and Kanban Dev.** Separate defaults domains keep their bindings apart, but both default to ⌃⌥⌘K. The second build to register it gets “used by another app”. After the first build quits, the second takes the chord the next time it becomes active. In a live check, a scratch process held ⌃⌥⌘K exclusively while Kanban Dev launched. Kanban Dev didn't get the chord, and it took the chord after the process quit and Kanban Dev became active again.

**Shortcuts sheet.** The sheet lists the app's window commands, so it also lists the bound global actions, under Anywhere on your Mac (§4.9). It shows the effective binding even when macOS refused it. Settings shows the reason.

**Tests.** `GlobalHotKeys` keeps the registration state and talks to macOS through `HotKeyRegistrar`, so Swift tests drive refusals and retries with a fake. One test uses the Carbon registrar. It registers ⌃⌥⇧⌘J, checks that a second exclusive registration fails, and sends itself a `kEventHotKeyPressed` event. It runs only where a probe registration of that chord succeeds, and it shows as skipped elsewhere. A sandboxed session refused every hotkey with `eventInternalErr` (-9868), and another app may hold the chord. The probe calls Carbon directly, so a fault in the registrar still fails the test. CI's `mac` job runs it through `make -C swift test` on the macOS runner, and the log says whether it ran or was skipped. Layout tests read layouts that ship with macOS, such as Brazilian ABNT2, ABC – AZERTY, and Dvorak – QWERTY ⌘, by ID without selecting them, and skip where the session can't read input sources. No test presses a real key, because posting key events needs Accessibility permission.

### 4.12 Catch Up (M4)

**Catch Up** (⌥⌘6) names every task and unassigned session that changed since you last looked at it. [DESIGN §9.0](DESIGN.md#90-what-the-desktop-app-must-show-required), item 7, has the rules for what counts, how rows are grouped, and when something becomes seen. This section has the page.

It sits below Done in the sidebar as ⌥⌘6. The six page keys are ⌥⌘1 to ⌥⌘6. The number of its rows is in `inkTertiary` when it is not zero. Its glyph is `clock.arrow.circlepath` in `inkNav`, because color stands for status only. The page has the layout of the status lists (§4.6) with the toolbar subtitle “Since you last looked”. The subtitle is short because **Mark All as Seen** also has to fit in the toolbar at the minimum window width.

| Group | Glyph | Rows |
| --- | --- | --- |
| Needs you | Needs you | Tasks and sessions that wait for you, blocked tasks, tasks whose snooze ended, tasks with a failed check, a request for changes, or a conflict on a pull request, and tasks with a shared worktree, a branch change, or an agent marking them done with uncommitted files while that warning holds |
| Finished | Done | Tasks that are done, tasks and sessions whose last turn ended, tasks with a pull request that was merged or closed, and a task an agent marked done with uncommitted files once that warning is over |
| Still working | Working | Tasks and sessions with a turn in progress |
| Other changes | None | The rest, such as an open task with a new note, a turn that was stopped, an approval, every check passed, anything about a snoozed task that would be in Needs you, or a row whose only news is an overlap of two turns that is over |

Empty groups are hidden. In each group, tasks come before sessions, and the newest change comes first.

**Rows.** A row has the status glyph, the ID, the title in 13 medium, and the age of the newest change. A session without a task shows its agent's avatar in place of the ID. Below the title are the newest three lines in 12.5 pt `inkSecondary`, newest first, one for each session and one for each change of the task. Then comes “N more changes” when there are more. A fourth change is shown itself, because “1 more change” would take the same room. A finished task ends with “Next: …”, by the rule of the other lists (§4.6). A next step that core took from the newest note is left out, because the note is a change of its own. The title and each line stay on one line and are cut off with an ellipsis. The row is as tall as its lines, with 10 pt above and below.

| What happened | Line |
| --- | --- |
| A session waits for you | “Claude is waiting: Install browsers”, or “Claude is waiting for your input” without a reason |
| A turn ended | “Claude finished its turn” |
| A turn failed, was interrupted, or was cut off | “Claude stopped before its turn ended” |
| A session works | “Claude started working” |
| A note | “Claude noted: …” |
| Blocked, unblocked | “Claude blocked it: …”, “Claude unblocked it” |
| Done, reopened, created | “Claude marked it done”, “Claude reopened it”, “Claude created the task” |
| A snooze ended | “Snooze ended” |
| Checks of a pull request failed (M6) | “#482: 2 checks failed: build / unit-tests, e2e / login”, or “#471: 1 check failed: e2e / migrate” |
| A reviewer asked for changes | “Lee Park asked for changes on #482” |
| A conflict appeared, and the next read still has it | “#482: conflicts with main” |
| A pull request was merged or closed | “#476 was merged”, “#476 was closed” |
| A reviewer approved | “Sam Ortiz approved #485” |
| Every check passed | “#485: every check passed” |
| Another session started in the task's worktree (M7) | “Codex on KAN-36 started working in the same worktree, ~/src/acme/web” on the row of the task that was there, “Codex started working where KAN-35’s Claude is working, ~/src/acme/web” on the row of the one that came |
| The branch of a session's folder changed (M7) | “The branch in ~/src/acme/web-2 changed from fix/AUTH-123-redirect to main during Claude’s turn” |
| An agent marked the task done with uncommitted changes (M7) | “Claude marked it done with 3 uncommitted files in ~/src/acme/api” |
| Two sessions shared a worktree and no longer do (M7) | “Claude and Codex worked in ~/src/acme/ui at the same time, 13:05–13:12” |

A change of a task without an agent drops the name: “Noted: …”, “Blocked: …”, “Marked done”.

**Pull requests (M6).** A pull request's lines join its task's row, newest first with the others, so the three lines are shared. This is how the page reads “under the agent lines”: in the same row and in the same order of time, not below them. A pull request alone brings its task to the page, and the row takes the most urgent group of its lines. The line that puts a row in Needs you or Finished always shows, in place of the third when it is older, so a row never sits in a group for a reason hidden in “+N”. The failed checks named are those that failed since you last looked. [DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) has the rules: a failure is listed once, a first read lists only what needs you or is merged or closed, a conflict waits for a second read, a merge the server dates before you last looked is no news, one added by hand counts from when you added it, and a hidden pull request never shows. Pull requests send no notification and add nothing to the sidebar's Needs you or the menu bar, but the sidebar's count of Catch Up includes their rows.

**Reading the page.** Clicking a row opens the task, or the session's page (§9.2), and the row leaves the list. The row below then has the selection, so Return, Esc, and Return again walk through the page. J and K in the detail still walk the board column, as from any list (§4.9). A footnote reads “A row leaves once you open its task or session. What you change yourself is not listed.”

**Mark All as Seen** is a secondary button in the toolbar and an action in the command palette (§4.7). It covers exactly the rows that were on screen at the click. A change that arrives later stays. It does not ask first and has no undo. With no rows it is disabled.

**Several rows** ([#208](https://github.com/benny123tw/kanban/issues/208)). Catch Up selects rows by the rules of the sidebar's session lists (§3.6): ⌘-click, ⇧-click, Esc, ⌫, and the row menus. Its keyboard cursor, the row with the ring, is the row of the last click, ⌘-click, or key, and ⇧J and ⇧K, or ⇧↓ and ⇧↑, move it as J and K do and select the rows from the anchor to it. J, K, and the other cursor keys select one row again. Every selected row has the `rowMultiSelected` fill while two or more are selected. One selected row shows only the ring, as before.

| Rows | Menu |
| --- | --- |
| One session | **Open**, **Mark as Seen**, a separator, **Assign to Task** with the open tasks as a submenu, a separator, **Dismiss Session** |
| One task | **Open**, **Mark as Seen** |
| Several sessions | **Mark N as Seen**, a separator, **Dismiss N Sessions** |
| Tasks, or tasks and sessions | **Mark N as Seen** |

- **Mark as Seen** writes the marks of the rows it acts on, as **Mark All as Seen** does for every row: no confirmation and no undo. The rows leave the list.
- **Dismiss** acts as it does in the sidebar, and the sessions leave Catch Up with Unassigned. One **Undo** returns them to both. A session of a task can't be dismissed, and Catch Up lists a session only while it has no task, so any task in the selection takes **Dismiss** out of the menu, and ⌫ does nothing.
- The selection builds on the cursor (§4.9). History saves the whole selection with the page, so Back returns with the rows that were selected. Rows that leave the list leave the selection. When the cursor's row leaves, the cursor moves to the nearest selected row still on the page, the next one first. When every selected row has left, the row drawn at the cursor's place takes the selection, as with one row.
- A notice for what Catch Up did shows at the bottom of the page, centered, as a small bar: the same text, **Undo**, and close button as the sidebar's, on an opaque `card` fill with a `cardBorderStrong` hairline and a soft shadow. The bar is a bottom safe-area inset of the page, not an overlay, so the rows scroll under it but the list ends above it, and its last row and footnote stay reachable. It stays there while Catch Up is on screen, and shows in the sidebar instead once you leave the page, or when a failed read replaces the page with **Try again**. A notice for an action taken elsewhere stays in the sidebar. The notice belongs next to the rows it is about, and the sidebar's notice sits below its lists, far from the Catch Up rows that were just dismissed. There is still one notice at a time, so a new action anywhere replaces it. The bar is not glass, because the palette is the window's only glass layer (§1), as for Keyboard Shortcuts.

Choices left out:

- No **Dismiss All** per group. A ⇧-click from the group's first row to its last selects the group, and the menu then dismisses it, so a group button would only repeat that.
- The other list pages, Needs you, Working, Waiting for next, and Done, keep one selected row. Their rows are tasks, and the row menu on Catch Up offers a task only **Open** and **Mark as Seen**. Elsewhere only **Open** would apply, and it opens one row. ⇧J and ⇧K there move the cursor, as in a table that selects one row.
- **Assign to Task** takes one session (§3.6).
- No toolbar buttons for the selection. The menu and ⌫ act on it where the rows are, and the toolbar keeps the room that **Mark All as Seen** needs at the minimum window width.

With no rows, the page reads “You’re all caught up.” When `seen.json` cannot be read, it reads “Kanban can’t tell what is new. It could not read seen.json in its data directory, or a newer version of Kanban wrote it.” A mark that could not be saved shows its error above the rows in `blockedText`, and the rows stay.

### 4.13 Projects (M4)

The board can show all projects, one project, or one repository ([#230](https://github.com/benny123tw/kanban/issues/230)). [DESIGN §5.7](DESIGN.md#57-projects-and-the-boards-scope--m4-projectsrs) has the projects and the rule for what each choice shows. The layout follows the M4 mockups, approved on 2026-12-19.

**Sidebar.** A **Projects** section sits below Catch Up. Its header has “Projects” in the style of the Unassigned header and a ghost `+` that opens the New project sheet. Below it come **All projects**, the first three favorites, in the order of `projects.json`, and **More**. More lists the other favorites, so the Unassigned and Dismissed lists keep room for their headers at the smallest window. The rows show names only ([#254](https://github.com/benny123tw/kanban/issues/254)). They have no star, because every favorite would have one, and no count, because the counts of the status rows above say what waits on Benny while a project's count says nothing to act on. The board's subtitle gives the choice's open tasks, and the More menu keeps a count on each item. Each row keeps an empty 10 pt glyph slot, so the titles line up with those of the rows above, and VoiceOver reads the name alone. The `+`, a row's `⋯`, and the key badges end 8 pt from the row's trailing edge, where the status rows' counts end. The row of the board's choice has the `rowSelected` fill while a page other than Needs you is on screen. A project's row also stands for one of its repositories. A choice without a row of its own, such as a project that is not a favorite or a repository in no project, fills More. More opens a menu:

- **Projects**: every project, in the order of `projects.json`, a star on the favorites, with its count as the item's badge.
- **Not in a project**: every repository in no project, with its count, then **New Project From** with those repositories as a submenu. Choosing one opens the New project sheet with the repository's name and the repository in its list.
- **Edit Projects…** opens Settings at Projects.

**The project sheet** ([#241](https://github.com/benny123tw/kanban/issues/241)) is one sheet for “New project” and “Edit project”, 520 pt wide, in the New Task sheet's style. The sidebar's `+`, **New Project From**, the row menu's **Edit Project…**, and Settings open it. It has a **Name** field and a **Repositories** list in a `field` box with a `cardBorder` hairline. An empty list reads “Add the repositories this project groups.” with **Add Repository** in the box. Each row is 42 pt tall and has a folder symbol, the name, the folder in monospace with the home folder as `~`, and a ghost × labelled “Remove <name>”. The list is as tall as its rows, up to five and a half of them. A longer list scrolls, the half row shows that it goes on, and a repository that was just added scrolls into view. So the sheet fits the smallest window, 600 pt tall, with an error of several lines too. A repository that another project has reads “Moves from Tools” in `needsYou` before its ×, because Create or Save takes it out of that project (DESIGN §5.7). **Add Repository** sits below a list that has rows and opens a menu. An **In this project** section has the project's repositories that × took off the list, because they stay in the project until Save. A **Not in a project** section has each repository in no project that the list does not hold. Each item has its folder as a badge. A separator and **Choose Folder…** follow. Choose Folder… opens a folder panel on the sheet with the prompt **Add**. Any folder in Git adds its repository, also one in another project, which then shows its “Moves from” note. A folder outside Git shows “~/Downloads is not in a Git repository.” in `blockedText` below the list, and nothing changes. A New project sheet from the sidebar with an empty list says “You can add repositories later from the project's menu in the sidebar.” **Cancel** closes the sheet and writes nothing. **Create**, or **Save** when editing, is off until the name has text, and Return in the name field does the same. While Create or Save writes, the whole sheet is off, Cancel too, because the write finishes anyway and the sheet has to show how it went. The name field has the keyboard when the sheet opens, after Choose Folder…, and after a Create or Save that was refused.

Core writes one change at a time. **Create** creates the project, stars it when it came from the sidebar, adds the repositories in no project, and then moves the ones that another project has. A project made from the sidebar has a row there, and the board shows it at once. Settings shows the star instead, so a project made there gets none. When a later write fails, the app puts each repository that it moved back in its old project and deletes the new project, so the name stays free, and the sheet shows core's error. The moves come last, so most failures have nothing to put back. A repository that cannot go back is in no project, and the error adds “web could not be put back in Tools.” **Save** compares the sheet with the project as it was when the sheet opened, plus everything that Save has written since. It writes the name when it differs, then adds, then removals. A name or a repository that only someone else changed meanwhile, such as one that `kan project add-repo` added, stays. Every row in the sheet ends up in the project: a repository that someone took out meanwhile is added again, and one that moved to Tools shows “Moves from Tools” and moves back. Save stops at the first write that fails, shows core's error, and keeps the sheet open with what it shows. What was written before the failure stays written. A second Save writes the rest, and takes back an earlier write that the sheet no longer shows. Every step is safe to repeat, because a rename to the same name, adding a repository the project has, and removing one it lacks all write nothing. A Save that changes nothing writes nothing and closes.

**Row menu.** A favorite's row in the sidebar shows a ghost `···` in place of its count, and of its badge while ⌘ is held, while the pointer is over it or the button has the keyboard. The `···` button and a right-click on the row open the same menu, so VoiceOver reaches it with VO-⇧-M too. The button is labelled “<name> menu”.

- **Edit Project…** opens the Edit project sheet.
- **Add Repository** has the Add Repository menu's items as a submenu and adds the repository at once. A repository in another project moves, as `kan project add-repo` does. A folder outside Git, or a write that fails, says why in the sidebar's notice, as “Acme web was not updated: ~/Downloads is not in a Git repository.”
- **Reveal in Finder** selects the repository's folder in Finder. With two or more repositories it has a submenu with each name and its folder as the badge. It is off for a project with none.
- **Remove from Sidebar** takes the star away. The project stays in More and in Settings.
- **Delete Project…** asks as Settings does and deletes the project. Its tasks and repositories stay.

**All projects** and **More** have no row menu, and neither do the projects that More lists, because their menu already has **Edit Projects…**.

**What the choice changes.** Board, Working, Waiting for next, Done with its archive, Catch Up, Unassigned, and Dismissed show only the tasks and sessions of the choice, and so do their sidebar counts, the toolbar subtitle, the list cursor, **Mark All as Seen**, **Dismiss Ended Sessions**, and **Archive All Done…**, which archives only the done tasks the page lists. Needs you, its count, notifications, the menu bar number, and the popover show every project. Choosing a project while Needs you is on screen shows the board. On another page the page stays, with nothing selected and any detail closed. Opening a task from Needs you does not change the choice. J and K in a task from another project walk that task's column of the whole board. A session opened from the popover can be from another project too. J and K then walk every project's Unassigned or Dismissed list, and dismissing it shows the session below it in that list. Either way the detail keeps walking the whole board's list until it closes, also once a step lands on a task or session of the chosen project, so the step back returns. The choice is not a page, so Back and Forward don't change it.

An empty board under a choice reads “No tasks in Acme web yet” with a line on what shows there and **New Task**, without the first-run hints.

**Toolbar.** The board's title is the project's name, the name of a repository in no project, or “All projects”. A project with more than one repository gets a compact secondary menu button after the title. It reads “All repositories”, or the repository the board shows, and lists **All repositories**, a separator, and each repository with its count. The checked item is the one the board shows. A repository of a project keeps the project's title. The subtitle is “N repositories · N open tasks” for a project, “Repository, not in a project · N open tasks” for a repository in no project, and “N open tasks” for all projects. While a choice is made, Needs you reads “All projects · board shows Acme web”, and the other list pages put the choice's name before their subtitle, as in “Acme web · Your move”.

**Cards** name the repository of their newest session that ran in one, in `inkSecondary` before the branch, while the board shows all projects or a project with more than one repository and no repository is chosen. A card too narrow for its whole footer leaves out the session count, then the repository, before the branch truncates, because the branch tells the cards apart.

**Needs you** rows carry a tag before the time: the names of the task's projects, or else the names of the repositories its sessions ran in. A task with neither has no tag. The tag is 11.5 pt `inkSecondary` on a 6% neutral fill with 5 pt corners. Its text truncates past 140 pt, so a long tag leaves the row its text. While a choice is made, the Needs input header reads “Every project, whatever the board shows” on its right. The board's own attention band follows the choice, because it is part of the board.

**New Task** creates the task in the project the board shows, or in the project of the repository it shows. A repository in no project, and All projects, create it in none. The sheet's title says where: “New task in Acme web”. A project deleted meanwhile fails with “That project no longer exists.” This applies to New Task from the popover too, because there is one New Task sheet. The window shows one sheet at a time, so New Task does nothing while the project sheet is open, or while the folder panel of a row menu's **Choose Folder…** is on the window. Closing either sheet gives the keyboard back to an edit that was open under it.

**Remembered choice.** The choice is kept per data folder in the app's defaults, under `boardScopes`, as `project:<id>` or `repository:<repo_id>`. A launch shows it again once a snapshot has it. Until then, and while a snapshot lacks it, the board shows all projects and the choice stays. A snapshot that lists at least one project read `projects.json`, so when such a snapshot lacks the chosen project or repository, the choice is gone and the board goes back to all projects for good. A snapshot with no projects can't tell an unreadable file from an empty one, so it keeps the choice: a project that disappears for a moment, while an editor rewrites the file, comes back chosen. Deleting the chosen project in Settings forgets the choice at once.

**Settings › Projects.** The pane is a grouped `Form` like the others, with **New Project** in the toolbar. Each project is a section. Its first row has the star as a button, which puts the project in the sidebar or takes it out, the name in semibold, “N repositories”, and a `···` menu with **Edit Project…** and **Delete…**. Its repository rows show the name, the folder in monospace with the home folder as `~`, and a **Remove** link. **Add Repository…** lists the repositories in no project, and shows only while there are any. A last section, **Not in a project**, lists those repositories with **Add to Project…**, a menu of the projects. Its footer reads “Repositories appear here once a session has run in them. Edit Project… also adds one from any folder in Git. A repository belongs to one project at most. The star puts a project in the sidebar; ··· edits or deletes it. Deleting a project keeps its tasks and repositories.” **Delete…** asks first, “Delete “Acme web”?”, and says “Its tasks and repositories stay.” **New Project** and **Edit Project…** open the project sheet. An error from core shows at the top of the pane. Search finds **New Project**, each project by its name and its repositories' names and folders, and each repository in no project by its name and folder.

**⌘K.** For a query, **Show on the board** lists the projects and repositories that match, and **Branches** every branch a task was bound to or one of its sessions recorded, old ones included. A project also matches its repositories' names. A folder matches only a query with a slash, such as `acme/api` or `~/src`, because the folders share their first components: a repository matches its own folder, and a project its repositories' folders. A folder matches both as it shows, with the home folder as `~`, and as an absolute path, so a pasted path finds it. A project row reads “Project”, a repository “Repository in Acme web” or “Repository, not in a project”. When the match was not the title, the row names it: “Project · has api”, “Repository in Acme web · ~/src/acme/api”. A branch row has the branch in monospace and the task's ID and title, and names the repository when that matched. Choosing a project or repository shows it on the board, as a click in the sidebar does. Choosing a branch opens its task. While a choice is made, **All projects** is a result too. An empty query lists none of them, so the palette opens as before. Return runs the best match, and a task when one ties for it (§4.7). **Add to Favorites** and **Remove from Favorites** that fail say why in the sidebar's notice, as the palette's other task changes do.

**Keys.** ⌘1 to ⌘9 choose the favorites in the sidebar's order, and ⌘0 chooses **All projects**. The six page keys moved to ⌥⌘1 to ⌥⌘6 to make room. Each number is its own keymap action, `app.showFavorite1` to `app.showFavorite9` and `app.showAllProjects`, so each can be rebound like the other `app` keys (§4.11). macOS and the menu bar use no ⌘ or ⌥⌘ digit (§4.11, refusals). The keys live in the Go menu after Back and Forward. A favorite's item takes the project's name, and a slot with no favorite is a disabled “Favorite Project N”. Because the menu holds them, ⌘4 to ⌘9 reach favorites that only **More** lists, and a key in Settings or the popover brings the board forward first. A key chooses as a click on the row does: from **Needs you** it shows the board, and the choice is remembered. It also closes the palette and Keyboard Shortcuts, as a page key does, also when the board was already on screen. The menu items are off while a sheet is open or the setup guide shows.

⌃Tab and ⌃⇧Tab step the board's choice through **All projects** and then the favorites in the sidebar's order, and wrap. A repository of a favorite counts as its project. From any other choice, a project that isn't a favorite or a repository outside the favorites, ⌃Tab goes to the first favorite and ⌃⇧Tab to the last. They work on the board, the lists, and in a task or session, and choose as a click on the row does, so in a detail they close it. They do nothing while a sheet, the palette, or Keyboard Shortcuts covers the page, and a text view that holds the keyboard keeps its own ⌃Tab. Holding the key doesn't repeat. SwiftUI's focus handling takes ⌃Tab before the board root's key handlers see it, so the board window's key monitor (`PageNavigationReader`) handles both. They are the page actions `board.nextProject` and `board.previousProject`, and since only the monitor sees a Tab chord, only these two can be bound to ⌃Tab or ⌃⇧Tab. Keyboard Shortcuts lists them under Anywhere in the window, next to the other project keys, because a row in Board and lists or Task or session would make the sheet taller than the smallest window.

### 4.14 Settings › Issues & Pull Requests (M5)

The pane connects at most one Jira and one Gitea server ([#246](https://github.com/benny123tw/kanban/issues/246)), and GitHub (M6). The layout follows the M5 mockups. [DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) has the servers, the tokens, and the FFI.

**Pane.** A grouped `Form` with a **Jira**, a **Gitea**, and a **GitHub** section. Without a board the pane is left out, because there is no data folder to keep a server in. M6 renamed it from **Issues** in the sidebar, the title, the Settings search, and the texts that send you there, because its Gitea token reads pull requests too (§4.17). Step 4 of M6 added the GitHub row, for github.com.

| Row | Text | Line below | Buttons |
| --- | --- | --- | --- |
| Not connected | Not connected | “Show issues from your Gitea server on their tasks”, and for GitHub “Show pull requests and checks from github.com” | **Connect…** |
| No result yet | The host, with the port when it isn't the default one | “Checking…” | **Change Token…**, **Disconnect…** |
| Connected | The host | “Connected · checked 2m ago”, or “Connected without encryption · checked 2m ago” when others on the network could read the token. With a trusted certificate: “Connected · certificate trusted in Kanban only · checked 2m ago” | The same |
| The check failed | The host | The reason in `needsYou`, then “Checked 2m ago” | The same |
| The certificate changed | The host | “The certificate changed, so Kanban sent nothing” in `blockedText` | **Review Certificate…**, **Disconnect…** |
| macOS refuses a certificate that can be trusted, on a connection that trusts none | The host | The reason in `needsYou`, then “Checked 2m ago” | **Review Certificate…**, **Disconnect…** |

- The whole address is the tooltip of the host. The lines take the full width below the host and the buttons, because a reason can be a long sentence. When the host doesn't fit beside the buttons, such as at the smallest window, the buttons go below the lines.
- **Trusted certificate**, only for a connection that trusts one and whose certificate didn't change, reads “Valid until 1 Mar 2029 · SHA-256 3F A2 91 … 2A 9C”, with the whole SHA-256 in the tooltip and for VoiceOver, and has **Stop Trusting…** ([DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) has the rules).
- **The GitHub row** follows the Gitea row in every state. Its host is always `github.com`, and Kanban never offers to trust a certificate for it, so it has no **Review Certificate…**. It has no **Linked tasks**, because GitHub brings no issues.
- **Linked tasks**, only for a connected server, counts the tasks with an issue of that system that are not archived. Until the board was read, and while it can't be read, the row is not there, and the search has no result for it.
- **A Gitea token that can't read pull requests.** When the first request of the last round of pull requests got 403, `BoardSnapshot.pull_problems` has `no_permission` for Gitea, and a row below the Gitea server has a triangle in `needsYou`, “This token can’t read pull requests”, and “Give a new token repository: Read as well as issue: Read” below. The issues keep working with that token. **Change Token…** is the way out. A new token is a new connection with a new server ID, which no round has tried yet, so the row goes at once. It comes back after the next round only if the new token can't read pull requests either.
- **A GitHub token that can't read some pull requests or their checks.** When GitHub's last round ended with `no_permission`, from a 403, or a 404 for a repository of a task ([DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs)), a row below the GitHub server has the triangle, “This token can’t read some pull requests or their checks”, and “Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it” below. Each host has its own row, so a Gitea warning never shows below GitHub.
- **Tasks** has the switch **Suggest a link from the branch name**, with “Looks up keys such as AUTH-123 on the server” below. It is on until you turn it off, and the app stores it under `suggestsIssues` in its own defaults domain. It is there without a server too. The Settings search finds it by “branch” and “suggestions”.
- **Tasks** also has **Show pull requests from the task’s branches**, with “Finds them by branch and repository, without asking” below. It is on until you turn it off. It is in `issue-servers.json` and not in the app's defaults, because `kan` follows it too ([DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs)). Off, the pull requests added by hand still show. When the change can't be saved, the switch goes back, and “Not changed.” with the reason shows below it in `blockedText`. The search finds it by “pull requests”, “PR”, and “branch”, and the Gitea and GitHub rows by “pull requests”.
- The footer reads “Kanban only reads. It never comments, approves, merges or runs checks again. While the app is open it checks issues and pull requests every 5 minutes, when you return to it, and on Refresh. For suggestions it also asks the server about the issue keys in branch names, each at most once an hour. Disconnecting deletes the token and the trusted certificate, and keeps the links and pull requests with their last known values.”
- When `issue-servers.json` can't be read, the pane shows only the error, **Tasks**, and the footer. **Connect…** could not save anything then. The same goes for a data folder that is gone.

**When it checks.** Each time the pane comes on screen, and each time the app becomes active while it is there. A check asks each connected server whether it still takes the token. One server is asked once at a time, and the old result stays until the new one comes. A result belongs to the ID of its connection, which is new each time, so an answer that comes after **Disconnect** or a new connection never shows. **Connect** has just asked the server, so it counts as a check.

**Disconnect…** asks first, “Disconnect Gitea?”, and says “Kanban deletes the token for git.acme.test from your macOS keychain. The links and their last known values stay.” For GitHub the second sentence is “The pull requests stay with their last known values.” Both buttons are off until it is done. When it fails, the server stays and “Not disconnected.” with the reason shows below its row in `blockedText`, until the pane opens again. The token can be deleted already, because it goes first, so the app drops the last result and checks the server again. A check on the way at that moment runs once more, because it may have read the token before.

**Stop Trusting…** asks first, “Stop trusting the certificate of jira.acme.test?”, and says “Kanban then accepts only certificates that your Mac trusts, so it can’t reach jira.acme.test until you trust this certificate again. The token and the links stay.” The connection keeps its ID, and the pane checks it again at once. When the change can't be saved, “Still trusted.” with the reason shows below the row in `blockedText`, until the pane opens again. 💡 The check that follows offers the certificate again under **Review Certificate…**, which trusts it with the token that the connection has.

**Review Certificate…** opens a sheet in the style of the Connect sheet. For a connection that trusts no certificate it is titled “Trust the certificate of jira.acme.test”, says the reason of the last check, shows the certificate, and says “Compare the SHA-256 with the one your browser shows for this address, or ask whoever runs the server. If you trust it, Kanban accepts this one certificate from jira.acme.test with the token that it has. Your Mac and other apps stay as they are. If the server gets another certificate, Kanban stops and asks you again.” **Trust Certificate** asks the server with the token and the certificate, and saves a new connection when that works.

For a changed certificate it is titled “The certificate of jira.acme.test changed”. It says “Kanban trusted one certificate of this server, and the server now shows another one. Kanban sent it nothing. A server gets a new certificate when the old one is renewed, but so does anyone who poses as it.” Then **Trusted until now** with the dates and the old SHA-256 struck through, **Shown now** with the new certificate, and “Compare it with what your browser shows, or ask whoever runs the server.” **Trust New Certificate** asks the server with the token and the new certificate, and saves a new connection when that works. When the server shows yet another certificate, the sheet shows that one with the reason. **Cancel** and Esc save nothing. Return does nothing in either sheet, and the trust button is off for a second after a certificate appears or changes (DESIGN §5.8). The connection has to be the one reviewed still: otherwise the sheet says “The connection to Jira changed while you reviewed the certificate.”

**Connect sheet.** One view for all three, 520 pt wide in the style of the project sheet, titled “Connect to Jira”, “Connect to Gitea”, or “Connect to GitHub”. **Change Token…** opens the same sheet with the address filled in, the token empty, and the keyboard in the token field. The saved token never comes back to the app.

- **Server address**, then **Personal access token** (Jira) or **Access token** (Gitea) in a secure field. GitHub's sheet has only **Personal access token**, because its address is always `https://github.com`, and the token field has the keyboard.
- Below an `http` address: “This address isn’t encrypted. Anyone on the network could read the token.” in `needsYou`. It still connects. An address of this Mac, such as `http://localhost:3000`, has no warning ([DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) lists them).
- The help says where to create a token. **Open that page** opens it in the browser, once the address is one. For Gitea that is `/user/settings/applications`. For GitHub it is `https://github.com/settings/tokens/new?description=Kanban&scopes=repo`, a classic token with the `repo` scope, and the help says “Create a classic token with the repo scope, or with no scope for public repositories only. GitHub doesn’t let a fine-grained token read checks.” For Jira it is `/secure/ViewProfile.jspa` with the tab of the personal access tokens. ⚠️ Atlassian documents the way there through the profile menu but not this address, and no real server has shown it yet.
- The last text says what the token can do and who can read it: “A Jira token has all of your own permissions. Kanban only sends requests that read.”, for GitHub “A token with the repo scope can also change your repositories. Kanban only sends requests that read.”, and for all “The token is kept in your macOS keychain, where other programs you run, agents included, could also read it.”
- **Connect** needs a text in every field shown. It shows “Connecting to git.acme.test…” with a spinner. A failure stays in the sheet, below the token field in `blockedText`, and the field to change gets the keyboard: the address when it leads to no Jira or Gitea server, and the token when the server refuses it. When neither is wrong, such as when the server didn't answer, the keyboard goes back to where it was, so Return tries again. The token stays for another try.
- VoiceOver reads each failure aloud, also that of **Disconnect**, with a high priority because the keyboard moves to a field at the same time.
- A server that didn't answer: “git.acme.test didn’t answer. If it’s on your local network, turn on Kanban in System Settings › Privacy & Security › Local Network, then try again.” macOS asks for that permission at the first connection and can refuse this one before the user has answered. An address of this Mac needs no permission, so its text is only the first sentence. ⚠️ **Not run:** no one has seen the dialog or a refusal in the app yet.
- A text that is no address: “… isn’t the address of a server. Use one such as https://gitea.example.com, without a user name or a query.”, with `jira` in the Jira sheet.
- Return in a field goes to the field that is still empty, or connects. Esc cancels. While a certificate is on offer, Return does nothing.
- **A certificate that macOS refuses** and that names the host shows below the reason, such as “Your Mac doesn’t trust the certificate of jira.acme.test: it is valid for longer than macOS allows. Kanban sent it nothing.”, in a box: **Issued to** with at most three names and then “and 2 more”, **Issued by**, **Valid** (“1 Mar 2024 to 1 Mar 2029”), and **SHA-256** in pairs of uppercase hex, as browsers show it. VoiceOver reads each line as a label and a value, and the SHA-256 can be selected. Below it, in place of the help for the token: “Compare the SHA-256 with the one your browser shows for this address, or ask whoever runs the server. If you trust it, Kanban accepts this one certificate from jira.acme.test. Your Mac and other apps stay as they are. If the server gets another certificate, Kanban stops and asks you again.” **Connect** becomes **Trust and Connect**, which saves the certificate only when the server then takes the token. It is off for a second after a certificate appears or changes, and only a click on it trusts. A certificate for another host shows no box, and the reason names its hosts: “…: it was issued for other.test, not jira.acme.test. Kanban sent it nothing.” A new address hides the box, because the certificate was that of the other one. **Change Token…** keeps the trusted certificate while the address stays.

💡 **Cancel during a check saves nothing.** The request can't be stopped, so checking and saving are two calls. The check returns a server that is not saved. The sheet saves it only while it is open, and both the cancel and that decision happen on the main actor. A closed sheet drops the checked server, and its token with it. While the token is being saved, a moment later, **Cancel** is off, as it is while the project sheet writes. That write counts as one that quitting waits for (§6).

💡 **The token stays in the sheet.** Only the sheet's model holds it. The sheet clears it on **Cancel**, after connecting, and when it goes away. AppKit records typing in a secure field for Undo like any other typing, so the sheet turns that off for the field's editor.

### 4.15 Linked issues (M5)

A task can be linked to one Jira or Gitea issue ([#246](https://github.com/benny123tw/kanban/issues/246)). The app shows the last values that Kanban read, and never changes the issue. The layout follows the M5 mockups. [DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) has the rules for the requests and when they run.

**On a card**, one more line shows the issue, below the warning when present, else the blocked reason, and above the branch. A task without an issue has no such line.

- The system's icon (`ticket` for Jira, `smallcircle.filled.circle` for Gitea) and the key, in `inkNav`. A click opens the issue in the browser and does not open the task. The rest of the line belongs to the card. The key gets an underline and `ink` under the pointer.
- The issue's status in the server's own words, as a tag that is always gray. The colors belong to the status of tasks, and Jira lets each team name its own.
- When both don't fit, the status gets shorter first, until the key has 60% of the width. The key loses its middle, because its end has the number.
- The key's tooltip has the title and the assignee, or “No assignee”. The tag's tooltip has the whole status.
- A triangle at the right end marks values that could not be refreshed. Its tooltip says how old they are and why, for example “Last read 3h ago. jira.acme.test didn’t answer.”
- An issue that the server can't find reads “Not found”, without a triangle, because that is a fresh answer.
- 💡 **Without a connected server the line has no triangle.** Nothing tried to read the issue, so nothing failed, and a triangle on every card would not go away for a user who disconnected on purpose. The key's tooltip has the age and “Kanban isn’t connected to Jira.”
- Rows in the lists, Catch Up, and the popover don't show the issue.

**When the branch names an issue**, an open task without a link has a suggestion, once the server has confirmed that the issue exists ([DESIGN §5.8](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) has the rules). A task has a link or a suggestion, never both.

- **The card** has “Link acme/web#52?” with the system's icon in a dashed outline, where the issue's line would be. It is part of the card, so a click opens the task and links nothing. The tooltip has the issue's title and “The branch names this issue. Click to review.” VoiceOver reads “suggested Gitea issue acme/web#52” with the card.
- **The detail** has a band with the same outline between the title and the next step. It shows the key and the title, then “Named by the branch `52-new-tokens` · Open · Dana Reyes” with the issue's status and assignee. The texts wrap, so you can read all of what you link. **Not This One** and **Link** stand beside them, or below them when the text would get less than 260 pt.
- **Link** links the task with the values on show. **Not This One** is remembered for this task and this issue, and its tooltip says so. Nothing undoes it, but **Link Issue…** still links that issue by hand. The band goes away with either. The branch can name a second issue, which the band shows next.
- A part of a branch that begins with a number, such as `fix/404-page`, suggests that Gitea issue, here 404, when the repository has it. The number may mean something else, so the band shows the issue's title before you link it.
- Both buttons wait for the current detail and a closed editor, as **Mark done** does. When the change can't be saved, the band stays, and the reason shows below the title and VoiceOver reads it.
- ⌘K has both as actions (§4.7), so they need no pointer.
- 💡 **The card offers no Link button of its own.** The band has the title, the status, and the assignee, which tell you whether it is the right issue.

**In the detail**, the properties column starts with an **Issue** section and a hairline.

| State | What it shows |
| --- | --- |
| Not linked | “Not linked to an issue.” and **Link Issue…** |
| Linked | The key in `link` with an arrow, which opens the issue. Then the title, **In Jira** or **In Gitea** with the status, **Assignee**, and **Checked** with the age |
| Could not be refreshed | The same values with their own age, then the triangle and the reason: “jira.acme.test didn’t answer. These are the last known values.” |
| A problem that Settings can solve, such as a refused token, a certificate that macOS refuses, or a changed certificate | The reason, and **Open Settings…**, which opens Settings › Issues & Pull Requests. A changed certificate reads “The certificate of jira.acme.test changed, so Kanban sent it nothing.” |
| Not found | The status “Not found”, and “Deleted, or your token can’t see it.” |
| No connected server | “Kanban isn’t connected to Jira. These are the last known values.” in `inkTertiary`, and **Open Settings…** |
| Never read | The key, and **Checked** “Not yet” |

- A task with a suggestion is not linked, so the section says so and keeps **Link Issue…** for another issue.
- The section's `···` menu has **Open in Jira** or **Open in Gitea**, **Copy Link**, **Refresh Issue**, **Link Another Issue…**, and **Unlink**. **Refresh Issue** is off without a connected server and while it runs, when **Checked** reads “Checking…”. The link actions wait for the current detail and a closed editor, as **Mark done** does.
- 💡 **The card and the detail say only “jira.acme.test didn’t answer.”** The link sheet and Settings › Issues & Pull Requests also name the permission for the local network (§4.14). Kanban connected the server itself, so it had the permission then, and the longer text would be on every card of a server that is down.
- VoiceOver hears why **Refresh Issue** brought nothing new, and why a link could not be removed.
- When the data folder is gone, **Refresh Issue** says so, because the core reads such a folder as one without links.
- The activity timeline has “linked AUTH-123” and “unlinked AUTH-123”.
- 💡 **Unlink has no undo of its own.** No other action on a task has one: Reopen is the way back from Done, and **Link Issue…** is the way back from Unlink. The timeline keeps the key.

**The link sheet**, “Link KAN-36 to an issue”, is 520 pt wide in the style of the project sheet. It has one field, a box for the issue, **Cancel**, and **Link**. **Link** is on only while the box shows an issue, so you always see what you link.

- The text is read once it has stayed the same for 400 ms, and at once on Return. A key's form is checked first, so a text that names no issue, such as `45` or `KAN-7`, gets the core's error without a request.
- The box shows “The issue shows here before you link it.”, then “Reading the issue…”, and then the issue's key, status, title, and assignee, or the reason in `blockedText`. A reason that Settings can solve, such as a refused token or one that can't read the issue, has **Open Settings…**. A server that didn't answer gets the whole text of §4.14, with the permission for the local network.
- The keyboard stays in the field, so VoiceOver reads out the issue that was found, or the reason.
- 💡 **A late answer never replaces a newer one.** A request can't be stopped, so each change of the text drops the answer to the one before, and closing the sheet drops them all. Return links only the issue on show, and reads again after a failure.
- 💡 **An answer goes when the connected servers change**: a disconnect, another server, or a new token. The sheet reads the text again, so it never links an issue that it no longer shows, and a new token clears “Jira refused the token.”
- For a task that has an issue, the sheet adds “The link replaces AUTH-7.” When the box shows that same issue, the line says “KAN-36 is already linked to AUTH-7.” instead, VoiceOver hears it with the issue, and **Link** stays off, because the link would write nothing.
- Without a connected Jira or Gitea server the box says “Kanban isn’t connected to a Jira or Gitea server.” and has **Open Settings…**, also while GitHub is connected, which has no issues. The field gets the keyboard once a server is connected.

**In ⌘K** (§4.7), a query finds a task by its issue's key or title, from the saved copy. Typing sends no request.

### 4.16 Live revisions

The live worker sends a whole snapshot for each revision, also when only one session's last event moved, as each tool call of a running agent does. The model builds its projection again, and the snapshot's time becomes `nowMs`, which every page reads. Through 0.13.2 that drew the whole board again for each revision, so the views below skip what a revision does not change on screen.

- **Times are compared by their step.** Every text of a time in §3.7, short, spoken, or with “ago”, depends on the time and `nowMs` only through `RelativeTime.Step`: “now”, the seconds, minutes, hours, or days, or the date. Cards and attention rows compare their values without their update time, then that time's step, the step of a linked issue's last read, the steps of the card's pull request's last read and of its status's first sight (§4.17), and for a snoozed task the text of its snooze, which reads the local calendar. A card updated 3 seconds ago still reads “now” after the next revision, so the card is left as it was.
- **The settings that texts read are compared too.** Dates, snoozes, and the list of agents in a card's label also read the time zone, the calendar, and the locale with its 12- or 24-hour clock. Each pass of the board and of Needs you takes a `FormatKey`: the time zone, the locale, and one sample date formatted as a snooze is, about 3 µs. Cards, columns, and attention rows compare it, so after a change to one of those settings the next revision draws their texts again.
- **The columns are skipped as one view.** The columns share one `HStack`, and a change to any card lays out every card in every column again. So `ColumnsRow` holds the five columns and is skipped while no column shows anything new.
- **A skipped view keeps its closures.** SwiftUI keeps the earlier view when it compares equal, closures included, so the closures given to cards, columns, and attention rows call the model and capture nothing a revision changes.
- **The open detail is kept when a read changes only its time.** Each revision reads the open task or session again. When the new read differs only in its `nowMs`, and both reads are no later than the model's `nowMs`, the model keeps the detail it has: the page counts from the later of the two times, so it would show the same. Before, every revision drew the detail twice, once for the new `nowMs` and once for the read.

`applyLiveRevisionBenchmark` hosts the board window with 150 tasks, 40 sessions, and three projects, and feeds revisions where one working session's last event moves, with a task moving between columns every seventh revision. It reports the main thread's CPU time and retired instructions per revision. The instruction count does not grow with other work on a busy machine. With a debug build on an M2 Pro:

| Case | Through 0.13.2 | Now |
| --- | --- | --- |
| Board, one session's last event | 761 M, 69 ms | 86 M, 8.2 ms |
| Board, a task changes columns | 1,062 M, 100 ms | 533 M, 52 ms |
| Board of one project, one session's last event | 331 M, 31 ms | 88 M, 7.9 ms |
| Task detail, one session's last event | 176 M, 18 ms | 77 M, 6.8 ms |

Each cell is the median per revision: retired instructions, then CPU time. What remains is mostly the projection, about 30 M instructions for the whole board and 18 M more for a chosen project, built on the main actor. A chosen project still needs the whole board's projection, for the project list and for Needs you, which lists every project. The open detail's Activity rows are built again for each new `nowMs`, about 10 M instructions with 300 rows. A move still lays out every column.

The benchmark is skipped unless `KANBAN_BENCH` is set. After `make build-tests`, run `KANBAN_BENCH=1 KANBAN_RUST_PROFILE=debug swift test --skip-build --scratch-path .build/debug-swiftpm --filter applyLiveRevisionBenchmark` in `swift/`. `KANBAN_BENCH_ROUNDS` sets the rounds per case, `KANBAN_BENCH_TIMELINE` the length of the open task's timeline, and `KANBAN_BENCH_CASE` keeps the cases whose name contains it, such as `window, all projects, board`.

### 4.17 Pull requests (M6)

A task shows the pull requests of its branches on Gitea and on github.com, and those added by hand ([roadmap M6](roadmap.md#m6--pull-requests-ci-and-review)). The app shows the last values that Kanban read, and never changes a pull request. The layout follows the M6 mockups, option A for the card. [DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) has the rules for which pull requests belong to a task, the requests, and the FFI.

**On a card**, one more line shows the pull request that most needs you, below the issue's line and above the branch. The card grows by this line only. A task without a pull request has no such line.

- The pull request glyph of the mockups and the number, such as `#482`, in `inkNav`. A number that the task has on both hosts names the host, “GitHub #482”, and so do its Catch Up lines. SF Symbols has no such glyph, so the app draws it (`PullRequestGlyph`). A click opens the pull request in the browser and does not open the task. The rest of the line belongs to the card. The number gets an underline and `ink` under the pointer, and its tooltip has the title.
- “+2” after the number counts the others, in `inkTertiary`, with “2 more in the task’s detail” as its tooltip. It is not part of the link, so a click on it opens the task. The order is that of DESIGN §5.9: checks failed, changes requested, conflicts, checks running, waiting for review, approved, merged, closed.
- **One gray tag** names the fact that most needs you, in Kanban's words: “2 checks failed”, “1 check failed”, “Changes requested”, “Conflicts”, “Checks running”, “Waiting for review”, “Approved”, “Merged”, or “Closed”. Failed checks add a red ✕ in `blockedText` inside the tag, always with the words. An open pull request always has a status, so only one that was not read yet has no tag. One that the server can't find reads “Not found”.
- **The tag's tooltip says who and when**: the failed checks by name, those who asked for changes or approved, or everyone the pull request waits for, the checks of the head commit, and “First seen 3h ago.” for the status.
- **A narrow card drops words in a fixed order**, as the footer does (`ViewThatFits`). First “+2” goes, which VoiceOver and the detail still give. Then the tag uses fewer words: “2 failed” with the ✕, “Changes”, “Waiting”, “Running”, “Conflicts”, “Approved”, “Merged”, “Closed”, or “Not found”. Each version keeps words, so a color never says it alone, and the tooltip and VoiceOver keep the whole words. On the narrowest card, a 200 pt column, the short words fit beside the number and the triangle. If even they don't, the tag gets shorter, as an issue's status does (§4.15). An issue's line is unchanged.
- A triangle at the right end marks values that could not be refreshed, with the tooltip of an issue's: “Last read 3h ago. git.acme.test didn’t answer.” Without its host connected there is no triangle, and the number's tooltip has the age and “Kanban isn’t connected to Gitea.” or “… to GitHub.”
- A done task with an open pull request shows the line too, dimmed with the card.
- VoiceOver reads “pull request #482, 2 checks failed, and 1 more pull request” with the card, and the card has the action “Open acme/web#482 in Gitea”, or “… in GitHub”. Every text that names the host takes it from the pull request (`PullHost`).

**In the detail**, a **Pull request** section follows the **Issue** section for each pull request, most urgent first, each after a hairline.

| Row | What it shows |
| --- | --- |
| Heading | The key, `acme/web#482`, in `link` with the icon and an arrow, which opens it in Gitea or GitHub. Then the title |
| In Gitea, or In GitHub | The state as a gray tag, Open, Draft, Merged, Closed, or Not found, and “into main” in `inkTertiary`, or “from a fork into main” |
| Checks | The ✕ and “2 of 9 failed”, then a link for each failed check, which opens its address. Otherwise “2 of 9 running”, “7 passed, 2 skipped”, “All 9 passed”, or “Passed”. When GitHub refused the token the check runs, “This token can’t read check runs. Use a classic token with the repo scope.” in `inkTertiary` follows, and the tag's tooltip has it too. A pull request without checks and without that line has no row |
| Review | A line for each reviewer: who asked for changes first, then who approved, then “Sam Ortiz hasn’t reviewed” in `inkTertiary` |
| Merge | “Conflicts with main”, only with conflicts |
| Checked | The age of the read, “Checking…” while **Refresh Pull Request** runs, or “Not yet” |

- Values that could not be refreshed, a problem that Settings can solve, a pull request that is not found, and a lost server read as for an issue (§4.15): “git.acme.test didn’t answer. These are the last known values.”, or the reason and **Open Settings…**. A Gitea token without repository: Read gets “This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.”, a GitHub token that can't read it “This token can’t read some pull requests or their checks. Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it.”, and the values stay. A reason names its host, such as “GitHub refused the token.”
- **A reason of the server or the token shows once**, in the first section that it kept from being read, with **Open Settings…** when Settings can solve it. Each later section with the same reason has only the triangle and “Last read 13 minutes ago.” A pull request that is not found is its own fact, so each such section says so.
- The section's `···` menu has **Open in Gitea** (or **Open in GitHub**), **Copy Address**, **Refresh Pull Request**, a divider, **Add Pull Request…**, and **Not About This Task**. **Refresh Pull Request** is off without its host connected and while it runs. Both act on the stored key (`TaskPull.id`), because `acme/web#482` can be on both hosts. The two below the divider wait for the current detail and a closed editor, as **Mark done** does.
- **Not About This Task** writes `decline_pull`, and a later listing does not bring the pull request back. **Add Pull Request…** with its address shows it again.
- A task without a pull request has a **Pull request** section with “No pull request.” and **Add Pull Request…** while Gitea or GitHub is connected, in the place where the **Issue** section offers **Link Issue…**. Without either there is no section.
- The values are a copy, so the timeline has no row for them. Adding and hiding a pull request have none either (DESIGN §5.9).
- VoiceOver reads each row with its label. The links of the failed checks are actions of the checks line, such as “Open the log of build”.
- **The command palette** offers **Open acme/web#482 in Gitea** (or **in GitHub**) for each pull request of the selected or open task, and **Add Pull Request…** while Gitea or GitHub is connected and no edit is open, next to the issue's actions (§4.7).

**The sheet**, “Add a pull request to KAN-35”, is 520 pt wide in the style of the link sheet. It takes the address of a pull request on the connected Gitea or on github.com while GitHub is connected, also one from a fork, which no branch of the task finds. Its placeholder is an address on the first connected host, Gitea first, and the note under it says “Copy it from Gitea or GitHub.” with the connected hosts. **Add** writes `add_pull`, closes the sheet, and reads that pull request at once. An address that names no pull request there fails in the sheet in `blockedText` without a request, such as “That isn’t the address of a pull request on git.acme.test or github.com.”

- 💡 **The sheet shows no preview**, unlike the link sheet. The address names exactly one pull request, which the section shows with its values once the read that follows comes back. A wrong one reads “Not found” there, and **Not About This Task** takes it away.

**Catch Up and archiving** (step 3). A failed check, a request for changes, a conflict, a merge or close, an approval, and every check passed join the task's row in Catch Up (§4.12). A done task with an open pull request stays on the board until its pull requests are merged or closed, unless you archive it, for 30 days past the last read at most, and its detail says “Kept on the board while #482 is open.” below the status while **Archive done tasks** is on, with “(last checked 3 days ago)” when the read after it failed (§4.8). A conflict joins Catch Up once a second read still has it. [DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) has the rules.

**Rounds.** Each round of issues (§4.15) reads the pull requests after the issues, and not beside them. A task without an issue counts too: while a connected Gitea or GitHub has pull requests to read (`BoardSnapshot.reads_pulls`), the app starts the rounds, and without any it sends no request, reads no token, and keeps no timer. The first time there are some, a round starts at once. Turning on the switch in Settings reads the board again and starts a round too, also when other pull requests were already being read. A round whose server didn't answer, also for one listing only, is tried again after 15 s. **Refresh Issue** reads no pull request. **Refresh Pull Request** reads one, and so does the read after **Add Pull Request…**. 💡 Each read of pull requests waits for the one before it, so a read of one never runs beside a round. A round sends up to 4 requests at once to each server, and a read of one pull request up to 5 more to Gitea or 8 to GitHub. After a round, the open detail is read again when it shows a pull request, as for an issue, because a read that changes only its time publishes no revision (§4.16).

### 4.18 Parallel-work warnings (M7)

Kanban warns when two sessions have a turn open in one worktree, when the folder of one of a task's sessions left a branch other than `main` while the session was on, and when a task is marked done with changes that are not committed ([roadmap M7](roadmap.md#m7--parallel-work-and-task-dependencies)). The core decides what is true and when it clears. The app shows what the snapshot has (`TaskView.warnings`, newest first). The layout follows the M7 mockups.

**On a card**, one line shows the most recent warning, below the blocked reason and above the issue's line. A task without a warning has no such line.

- The `exclamationmark.triangle.fill` glyph in `warning`, then the words in 11.5 medium `inkBody`, on one line cut off at the end. The color never says it alone.

| Warning | Line | Tooltip |
| --- | --- | --- |
| Two sessions of the task in one worktree | “Claude and Codex both working in web”, “Two Claude sessions working in web”, or “3 sessions working in web” | “Both turns are open in ~/src/acme/web, so they may change the same files.” and “Since 14:20 · clears when one finishes its turn” |
| A session of another task, or one without a task | “KAN-35 is also working in web”, or “An unassigned Claude session is also working in web” | The same |
| The branch changed | “Codex’s folder is now on main”, or “… on a detached HEAD” | “The branch in ~/src/acme/ui changed from 52-new-tokens to main during Codex’s turn.” and “At 14:40 · Kanban can’t tell who switched it” |
| Done with uncommitted changes | “3 uncommitted files in api” | “~/src/acme/api still has 3 uncommitted files on feat/audit-paging.” and “Since 13:10 · clears when the folder is clean” |

- The line names the folder by its last part. The tooltip has the whole path, with `~` for home. With three or more turns the tooltip reads “3 turns are open …” and “clears when all but one finish their turns”.
- When the other session belongs to a task, the words open that task, with an underline and `ink` under the pointer. The rest of the line belongs to the card. With several other sessions, the line names one of a task before one without.
- “+2” after the words counts the other warnings, in `inkTertiary`, with “2 more in the task’s detail” as its tooltip.
- A folder that didn't answer the check of a done task keeps the count it had, and the tooltip says “The folder didn’t answer, so Kanban couldn’t check them again.”
- A done card with a warning shows the line too, dimmed with the card.
- VoiceOver reads “warning: KAN-35 is also working in web, and 1 more warning” with the card, and the card has the action “Open KAN-35” when the line opens a task.

**In the detail**, every warning has a box between the title and the issue suggestion (§4.15), above the next step, newest first.

- A box on `card` with a `cardBorder` hairline: the glyph, a title in 13 medium `ink`, and a sentence in 12.5 `inkSecondary`. Paths and branches are in 11.5 mono.
- Two sessions in one worktree: “Codex on KAN-36 is also working in `~/src/acme/web`”, or “Claude and Codex are both working in …” for the task's own sessions, then “Both turns have been open since 14:20, so they may change the same files. This clears when one of them finishes its turn.” When the other session belongs to a task, **Open KAN-36** opens it.
- A branch change: “The branch in `~/src/acme/web-2` changed to `main`”, then “It was `fix/AUTH-123-redirect` until 14:40, during Claude’s second session. Kanban can’t tell who switched it.” The session is “Claude’s session” when the task has one Claude session, and is counted in the order they started when it has more.
- Uncommitted changes: “3 uncommitted files in `~/src/acme/api`”, then “The task was marked done at 13:10 with changes on `feat/audit-paging` that are still not committed. This clears when the folder is clean, on another branch or gone, after a commit, or once a turn starts there.” and the files, as in the Done sheet. A folder that didn't answer has no list, and says so.
- Each session row in the warning gets a gray tag after its last activity: “Shares the folder with KAN-36”, “Shares the folder with Codex”, or “Folder now on main”.
- The properties column's **Worktree** row lists the resume context's folder, then each folder a warning names, as **Worktrees**. Under each path, a note in `inkTertiary` says what the warnings say about it: “also KAN-36, Codex working”, “Claude and Codex both working”, “now on main”, or “3 uncommitted files”.
- The warnings come from what Git says now, so they are not in Activity.

**The Done sheet.** **Mark done** in the detail and in ⌘K first asks the core for the uncommitted changes of the task's worktrees (`Board.uncommittedChanges`), off the main thread. With none, the task is done at once, as before. Otherwise a sheet asks first.

- “Mark KAN-31 as done?”, 520 pt wide. For each worktree: “`~/src/acme/api` has changes that are not committed, on `feat/audit-paging`:”, and up to five files in mono with their marker, `M` changed, `?` new, `D` deleted, then “and 12 more”. Then “The task’s card will say so until that folder is clean.”
- A folder that didn't answer within the limits of the core reads “`~/src/acme/api` on `feat/audit-paging` wasn’t checked, because it didn’t answer in time.”, never as clean. Both buttons stay.
- **Mark Done Anyway** marks the task done and passes back the worktrees that the check found, so the `done` op records them as `kan done` does. **Cancel** is the default, so Return keeps the task open, and so does Esc.
- 💡 **The task's detail waits for the check**, as it does for a write. `git status` can take seconds in a large worktree, and a second click would ask twice. Another task opened meanwhile doesn't wait, and one check runs at a time.
- 💡 **The footnote counts only folders with files on a branch other than the default.** The core records only folders with files, so one that wasn't checked puts no line on the card, and it doesn't watch a default branch after the task is done (`isDefaultBranch`, [DESIGN §5.10](DESIGN.md#510-parallel-work-warnings--m7-step-1-warningsrs)).

**Catch Up.** A warning joins its task's row in Catch Up (§4.12) once, when it starts: a shared worktree, a branch change, or a task an agent marked done with uncommitted changes, under Needs you. An overlap that has already ended joins Other changes with its times, one line for each stretch of one pair of sessions, and a row whose only news is overlaps sits under Other changes. A stretch on another day has its day, as other times in the app: “Mon 13:05–13:12”, or “Dec 20 13:05–13:12” after a week. Each task's row reads the overlap from its own side. The words never say who switched a branch. A task you marked done yourself brings no line, as for every change of yours. Warnings send no notification and add nothing to the sidebar's Needs you or the menu bar, but the sidebar's count of Catch Up includes their rows. Opening the task marks them seen with its other changes.

## 12. Deferred to M3

Decided on 2026-12-06.

| Item | Reason |
| --- | --- |
| ⌘K command palette (jump to a task, run an action) | Not in the M2 plan. M2 gives frequent actions their own shortcuts instead. Landed for 0.2; see §4.7 |
| Sidebar views for Working, Waiting for next, and Done | The plan’s PR 4 needs only the board, the attention list, and the unassigned panel. The mockups show these views as filtered lists grouped by status. Landed in M3 PR 8; see §4.6 |
