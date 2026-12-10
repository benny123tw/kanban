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
codesign --verify --strict "$bundle"

rm -rf "$app"
mv "$bundle" "$app"
