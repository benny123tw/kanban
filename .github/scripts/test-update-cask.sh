#!/usr/bin/env bash
# Runs update-cask.sh against a stand-in gh and curl that serve canned answers and log every call.
set -euo pipefail

scripts=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$scripts/../.." && pwd)
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
mkdir "$temp/bin"
cat > "$temp/bin/gh" <<'GH'
#!/usr/bin/env bash
printf 'gh %s\n' "$*" | sed 's/ content=[^ ]*//' >> "$FAKE_LOG"
if [[ "$*" != *"--method PUT"* ]]; then
    if [[ ! -f "$FAKE_TAP_FILE" ]]; then
        echo '{"message":"refused"}'
        echo "gh: refused (HTTP $FAKE_GET_STATUS)" >&2
        exit 1
    fi
    jq -n --arg content "$(base64 < "$FAKE_TAP_FILE")" '{sha: "blob1", content: $content}'
    exit 0
fi
if [[ -n "${FAKE_PUT_FAILS:-}" ]]; then
    echo "gh: refused (HTTP 403)" >&2
    exit 1
fi
for arg; do
    if [[ "$arg" == content=* ]]; then base64 --decode <<< "${arg#content=}" > "$FAKE_COMMITTED"; fi
done
echo https://example.invalid/commit
GH
cat > "$temp/bin/curl" <<'CURL'
#!/usr/bin/env bash
url=${!#}
printf 'curl %s\n' "$url" >> "$FAKE_LOG"
if [[ -n "${FAKE_DOWNLOAD_FAILS:-}" ]]; then exit 22; fi
while [[ "$1" != --output ]]; do shift; done
if [[ "$url" == *.sha256 ]]; then
    printf '%s  Kanban.dmg\n' "$FAKE_PUBLISHED_SHA256" > "$2"
else
    printf 'the DMG' > "$2"
fi
CURL
chmod +x "$temp/bin/gh" "$temp/bin/curl"
sha256=$(printf 'the DMG' | shasum -a 256 | cut -d ' ' -f 1)

failures=0
fail() {
    printf 'FAIL %s: %s\n' "$1" "$2"
    failures=$((failures + 1))
}
# run NAME EXPECTED_STATUS VERSION, with the tap's cask in $temp/tap.rb if it has one.
run() {
    local name=$1 expected=$2 version=$3 status=0
    : > "$temp/log"
    rm -f "$temp/committed.rb"
    PATH="$temp/bin:$PATH" FAKE_LOG="$temp/log" FAKE_TAP_FILE="$temp/tap.rb" FAKE_COMMITTED="$temp/committed.rb" \
        FAKE_GET_STATUS="${FAKE_GET_STATUS:-404}" FAKE_PUBLISHED_SHA256="${FAKE_PUBLISHED_SHA256:-$sha256}" \
        TAP_REPO=owner/homebrew-tap VERSION=$version GH_TOKEN="${TEST_TOKEN-token}" \
        bash "$scripts/update-cask.sh" > "$temp/out" 2>&1 || status=$?
    if [[ "$status" != "$expected" ]]; then
        fail "$name" "exit $status, expected $expected"
        sed 's/^/    /' "$temp/out"
        return 1
    fi
}
expect() {
    if ! grep -qE -- "$3" "$temp/$2"; then
        fail "$1" "$2 lacks $3"
        sed 's/^/    /' "$temp/$2"
    fi
}
expect_commit() {
    local name=$1 version=$2
    if ! cmp -s "$temp/committed.rb" <(bash "$scripts/render-cask.sh" "$version" "$sha256"); then
        fail "$name" "the committed cask is not the one for $version"
    fi
}
refute_commit() {
    if [[ -e "$temp/committed.rb" ]] || grep -qF -- '--method PUT' "$temp/log"; then
        fail "$1" "a commit was made"
    fi
}
tap_holds() { bash "$scripts/render-cask.sh" "$1" "$sha256" > "$temp/tap.rb"; }

cask=$(bash "$scripts/render-cask.sh" 0.6.0 "$sha256")
for line in '  version "0.6.0"' "  sha256 \"$sha256\""; do
    grep -qxF -- "$line" <<< "$cask" || fail "rendered cask" "it lacks $line"
done
if grep -qE '@[A-Z0-9]+@' <<< "$cask"; then
    fail "rendered cask" "a placeholder is left"
fi
if command -v ruby > /dev/null && ! ruby -c <<< "$cask" > /dev/null; then
    fail "rendered cask" "it is not valid Ruby"
fi
refuse_to_render() {
    if bash "$scripts/render-cask.sh" "$1" "$2" > /dev/null 2>&1; then
        fail "rendered cask" "it accepted version $1 and SHA-256 $2"
    fi
}
refuse_to_render 0.6.0-rc.1 "$sha256"
refuse_to_render 0.6.0 abc

# The install guide tells people to delete the same tools by hand.
documented=$(sed -n '/cd ~\/\.kanban\/bin && rm -f /,/```/p' "$root/docs/install.md" |
    sed 's/.*rm -f//' | tr -s ' \\`' '\n' | grep . | sort || true)
zapped=$(sed -nE 's|^ *"~/\.kanban/bin/(.*)",$|\1|p' "$root/homebrew/kanban.rb" | sort)
if [[ -z "$zapped" || "$documented" != "$zapped" ]]; then
    fail "tools list" "the cask's zap and step 4 of uninstalling by hand in docs/install.md name different files"
    diff <(printf '%s\n' "$documented") <(printf '%s\n' "$zapped") | sed 's/^/    /' || true
fi

if TEST_TOKEN= run "no token" 1 0.6.0; then
    expect "no token" out '^::error::The HOMEBREW_TAP_TOKEN secret is missing'
    if [[ -s "$temp/log" ]]; then fail "no token" "it made a call"; fi
fi
if run "first release" 0 0.6.0; then
    expect "first release" log '^curl https://github\.com/benny123tw/kanban/releases/download/v0\.6\.0/Kanban-0\.6\.0\.dmg$'
    expect "first release" log '--method PUT repos/owner/homebrew-tap/contents/Casks/kanban\.rb -f message=build\(cask\): update kanban to 0\.6\.0 -f --jq'
    expect_commit "first release" 0.6.0
fi
if FAKE_GET_STATUS=401 run "bad token" 1 0.6.0; then
    expect "bad token" out '::error::Cannot read owner/homebrew-tap'
    refute_commit "bad token"
fi
if FAKE_PUT_FAILS=1 run "read-only token" 1 0.6.0; then
    expect "read-only token" out '::error::GitHub refused the commit'
fi
if FAKE_DOWNLOAD_FAILS=1 run "no published DMG" 1 0.6.0; then
    expect "no published DMG" out '::error::Cannot download'
    refute_commit "no published DMG"
fi
if FAKE_PUBLISHED_SHA256=abc run "wrong checksum" 1 0.6.0; then
    expect "wrong checksum" out 'does not match its published SHA-256'
    refute_commit "wrong checksum"
fi

tap_holds 0.9.0
if run "next release" 0 0.10.0; then
    expect "next release" log '--method PUT .* -f sha=blob1'
    expect_commit "next release" 0.10.0
fi
if run "rerun" 0 0.9.0; then
    expect "rerun" out 'already has this cask'
    refute_commit "rerun"
fi
tap_holds 0.10.0
if run "older release" 0 0.9.0; then
    expect "older release" out '::notice::.*0\.10\.0, newer than 0\.9\.0'
    refute_commit "older release"
fi
tap_holds 0.6.0
echo '# edited in the tap' >> "$temp/tap.rb"
if run "edited cask" 0 0.6.0; then
    expect_commit "edited cask" 0.6.0
fi
echo 'cask "kanban"' > "$temp/tap.rb"
if run "unreadable version" 1 0.6.0; then
    expect "unreadable version" out '::error::Cannot read the version'
    refute_commit "unreadable version"
fi

if ((failures > 0)); then
    printf '%s update-cask.sh check(s) failed.\n' "$failures"
    exit 1
fi
echo "update-cask.sh passed all cases."
