import Foundation
import KanbanBindings
import KanbanUI
import Synchronization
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
  #expect(await service.uninstallInstructions(.codex, InstalledInstructions(text: "", token: "")).error == message)
}

/// What the login shell answers, or nil when it does not.
private final class LoginShellAnswer: Sendable {
  let overrides = Mutex<LiveSetupService.ConfigOverrides?>(.init())
}

/// A temporary home with Codex in it, and an app whose tools are two text files.
@MainActor
private struct CodexHome {
  let root: URL
  let service: LiveSetupService
  let loginShell = LoginShellAnswer()
  var home: URL { root.appendingPathComponent("home") }
  var agentsFile: URL { home.appendingPathComponent(".codex/AGENTS.md") }
  var kan: URL { home.appendingPathComponent(".kanban/bin/kan") }

  init(agentsFile text: String) async throws {
    let files = FileManager.default
    root = files.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent("instructions-\(UUID())")
    let helpers = root.appendingPathComponent("Helpers")
    try files.createDirectory(at: helpers, withIntermediateDirectories: true)
    for tool in ["kan", "kanban-hook"] {
      let data = Data("the app's \(tool)".utf8)
      let path = helpers.appendingPathComponent(tool).path
      #expect(files.createFile(atPath: path, contents: data, attributes: [.posixPermissions: 0o755]))
    }
    service = setupService(home: root.appendingPathComponent("home").path, sourceDir: helpers.path) {
      [loginShell] in loginShell.overrides.withLock { $0 }
    }
    try files.createDirectory(at: agentsFile.deletingLastPathComponent(), withIntermediateDirectories: true)
    try write(text)
  }

  func write(_ text: String) throws { try text.write(to: agentsFile, atomically: true, encoding: .utf8) }
  func read() throws -> String { try String(contentsOf: agentsFile, encoding: .utf8) }
  func codex() async -> AgentInstructions { await service.agentWorkflow().agents[1] }
  func remove() { try? FileManager.default.removeItem(at: root) }
}

