#!/usr/bin/env bash
set -euo pipefail

app=$1
flavor=$2
case "$flavor" in
    release) identifier=io.github.benny123tw.kanban bundle_name=Kanban ;;
    dev) identifier=io.github.benny123tw.kanban.dev bundle_name="Kanban Dev" ;;
    *) printf 'Expected release or dev as the flavor, got %s.\n' "$flavor" >&2; exit 1 ;;
esac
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

if [[ "$flavor" == release ]]; then
    if [[ ! -d "$app/Contents/Frameworks/Sparkle.framework" ]]; then
        echo "The release bundle has no Sparkle.framework." >&2
        exit 1
    fi
    public_key=$(plutil -extract SUPublicEDKey raw -expect string -o - "$info")
    if [[ -z "$public_key" || "$public_key" == REPLACE_WITH_SPARKLE_PUBLIC_KEY ]]; then
        echo "Set SUPublicEDKey to the release signing public key in swift/Info.plist." >&2
        exit 1
    fi
fi
codesign --verify --strict --deep "$app"
expect_arm64_executable() {
    local path=$1 archs
    if [[ ! -f "$path" || ! -x "$path" ]]; then
        printf 'Expected an executable at %s\n' "$path" >&2
        return 1
    fi
    archs=$(lipo -archs "$path")
    if [[ "$archs" != arm64 ]]; then
        printf '%s: expected an arm64-only executable, got %s\n' "$path" "$archs" >&2
        return 1
    fi
}

expect_arm64_executable "$executable"
for name in kan kanban-hook; do
    helper="$app/Contents/Helpers/$name"
    expect_arm64_executable "$helper"
    codesign --verify --strict "$helper"
done
kan_version=$("$app/Contents/Helpers/kan" version)
expect_value "$info" CFBundleShortVersionString "${kan_version#kan }"
expect_value "$info" CFBundleVersion "${KANBAN_BUILD_NUMBER:-0}"
plutil -lint -s Info.plist
for key in CFBundleShortVersionString CFBundleVersion; do
    if plutil -extract "$key" raw -o - Info.plist > /dev/null 2>&1; then
        printf 'swift/Info.plist must not set %s; bundle-app.sh writes it.\n' "$key" >&2
        exit 1
    fi
done
expect_value "$info" CFBundleIdentifier "$identifier"
expect_value "$info" CFBundleName "$bundle_name"
expect_value "$info" LSMinimumSystemVersion 26.0
expect_value "$info" LSUIElement true
expect_value "$info" CFBundleIconFile AppIcon
local_network_reason=$(plutil -extract NSLocalNetworkUsageDescription raw -expect string -o - Info.plist)
expect_value "$info" NSLocalNetworkUsageDescription "$local_network_reason"
for name in Intro.m4a ThirdPartyNotices.txt; do
    if ! cmp -s "Resources/$name" "$app/Contents/Resources/$name"; then
        printf 'The bundle has no current %s.\n' "$name" >&2
        exit 1
    fi
done

temp=$(mktemp -d "${TMPDIR:-/tmp}/kanban-smoke.XXXXXXXX")
trap 'rm -rf "$temp"' EXIT
iconutil -c iconset "$app/Contents/Resources/AppIcon.icns" -o "$temp/AppIcon.iconset"
for size in 16 32 128 256 512; do
    for name in "icon_${size}x${size}.png" "icon_${size}x${size}@2x.png"; do
        if [[ ! -f "$temp/AppIcon.iconset/$name" ]]; then
            printf 'AppIcon.icns has no %s\n' "$name" >&2
            exit 1
        fi
    done
done
logs="$temp/fixture logs"
report="$temp/snapshot.json"
cp -R Tests/KanbanBindingsTests/Fixtures "$logs"
mkdir "$temp/empty"

if [[ "$flavor" == dev ]]; then
    # A throwaway home keeps Dev's checks off the developer's own kanban-dev board.
    home="$temp/home"
    mkdir -p "$home/Library/Application Support"
    support=$(cd "$home/Library/Application Support" && pwd -P)
    HOME="$home" CFFIXED_USER_HOME="$home" KANBAN_HOME="$logs" "$executable" --snapshot > "$report"
    expect_value "$report" dataDirectory "$support/kanban-dev/data"
    expect_value "$report" taskCount 0
    if HOME="$home" CFFIXED_USER_HOME="$home" "$executable" --snapshot --data-dir "$home/Library/Application Support/kanban" \
        > /dev/null 2> "$temp/error"; then
        echo "Expected Kanban Dev to refuse the real data directory." >&2
        exit 1
    fi
    grep -F 'Kanban Dev does not open the real board.' "$temp/error"
else
    KANBAN_HOME="$logs" "$executable" --snapshot > "$report"
    expect_value "$report" dataDirectory "$logs"
    expect_value "$report" taskCount 1
    expect_value "$report" unassignedSessionCount 1
fi

KANBAN_HOME="$temp/empty" "$executable" --snapshot --data-dir "$logs" > "$report"
expect_value "$report" dataDirectory "$logs"
expect_value "$report" taskCount 1
expect_value "$report" unassignedSessionCount 1

KANBAN_HOME="$logs" "$executable" --snapshot --data-dir "$temp/empty" > "$report"
expect_value "$report" dataDirectory "$temp/empty"
expect_value "$report" taskCount 0
expect_value "$report" unassignedSessionCount 0

# --snapshot returns before the app starts. Only a GitHub-hosted runner starts the release app, because on a Mac with
# Kanban installed it would withdraw the reminders of the real board.
if [[ "$flavor" == release && "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]]; then
    bash scripts/smoke-launch.sh "$app" "$logs"
fi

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

echo "Signed arm64 $(basename "$app") ($flavor) and helpers verified; the app read the fixture with KANBAN_HOME and --data-dir."
