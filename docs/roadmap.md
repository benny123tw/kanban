# Kanban roadmap

Proposed on 2026-12-16. M3 [passed its closeout](m3-plan.md#closeout-results-pr-12) on 2026-12-10. The [milestone table](DESIGN.md#10-milestones-re-cut-2026-12-03-for-kanban) tracks progress. M4–M8 have no target release dates yet.

“What changed while I was away, and what needs my attention?” Start with the activity Kanban already records on this Mac. Then follow a task from its issue through review and merge, even after the agent has finished.

## M4 — Projects, Catch Up and Copy Handoff

- **Projects.** Group related repositories into a project, mark favorite projects, and filter the board by project or repository. Keep **Needs you** available across all projects. Extend ⌘K search to repository and branch names.
- **Catch Up.** Use the local event log and task timeline to show what changed since the last visit. Lead with tasks that need a response, then show what finished and what is still running. Each entry opens the task that explains it.
- **Copy Handoff.** Give a fresh Claude Code or Codex session enough context to continue. Copy the goal, progress, decisions and reasons, branch and worktree, blockers, next step, and any recorded acceptance criteria. Include issue and pull request links as M5 and M6 make them available.

**Open question.** When should Catch Up advance its starting point? Opening the menu bar popover for a quick glance could otherwise clear changes the user still wants to review.

## M5 — Read-only Jira and Gitea issues

Link a local task such as `KAN-42` to an issue on a self-hosted Jira or Gitea instance. Keep the local ID stable and store the external key separately, for example `AUTH-123` or `gitea:org/repo#45`.

- Suggest a link when a branch name contains an issue key. Let the user confirm it and open the original issue from the card.
- Periodically refresh the external title, status and assignee. Show the issue status alongside the local task status. All Jira and Gitea access is read-only.
- Extend ⌘K to find a task by its external key.

**Open questions.** Verify the APIs and token permissions on both installations. Decide whether `kan claim AUTH-123` may create a local task when the issue exists but has no local match. The [current CLI rule](DESIGN.md#13-decisions-resolved-by-benny-2026-12-03) requires an explicit new task.

## M6 — Pull requests, CI and review

Follow a linked change through Gitea review and merge. Show the pull request, CI results, review requests, requested changes, approvals and merge status on the task. Surface new failures and review feedback in Catch Up.

For example, an agent can mark `KAN-42` done with `kan done` while Jira still lists `AUTH-123` as in progress and Gitea PR `#482` has two failing checks. Keep all three facts visible and link directly to the failed checks. Jira and Gitea supply their own status independently of the local task.

**Open question.** How should a task with several pull requests across repositories show which change needs attention, especially after the task is archived?

## M7 — Parallel work and task dependencies

- Flag active sessions sharing a worktree, branch changes during a session, and uncommitted changes when a task is marked done. Start with signals Git can verify. File-level warnings depend on reliable attribution of edits to sessions.
- Record when one task depends on another. If both frontend work and end-to-end tests depend on a backend change, show both as ready to revisit when that dependency clears.
- Let the user pin an important task, snooze a reminder until a chosen time, and request a reminder when dependencies clear.

**Open question.** Which reminders should appear in Catch Up alone, and which should also send a macOS notification?

## M8 — Optional AI summaries and prioritization

Kanban already reads [Claude recaps and Codex thread titles](DESIGN.md#6-intent--next-step-fields-what-pitwall-does-not-have). M4 can use those alongside intent, notes and next steps. This moves the original M4 auto-summary proposal to M8, when gaps in that context should be easier to identify.

- Offer an explicit opt-in for a two-sentence summary of what happened and what comes next. Run it after `Stop` when `NEXT:` is missing, with a per-session rate limit and the existing recursion guard. Confirm model invocation, cost and what text would leave the Mac before implementation.
- Explore suggestions for which task to revisit first, with a reason the user can check against the activity.
- Revisit reading `Backlog.md` if it still fills a gap after projects and issue links are available.