@MainActor
@Test func instructionsAreAppliedAsPreviewedAndRemovedAgain() async throws {
  let mine = "# Mine\n"
  let setup = try await CodexHome(agentsFile: mine)
  defer { setup.remove() }
  let service = setup.service

  #expect(await !service.agentWorkflow().toolsAreCurrent)
  #expect(await service.installTools(replace: false).map(\.state) == [.installed, .installed])
  let workflow = await service.agentWorkflow()
  #expect(workflow.toolsAreCurrent)
  #expect(workflow.kanPath == setup.kan.path)
  #expect(workflow.agents.map(\.state) == [.notFound, .notAdded])
  #expect(workflow.agents[1].filePath == "~/.codex/AGENTS.md")
  let stale = try #require(workflow.agents[1].change)
  #expect(stale.backupPath?.hasPrefix("~/.codex/AGENTS.md.kanban-backup-") == true)

  let edited = mine + "More\n"
  try setup.write(edited)
  let refused = await service.installInstructions(.codex, stale)
  #expect(refused.error?.contains("~/.codex/AGENTS.md") == true)
  #expect(try setup.read() == edited)

  let fresh = try #require(await setup.codex().change)
  let installed = await service.installInstructions(.codex, fresh)
  #expect(installed == InstructionsResult(backupPath: fresh.backupPath, error: nil))
  #expect(try setup.read().hasPrefix(edited))
  let added = await setup.codex()
  #expect(added.state == .added && added.installed?.text == fresh.text)

  try FileManager.default.removeItem(at: setup.kan)
  try setup.write(setup.read() + "Even more\n")
  let outdated = await service.uninstallInstructions(.codex, try #require(added.installed))
  #expect(outdated.error?.contains("~/.codex/AGENTS.md") == true)
  #expect(await setup.codex().state == .added)

  let confirmed = try #require(await setup.codex().installed)
  #expect(await service.uninstallInstructions(.codex, confirmed).error == nil)
  #expect(try setup.read() == edited + "Even more\n")
}

@MainActor
@Test(arguments: [InstructionsChangeKind.add, .adopt], [nil, "another kan"])
func toolsThatChangedSinceThePreviewStopAnInstall(_ kind: InstructionsChangeKind, _ other: String?) async throws {
  let setup = try await CodexHome(agentsFile: "# Mine\n")
  defer { setup.remove() }
  let service = setup.service
  _ = await service.installTools(replace: false)
  if kind == .adopt { try setup.write(#require(await setup.codex().change).text) }
  let before = try setup.read()
  let change = try #require(await setup.codex().change)
  #expect(change.kind == kind)

  try FileManager.default.removeItem(at: setup.kan)
  try other?.write(to: setup.kan, atomically: true, encoding: .utf8)
  let refused = await service.installInstructions(.codex, change)
  #expect(refused == InstructionsResult(backupPath: nil, error: LiveSetupService.otherToolsMessage))
  #expect(try setup.read() == before)
  let record = setup.home.appendingPathComponent(".kanban/instructions.json").path
  #expect(!FileManager.default.fileExists(atPath: record))

  _ = await service.installTools(replace: true)
  #expect(await service.installInstructions(.codex, change).error == nil)
  #expect(await setup.codex().state == .added)
}

@MainActor
@Test(arguments: [InstructionsChangeKind.add, .adopt, nil])
func aCodexHomeThatChangedSinceTheReadingStopsTheChange(_ kind: InstructionsChangeKind?) async throws {
  let mine = "# Mine\n"
  let setup = try await CodexHome(agentsFile: mine)
  defer { setup.remove() }
  let service = setup.service
  _ = await service.installTools(replace: false)
  let added = try #require(await setup.codex().change)
  if kind == .adopt { try setup.write(added.text) }
  if kind == nil { #expect(await service.installInstructions(.codex, added).error == nil) }
  let shown = await setup.codex()
  #expect(shown.change?.kind == kind)
  let before = try setup.read()

  let work = setup.home.appendingPathComponent("work")
  try FileManager.default.createDirectory(at: work, withIntermediateDirectories: false)
  let workFile = work.appendingPathComponent("AGENTS.md")
  try mine.write(to: workFile, atomically: true, encoding: .utf8)
  setup.loginShell.overrides.withLock { $0 = .init(codex: work.path) }
  let refused =
    if let change = shown.change {
      await service.installInstructions(.codex, change)
    } else {
      await service.uninstallInstructions(.codex, try #require(shown.installed))
    }
  #expect(refused.error != nil && refused.backupPath == nil)
  #expect(try setup.read() == before)
  #expect(try String(contentsOf: workFile, encoding: .utf8) == mine)

  let current = await setup.codex()
  #expect(current.filePath == "~/work/AGENTS.md" && current.state == .notAdded)
  #expect(await service.installInstructions(.codex, try #require(current.change)).error == nil)
  #expect(try setup.read() == before)
}

@MainActor
@Test func aLoginShellThatDoesNotAnswerLeavesTheFileThatTheAppShowed() async throws {
  let setup = try await CodexHome(agentsFile: "# Default\n")
  defer { setup.remove() }
  let service = setup.service
  _ = await service.installTools(replace: false)
  let work = setup.home.appendingPathComponent("work", isDirectory: true)
  try FileManager.default.createDirectory(at: work, withIntermediateDirectories: false)
  let workFile = work.appendingPathComponent("AGENTS.md")
  try "# Work\n".write(to: workFile, atomically: true, encoding: .utf8)
  setup.loginShell.overrides.withLock { $0 = .init(codex: work.path) }
  let change = try #require(await setup.codex().change)

  setup.loginShell.overrides.withLock { $0 = nil }
  #expect(await service.installInstructions(.codex, change).error == nil)
  #expect(try String(contentsOf: workFile, encoding: .utf8).contains("kanban:begin"))
  #expect(await service.uninstallInstructions(.codex, try #require(await setup.codex().installed)).error == nil)
  #expect(try String(contentsOf: workFile, encoding: .utf8) == "# Work\n")
  #expect(try setup.read() == "# Default\n")
}

@MainActor
@Test func hooksGoToTheFileThatTheGuideShowedAfterTheProfileChanges() async throws {
  let setup = try await CodexHome(agentsFile: "# Mine\n")
  defer { setup.remove() }
  let service = setup.service
  _ = await service.installTools(replace: false)
  let shown = try #require(await service.agentStatus().first { $0.agent == .codex })
  let change = try #require(await setup.codex().change)
  let work = setup.home.appendingPathComponent("work", isDirectory: true)
  try FileManager.default.createDirectory(at: work, withIntermediateDirectories: false)
  setup.loginShell.overrides.withLock { $0 = .init(codex: work.path) }
  #expect(await service.installInstructions(.codex, change).error != nil)

  let installed = try #require(await service.installHooks([.codex]).first)
  #expect(installed.filePath == shown.filePath && installed.error == nil)
  #expect(FileManager.default.fileExists(atPath: shown.filePath))
  #expect(!FileManager.default.fileExists(atPath: work.appendingPathComponent("hooks.json").path))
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
private func setupService(
  home: String, sourceDir: String = "/nonexistent",
  overridesProbe: (@Sendable () -> LiveSetupService.ConfigOverrides?)? = nil
) -> LiveSetupService {
  LiveSetupService(
    notifications: SystemNotifications(
      readStatus: { .notDetermined }, requestPermission: {}, delivery: AuthorizedDelivery { _ in }),
    environment: ["KANBAN_SETUP_HOME": home], sourceDir: sourceDir, overridesProbe: overridesProbe)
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
