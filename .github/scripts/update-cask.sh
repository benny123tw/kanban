#!/usr/bin/env bash
# Commits the cask for VERSION to TAP_REPO's default branch, unless the tap already holds that cask or a newer one.
# Reads TAP_REPO, VERSION, and GH_TOKEN, a token that can write TAP_REPO's contents; release.yml's cask job sets them.
set -euo pipefail

scripts=$(dirname "$0")
endpoint="repos/$TAP_REPO/contents/Casks/kanban.rb"
fail() {
    echo "::error::$1 Release v$VERSION is published and unaffected."
    exit 1
}
if [[ -z "${GH_TOKEN:-}" ]]; then
    fail "The HOMEBREW_TAP_TOKEN secret is missing, so $TAP_REPO still has the previous cask. Add the secret as docs/release-plan.md says, then rerun this job."
fi

temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT

# GitHub refuses a write whose blob is no longer the file's, so a release that runs at the same time is not overwritten.
blob=
if gh api "$endpoint" > "$temp/current.json" 2> "$temp/error"; then
    blob=$(jq -er .sha "$temp/current.json")
    jq -er .content "$temp/current.json" | base64 --decode > "$temp/current.rb"
    held=$(sed -nE 's/^  version "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$temp/current.rb")
    if [[ -z "$held" ]]; then
        fail "Cannot read the version of Casks/kanban.rb in $TAP_REPO, so it may be newer. Check that file, then rerun this job."
    fi
    newest=$(printf '%s\n' "$held" "$VERSION" | sort -V | tail -n 1)
    if [[ "$held" != "$VERSION" && "$newest" == "$held" ]]; then
        echo "::notice::$TAP_REPO already has Kanban $held, newer than $VERSION. Nothing to do."
        exit 0
    fi
elif ! grep -qF 'HTTP 404' "$temp/error"; then
    cat "$temp/error" >&2
    fail "Cannot read $TAP_REPO. Check that HOMEBREW_TAP_TOKEN has not expired, then rerun this job."
fi

url=$(sed -nE 's/^  url "(.*)"$/\1/p' "$scripts/../../homebrew/kanban.rb" | sed "s/#{version}/$VERSION/g")
for suffix in "" .sha256; do
    if ! curl --fail --silent --show-error --location --retry 3 --output "$temp/Kanban.dmg$suffix" "$url$suffix"; then
        fail "Cannot download $url$suffix, so the cask was not changed. Rerun this job."
    fi
done
sha256=$(shasum -a 256 "$temp/Kanban.dmg" | cut -d ' ' -f 1)
if [[ "$(cut -d ' ' -f 1 "$temp/Kanban.dmg.sha256")" != "$sha256" ]]; then
    fail "$url does not match its published SHA-256, so the cask was not changed."
fi

bash "$scripts/render-cask.sh" "$VERSION" "$sha256" > "$temp/kanban.rb"
if [[ -n "$blob" ]] && cmp -s "$temp/current.rb" "$temp/kanban.rb"; then
    echo "$TAP_REPO already has this cask for Kanban $VERSION."
    exit 0
fi
fields=(-f "message=build(cask): update kanban to $VERSION" -f "content=$(base64 < "$temp/kanban.rb" | tr -d '\n')")
if [[ -n "$blob" ]]; then
    fields+=(-f "sha=$blob")
fi
if ! gh api --method PUT "$endpoint" "${fields[@]}" --jq .commit.html_url; then
    fail "GitHub refused the commit to $TAP_REPO. Check that the repository exists and that HOMEBREW_TAP_TOKEN has Contents read and write on it, then rerun this job."
fi
