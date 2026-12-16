import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

struct TemporaryDirectory {
  let url: URL

  init() throws {
    url = FileManager.default.temporaryDirectory.appendingPathComponent("KanbanUITests-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
  }

  func write(_ name: String, bytes: Int) throws {
    try Data(count: bytes).write(to: url.appendingPathComponent(name))
  }

  func remove() {
    try? FileManager.default.removeItem(at: url)
  }
}

/// A name kanban-core accepts as a compaction archive.
func archiveName(_ sequence: Int) -> String {
  let padded = String(format: "%020d", sequence)
  return "events.archive-\(padded)-00000001765000000000-1a2b-17f3c-fa0-0123456789abcdef0123456789abcdef.jsonl"
}

@Suite struct PaneHistoryTests {
  @Test func backAndForwardRetraceTheVisitedPanes() {
    var history = PaneHistory(.general)
    #expect(!history.canGoBack)
    #expect(!history.canGoForward)

    history.visit(.shortcuts)
    history.visit(.agentsAndTools)
    history.goBack()
    #expect(history.current == .shortcuts)
    history.goBack()
    #expect(history.current == .general)
    #expect(!history.canGoBack)
    history.goBack()
    #expect(history.current == .general)

    history.goForward()
    history.goForward()
    #expect(history.current == .agentsAndTools)
    #expect(!history.canGoForward)
    history.goForward()
    #expect(history.current == .agentsAndTools)
  }

  @Test func aVisitAfterGoingBackDropsThePanesAhead() {
    var history = PaneHistory(.general)
    history.visit(.shortcuts)
    history.visit(.agentsAndTools)
    history.goBack()
    history.goBack()

    history.visit(.agentsAndTools)
    #expect(!history.canGoForward)
    history.goBack()
    #expect(history.current == .general)
    #expect(!history.canGoBack)
  }

  @Test func revisitingTheCurrentPaneAddsNoStep() {
    var history = PaneHistory(.shortcuts)
    history.visit(.shortcuts)
    #expect(!history.canGoBack)
  }
}

@Suite struct EventLogTests {
  @Test func theTotalCountsTheCurrentAndRotatedLogsAndTheArchives() async throws {
    let directory = try TemporaryDirectory()
    defer { directory.remove() }
    try directory.write("events.jsonl", bytes: 100)
    try directory.write("events.1.jsonl", bytes: 20)
    try directory.write(archiveName(1), bytes: 3_000)
    try directory.write(archiveName(2), bytes: 400)
    try directory.write("events.archive-backup.jsonl", bytes: 50_000)
    try directory.write("events.archive-00000000000000000003-00000001765000000000-a1.jsonl", bytes: 50_000)
    try directory.write("tasks.jsonl", bytes: 50_000)
    try directory.write("events.lock", bytes: 50_000)
    try directory.write(".events.archive.tmp", bytes: 50_000)
    try FileManager.default.createDirectory(
      at: directory.url.appendingPathComponent(archiveName(4)), withIntermediateDirectories: false)

    #expect(await EventLog.bytes(in: directory.url.path) == 3_520)
  }

  @Test func aFolderWithoutLogsIsEmptyAndAMissingFolderIsUnknown() async throws {
    let directory = try TemporaryDirectory()
    defer { directory.remove() }
    #expect(await EventLog.bytes(in: directory.url.path) == 0)
    #expect(await EventLog.bytes(in: directory.url.appendingPathComponent("missing").path) == nil)
  }

  @Test func anEmptyLogReadsNone() {
    #expect(GeneralSettingsView.eventLogSize(0) == "None")
    #expect(
      GeneralSettingsView.eventLogSize(2_000_000) == ByteCountFormatter.string(fromByteCount: 2_000_000, countStyle: .file))
  }

  @Test func onlyAnAbsoluteFolderIsMeasured() async throws {
    let directory = try TemporaryDirectory()
    defer { directory.remove() }
    try directory.write("events.jsonl", bytes: 100)
    #expect(await EventLog.bytes(in: directory.url.appendingPathComponent("events.jsonl").path) == nil)
    for path in ["", ".", directory.url.lastPathComponent] {
      #expect(await EventLog.bytes(in: path) == nil)
    }
  }
}

