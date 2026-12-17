#!/usr/bin/env bash
# Starts the app on a data directory, with a throwaway home, and fails if it does not keep running.
set -euo pipefail

app=$1
data=$2
seconds=10
home=$(mktemp -d "${TMPDIR:-/tmp}/kanban-launch.XXXXXXXX")
mkdir -p "$home/Library/Application Support"

HOME="$home" CFFIXED_USER_HOME="$home" "$app/Contents/MacOS/Kanban" \
    --data-dir "$data" -setupState completed -introPlayed YES > "$home/output" 2>&1 &
pid=$!
trap 'kill "$pid" 2> /dev/null || true; wait "$pid" 2> /dev/null || true; rm -rf "$home"' EXIT

for ((i = 0; i < seconds; i++)); do
    sleep 1
    if ! kill -0 "$pid" 2> /dev/null; then
        status=0
        wait "$pid" || status=$?
        printf 'The app stopped within %s seconds of its launch, with status %s.\n' "$((i + 1))" "$status" >&2
        cat "$home/output" >&2
        exit 1
    fi
done
echo "$(basename "$app") kept running for $seconds seconds after its launch."
