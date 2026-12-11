#!/usr/bin/env bash
# Runs publish-draft.sh against a stand-in gh that serves canned API answers and logs every call.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/publish-draft.sh"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
mkdir "$temp/bin"
cat > "$temp/bin/gh" <<'GH'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_LOG"
case "$*" in
    *"/commits/refs/tags/"*)
        if [[ -n "${FAKE_TAGGED_AFTER:-}" ]] && grep -qE '^release (create|upload)' "$FAKE_LOG"; then
            echo "$FAKE_TAGGED_AFTER"
        else
            echo "$FAKE_TAGGED"
        fi ;;
    *"/releases/1 "*) printf '%b\n' "$FAKE_BODY" ;;
    *"/releases "*) if [[ -n "$FAKE_RELEASES" ]]; then printf '%b\n' "$FAKE_RELEASES"; fi ;;
    "release edit"* | "release create"*)
        for arg; do
            if [[ "$arg" == */notes.new ]]; then cp "$arg" "$FAKE_NOTES"; fi
        done ;;
esac
exit 0
GH
chmod +x "$temp/bin/gh"

failures=0
# run NAME EXPECTED_STATUS TAGGED RELEASES BODY [BUILD_NUMBER] [DMG]
run() {
    local name=$1 expected=$2 status=0
    : > "$temp/log"
    rm -f "$temp/notes"
    PATH="$temp/bin:$PATH" FAKE_LOG="$temp/log" FAKE_NOTES="$temp/notes" \
        FAKE_TAGGED=$3 FAKE_RELEASES=$4 FAKE_BODY=$5 \
        GH_REPO=owner/repo TAG=v0.1.0-rc.1 GITHUB_SHA=abc123 PRERELEASE=true \
        BUILD_NUMBER=${6:-5001} DMG=${7:-Kanban-0.1.0.dmg} \
        bash "$script" "$temp/dist" > "$temp/out" 2>&1 || status=$?
    if [[ "$status" != "$expected" ]]; then
        printf 'FAIL %s: exit %s, expected %s\n' "$name" "$status" "$expected"
        sed 's/^/    /' "$temp/out"
        failures=$((failures + 1))
        return 1
    fi
}
expect() {
    local name=$1 file=$2 pattern=$3
    if ! grep -qE -- "$pattern" "$temp/$file"; then
        printf 'FAIL %s: %s lacks %s\n' "$name" "$file" "$pattern"
        sed 's/^/    /' "$temp/$file"
        failures=$((failures + 1))
    fi
}
refute() {
    local name=$1 file=$2 pattern=$3
    if grep -qE -- "$pattern" "$temp/$file"; then
        printf 'FAIL %s: %s has %s\n' "$name" "$file" "$pattern"
        failures=$((failures + 1))
    fi
}
draft() { printf 'Notes\\n<!-- kanban-release build=%s commit=abc123 -->\\n' "$1"; }
marker='^<!-- kanban-release build=5001 commit=abc123 -->$'

dist="$temp/dist"
assets="$dist/Kanban-0\.1\.0\.dmg $dist/Kanban-0\.1\.0\.dmg\.sha256"
if run "no release" 0 abc123 "" ""; then
    expect "no release" log "^release create v0\\.1\\.0-rc\\.1 $assets --draft --verify-tag .*--prerelease"
    expect "no release" notes "$marker"
fi
if FAKE_TAGGED_AFTER=def456 run "tag moved during upload" 1 abc123 "" ""; then
    expect "tag moved during upload" log '^release create '
    expect "tag moved during upload" out 'now points at def456'
fi
if run "moved tag" 1 def456 "" ""; then
    expect "moved tag" out 'now points at def456'
    refute "moved tag" log '^release '
fi
if run "published" 1 abc123 'published\t1' ""; then
    expect "published" out 'already published'
    refute "published" log '^release '
fi
if run "two drafts" 1 abc123 'draft\t1\ndraft\t2' ""; then
    expect "two drafts" out 'More than one draft'
fi
if run "older draft" 0 abc123 'draft\t1' "Changelog mentions build 9999.\n$(draft 4001)"; then
    expect "older draft" log '^release edit v0\.1\.0-rc\.1 .*--prerelease=true'
    expect "older draft" log "^release upload v0\\.1\\.0-rc\\.1 $assets --clobber$"
    expect "older draft" notes '^Changelog mentions build 9999\.$'
    expect "older draft" notes "$marker"
    refute "older draft" notes 'build=4001'
    if [[ $(grep -n '^release edit' "$temp/log" | cut -d: -f1) -gt $(grep -n '^release upload' "$temp/log" | cut -d: -f1) ]]; then
        echo "FAIL older draft: assets were replaced before the build was recorded"
        failures=$((failures + 1))
    fi
fi
if run "same build retry" 0 abc123 'draft\t1' "$(draft 5001)"; then
    expect "same build retry" log '^release upload '
fi
for retry in 1 2; do
    body=${notes_after_retry:-"$(draft 5001)"}
    if run "repeated retry $retry" 0 abc123 'draft\t1' "$body"; then
        printf 'Notes\n\n<!-- kanban-release build=5001 commit=abc123 -->\n' > "$temp/want"
        if ! cmp -s "$temp/notes" "$temp/want"; then
            echo "FAIL repeated retry $retry: notes changed shape"
            sed 's/^/    /' "$temp/notes"
            failures=$((failures + 1))
        fi
        notes_after_retry=$(sed 's/\\/\\\\/g' "$temp/notes" | awk '{printf "%s\\n", $0}')
    fi
done
if run "blank lines with spaces before the marker" 0 abc123 'draft\t1' \
    'Notes  \n\n  More\n \t\n\r\n<!-- kanban-release build=4001 commit=abc123 -->\n\n'; then
    printf 'Notes  \n\n  More\n\n<!-- kanban-release build=5001 commit=abc123 -->\n' > "$temp/want"
    if ! cmp -s "$temp/notes" "$temp/want"; then
        echo "FAIL blank lines with spaces before the marker: notes changed shape"
        od -c "$temp/notes" | sed 's/^/    /'
        failures=$((failures + 1))
    fi
fi
if run "newer draft" 1 abc123 'draft\t1' "$(draft 6001)"; then
    expect "newer draft" out 'holds build 6001'
    refute "newer draft" log '^release '
fi
if run "draft without marker" 0 abc123 'draft\t1' 'Hand-written notes\n'; then
    expect "draft without marker" notes '^Hand-written notes$'
    expect "draft without marker" notes "$marker"
fi
if run "malformed build number" 1 abc123 "" "" '1+$(id)'; then
    expect "malformed build number" out 'malformed'
    refute "malformed build number" log .
fi
if run "malformed DMG name" 1 abc123 "" "" 5001 'x;id'; then
    expect "malformed DMG name" out 'malformed'
fi

if ((failures > 0)); then
    printf '%s publish-draft.sh check(s) failed.\n' "$failures"
    exit 1
fi
echo "publish-draft.sh passed all cases."
