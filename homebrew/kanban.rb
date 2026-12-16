# The release workflow of benny123tw/kanban writes this file to the tap from homebrew/kanban.rb.
# Change it there. The next release overwrites any change made in the tap.
cask "kanban" do
  version "@VERSION@"
  sha256 "@SHA256@"

  url "https://github.com/benny123tw/kanban/releases/download/v#{version}/Kanban-#{version}.dmg"
  name "Kanban"
  desc "Agent-first task tracker for Claude Code and Codex"
  homepage "https://github.com/benny123tw/kanban"

  livecheck do
    url "https://github.com/benny123tw/kanban/releases/latest/download/appcast.xml"
    strategy :sparkle, &:short_version
  end

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: :tahoe

  app "Kanban.app"

  uninstall quit: "io.github.benny123tw.kanban"

  # The agents' hooks run ~/.kanban/bin/kanban-hook, so it must stay until `kan` has removed every hook.
  # Homebrew runs the script first and stops the zap if it fails.
  zap script: {
        executable: "/bin/sh",
        args:       ["-c", 'kan="$HOME/.kanban/bin/kan"; if [ -e "$kan" ]; then "$kan" hooks uninstall --all; fi'],
      },
      trash:  [
        "~/.kanban/bin/.kanban-tools.json",
        "~/.kanban/bin/.kanban-tools.json.kanban-tmp",
        "~/.kanban/bin/.kanban-tools.lock",
        "~/.kanban/bin/.kanban-tools.recovery.json",
        "~/.kanban/bin/.kanban-tools.recovery.json.kanban-tmp",
        "~/.kanban/bin/kan",
        "~/.kanban/bin/kan.kanban-previous",
        "~/.kanban/bin/kan.kanban-tmp",
        "~/.kanban/bin/kanban-hook",
        "~/.kanban/bin/kanban-hook.kanban-previous",
        "~/.kanban/bin/kanban-hook.kanban-tmp",
        "~/Library/Application Support/kanban",
        "~/Library/Caches/io.github.benny123tw.kanban",
        "~/Library/HTTPStorages/io.github.benny123tw.kanban",
        "~/Library/HTTPStorages/io.github.benny123tw.kanban.binarycookies",
        "~/Library/Preferences/io.github.benny123tw.kanban.plist",
      ]

  caveats <<~EOS
    macOS blocks the first launch, because Kanban is not notarized. Open Kanban once,
    then choose Open Anyway in System Settings > Privacy & Security.

    `brew uninstall --zap` uses ~/.kanban/bin/kan to remove Kanban's hooks and
    instructions from your agents. If you deleted kan by hand, check the agent configs
    for `kanban-hook`. If ~/.kanban/instructions.json exists, it lists the files with
    Kanban's instructions. Delete only Kanban's text from them.
  EOS
end
