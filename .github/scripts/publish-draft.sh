#!/usr/bin/env bash
# Creates the draft release for TAG, or replaces the assets of its draft, from the DMG in DIST.
# Reads GH_REPO, TAG, GITHUB_SHA, DMG, PRERELEASE, and BUILD_NUMBER; release.yml's publish job sets them.
set -euo pipefail

dist=$1
if [[ ! "$BUILD_NUMBER" =~ ^[1-9][0-9]{0,8}$ || ! "$PRERELEASE" =~ ^(true|false)$ ||
      ! "$DMG" =~ ^Kanban-[0-9]+\.[0-9]+\.[0-9]+\.dmg$ ]]; then
    echo "::error::The build job's outputs are malformed."
    exit 1
fi

check_tag() {
    local tagged
    tagged=$(gh api "repos/$GH_REPO/commits/refs/tags/$TAG" --jq .sha)
    if [[ "$tagged" != "$GITHUB_SHA" ]]; then
        echo "::error::$TAG now points at $tagged, not the built commit $GITHUB_SHA. Rerun the newest run instead."
        exit 1
    fi
}
check_tag

temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
assets=("$dist/$DMG" "$dist/$DMG.sha256")
marker="<!-- kanban-release build=$BUILD_NUMBER commit=$GITHUB_SHA -->"
releases=$(gh api --paginate "repos/$GH_REPO/releases" \
    --jq '.[] | select(.tag_name == env.TAG) | [(if .draft then "draft" else "published" end), .id] | @tsv')
count=$(grep -c . <<< "$releases" || true)
if grep -q '^published' <<< "$releases"; then
    echo "::error::Release $TAG is already published. Tag a new version instead."
    exit 1
elif ((count > 1)); then
    echo "::error::More than one draft release exists for $TAG. Delete the extras first."
    exit 1
elif ((count == 1)); then
    gh api "repos/$GH_REPO/releases/$(cut -f2 <<< "$releases")" --jq .body > "$temp/notes.md"
    held=$(sed -nE 's/^<!-- kanban-release build=([0-9]+) commit=[0-9a-f]+ -->$/\1/p' "$temp/notes.md" | tail -n 1)
    if [[ -n "$held" ]] && ((held > BUILD_NUMBER)); then
        echo "::error::The $TAG draft holds build $held, newer than this run's $BUILD_NUMBER."
        exit 1
    fi
    kept=$(awk '/^<!-- kanban-release build=/ { next }
        /^[[:space:]]*$/ { blank = blank $0 "\n"; next }
        { printf "%s%s\n", blank, $0; blank = "" }' "$temp/notes.md")
    if [[ -n "$kept" ]]; then
        printf '%s\n\n%s\n' "$kept" "$marker" > "$temp/notes.new"
    else
        printf '%s\n' "$marker" > "$temp/notes.new"
    fi
    # Record the build before replacing assets, so an older rerun is refused even if the upload fails.
    gh release edit "$TAG" --notes-file "$temp/notes.new" --prerelease="$PRERELEASE"
    gh release upload "$TAG" "${assets[@]}" --clobber
else
    printf 'Kanban %s for Apple silicon Macs on macOS 26. Check the download against %s.\n\n%s\n' \
        "$TAG" "$DMG.sha256" "$marker" > "$temp/notes.new"
    flags=(--draft --verify-tag --title "$TAG" --notes-file "$temp/notes.new")
    if [[ "$PRERELEASE" == true ]]; then
        flags+=(--prerelease)
    fi
    gh release create "$TAG" "${assets[@]}" "${flags[@]}"
fi
check_tag
