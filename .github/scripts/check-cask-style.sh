#!/usr/bin/env bash
set -euo pipefail

brew=$(command -v brew || echo /home/linuxbrew/.linuxbrew/bin/brew)
export HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_ENV_HINTS=1
cask=benny123tw/tap/kanban
tap=$("$brew" --repository benny123tw/tap)
if [[ -e "$tap" || -L "$tap" ]]; then
    echo "::error::$tap already exists, so check-cask-style.sh changes nothing." >&2
    exit 1
fi
mkdir -p "$(dirname "$tap")"
mkdir "$tap"
trap 'rm -rf "$tap"' EXIT
mkdir "$tap/Casks"
bash "$(dirname "$0")/render-cask.sh" 1.2.3 "$(printf '%064d' 0)" > "$tap/Casks/kanban.rb"
# Without HOMEBREW_DEVELOPER, `brew style` turns developer mode on for good.
HOMEBREW_DEVELOPER=1 "$brew" style --cask "$cask"
