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
   - Include issue and pull request links as M5 and M6 make them available.
3. **Catch Up.** Show what changed since you last looked.
   - Done: the [Catch Up page](DESIGN.md#90-what-the-desktop-app-must-show-required) leads with what needs a response, then shows what finished, what is still running, and other changes. Each row opens the task that explains it, or the session's page when no task has the session. Kanban [remembers what you have seen](DESIGN.md#71-storage) for each task. Opening a task marks it as seen, and **Mark All as Seen** clears the rest. A glance at the menu bar popover changes nothing.
   - Old session activity can [expire after 30 days](DESIGN.md#71-storage). Task notes stay.
4. **Pin and snooze.** Pin an important task, or snooze its reminder until a chosen time.
   - Done: a [pinned task](DESIGN.md#90-what-the-desktop-app-must-show-required) stays at the top of wherever its state puts it. A snoozed task stops asking for you until the time you chose. Then macOS shows one reminder, also when Kanban is not running, and **Catch Up** lists the task. Both are in the task detail, the command palette, and `kan`, and the rows under **Needs you** have the snooze.
5. **Projects.** Group related repositories into a project, mark favorite projects, and filter the board by project or repository. Keep **Needs you** available across all projects. Extend ⌘K search to repository and branch names.
   - In progress: [projects](DESIGN.md#57-projects-and-the-boards-scope--m4-projectsrs), their storage, and the rule for what a project or a repository shows are in the core, `kan project`, `kan list --project` and `--repo`, and the app's bindings. The app's sidebar section, the scoped lists and toolbar, Settings › Projects, the remembered choice, and the ⌘K results are in too ([m2-app-ui §4.13](m2-app-ui.md#413-projects-m4)). Number keys for the favorites are left, because ⌘1 to ⌘6 already go to the sidebar's pages.

**Done when** a fresh session in either agent continues a real task from the copied handoff alone, and after a day away Catch Up names every task that changed.

**Open question.** Should a task have its own acceptance criteria, or are notes enough?

## M5 — Read-only Jira and Gitea issues

Link a local task such as `KAN-42` to an issue on a self-hosted Jira or Gitea instance. Keep the local ID stable and store the external key separately, for example `AUTH-123` or `gitea:org/repo#45`.

- Suggest a link when a branch name contains an issue key. Let the user confirm it and open the original issue from the card.
- Periodically refresh the external title, status and assignee. Show the issue status alongside the local task status. All Jira and Gitea access is read-only.
- Let `kan claim AUTH-123` create a local task when the issue exists but has no local match. When the issue is not found, or the server does not answer, the command fails and creates nothing. Until then the [current CLI rule](DESIGN.md#13-decisions-resolved-by-benny-2026-12-03) requires an explicit new task.
- Extend ⌘K to find a task by its external key.

**Done when** a linked card shows the issue's current title, status and assignee, and a lost connection leaves the last known values with their age.

**Open questions.** Verify the APIs and token permissions on both installations. Test whether a token in the Keychain survives an app update without a new prompt. The app is ad-hoc signed, and macOS has already [asked for Documents access again](release-plan.md#pr-9-results) after an upgrade.

## M6 — Pull requests, CI and review

Follow a linked change through Gitea review and merge. Show the pull request, CI results, review requests, requested changes, approvals and merge status on the task. Surface new failures and review feedback in Catch Up.

For example, an agent can mark `KAN-42` done with `kan done` while Jira still lists `AUTH-123` as in progress and Gitea PR `#482` has two failing checks. Keep all three facts visible and link directly to the failed checks. Jira and Gitea supply their own status independently of the local task.

- When a task has several pull requests, the card shows the one that most needs attention, and the detail lists them all.
- A done task with an open pull request stays out of [automatic archiving](DESIGN.md#13-decisions-resolved-by-benny-2026-12-03), whatever the chosen number of days. Archiving it by hand still works.

**Done when** a failed check on a done task shows up in Catch Up, and the task stays on the board until its pull requests are merged or closed, unless the user archives it.

**Open question.** Should this cover GitHub too? Kanban's own repository is there.

## M7 — Parallel work and task dependencies

- Flag active sessions sharing a worktree, branch changes during a session, and uncommitted changes when a task is marked done. Start with signals Git can verify. File-level warnings depend on reliable attribution of edits to sessions.
- Record when one task depends on another. If both frontend work and end-to-end tests depend on a backend change, show both as ready to revisit when that dependency clears.
- Let the user ask for a reminder when dependencies clear.
- Send a macOS notification only for a reminder the user set. Everything else here appears in Catch Up alone. The [existing notifications](DESIGN.md#56-notifications-and-the-unassigned-list-) stay as they are.

**Done when** two sessions in one worktree are flagged while both run, and finishing a task lists the tasks that waited for it.

## M8 — Optional AI summaries and prioritization

Start this only if tasks still lack context after M4. Kanban already reads [Claude recaps and Codex thread titles](DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have), and M4 uses those alongside intent, notes and next steps. A hosted model would send text off this Mac and could cost money, so summaries need a gap that those cannot fill.

- Offer an explicit opt-in for a two-sentence summary of what happened and what comes next. Run it after `Stop` when `NEXT:` is missing, with a per-session rate limit and the existing recursion guard. Confirm model invocation, cost and what text would leave the Mac before implementation.
- Explore suggestions for which task to revisit first, with a reason the user can check against the activity.

Reading `Backlog.md` is no longer planned. Projects and issue links cover what it was for.
