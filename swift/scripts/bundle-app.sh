#!/usr/bin/env bash
set -euo pipefail

executable=$1
app=$2
helpers=$3
flavor=$4
case "$flavor" in
    release|dev) ;;
    *) printf 'Expected release or dev as the flavor, got %s.\n' "$flavor" >&2; exit 1 ;;
esac
build_dir=$(dirname "$app")
mkdir -p "$build_dir"
stage=$(mktemp -d "$build_dir/app.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

bundle="$stage/$(basename "$app")"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Helpers" "$bundle/Contents/Resources" "$bundle/Contents/Frameworks"
binary="$bundle/Contents/MacOS/Kanban"
install -m 755 "$executable" "$binary"
install_name_tool -add_rpath '@executable_path/../Frameworks' "$binary"
framework="$bundle/Contents/Frameworks/Sparkle.framework"
ditto "$(dirname "$executable")/Sparkle.framework" "$framework"
sparkle="$framework/Versions/Current"
for code in "$sparkle/Autoupdate" "$sparkle/Updater.app" "$sparkle"/XPCServices/*.xpc "$framework"; do
    codesign --force -s - "$code"
done
install -m 644 Info.plist "$bundle/Contents/Info.plist"
icon_source=Resources/AppIcon.png
[[ "$flavor" == dev ]] && icon_source=Resources/AppIcon-Dev.png
iconset="$stage/AppIcon.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon_source" --out "$iconset/icon_${size}x${size}.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) "$icon_source" --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/AppIcon.icns"
install -m 644 Resources/Intro.m4a Resources/ThirdPartyNotices.txt "$bundle/Contents/Resources/"
if [[ "$flavor" == dev ]]; then
    # The app recognizes this identifier and keeps to its own data, tools, and hooks (DevSandbox.swift).
    plutil -replace CFBundleIdentifier -string io.github.benny123tw.kanban.dev "$bundle/Contents/Info.plist"
    plutil -replace CFBundleName -string "Kanban Dev" "$bundle/Contents/Info.plist"
    for key in SUAllowsAutomaticUpdates SUEnableAutomaticChecks SUFeedURL SUPublicEDKey SUScheduledCheckInterval; do
        plutil -remove "$key" "$bundle/Contents/Info.plist"
    done
fi
metadata=$(cargo metadata --no-deps --format-version 1 --manifest-path ../Cargo.toml)
version=
count=$(plutil -extract packages raw -o - - <<< "$metadata")
for ((i = 0; i < count; i++)); do
    if [[ $(plutil -extract "packages.$i.name" raw -o - - <<< "$metadata") == kanban-cli ]]; then
        version=$(plutil -extract "packages.$i.version" raw -o - - <<< "$metadata")
    fi
done
if [[ -z "$version" ]]; then
    echo "cargo metadata lists no kanban-cli package." >&2
    exit 1
fi
# Apple requires numeric versions; a prerelease suffix belongs in the release tag, not here.
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    printf 'The workspace version must be X.Y.Z for CFBundleShortVersionString, got %s.\n' "$version" >&2
    exit 1
fi
build_number=${KANBAN_BUILD_NUMBER:-0}
if [[ ! "$build_number" =~ ^[0-9]+$ ]]; then
    printf 'KANBAN_BUILD_NUMBER must be a nonnegative integer, got %s.\n' "$build_number" >&2
    exit 1
fi
plutil -insert CFBundleShortVersionString -string "$version" "$bundle/Contents/Info.plist"
plutil -insert CFBundleVersion -string "$build_number" "$bundle/Contents/Info.plist"
for name in kan kanban-hook; do
    helper="$bundle/Contents/Helpers/$name"
    install -m 755 "$helpers/$name" "$helper"
    codesign --force -s - "$helper"
done
codesign --force -s - "$bundle"
codesign --verify --strict --deep "$bundle"

rm -rf "$app"
mv "$bundle" "$app"
