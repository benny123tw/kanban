#!/usr/bin/env bash
# Prints the Homebrew cask for VERSION, whose DMG has the checksum SHA256.
set -euo pipefail

version=$1
sha256=$2
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ || ! "$sha256" =~ ^[0-9a-f]{64}$ ]]; then
    echo "::error::The cask needs a version X.Y.Z and a SHA-256, got '$version' and '$sha256'." >&2
    exit 1
fi
sed -e "s/@VERSION@/$version/" -e "s/@SHA256@/$sha256/" "$(dirname "$0")/../../homebrew/kanban.rb"
