#!/usr/bin/env bash
set -euo pipefail

executable=$1
app=$2
build_dir=$(dirname "$app")
mkdir -p "$build_dir"
stage=$(mktemp -d "$build_dir/app.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

bundle="$stage/Kanban.app"
mkdir -p "$bundle/Contents/MacOS"
install -m 755 "$executable" "$bundle/Contents/MacOS/Kanban"
install -m 644 Info.plist "$bundle/Contents/Info.plist"
codesign --force -s - "$bundle"
codesign --verify --strict "$bundle"

rm -rf "$app"
mv "$bundle" "$app"
