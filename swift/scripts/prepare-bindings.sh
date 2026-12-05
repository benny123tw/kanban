#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
    echo "Kanban's Swift package requires an Apple silicon Mac and full Xcode." >&2
    exit 1
fi

profile=$1
case "$profile" in
    debug|release) ;;
    *) echo "Expected debug or release, got $profile." >&2; exit 1 ;;
esac

target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=26.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
artifacts="$CARGO_TARGET_DIR/$target"
generated="swift/.generated/$profile"

cargo build --locked -p kanban-ffi --target "$target"
if [[ "$profile" == release ]]; then
    cargo build --locked -p kanban-ffi --target "$target" --release
fi

mkdir -p swift/.generated
stage=$(mktemp -d "$PWD/swift/.generated/staging.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

# The XCFramework holds a plain archive. Generate a Clang module for its adjacent headers.
cargo run --locked -p uniffi-bindgen --bin uniffi-bindgen-swift -- \
    "$artifacts/debug/libkanban_ffi.dylib" "$stage" \
    --swift-sources --headers --modulemap \
    --module-name KanbanBindingsFFI --modulemap-filename module.modulemap \
    --metadata-no-deps

archive="$artifacts/$profile/libkanban_ffi.a"
framework=KanbanBindingsFFI.xcframework
installed="$generated/$framework/macos-arm64"
if cmp -s "$stage/KanbanBindings.swift" "$generated/Sources/KanbanBindings.swift" &&
    cmp -s "$stage/KanbanBindingsFFI.h" "$installed/Headers/KanbanBindingsFFI.h" &&
    cmp -s "$stage/module.modulemap" "$installed/Headers/module.modulemap" &&
    cmp -s "$archive" "$installed/libkanban_ffi.a"; then
    exit 0
fi

mkdir "$stage/Sources" "$stage/Headers"
mv "$stage/KanbanBindings.swift" "$stage/Sources/"
mv "$stage/KanbanBindingsFFI.h" "$stage/module.modulemap" "$stage/Headers/"
xcodebuild -create-xcframework -library "$archive" -headers "$stage/Headers" \
    -output "$stage/$framework"
rm -rf "$stage/Headers"

rm -rf "$generated"
mv "$stage" "$generated"
