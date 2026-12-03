#!/bin/sh
# AgentBoard M0：把 hook 的原始 stdin 加上時間戳，原封不動附加到 raw-events.jsonl。
# 用法：agentboard-m0-shim.sh claude|codex   （永遠 exit 0、stdout 印 {}）
# 資料目錄：$AGENTBOARD_HOME，未設時用 ~/Library/Application Support/AgentBoard
[ -n "$AGENTBOARD_INTERNAL" ] || { d="${AGENTBOARD_HOME:-$HOME/Library/Application Support/AgentBoard}"; mkdir -p "$d" && line="{\"ts\":\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\",\"epoch\":$(date +%s),\"agent\":\"$(printf %s "${1:-unknown}" | tr -cd 'a-z0-9_-')\",\"pid\":$$,\"env_names\":\"$(env | cut -d= -f1 | grep -E '^(CLAUDE|CODEX|AGENTBOARD|TMUX_PANE|TERM_PROGRAM)' | sort | tr '\n' ' ')\",\"raw\":$(tr -d '\n\r' | grep . || printf null)}" && printf '%s\n' "$line" >> "$d/raw-events.jsonl"; } 2>/dev/null
printf '{}\n'; exit 0
