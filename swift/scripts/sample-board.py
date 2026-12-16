"""Writes an invented board to a new directory, for the README's screenshot.

A session with no events for 10 minutes turns stale, so take the picture within a few minutes.
"""

import json
import sys
import time
from pathlib import Path

REPO = "/Users/sam/src/recipes"
MINUTE, HOUR, DAY = 60, 3600, 86400

# (title, branch, [(agent, prompt, state, seconds since the last event, text)], blocked reason, seconds since done)
TASKS = [
    ("Show allergens on recipe cards", "allergens",
     [("claude", "Show allergen icons on each recipe card", "ended", 2 * DAY, "")], None, 2 * DAY),
    ("Retry failed photo uploads", "retry",
     [("codex", "Photo uploads fail on slow networks, add a retry", "ended", DAY, "")], None, DAY),
    ("Add a print view for shopping lists", "print",
     [("claude", "Add a print stylesheet for shopping lists", "ended", 5 * HOUR, ""),
      ("codex", "Review the print view", "ended", 5 * HOUR, "")], None, 5 * HOUR),
    ("Remember the last used serving size", "servings",
     [("codex", "Keep the serving size between visits", "ended", 2 * HOUR, "")], None, 2 * HOUR),
    ("Upgrade the database driver", "db",
     [("codex", "Upgrade the database driver and fix the deprecations", "working", 34 * MINUTE, "")], None, None),
    ("Write the 2.0 migration guide", None, [], None, None),
    ("Let people sign in with a passkey", "auth",
     [("claude", "Add passkeys to the sign-in page", "idle", 18 * MINUTE, "try it with a second device")],
     None, None),
    ("Send the weekly meal plan by email", "meals",
     [("claude", "Send each user a weekly meal plan", "idle", 11 * MINUTE, "send a test email once the domain is ready")],
     "Needs a verified sender domain for production email", None),
    ("Speed up the recipe list", "fast-list",
     [("claude", "The recipe list takes two seconds to load, find out why", "working", 95, "")], None, None),
    ("Add full-text search to the pantry", "search",
     [("codex", "Add full-text search to the pantry page", "working", 48, "")], None, None),
    ("Keep recipe photos available offline", "photos",
     [("claude", "Cache recipe photos for offline use", "needs input", 4 * MINUTE, "Delete the old photo cache")],
     None, None),
    ("Fix rounding when scaling servings", "rounding",
     [("claude", "1/3 cup doubles to 0.67 cup, show fractions instead", "working", 20, ""),
      ("codex", "Write property tests for unit scaling", "working", 8, "")], None, None),
    ("Import recipes from a web page", "import",
     [("codex", "Import a recipe from its URL", "needs input", 35, "Install browsers (needs network)"),
      ("claude", "Parse the recipe metadata on the page", "working", 70, "")], None, None),
]
UNASSIGNED = [
    ("claude", "Why does the nightly CI job fail?", "idle", 6 * MINUTE, ""),
    ("codex", "Try the new formatter settings", "ended", 50 * MINUTE, ""),
]


def session_events(session, number, branch, now):
    agent, prompt, state, age, text = session
    cwd = f"{REPO}-{branch}" if branch else REPO
    session_id = f"{number:08x}-5a3e-4c1d-9b7f-2f6d8e0a1c{number:02x}"
    started = now - age - 12 * MINUTE

    def event(name, at, **detail):
        turn = {"turn_id": f"turn-{number}"} if agent == "codex" and name != "SessionStart" else {}
        return {"v": 1, "ts_ms": int(at * 1000), "agent": agent, "event": name, "session_id": session_id,
                "cwd": cwd, "detail": detail, "env": {}, **turn}

    events = [event("SessionStart", started, source="startup"),
              event("UserPromptSubmit", started + 5, prompt=prompt)]
    if state == "working":
        events.append(event("PostToolUse", now - age, tool_name="Bash"))
    elif state == "needs input":
        events.append(event("PermissionRequest", now - age, tool_name="Bash", tool_description=text))
    else:
        events.append(event("Stop", now - age, last_message=f"NEXT: {text or 'done'}"))
    if state == "ended":
        events.append(event("SessionEnd", now - age + 1, reason="other"))
    return f"{agent}:{session_id}", started, events


def main():
    if len(sys.argv) != 2:
        sys.exit("Usage: sample-board.py <new directory>")
    directory = Path(sys.argv[1])
    now = time.time()
    events, ops, sessions = [], [], 0

    for number, (title, branch, task_sessions, blocked, done) in enumerate(TASKS, 1):
        task = f"KAN-{number}"
        ages = [session[3] for session in task_sessions] or [3 * HOUR]

        def op(name, at, **fields):
            ops.append({"v": 1, "ts_ms": int(at * 1000), "op": name, "task": task, **fields})

        op("create", now - max(ages) - 20 * MINUTE, text=title, by="user")
        for session in task_sessions:
            sessions += 1
            key, started, rows = session_events(session, sessions, branch, now)
            events += rows
            op("claim", started + 10, session=key, by="agent", repo_id=f"{REPO}/.git", branch=branch)
        if blocked:
            op("block", now - ages[0] + 1, text=blocked, by="agent", session=key)
        if done:
            op("done", now - done, by="agent")
    for session in UNASSIGNED:
        sessions += 1
        events += session_events(session, sessions, None, now)[2]

    # mkdir fails on an existing directory, so this never overwrites a real board.
    directory.mkdir()
    for name, rows in (("events.jsonl", events), ("tasks.jsonl", ops)):
        rows.sort(key=lambda row: row["ts_ms"])
        (directory / name).write_text("".join(json.dumps(row) + "\n" for row in rows))


if __name__ == "__main__":
    main()
