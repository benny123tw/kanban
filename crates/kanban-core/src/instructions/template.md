## Kanban

- Track work only when the user gives a Kanban task ID or a Jira or Gitea issue key, asks to track it, or project instructions enable Kanban.
- Start with `kan whoami --json`. Check existing tasks with `kan show <ID>`.
- If the session or task is unclear, ask before writing. Report tracking failures without repeated retries.
- Run `kan claim <ID>` for the matching unfinished task unless this session already claims it.
- For work on a Jira or Gitea issue, run `kan claim <KEY>`, such as `AUTH-123` or `acme/web#45`. It creates the task when there is none.
- For other new tracked work, run `kan claim --new "<title>"` once and remember the returned ID.
- For a follow-up you are only recording, run `kan new "<title>"` without claiming it.
- Run `kan note --task <ID> "<what and why>"` for a decision or finding that a later session needs. Skip routine progress.
- If you cannot continue without a person, run `kan block --task <ID> "<what you need>"`, then ask.
- Run `kan unblock --task <ID>` when that blocker is resolved.
- If you stop with work unfinished, end with `NEXT: <one sentence>` unless a specific output format was requested.
- When all acceptance criteria are met, run `kan done --task <ID>`.
