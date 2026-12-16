import Foundation
import KanbanBindings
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

@Test(arguments: [
  (LoginShell.zsh, "-lic"), (.bash, "-lc"), (.fish, "-lc"), (.other("tcsh"), "-lc"),
])
func shellProbeUsesInteractiveLoginOnlyForZsh(_ shell: LoginShell, _ flag: String) {
  let command = "command -v kan"
  #expect(LiveSetupService.probeArguments(for: shell, command: command) == [flag, command])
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

@Test func configProbeReadsExactlyTheFieldsAfterTheLastMarker() {
  let earlierFrame = "startup\0KANBAN-SETUP\0/old/claude\0/old/codex\0"
  let lastFrame = "\0KANBAN-SETUP\0\0/new/codex/KANBAN-SETUP\0"
  let output = Data((earlierFrame + lastFrame).utf8)
  let overrides = LiveSetupService.parseConfigOverrides(output)
  #expect(overrides == .init(claude: nil, codex: "/new/codex/KANBAN-SETUP"))
  #expect(LiveSetupService.parseConfigOverrides(Data("\0KANBAN-SETUP\0\0\0".utf8)) == .init())
}

@Test(arguments: [
  "/claude\0/codex\0",
  "\0KANBAN-SETUP\0/claude\0",
  "\0KANBAN-SETUP\0/claude\0/codex",
  "\0KANBAN-SETUP\0/claude\0/codex\0trailer\0",
  "\0KANBAN-SETUP\0/claude\0/codex\0\0KANBAN-SETUP\0",
])
func configProbeRejectsMissingOrMalformedFrames(_ output: String) {
  #expect(LiveSetupService.parseConfigOverrides(Data(output.utf8)) == nil)
}

@MainActor
@Test(arguments: ["", "./fixture", "~/fixture", "/fixture\0/home"])
func invalidSetupHomeDisablesToolAndHookOperations(_ home: String) async {
  let service = setupService(home: home)
  let message = "KANBAN_SETUP_HOME must be an absolute path"

  #expect(await service.toolStatus().map(\.state) == [.notInstalled, .notInstalled])
  #expect(await service.installTools(replace: true).map(\.state) == [.failed(message), .failed(message)])
  #expect(await service.checkPath() == .failed)

  let status = await service.agentStatus()
  #expect(status.map(\.agent) == [.claude, .codex])
  #expect(status.map(\.availability) == [.invalid, .invalid])
  #expect(status.map(\.error) == [message, message])
  #expect(status.allSatisfy { $0.filePath.isEmpty })

  let installed = await service.installHooks([.codex])
  #expect(installed == [status[1]])

  let workflow = await service.agentWorkflow()
  #expect(!workflow.toolsAreCurrent)
  #expect(workflow.agents.map(\.state) == [.invalid, .invalid] && workflow.agents.map(\.message) == [message, message])
  let change = InstructionsChange(kind: .add, text: "", diff: "", backupPath: nil, token: "", timestampMs: 0)
  #expect(await service.installInstructions(.codex, change).error == message)
  #expect(await service.uninstallInstructions(.codex).error == message)
}

@MainActor
@Test func instructionsAreAppliedAsPreviewedAndRemovedAgain() async throws {
  let files = FileManager.default
  let home = files.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent("instructions-\(UUID())")
  defer { try? files.removeItem(at: home) }
  let agentsFile = home.appendingPathComponent(".codex/AGENTS.md")
  try files.createDirectory(at: agentsFile.deletingLastPathComponent(), withIntermediateDirectories: true)
  let mine = "# Mine\n"
  try mine.write(to: agentsFile, atomically: true, encoding: .utf8)
  let service = setupService(home: home.path)

  var workflow = await service.agentWorkflow()
  #expect(!workflow.toolsAreCurrent)
  #expect(workflow.kanPath.hasSuffix("/.kanban/bin/kan") && workflow.kanPath.hasPrefix("/"))
  #expect(workflow.agents.map(\.state) == [.notFound, .notAdded])
  #expect(workflow.agents[1].filePath == "~/.codex/AGENTS.md")
  let stale = try #require(workflow.agents[1].change)
  #expect(stale.backupPath?.hasPrefix("~/.codex/AGENTS.md.kanban-backup-") == true)

  let edited = mine + "More\n"
  try edited.write(to: agentsFile, atomically: true, encoding: .utf8)
  let refused = await service.installInstructions(.codex, stale)
  #expect(refused.error?.contains("~/.codex/AGENTS.md") == true)
  #expect(try String(contentsOf: agentsFile, encoding: .utf8) == edited)

  workflow = await service.agentWorkflow()
  let fresh = try #require(workflow.agents[1].change)
  let installed = await service.installInstructions(.codex, fresh)
  #expect(installed == InstructionsResult(backupPath: fresh.backupPath, kept: nil, error: nil))
  #expect(try String(contentsOf: agentsFile, encoding: .utf8).hasPrefix(edited))
  #expect(await service.agentWorkflow().agents[1].state == .added)

  let removed = await service.uninstallInstructions(.codex)
  #expect(removed.error == nil && removed.kept == nil)
  #expect(try String(contentsOf: agentsFile, encoding: .utf8) == edited)
}

@MainActor
@Test func absoluteSetupHomeUsesTheStandardizedDirectory() async throws {
  let files = FileManager.default
  let root = files.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
  let home = root.appendingPathComponent("home", isDirectory: true)
  try files.createDirectory(at: home, withIntermediateDirectories: true)
  defer { try? files.removeItem(at: root) }
  try files.createDirectory(
    at: root.appendingPathComponent("other"), withIntermediateDirectories: false)
  try files.createSymbolicLink(at: root.appendingPathComponent("alias"), withDestinationURL: home)

  let service = setupService(home: "\(root.path)/other/../alias")
  let status = await service.agentStatus()
  let canonicalHome = home.resolvingSymlinksInPath().path
  #expect(
    status.map(\.filePath) == [
      "\(canonicalHome)/.claude/settings.json", "\(canonicalHome)/.codex/hooks.json",
    ])
  #expect(status.map(\.displayPath) == ["~/.claude/settings.json", "~/.codex/hooks.json"])
}

