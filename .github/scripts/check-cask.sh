#!/usr/bin/env bash
# Installs DMG through the Homebrew cask with the real brew, then checks `brew uninstall` with and without --zap.
# It writes to the real home: agent configs, ~/.kanban, ~/Library, and the login shell's startup file. It runs only
# on a disposable GitHub-hosted runner, and only when that home has no Kanban and no agent configs.
set -euo pipefail

if [[ "${GITHUB_ACTIONS:-}" != true || "${RUNNER_ENVIRONMENT:-}" != github-hosted ]]; then
    echo "check-cask.sh changes the home directory it runs in, so it runs only on a GitHub-hosted runner." >&2
    exit 1
fi
app=/Applications/Kanban.app
data="$HOME/Library/Application Support/kanban"
instructions=("$HOME/.claude/rules/kanban.md" "$HOME/.codex/AGENTS.md")
for path in "$app" "$data" "$HOME/.kanban" "$HOME/.claude/settings.json" "$HOME/.codex/hooks.json" "${instructions[@]}"; do
    if [[ -e "$path" || -L "$path" ]]; then
        echo "::error::$path already exists, so check-cask.sh changes nothing." >&2
        exit 1
    fi
done

dmg="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
scripts=$(cd "$(dirname "$0")" && pwd)
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
unset CLAUDE_CONFIG_DIR CODEX_HOME
# The runner image sets --no-quarantine here, and Homebrew no longer has that option.
unset HOMEBREW_CASK_OPTS
export HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_AUTOREMOVE=1 \
    HOMEBREW_NO_ENV_HINTS=1 HOMEBREW_NO_INSTALL_CLEANUP=1
brew --version

cask=benny123tw/tap/kanban
bin="$HOME/.kanban/bin"
shell_claude="$HOME/claude-from-login-shell"
claude_config="$HOME/.claude/settings.json"
configs=("$claude_config" "$HOME/.codex/hooks.json" "$shell_claude/settings.json")
kept=("$HOME/.kanban/keep" "$bin/my-tool" "$HOME/Library/Application Support/kanban-dev/keep")

