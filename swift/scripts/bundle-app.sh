#!/usr/bin/env bash
set -euo pipefail

executable=$1
app=$2
helpers=$3
build_dir=$(dirname "$app")
mkdir -p "$build_dir"
stage=$(mktemp -d "$build_dir/app.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

bundle="$stage/Kanban.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Helpers"
install -m 755 "$executable" "$bundle/Contents/MacOS/Kanban"
install -m 644 Info.plist "$bundle/Contents/Info.plist"
# The workspace version is the only version; kan and kanban-hook print the same one.
version=$(cargo metadata --no-deps --format-version 1 --manifest-path ../Cargo.toml |
    plutil -extract packages.0.version raw -o - -)
plutil -insert CFBundleShortVersionString -string "$version" "$bundle/Contents/Info.plist"
plutil -insert CFBundleVersion -string "${KANBAN_BUILD_NUMBER:-0}" "$bundle/Contents/Info.plist"
for name in kan kanban-hook; do
    helper="$bundle/Contents/Helpers/$name"
    install -m 755 "$helpers/$name" "$helper"
    codesign --force -s - "$helper"
done
codesign --force -s - "$bundle"
codesign --verify --strict "$bundle"

rm -rf "$app"
mv "$bundle" "$app"