@MainActor
private func setupService(home: String) -> LiveSetupService {
  LiveSetupService(
    notifications: SystemNotifications(
      readStatus: { .notDetermined }, requestPermission: {}, delivery: AuthorizedDelivery { _ in }),
    environment: ["KANBAN_SETUP_HOME": home])
}

@Test func theProbeReadsAnyNumberOfVariablesAfterTheLastMarker() {
  let output = Data("noise\0KANBAN-SETUP\0stale\0KANBAN-SETUP\0/usr/bin:/Users/me/.kanban/bin\0".utf8)
  #expect(LiveSetupService.parseProbe(output, count: 1) == ["/usr/bin:/Users/me/.kanban/bin"])
  #expect(LiveSetupService.parseProbe(output, count: 2) == nil)
  #expect(LiveSetupService.parseProbe(Data("\0KANBAN-SETUP\0a\0b".utf8), count: 2) == nil)
}

@Test func settingsShowsTheSetupHomeAsTilde() {
  let home = "/Users/me"
  let report = HealthReport(
    dataDir: "/Users/me/data", dataDirExists: true, logFiles: [], badEventLines: 0, badTaskLines: 0,
    agents: [AgentHealth(agent: .claude, configPath: "/Users/me/.claude/settings.json", hookState: .connected, lastEventMs: nil)],
    tools: [ToolHealth(name: "kan", path: "/Users/me/.kanban/bin/kan", present: true, executable: true, matchesApp: true)],
    path: PathHealth(source: "your login shell (zsh)", kan: "/Users/me2/bin/kan"),
    findings: [
      HealthFinding(level: .warning, code: "bin_not_on_path", message: "/Users/me/.kanban/bin is not on PATH, so kan there runs /Users/me2/bin/kan."),
      HealthFinding(level: .info, code: "agent_not_set_up", message: "Codex is not set up on this Mac: /Volumes/Backup/Users/me/.codex does not exist."),
    ])

  let shown = LiveSetupService.displayReport(report, home: home)

  #expect(shown.findings[0].message == "~/.kanban/bin is not on PATH, so kan there runs /Users/me2/bin/kan.")
  #expect(shown.findings[1].message == "Codex is not set up on this Mac: /Volumes/Backup/Users/me/.codex does not exist.")
  #expect(shown.agents[0].configPath == "~/.claude/settings.json")
  #expect(shown.tools[0].path == "~/.kanban/bin/kan")
  #expect(shown.path?.kan == "/Users/me2/bin/kan")
}

private func assessment(_ state: ToolsState, record: ToolRecord? = nil) -> ToolsAssessment {
  ToolsAssessment(state: state, files: [], record: record, recordMatches: record != nil)
}

private let build1 = BundleVersion(version: "0.1.0", build: 1001)
private let build2 = BundleVersion(version: "0.1.0", build: 2001)

@Test func settingsSaysWhatTheLaunchUpdateChanged() {
  let summary = LiveSetupService.summary(
    assessment(.current, record: ToolRecord(installed: build2, updatedFrom: build1)), launch: nil)
  #expect(summary.line == "Kanban 0.1.0 (build 2001), updated automatically from Kanban 0.1.0 (build 1001).")
  #expect(!summary.needsReplace)
}

@Test(arguments: [ToolsState.notRecorded, .changed, .notAFile, .notNewer, .upgradable, .interrupted])
func pairsKanbanLeavesAloneOfferReplaceTools(_ state: ToolsState) {
  let summary = LiveSetupService.summary(
    assessment(state, record: ToolRecord(installed: build1, updatedFrom: nil)), launch: nil)
  #expect(summary.needsReplace)
}

@Test func aFailedLaunchUpdateIsReported() {
  let summary = LiveSetupService.summary(
    assessment(.upgradable, record: ToolRecord(installed: build1, updatedFrom: nil)),
    launch: .failure("I/O error"))
  #expect(summary.line.hasSuffix("At launch: I/O error"))
}

@Test func theBundleVersionNeedsAWholeBuildNumber() {
  #expect(
    LiveSetupService.bundleVersion(["CFBundleShortVersionString": "0.1.0", "CFBundleVersion": "2001"])
      == build2)
  #expect(LiveSetupService.bundleVersion(["CFBundleShortVersionString": "0.1.0", "CFBundleVersion": "2.1"]) == nil)
  #expect(LiveSetupService.bundleVersion([:]) == nil)
}

@Test(arguments: [ToolsState.current, .missing, .noSource, .linkedFolder])
func pairsWithNothingToReplaceOfferNoReplaceTools(_ state: ToolsState) {
  #expect(!LiveSetupService.summary(assessment(state), launch: nil).needsReplace)
}

@Test func aRecordThatNamesOtherFilesIsNotShownAsTheInstall() {
  let summary = LiveSetupService.summary(
    ToolsAssessment(
      state: .current, files: [], record: ToolRecord(installed: build1, updatedFrom: nil), recordMatches: false),
    launch: nil)
  #expect(summary.line.hasPrefix("Match this app, but Kanban has no record"))
}
