#!/usr/bin/env bash
set -euo pipefail

app=$1
executable="$app/Contents/MacOS/Kanban"
info="$app/Contents/Info.plist"

expect_value() {
    local input=$1 key=$2 expected=$3 actual
    actual=$(plutil -extract "$key" raw -o - "$input")
    if [[ "$actual" != "$expected" ]]; then
        printf '%s: expected %s, got %s\n' "$key" "$expected" "$actual" >&2
        return 1
    fi
}

codesign --verify --strict "$app"
archs=$(lipo -archs "$executable")
if [[ "$archs" != arm64 ]]; then
    printf 'Expected an arm64-only executable, got %s\n' "$archs" >&2
    exit 1
fi
expect_value "$info" CFBundleIdentifier io.github.benny123tw.kanban
expect_value "$info" LSMinimumSystemVersion 26.0
expect_value "$info" LSUIElement true

temp=$(mktemp -d "${TMPDIR:-/tmp}/kanban-smoke.XXXXXXXX")
trap 'rm -rf "$temp"' EXIT
logs="$temp/fixture logs"
report="$temp/snapshot.json"
cp -R Tests/KanbanBindingsTests/Fixtures "$logs"
mkdir "$temp/empty"

KANBAN_HOME="$logs" "$executable" --snapshot > "$report"
expect_value "$report" dataDirectory "$logs"
expect_value "$report" taskCount 1
expect_value "$report" unassignedSessionCount 1

KANBAN_HOME="$temp/empty" "$executable" --snapshot --data-dir "$logs" > "$report"
expect_value "$report" dataDirectory "$logs"
expect_value "$report" taskCount 1
expect_value "$report" unassignedSessionCount 1

KANBAN_HOME="$logs" "$executable" --snapshot --data-dir "$temp/empty" > "$report"
expect_value "$report" dataDirectory "$temp/empty"
expect_value "$report" taskCount 0
expect_value "$report" unassignedSessionCount 0

if KANBAN_HOME="$logs" "$executable" --snapshot --data-dir "$temp/missing" > "$report" 2> "$temp/error"; then
    echo "Expected a missing --data-dir to fail." >&2
    exit 1
fi
grep -F "data directory does not exist: $temp/missing" "$temp/error"

if KANBAN_HOME="$logs" "$executable" --snapshot --data-dir "$report" > /dev/null 2> "$temp/error"; then
    echo "Expected a file passed as --data-dir to fail." >&2
    exit 1
fi
grep -F "data path is not a directory: $report" "$temp/error"

if KANBAN_HOME="$logs" "$executable" --snapshot --data-dir relative > "$report" 2> "$temp/error"; then
    echo "Expected a relative --data-dir to fail." >&2
    exit 1
fi
grep -F 'data directory must be an absolute path' "$temp/error"

echo "Signed arm64 Kanban.app read the fixture with KANBAN_HOME and --data-dir."
