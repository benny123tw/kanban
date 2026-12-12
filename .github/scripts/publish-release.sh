#!/usr/bin/env bash
# Publishes the release for TAG with the DMG in DIST and the notes in NOTES. A release is first
# created as a draft, or a draft left by an earlier run is updated, and is published only once its
# assets are uploaded and TAG still names the built commit.
# Reads GH_REPO, TAG, GITHUB_SHA, DMG, PRERELEASE, and BUILD_NUMBER; release.yml's publish job sets them.
set -euo pipefail

dist=$1
notes=$2
if [[ ! "$BUILD_NUMBER" =~ ^[1-9][0-9]{0,8}$ || ! "$PRERELEASE" =~ ^(true|false)$ ||
      ! "$DMG" =~ ^Kanban-[0-9]+\.[0-9]+\.[0-9]+\.dmg$ ]]; then
    echo "::error::The build job's outputs are malformed."
    exit 1
fi
if ! body=$(cat "$notes") || ! grep -q '^- ' <<< "$body"; then
    echo "::error::The release notes in $notes are missing or list no changes."
    exit 1
fi
assets=("$dist/$DMG" "$dist/$DMG.sha256")
asset_names=(-e "$DMG" -e "$DMG.sha256")
if [[ "$PRERELEASE" == false ]]; then
    if [[ ! -s "$dist/appcast.xml" ]]; then
        echo "::error::The stable release appcast is missing or empty."
        exit 1
    fi
    assets+=("$dist/appcast.xml")
    asset_names+=(-e appcast.xml)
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
marker="<!-- kanban-release build=$BUILD_NUMBER commit=$GITHUB_SHA -->"
printf '%s\n\n%s\n' "$body" "$marker" > "$temp/notes.new"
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
    id=$(cut -f2 <<< "$releases")
    held=$(gh api "repos/$GH_REPO/releases/$id" --jq .body |
        sed -nE 's/^<!-- kanban-release build=([0-9]+) commit=[0-9a-f]+ -->$/\1/p' | tail -n 1)
    names=$(gh api "repos/$GH_REPO/releases/$id" --jq '.assets[].name')
    others=$(grep -vxF "${asset_names[@]}" <<< "$names" || true)
    if [[ -z "$held" ]]; then
        echo "::error::The $TAG draft has no kanban-release line, so its build is unknown. Delete the draft first."
        exit 1
    elif [[ -n "$others" ]]; then
        echo "::error::The $TAG draft holds other files that would be published: $others. Delete them first."
        exit 1
    elif ((held > BUILD_NUMBER)); then
        echo "::error::The $TAG draft holds build $held, newer than this run's $BUILD_NUMBER."
        exit 1
    fi
    # Record the build before replacing assets, so an older rerun is refused even if the upload fails.
    gh release edit "$TAG" --notes-file "$temp/notes.new" --prerelease="$PRERELEASE"
    gh release upload "$TAG" "${assets[@]}" --clobber
else
    flags=(--draft --verify-tag --title "$TAG" --notes-file "$temp/notes.new")
    if [[ "$PRERELEASE" == true ]]; then
        flags+=(--prerelease)
    fi
    gh release create "$TAG" "${assets[@]}" "${flags[@]}"
fi
check_tag
gh release edit "$TAG" --draft=false
