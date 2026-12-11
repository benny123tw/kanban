#!/usr/bin/env bash
set -euo pipefail

app=$1
codesign --verify --strict "$app"
version=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
out_dir=$(dirname "$app")
dmg="$out_dir/Kanban-$version.dmg"
stage=$(mktemp -d "$out_dir/dmg.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

mkdir "$stage/root"
ditto "$app" "$stage/root/Kanban.app"
ln -s /Applications "$stage/root/Applications"

# hdiutil sometimes fails with "Resource busy" on hosted macOS runners; a retry clears it.
for attempt in 1 2 3; do
    if hdiutil create -quiet -volname Kanban -srcfolder "$stage/root" -fs HFS+ -format UDZO -ov "$stage/Kanban.dmg"; then
        break
    fi
    if ((attempt == 3)); then
        echo "hdiutil create failed three times." >&2
        exit 1
    fi
    sleep 5
done
hdiutil verify -quiet "$stage/Kanban.dmg"
mv -f "$stage/Kanban.dmg" "$dmg"
echo "$dmg"
