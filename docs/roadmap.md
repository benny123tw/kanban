# Kanban roadmap

Proposed on 2026-12-16 and revised the same day. M3 [passed its closeout](m3-plan.md#closeout-results-pr-12) on 2026-12-10. The [milestone table](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban) tracks progress. M4–M8 have no target release dates yet.

“What changed while I was away, and what needs my attention?” Start with the activity Kanban already records on this Mac. Then follow a task from its issue through review and merge, even after the agent has finished.

## M4 — Copy Handoff, Catch Up and Projects

Each step can ship on its own, in this order.

1. **Record what the later steps read.** Nothing recorded too late can be recovered, so this comes first.
   - Done: the [hook records](DESIGN.md#42-the-shim-program) a session's repository, worktree and branch when the session starts, at each prompt, at the end of each turn and when the session ends. It writes them on a line of their own after the event, because Claude kills its hooks as it exits: 3 of 10 turn ends were lost when their line waited for Git. An old session keeps its branch after its worktree is deleted or another branch is checked out.
   - Done: the [agent instructions](DESIGN.md#61-agent-instructions-kan-instructions) tell agents to run `kan note` for decisions and their reasons, so a handoff has them to copy.
2. **Copy Handoff.** Give a fresh Claude Code or Codex session enough context to continue.
   - Done: **Copy handoff** in the task detail and the command palette, and `kan handoff`, give [one text](DESIGN.md#90-what-the-desktop-app-must-show-required) with the goal, blockers, progress, decisions and reasons, next step, branch and worktree. It ends with the first steps for the new session, such as `kan claim`.
   - The handoff includes the [linked issue](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) (M5) and the task's [pull requests](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) (M6).
3. **Catch Up.** Show what changed since you last looked.
   - Done: the [Catch Up page](DESIGN.md#90-what-the-desktop-app-must-show-required) leads with what needs a response, then shows what finished, what is still running, and other changes. Each row opens the task that explains it, or the session's page when no task has the session. Kanban [remembers what you have seen](DESIGN.md#71-storage) for each task. Opening a task marks it as seen, and **Mark All as Seen** clears the rest. A glance at the menu bar popover changes nothing.
   - Old session activity can [expire after 30 days](DESIGN.md#71-storage). Task notes stay.
4. **Pin and snooze.** Pin an important task, or snooze its reminder until a chosen time.
   - Done: a [pinned task](DESIGN.md#90-what-the-desktop-app-must-show-required) stays at the top of wherever its state puts it. A snoozed task stops asking for you until the time you chose. Then macOS shows one reminder, also when Kanban is not running, and **Catch Up** lists the task. Both are in the task detail, the command palette, and `kan`, and the rows under **Needs you** have the snooze.
5. **Projects.** Group related repositories into a project, mark favorite projects, and filter the board by project or repository. Keep **Needs you** available across all projects. Extend ⌘K search to repository and branch names.
   - Done: [projects](DESIGN.md#57-projects-and-the-boards-scope--m4-projectsrs), their storage, and the rule for what a project or a repository shows are in the core, `kan project`, `kan list --project` and `--repo`. The app has the sidebar section, the scoped lists and toolbar, Settings › Projects, the remembered choice, the ⌘K results, ⌘0 to ⌘9 for **All projects** and the favorites, and ⌃Tab and ⌃⇧Tab to step through them ([m2-app-ui §4.13](m2-app-ui.md#413-projects-m4)). The sidebar's pages moved to ⌥⌘1 to ⌥⌘6.

**Done when** a fresh session in either agent continues a real task from the copied handoff alone, and after a day away Catch Up names every task that changed.

**Open question.** Should a task have its own acceptance criteria, or are notes enough?

## M5 — Read-only Jira and Gitea issues

Link a local task such as `KAN-42` to an issue on a self-hosted Jira or Gitea instance. The local ID stays, and the issue's key is stored separately, as `jira:AUTH-123` or `gitea:org/repo#45`. All access is read-only. [Issue #246](https://github.com/benny123tw/kanban/issues/246) has the approved design and the four steps.

1. **Core, servers, and `kan`.**
   - Done: the [keys, the links, the copy of issue values, the requests, and the token store](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues). `kan claim AUTH-123` claims the open task with the issue, or creates one after it read the issue. When the issue is not found, or the server does not answer, it fails and creates nothing. `kan link` and `kan unlink` change the link by hand, and `kan show`, `kan list`, and the handoff include the issue.
2. **Settings › Issues & Pull Requests.** Connect and disconnect one Jira and one Gitea server.
   - Done: [the pane and the connect sheet](m2-app-ui.md#414-settings--issues--pull-requests-m5). The pane asks each server whether it still takes its token, and shows how many tasks are linked to it. Kanban Dev and a board with `--data-dir` have their own servers.
3. **The app.** Show the issue's key and status on the card, next to the task's own status, and open the issue from there. Show its title and assignee in the detail. Refresh the values periodically, and extend ⌘K to find a task by its issue's key or title.
   - Done: [the card's line, the detail's section, the link sheet, and ⌘K](m2-app-ui.md#415-linked-issues-m5). While the app is open, it [reads the linked issues again](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues) every 5 minutes, when you return to it, and on **Refresh**.
4. **Suggestions.** Suggest a link when a branch name contains the key of an issue that exists. Let the user confirm it.
   - Done: [the card's line, the band in the detail, and the switch in Settings › Issues & Pull Requests](m2-app-ui.md#415-linked-issues-m5). Kanban suggests an issue [only when the server confirms it](DESIGN.md#58-issue-links--m5-issuesrs-and-crateskanban-issues), takes the repository of a Gitea issue from the Git remote, and remembers **Not This One** for the task.

**Done when** a linked card shows the issue's key and current status, the detail shows its title and assignee as well, and a lost connection leaves the last known values with their age.

**Answered: does a token in the keychain survive an app update?** Not when the app saves it. In a test on 2026-12-21 with two builds of a probe app, the second build could not read an item that the first had saved without a password dialog, because each ad-hoc signed build has a new code identity. The data protection keychain refuses such an app (`-34018`). Kanban therefore saves tokens through `/usr/bin/security`, whose identity does not change with an update.

**Open question.** All four steps are built. Verify the APIs and token permissions on both installations. The tests use a local server with the documented answers.

## M6 — Pull requests, CI and review

Follow a linked change through Gitea or GitHub review and merge. Show the pull request, CI results, review requests, requested changes, approvals and merge status on the task. Surface new failures and review feedback in Catch Up.

For example, an agent can mark `KAN-42` done with `kan done` while Jira still lists `AUTH-123` as in progress and Gitea PR `#482` has two failing checks. Keep all three facts visible and link directly to the failed checks. Jira and Gitea supply their own status independently of the local task.

- When a task has several pull requests, the card shows the one that most needs attention, and the detail lists them all.
- A done task with an open pull request stays out of [automatic archiving](DESIGN.md#13-decisions-resolved-by-benny-2026-12-03), whatever the chosen number of days. Archiving it by hand still works.

1. **Core, Gitea, and `kan`.**
   - Done: a task has the [pull requests of its branches](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs), with the checks of their head commit and their reviews, in a copy next to the issues. Pull requests added by hand and hidden ones are ops in `tasks.jsonl`. `kan list`, `kan show`, and the handoff show them, and `kan` never asks the server. The setting that finds them by branch is in the core, on until turned off.
2. **The app.** The card's line, the detail's section, **Add Pull Request…** and **Not About This Task**, the rounds, and the setting and the token warning in Settings.
   - Done: [the card's line, the detail's section with its menu and the sheet to add one, and Settings › Issues & Pull Requests](m2-app-ui.md#417-pull-requests-m6). While the app is open, it [reads the pull requests](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) after each round of issues, also when no issue is linked. A token without repository: Read gets a warning on the Gitea row, and issues keep working.
3. **Catch Up and archiving.** A new failed check or new review feedback shows up in Catch Up, and a done task with an open pull request stays out of automatic archiving.
   - Done: [Catch Up lists what changed on a task's pull requests](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs): failed checks, requests for changes, and conflicts under Needs you, merges and closes under Finished, and approvals and passed checks under Other changes, each failure once. A done task with an open pull request is not archived automatically while Kanban can still read it, for 30 days past the last read at most, and its days count from the last merge or close.
4. **GitHub.**
   - Done: [github.com beside Gitea](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs), with a GitHub row in [Settings › Issues & Pull Requests](m2-app-ui.md#414-settings--issues--pull-requests-m5) that asks only for a token. The card, the detail, ⌘K, **Add Pull Request…**, Catch Up, archiving, and `kan` treat both hosts alike, and one task can have pull requests on both. A classic token with the `repo` scope reads checks, which a fine-grained token can't. A rate limit makes Kanban wait as GitHub asks.

**Built** 🧪. **Not run:** a real Gitea server and a real GitHub token in the app.

**Done when** a failed check on a done task shows up in Catch Up, and the task stays on the board until its pull requests are merged or closed, unless the user archives it.

**Answered: should this cover GitHub too?** Yes, as the last step, github.com only. Kanban's own repository is there. The core's pull requests name their host, and Kanban's words for states, checks, and reviews are not Gitea's, so GitHub fills the same fields.

**Answered: which token permission do pull requests need?** Gitea's repository: Read, as well as the issue: Read that M5 asks for. A token with only issue: Read gets 403 for pull requests, reviews, and commit statuses ([DESIGN §5.9](DESIGN.md#59-pull-requests--m6-pullsrs-and-crateskanban-issuessrcpullsrs) cites Gitea's source). Kanban keeps reading issues with such a token and says what to give. Not yet confirmed on a real server. GitHub needs a classic token with `repo` for private repositories, because a fine-grained token can't read checks.

## M7 — Parallel work and task dependencies

1. **Parallel-work warnings.** Flag active sessions sharing a worktree, branch changes during a session, and uncommitted changes when a task is marked done. Start with signals Git can verify. File-level warnings depend on reliable attribution of edits to sessions.
   - Done: [three warnings](DESIGN.md#510-parallel-work-warnings--m7-step-1-warningsrs) that the board derives from the logs and Git. Two sessions with a turn open in one worktree warn every task among them until one turn ends. A session's folder that leaves a branch other than `main` warns until it is back or the session ends, and the words never say who switched it. Mark Done in the app first runs `git status` in the task's worktrees and asks when one has changes, and `kan done` prints them to stderr. The `done` op records them, and the task warns until the folder is clean.
   - The app shows them on the card, in the detail, and in [Catch Up](m2-app-ui.md#418-parallel-work-warnings-m7). `kan list`, `kan show`, and the handoff name them. No macOS notification.
2. **Task dependencies.**
   - Record when one task depends on another. If both frontend work and end-to-end tests depend on a backend change, show both as ready to revisit when that dependency clears.
   - Let the user ask for a reminder when dependencies clear.
   - Send a macOS notification only for a reminder the user set. Everything else here appears in Catch Up alone. The [existing notifications](DESIGN.md#56-notifications-and-the-unassigned-list-) stay as they are.

**Step 1 is built** 🧪. **Not run:** the app's warnings checked by eye with real agents.

**Done when** two sessions in one worktree are flagged while both run, and finishing a task lists the tasks that waited for it.

## M8 — Optional AI summaries and prioritization

Start this only if tasks still lack context after M4. Kanban already reads [Claude recaps and Codex thread titles](DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have), and M4 uses those alongside intent, notes and next steps. A hosted model would send text off this Mac and could cost money, so summaries need a gap that those cannot fill.

- Offer an explicit opt-in for a two-sentence summary of what happened and what comes next. Run it after `Stop` when `NEXT:` is missing, with a per-session rate limit and the existing recursion guard. Confirm model invocation, cost and what text would leave the Mac before implementation.
- Explore suggestions for which task to revisit first, with a reason the user can check against the activity.

Reading `Backlog.md` is no longer planned. Projects and issue links cover what it was for.