@MainActor
@Suite struct SettingsSearchTests {
  private func searchEntries(
    health: HealthCheck = .report(report()), needsReplace: Bool = false, keymap: Keymap,
    updateStatus: UpdateStatus? = UpdateStatus {}
  ) async -> [SettingsSearchEntry] {
    let service = FakeSetupService()
    service.health = health
    service.summary = ToolsSummary(line: "Kanban 0.4.0 (build 1), installed by Kanban.", needsReplace: needsReplace)
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()
    return SettingsSearch.entries(settings: settings, keymap: keymap, updateStatus: updateStatus)
  }

  private func found(_ query: String, in entries: [SettingsSearchEntry]) -> [SettingsPane: [String]] {
    let groups = SettingsSearch.results(query, in: entries)
    return Dictionary(uniqueKeysWithValues: groups.map { ($0.pane, $0.entries.map(\.label)) })
  }

  @Test func labelsMatchIgnoringCaseAndAccentsInSidebarOrder() async throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let entries = await searchEntries(keymap: temporary.keymap)

    #expect(found("APPEARANCE", in: entries) == [.general: ["Appearance"]])
    #expect(found("dark", in: entries) == [.general: ["Appearance"]])
    #expect(found("logs", in: entries) == [.agentsAndTools: ["Logs"], .general: ["Event log"]])
    #expect(found("events", in: entries) == [.general: ["Event log"]])
    #expect(found("done tasks", in: entries) == [.general: ["Archive done tasks"]])
    #expect(found("automatically", in: entries) == [.general: ["Archive done tasks"]])
    #expect(found("códex", in: entries) == [.agentsAndTools: ["Codex", "Agent workflow for Codex"]])
    let workflow = ["Agent workflow for Claude Code", "Agent workflow for Codex"]
    for query in ["workflow", "instructions", "not added"] {
      #expect(found(query, in: entries) == [.agentsAndTools: workflow])
    }
    #expect(SettingsSearch.results("palette", in: entries).map(\.pane) == [.shortcuts])
    #expect(SettingsSearch.results("version", in: entries).map(\.pane) == [.agentsAndTools, .general])
    #expect(SettingsSearch.results("  ", in: entries).isEmpty)
    #expect(SettingsSearch.results("zzz", in: entries).isEmpty)
  }

  @Test func shortcutsMatchByTheirKeys() async throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    var entries = await searchEntries(keymap: keymap)

    #expect(found("⌘K", in: entries) == [.shortcuts: ["Show board", "Command Palette"]])
    #expect(found("⌃U", in: entries) == [.shortcuts: ["Scroll half a page up"]])
    let palette = try #require(entries.first { $0.id == .shortcut(.commandPalette) })
    #expect(palette.keys == "⌘K")
    #expect(try #require(entries.first { $0.id == .shortcut(.globalCommandPalette) }).keys == nil)

    #expect(keymap.bind(KeyChord("t", [.shift, .command]), to: .commandPalette) == nil)
    entries = await searchEntries(keymap: keymap)
    #expect(found("⇧⌘T", in: entries) == [.shortcuts: ["Command Palette"]])
    #expect(found("⌘K", in: entries) == [.shortcuts: ["Show board"]])
  }

  @Test func resultsListOnlyRowsThePaneShows() async throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap

    let current = await searchEntries(keymap: keymap)
    #expect(found("replace", in: current).isEmpty)
    #expect(found("check for", in: current) == [.general: ["Check for Updates"]])

    let waiting = await searchEntries(needsReplace: true, keymap: keymap)
    #expect(found("replace", in: waiting) == [.agentsAndTools: ["Replace Tools"]])

    let failed = await searchEntries(health: .failed("no report"), keymap: keymap)
    #expect(found("codex", in: failed) == [.agentsAndTools: ["Agent workflow for Codex"]])
    #expect(found("kanban-hook", in: failed).isEmpty)
    #expect(found("set up", in: failed) == [.agentsAndTools: ["Set up agents"]])

    let withoutUpdater = await searchEntries(keymap: keymap, updateStatus: nil)
    #expect(found("check for", in: withoutUpdater).isEmpty)
  }

  @Test func theUpdateRowIsFoundByWhatItsButtonSays() async throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let status = UpdateStatus {}
    status.availableVersion = "0.4.1"
    let entries = await searchEntries(keymap: temporary.keymap, updateStatus: status)

    #expect(found("install", in: entries) == [.general: ["Install"]])
    #expect(found("0.4.1", in: entries) == [.general: ["Install"]])
    #expect(found("check for", in: entries).isEmpty)
  }
}
