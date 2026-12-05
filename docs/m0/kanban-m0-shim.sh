#!/bin/sh
# kanban M0: append the hook's raw stdin plus a timestamp to raw-events.jsonl, unchanged.
# Usage: kanban-m0-shim.sh claude|codex   (always exit 0, print {} on stdout)
# Data dir: $KANBAN_HOME, or ~/Library/Application Support/kanban if unset
[ -n "$KANBAN_INTERNAL" ] || { d="${KANBAN_HOME:-$HOME/Library/Application Support/kanban}"; mkdir -p "$d" && line="{\"ts\":\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\",\"epoch\":$(date +%s),\"agent\":\"$(printf %s "${1:-unknown}" | tr -cd 'a-z0-9_-')\",\"pid\":$$,\"env_names\":\"$(env | cut -d= -f1 | grep -E '^(CLAUDE|CODEX|KANBAN|TMUX_PANE|TERM_PROGRAM)' | sort | tr '\n' ' ')\",\"raw\":$(tr -d '\n\r' | grep . || printf null)}" && printf '%s\n' "$line" >> "$d/raw-events.jsonl"; } 2>/dev/null
printf '{}\n'; exit 0
