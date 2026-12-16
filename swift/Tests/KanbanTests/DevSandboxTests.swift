import Foundation
import Testing

@testable import Kanban

private struct Scratch {
  let base: URL
  let home: URL
  let sandbox: DevSandbox

  init() throws {
    base = FileManager.default.temporaryDirectory
      .appendingPathComponent("dev-sandbox-\(UUID().uuidString)", isDirectory: true)
    home = base.appendingPathComponent("home", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    sandbox = .standard(home: home, environment: [:])
  }

  var realData: URL { home.appendingPathComponent("Library/Application Support/kanban", isDirectory: true) }

  func make(_ url: URL) throws {
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
  }

  func link(_ url: URL, to target: URL) throws {
    try make(url.deletingLastPathComponent())
    try FileManager.default.createSymbolicLink(at: url, withDestinationURL: target)
  }

  func remove() { try? FileManager.default.removeItem(at: base) }
}

@Test func onlyTheDevBundleIdentifierIsADevBuild() {
  #expect(BuildFlavor.of(bundleIdentifier: "io.github.benny123tw.kanban.dev") == .dev)
  #expect(BuildFlavor.of(bundleIdentifier: "io.github.benny123tw.kanban") == .release)
  #expect(BuildFlavor.of(bundleIdentifier: nil) == .release)
}

@MainActor
@Test func onlyTheReleaseBuildCreatesAnUpdater() {
  let sandbox = DevSandbox.standard()
  #expect(AppUpdater(sandbox: sandbox) == nil)
  #expect(AppUpdater(sandbox: nil) != nil)
}

@Test func devOpensItsOwnBoardByDefault() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }

  let directory = try scratch.sandbox.dataDirectory(launchArgument: nil)

  #expect(directory == scratch.sandbox.dataDirectory.path)
  #expect(FileManager.default.fileExists(atPath: directory))
  #expect(directory.hasSuffix("Library/Application Support/kanban-dev/data"))
}

@Test func devOpensAFixtureOutsideTheRealBoard() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let fixture = scratch.base.appendingPathComponent("fixture logs", isDirectory: true)
  try scratch.make(fixture)

  #expect(try scratch.sandbox.dataDirectory(launchArgument: fixture.path) == fixture.path)
}

@Test func devRefusesTheRealBoardByPathOrThroughALink() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.realData)
  let alias = scratch.base.appendingPathComponent("alias", isDirectory: true)
  try scratch.link(alias, to: scratch.realData)

  for path in [scratch.realData.path, scratch.realData.path + "/nested", alias.path] {
    #expect(throws: DevSandboxError.self) { try scratch.sandbox.dataDirectory(launchArgument: path) }
  }
}

@Test func devRefusesTheDirectoryKanbanHomeNames() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let custom = scratch.base.appendingPathComponent("custom board", isDirectory: true)
  try scratch.make(custom)
  let sandbox = DevSandbox.standard(home: scratch.home, environment: ["KANBAN_HOME": custom.path])

  #expect(throws: DevSandboxError.self) { try sandbox.dataDirectory(launchArgument: custom.path) }
}

@Test func setupProceedsWhenEveryDestinationStaysInside() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.sandbox.setupHome.appendingPathComponent(".kanban/bin"))
  try scratch.make(scratch.sandbox.setupHome.appendingPathComponent(".claude"))
  FileManager.default.createFile(
    atPath: scratch.sandbox.setupHome.appendingPathComponent(".claude/settings.json").path, contents: Data("{}".utf8))
  let notes = scratch.sandbox.setupHome.appendingPathComponent("notes.md")
  FileManager.default.createFile(atPath: notes.path, contents: Data())
  try scratch.link(scratch.sandbox.setupHome.appendingPathComponent(".claude/rules/notes.md"), to: notes)

  try scratch.sandbox.checkSetupDestinations()
}

@Test(arguments: [".claude", ".claude/rules", ".codex", ".kanban", ".kanban/bin"])
func setupRefusesADirectoryThatLinksOutside(_ relative: String) throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let real = scratch.home.appendingPathComponent(relative, isDirectory: true)
  try scratch.make(real)
  try scratch.link(scratch.sandbox.setupHome.appendingPathComponent(relative), to: real)

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.checkSetupDestinations() }
}

@Test(arguments: [
  ".claude/settings.json", ".claude/CLAUDE.md", ".claude/rules/kanban.md", ".claude/rules/mine.md",
  ".codex/hooks.json", ".codex/AGENTS.md", ".codex/AGENTS.override.md", ".kanban/instructions.json",
  ".kanban/bin/kan", ".kanban/bin/kanban-hook",
])
func setupRefusesAFileThatLinksOutside(_ relative: String) throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let real = scratch.home.appendingPathComponent(relative)
  try scratch.make(real.deletingLastPathComponent())
  FileManager.default.createFile(atPath: real.path, contents: Data())
  try scratch.link(scratch.sandbox.setupHome.appendingPathComponent(relative), to: real)

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.checkSetupDestinations() }
}

/// The file does not exist yet, so only its name gives the link away.
@Test(arguments: [".claude/rules/kanban.md", ".codex/AGENTS.md", ".kanban/instructions.json"])
func setupRefusesALinkToAMissingFileOutside(_ relative: String) throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.link(
    scratch.sandbox.setupHome.appendingPathComponent(relative), to: scratch.home.appendingPathComponent(relative))

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.checkSetupDestinations() }
}

