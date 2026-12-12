#!/usr/bin/env bash
# Runs publish-release.sh against a stand-in gh that serves canned API answers and logs every call.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/publish-release.sh"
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
    *"/releases/1 --jq .assets"*) if [[ -n "${FAKE_ASSETS:-}" ]]; then printf '%b\n' "$FAKE_ASSETS"; fi ;;
    *"/releases/1 "*) printf '%b\n' "$FAKE_BODY" ;;
    "release upload"*) if [[ -n "${FAKE_UPLOAD_FAILS:-}" ]]; then exit 1; fi ;;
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
    local name=$1 expected=$2 status=0 prerelease=${TEST_PRERELEASE:-true} tag=v0.1.0
    if [[ "$prerelease" == true ]]; then
        tag+=-rc.1
    fi
    : > "$temp/log"
    rm -f "$temp/notes"
    PATH="$temp/bin:$PATH" FAKE_LOG="$temp/log" FAKE_NOTES="$temp/notes" \
        FAKE_TAGGED=$3 FAKE_RELEASES=$4 FAKE_BODY=$5 \
        GH_REPO=owner/repo TAG=$tag GITHUB_SHA=abc123 PRERELEASE=$prerelease \
        BUILD_NUMBER=${6:-5001} DMG=${7:-Kanban-0.1.0.dmg} \
        bash "$script" "$temp/dist" "${FAKE_NOTES_IN:-$temp/generated.md}" > "$temp/out" 2>&1 || status=$?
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
draft() { printf 'Old notes\\n<!-- kanban-release build=%s commit=abc123 -->\\n' "$1"; }
# Publishing must come last, right after the assets are uploaded and the tag is checked again.
published_last() {
    local name=$1 order
    order=$(grep -nE '^release (create|upload)|/commits/refs/tags/|--draft=false$' "$temp/log" |
        tail -n 3 | sed -E 's/^[0-9]+:(release [a-z]+|api).*/\1/' | tr '\n' ' ')
    if [[ "$order" != "release "?*" api release edit " ||
          "$(tail -n 1 "$temp/log")" != "release edit v0.1.0-rc.1 --draft=false" ]]; then
        echo "FAIL $name: the release was not published right after its assets and a tag check ($order)"
        sed 's/^/    /' "$temp/log"
        failures=$((failures + 1))
    fi
}
printf '### Bug fixes\n\n- Fix it\n' > "$temp/generated.md"
marker='^<!-- kanban-release build=5001 commit=abc123 -->$'

dist="$temp/dist"
assets="$dist/Kanban-0\.1\.0\.dmg $dist/Kanban-0\.1\.0\.dmg\.sha256"
if run "no release" 0 abc123 "" ""; then
    expect "no release" log "^release create v0\\.1\\.0-rc\\.1 $assets --draft --verify-tag .*--prerelease"
    printf '### Bug fixes\n\n- Fix it\n\n<!-- kanban-release build=5001 commit=abc123 -->\n' > "$temp/want"
    if ! cmp -s "$temp/notes" "$temp/want"; then
        echo "FAIL no release: notes are not the generated notes and the marker"
        sed 's/^/    /' "$temp/notes"
        failures=$((failures + 1))
    fi
    published_last "no release"
fi
if FAKE_TAGGED_AFTER=def456 run "tag moved during upload" 1 abc123 "" ""; then
    expect "tag moved during upload" log '^release create '
    expect "tag moved during upload" out 'now points at def456'
    refute "tag moved during upload" log 'draft=false'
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
    refute "two drafts" log '^release '
fi
if run "older draft" 0 abc123 'draft\t1' "$(draft 4001)"; then
    expect "older draft" log '^release edit v0\.1\.0-rc\.1 --notes-file .*--prerelease=true'
    expect "older draft" log "^release upload v0\\.1\\.0-rc\\.1 $assets --clobber$"
    expect "older draft" notes '^- Fix it$'
    expect "older draft" notes "$marker"
    refute "older draft" notes 'Old notes|build=4001'
    if [[ $(grep -n '^release edit' "$temp/log" | head -n 1 | cut -d: -f1) -gt $(grep -n '^release upload' "$temp/log" | cut -d: -f1) ]]; then
        echo "FAIL older draft: assets were replaced before the build was recorded"
        failures=$((failures + 1))
    fi
    published_last "older draft"
fi
if run "same build retry" 0 abc123 'draft\t1' "$(draft 5001)"; then
    expect "same build retry" log '^release upload '
    published_last "same build retry"
fi
if run "newer draft" 1 abc123 'draft\t1' "$(draft 6001)"; then
    expect "newer draft" out 'holds build 6001'
    refute "newer draft" log '^release '
fi
if run "draft without marker" 1 abc123 'draft\t1' 'Hand-written notes\n'; then
    expect "draft without marker" out 'no kanban-release line'
    refute "draft without marker" log '^release '
fi
if FAKE_ASSETS='Kanban-0.1.0.dmg\ndebug.zip' run "draft with other files" 1 abc123 'draft\t1' "$(draft 4001)"; then
    expect "draft with other files" out 'debug.zip'
    refute "draft with other files" log '^release '
fi
if FAKE_TAGGED_AFTER=def456 run "tag moved during a draft upload" 1 abc123 'draft\t1' "$(draft 4001)"; then
    expect "tag moved during a draft upload" log '^release upload '
    refute "tag moved during a draft upload" log 'draft=false'
fi
if FAKE_UPLOAD_FAILS=1 run "upload fails" 1 abc123 'draft\t1' "$(draft 4001)"; then
    refute "upload fails" log 'draft=false'
fi
for notes_in in missing empty; do
    : > "$temp/empty.md"
    if FAKE_NOTES_IN="$temp/$notes_in.md" run "$notes_in notes" 1 abc123 "" ""; then
        expect "$notes_in notes" out 'missing or list no changes'
        refute "$notes_in notes" log .
    fi
done
if run "malformed build number" 1 abc123 "" "" '1+$(id)'; then
    expect "malformed build number" out 'malformed'
    refute "malformed build number" log .
fi
if run "malformed DMG name" 1 abc123 "" "" 5001 'x;id'; then
    expect "malformed DMG name" out 'malformed'
fi

mkdir "$dist"
if TEST_PRERELEASE=false run "stable release without appcast" 1 abc123 "" ""; then
    expect "stable release without appcast" out 'appcast is missing or empty'
    refute "stable release without appcast" log .
fi
printf '<rss/>\n' > "$dist/appcast.xml"
if TEST_PRERELEASE=false run "new stable release" 0 abc123 "" ""; then
    expect "new stable release" log "^release create v0\\.1\\.0 $assets $dist/appcast\\.xml --draft --verify-tag "
    refute "new stable release" log --prerelease
    expect "new stable release" log '^release edit v0\.1\.0 --draft=false$'
fi
if TEST_PRERELEASE=false FAKE_ASSETS='Kanban-0.1.0.dmg\nKanban-0.1.0.dmg.sha256\nappcast.xml' \
        run "stable draft with appcast" 0 abc123 'draft\t1' "$(draft 4001)"; then
    expect "stable draft with appcast" log "^release upload v0\\.1\\.0 $assets $dist/appcast\\.xml --clobber$"
fi
if run "prerelease ignores appcast" 0 abc123 "" ""; then
    refute "prerelease ignores appcast" log 'appcast\.xml'
fi

if ((failures > 0)); then
    printf '%s publish-release.sh check(s) failed.\n' "$failures"
    exit 1
fi
echo "publish-release.sh passed all cases."
