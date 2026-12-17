#!/usr/bin/env bash
# Runs `brew style` on the cask as the tap will hold it.
set -euo pipefail

brew=$(command -v brew || echo /home/linuxbrew/.linuxbrew/bin/brew)
export HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_ENV_HINTS=1
cask=benny123tw/tap/kanban
tap=$("$brew" --repository benny123tw/tap)
if [[ -e "$tap" ]]; then
    echo "::error::$tap already exists, so check-cask-style.sh changes nothing." >&2
    exit 1
fi
trap 'rm -rf "$tap"' EXIT
mkdir -p "$tap/Casks"
bash "$(dirname "$0")/render-cask.sh" 1.2.3 "$(printf '%064d' 0)" > "$tap/Casks/kanban.rb"
"$brew" trust --cask "$cask"
"$brew" style --cask "$cask"
