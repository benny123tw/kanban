import KanbanUI
import Testing

@testable import Kanban

@Test(arguments: [
  ("/bin/zsh", LoginShell.zsh, "~/.zshrc", #"export PATH="$HOME/.kanban/bin:$PATH""#),
  ("/bin/bash", .bash, "~/.bash_profile", #"export PATH="$HOME/.kanban/bin:$PATH""#),
  ("/opt/homebrew/bin/fish", .fish, "~/.config/fish/config.fish", "fish_add_path ~/.kanban/bin"),
  (
    "/bin/tcsh", .other("tcsh"), "your shell’s startup file",
    #"export PATH="$HOME/.kanban/bin:$PATH""#
  ),
])
func loginShellUsesTheExecutableBasename(
  path: String, shell: LoginShell, file: String, line: String
) {
  let detected = LiveSetupService.loginShell(from: path)
  #expect(detected == shell)
  #expect(detected.startupFile == file)
  #expect(detected.pathLine == line)
}

@Test func displayPathsAbbreviateOnlyTheSetupHome() {
  let home = "/fixture/my home"
  #expect(
    LiveSetupService.displayPath("\(home)/.codex/hooks.json", home: home) == "~/.codex/hooks.json")
  #expect(
    LiveSetupService.displayPath("\(home)/.claude/settings.json", home: home + "/")
      == "~/.claude/settings.json")
  #expect(LiveSetupService.displayPath("\(home)2/hooks.json", home: home) == "\(home)2/hooks.json")
  #expect(
    LiveSetupService.displayPath("/another/config/hooks.json", home: home)
      == "/another/config/hooks.json")
}

@Test(arguments: [nil, "", ".claude", "~/codex", "/fixture\0/codex"] as [String?])
func configOverridesRejectPathsThatAreNotValidAbsolutePaths(_ path: String?) {
  #expect(LiveSetupService.absolutePath(path) == nil)
}

@Test func configOverridesPreserveAbsolutePaths() {
  let path = "/fixture/config with spaces"
  #expect(LiveSetupService.absolutePath(path) == path)
}
