#!/usr/bin/env bash
set -euo pipefail

app=$1
version=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
dmg="$(dirname "$app")/Kanban-$version.dmg"
temp=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/kanban-dmg.XXXXXXXX")" && pwd -P)
image="$temp/Kanban.dmg"
mount="$temp/mount"
# Find the disk by image path: a signal during attach, or an unmount by someone else, leaves the mount point unreliable.
image_device() {
    hdiutil info | IMAGE="$image" awk '
        /^image-path/ { sub(/^image-path[[:space:]]*:[[:space:]]*/, ""); found = ($0 == ENVIRON["IMAGE"]) }
        found && /^\/dev\/disk[0-9]+[[:space:]]/ { print $1; exit }'
}
cleanup() {
    local device
    device=$(image_device)
    if [[ -n "$device" ]]; then
        hdiutil detach -quiet "$device" || hdiutil detach -quiet -force "$device" || true
    fi
    if [[ -z "$(image_device)" ]] && { [[ ! -d "$mount" ]] || [[ $(stat -f %d "$mount") == $(stat -f %d "$temp") ]]; }; then
        rm -rf "$temp"
    else
        printf 'Could not detach %s; left %s in place.\n' "$device" "$temp" >&2
    fi
}
trap cleanup EXIT
# A copy can be attached while Finder still has the original open.
cp "$dmg" "$image"
mkdir "$mount"
hdiutil attach -quiet -nobrowse -noautoopen -readonly -mountpoint "$mount" "$image"

entries=$(find "$mount" -mindepth 1 -maxdepth 1 ! -name '.*' -exec basename {} \; | sort | paste -sd , -)
if [[ "$entries" != Applications,Kanban.app ]]; then
    printf 'Expected only Applications and Kanban.app in the DMG, found %s\n' "$entries" >&2
    exit 1
fi
for layout in .DS_Store .background.tiff .VolumeIcon.icns; do
    if [[ ! -s "$mount/$layout" ]]; then
        printf 'Expected the install window layout file %s in the DMG.\n' "$layout" >&2
        exit 1
    fi
done
# make-dmg.sh leaves the dmgbuild environment beside the app, with the ds_store and mac_alias readers.
"$(dirname "$app")/dmgbuild-venv/bin/python" scripts/check-dmg-layout.py "$mount" "$app" scripts/dmg-settings.py
if [[ ! -L "$mount/Applications" || $(readlink "$mount/Applications") != /Applications ]]; then
    echo "Expected Applications in the DMG to link to /Applications." >&2
    exit 1
fi
cdhash() {
    local line
    line=$(codesign --display --verbose=3 "$1" 2>&1 | grep '^CDHash=')
    printf '%s\n' "${line#CDHash=}"
}
packaged_hash=$(cdhash "$mount/Kanban.app")
built_hash=$(cdhash "$app")
if [[ -z "$packaged_hash" || "$packaged_hash" != "$built_hash" ]]; then
    echo "The app in the DMG is not the signed release build." >&2
    exit 1
fi
bash scripts/smoke-app.sh "$mount/Kanban.app" release
echo "$(basename "$dmg") holds the signed release build and a link to /Applications."