fail() {
    echo "::error::$1"
    exit 1
}
step() { printf '\n=== %s (%ss)\n' "$1" "$SECONDS"; }
snapshot() {
    find "$HOME/.kanban" "$HOME/.claude" "$HOME/.codex" "$shell_claude" "$data" -type f -print0 |
        sort -z | xargs -0 shasum -a 256
}
expect_unchanged() {
    if ! diff "$temp/before" <(snapshot); then
        fail "$1 changed files that it must leave alone."
    fi
}
install_cask() {
    brew install --cask "$cask"
    [[ -d "$app" ]] || fail "brew install did not install $app."
}
zapped_paths() { sed -nE 's|^ *"~/(.*)",$|\1|p' "$tap/Casks/kanban.rb"; }
# Adds an empty file or folder for every path in the cask's zap that does not exist yet.
create_zapped_files() {
    local path
    while IFS= read -r path; do
        mkdir -p "$(dirname "$HOME/$path")"
        case "$path" in
            .kanban/* | *.plist | *.binarycookies) touch "$HOME/$path" ;;
            *) mkdir -p "$HOME/$path" && touch "$HOME/$path/file" ;;
        esac
    done < <(zapped_paths)
}
expect_zapped() {
    local path
    [[ ! -e "$app" ]] || fail "The zap left $app."
    while IFS= read -r path; do
        [[ ! -e "$HOME/$path" ]] || fail "The zap left ~/$path."
    done < <(zapped_paths)
    for path in "${kept[@]}"; do
        [[ -e "$path" ]] || fail "The zap deleted $path."
    done
}

step "Put the cask in a local tap"
version=$(basename "$dmg" .dmg)
version=${version#Kanban-}
tap=$(brew --repository benny123tw/tap)
mkdir -p "$tap/Casks"
bash "$scripts/render-cask.sh" "$version" "$(shasum -a 256 "$dmg" | cut -d ' ' -f 1)" > "$tap/Casks/kanban.rb"
brew trust --cask "$cask"

step "Check the cask as the tap will hold it"
brew style --cask "$cask"
brew audit --cask --strict --skip-style "$cask"

# Only the URL differs from the cask in the tap, because this DMG is not published.
sed -i '' "s|^  url \"https://github.com/benny123tw/kanban/releases/download/.*\"\$|  url \"file://$dmg\"|" \
    "$tap/Casks/kanban.rb"
grep -qxF "  url \"file://$dmg\"" "$tap/Casks/kanban.rb" || fail "The cask still points at the published DMG."

step "Install, then connect the agents as the setup guide does"
install_cask
for path in "${kept[@]}"; do
    mkdir -p "$(dirname "$path")"
    touch "$path"
done
# The app writes its tools without the quarantine attribute that Homebrew puts on the app, so leave it out here too.
cp -X "$app/Contents/Helpers/kan" "$app/Contents/Helpers/kanban-hook" "$bin/"
create_zapped_files
for config in "${configs[@]}"; do
    mkdir -p "$(dirname "$config")"
    echo '{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "my-hook"}]}]}}' > "$config"
done
"$bin/kan" hooks install --agent claude --agent codex
CLAUDE_CONFIG_DIR=$shell_claude "$bin/kan" hooks install --agent claude
"$bin/kan" instructions install --agent claude --agent codex
for path in "${instructions[@]}"; do
    [[ -f "$path" ]] || fail "$path has no Kanban instructions to remove."
done
for config in "${configs[@]}"; do
    grep -qF kanban-hook "$config" || fail "$config has no Kanban hooks to remove."
done
login_shell=$(dscl . -read "/Users/$(id -un)" UserShell | awk '{print $2}')
case "$login_shell" in
    */bash) startup="$HOME/.bash_profile" ;;
    */zsh) startup="$HOME/.zshrc" ;;
    *) fail "Unknown login shell $login_shell: set CLAUDE_CONFIG_DIR in the file it reads." ;;
esac
printf '\nexport CLAUDE_CONFIG_DIR="%s"\n' "$shell_claude" >> "$startup"
snapshot > "$temp/before"

step "Uninstall without --zap: only the app goes"
brew uninstall --cask kanban
[[ ! -e "$app" ]] || fail "brew uninstall left $app."
expect_unchanged "brew uninstall"

step "Zap with a config that does not parse: nothing goes"
install_cask
cp "$claude_config" "$temp/settings.json"
echo '{' >> "$claude_config"
snapshot > "$temp/before"
if brew uninstall --cask --zap kanban > "$temp/zap.log" 2>&1; then
    cat "$temp/zap.log"
    fail "The zap succeeded although $claude_config does not parse."
fi
cat "$temp/zap.log"
grep -qF "$claude_config" "$temp/zap.log" || fail "The zap did not name the config to fix."
[[ -d "$app" ]] || fail "The failed zap deleted $app."
expect_unchanged "The failed zap"

step "Fix the config and zap again: every hook and instruction goes, then Kanban's files"
cp "$temp/settings.json" "$claude_config"
brew uninstall --cask --zap kanban
expect_zapped
for config in "${configs[@]}"; do
    if grep -qF kanban-hook "$config"; then fail "The zap left a Kanban hook in $config."; fi
    grep -qF my-hook "$config" || fail "The zap removed a hook that is not Kanban's from $config."
    grep -qF kanban-hook "$config".kanban-backup-* || fail "$config has no backup with its Kanban hooks."
done
for path in "${instructions[@]}" "$HOME/.kanban/instructions.json"; do
    [[ ! -e "$path" ]] || fail "The zap left $path."
done
[[ "$(ls -A "$bin")" == my-tool ]] || fail "~/.kanban/bin holds more than the user's own tool: $(ls -A "$bin")"

step "Zap when kan is already gone"
install_cask
create_zapped_files
rm "$bin/kan"
brew uninstall --cask --zap kanban
expect_zapped

step "The cask passed"