@Test func setupRefusesASetupHomeThatLinksOutside() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.sandbox.root)
  try scratch.link(scratch.sandbox.setupHome, to: scratch.home)

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.checkSetupDestinations() }
}

@Test func resolveFollowsLinksInParentsThatExist() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let target = scratch.base.appendingPathComponent("target", isDirectory: true)
  try scratch.make(target)
  let link = scratch.base.appendingPathComponent("link")
  try scratch.link(link, to: target)

  let resolved = DevSandbox.resolve(link.appendingPathComponent("missing/child"))

  #expect(resolved.path == DevSandbox.resolve(target).appendingPathComponent("missing/child").path)
}

@Test func devRefusesARootThatIsALink() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let elsewhere = scratch.base.appendingPathComponent("elsewhere", isDirectory: true)
  try scratch.make(elsewhere)
  try scratch.link(scratch.sandbox.root, to: elsewhere)

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.dataDirectory(launchArgument: nil) }
  #expect(throws: DevSandboxError.self) { try scratch.sandbox.checkSetupDestinations() }
  #expect(!FileManager.default.fileExists(atPath: elsewhere.appendingPathComponent("data").path))
  #expect(!FileManager.default.fileExists(atPath: elsewhere.appendingPathComponent("home").path))
}

@Test func devRefusesItsOwnBoardWhenItLinksToTheRealOne() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.realData)
  try scratch.make(scratch.sandbox.root)
  try scratch.link(scratch.sandbox.dataDirectory, to: scratch.realData)

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.dataDirectory(launchArgument: nil) }
}

@Test(arguments: [
  "tasks.jsonl", "events.jsonl", ".events.archive.tmp",
  "events.archive-00000000000000000001-00000001766000000000-1-2-3-4.jsonl",
])
func devRefusesABoardWhoseLogLinksToTheRealOne(_ name: String) throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.realData)
  FileManager.default.createFile(atPath: scratch.realData.appendingPathComponent(name).path, contents: Data())
  let fixture = scratch.base.appendingPathComponent("fixture", isDirectory: true)
  try scratch.link(fixture.appendingPathComponent(name), to: scratch.realData.appendingPathComponent(name))

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.dataDirectory(launchArgument: fixture.path) }
}

@Test func devRefusesTheRealBoardSpelledInAnotherCase() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let support = scratch.home.appendingPathComponent("Library/Application Support", isDirectory: true)
  try scratch.make(support)

  #expect(throws: DevSandboxError.self) {
    try scratch.sandbox.dataDirectory(launchArgument: support.appendingPathComponent("Kanban").path)
  }
}

@Test func devRefusesARelativeKanbanHomeFromTheWorkingDirectory() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let board = scratch.base.appendingPathComponent("board", isDirectory: true)
  try scratch.make(board)
  let sandbox = DevSandbox.standard(
    home: scratch.home, environment: ["KANBAN_HOME": "board"], workingDirectory: scratch.base.path)

  #expect(throws: DevSandboxError.self) { try sandbox.dataDirectory(launchArgument: board.path) }
}

@Test(arguments: ["tasks.jsonl", "seen.json", "seen.json.kanban-tmp"])
func devRefusesABoardFileThatLinksToARealOneNotCreatedYet(_ name: String) throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  try scratch.make(scratch.realData)
  let fixture = scratch.base.appendingPathComponent("fixture", isDirectory: true)
  try scratch.link(fixture.appendingPathComponent(name), to: scratch.realData.appendingPathComponent(name))

  #expect(throws: DevSandboxError.self) { try scratch.sandbox.dataDirectory(launchArgument: fixture.path) }
}

@Test func devRefusesTheDefaultBoardUnderTheHomeVariable() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let other = scratch.base.appendingPathComponent("other home", isDirectory: true)
  let board = other.appendingPathComponent("Library/Application Support/kanban", isDirectory: true)
  try scratch.make(board)
  let sandbox = DevSandbox.standard(home: scratch.home, environment: ["HOME": other.path])

  #expect(throws: DevSandboxError.self) { try sandbox.dataDirectory(launchArgument: board.path) }
}

@Test func devDoesNotCreateItsBoardWhenKanbanHomeNamesIt() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let devBoard = DevSandbox.standard(home: scratch.home, environment: [:]).dataDirectory
  let sandbox = DevSandbox.standard(home: scratch.home, environment: ["KANBAN_HOME": devBoard.path])

  #expect(throws: DevSandboxError.self) { try sandbox.dataDirectory(launchArgument: nil) }
  #expect(!FileManager.default.fileExists(atPath: devBoard.path))
}

@Test func devFindsKanOnItsLaunchPath() throws {
  let scratch = try Scratch()
  defer { scratch.remove() }
  let bin = scratch.base.appendingPathComponent("bin", isDirectory: true)
  try scratch.make(bin)
  FileManager.default.createFile(
    atPath: bin.appendingPathComponent("kan").path, contents: Data(), attributes: [.posixPermissions: 0o755])

  #expect(LiveSetupService.searchPath("/usr/bin:\(bin.path)", for: "kan"))
  #expect(!LiveSetupService.searchPath("/usr/bin:relative", for: "kan"))
}
