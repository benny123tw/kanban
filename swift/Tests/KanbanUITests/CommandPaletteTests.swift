import Foundation
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private func taskEntry(_ id: String, _ title: String) -> PaletteEntry {
  PaletteEntry(id: "task:\(id)", title: title, detail: id, status: .waiting, keyAction: nil, action: .openTask(id))
}

private func commandEntry(_ title: String) -> PaletteEntry {
  PaletteEntry(id: "command:\(title)", title: title, detail: nil, status: nil, keyAction: nil, action: .refresh)
}

private func detail(_ task: TaskView) -> TaskDetail {
  TaskDetail(
    nowMs: 0, task: task,
    resume: ResumeContext(
      taskId: task.id, intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
    timeline: [])
}

/// A pull model over a fixed snapshot. The directory only has to exist; nothing is written to it.
@MainActor
private func makeModel(_ tasks: [TaskView]) async throws -> (BoardModel, URL) {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  let board = snapshot(tasks: tasks)
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board },
    readDetail: { _, taskID in
      guard let task = board.tasks.first(where: { $0.id == taskID }) else {
        throw BoardError.NotFound(message: "task \(taskID)")
      }
      return detail(task)
    })
  await model.refresh()
  return (model, directory)
}

private let mixedBoard = [
  task("KAN-1", .needsYou, updated: 5),
  task("KAN-2", .idle, updated: 9),
  task("KAN-3", .working, updated: 3),
  task("KAN-4", .done, updated: 1, done: 1),
]

@MainActor
@Test(arguments: [
  ("j", KeyAction.paletteDown), ("n", .paletteDown), ("k", .paletteUp), ("p", .paletteUp),
])
func controlChordsMoveThePaletteSelection(key: String, movement: KeyAction) throws {
  let temporary = try TemporaryKeymap()
  defer { temporary.remove() }
  let letter = try #require(key.first)
  let capital = try #require(key.uppercased().first)
  for phase in [KeyPress.Phases.down, .repeat] {
    let plain = ShortcutPress(key: KeyEquivalent(letter), characters: key, modifiers: .control, phase: phase)
    let caps = ShortcutPress(
      key: KeyEquivalent(capital), characters: key.uppercased(), modifiers: [.control, .capsLock], phase: phase)
    #expect(temporary.keymap.action(for: plain, in: .palette) == movement)
    #expect(temporary.keymap.action(for: caps, in: .palette) == movement)
  }
}

@MainActor
@Test func defaultPaletteSelectionChordsRequireControlAlone() throws {
  let temporary = try TemporaryKeymap()
  defer { temporary.remove() }
  let otherChords: [(KeyEquivalent, EventModifiers)] = [
    ("k", [.control, .shift]), ("k", .command), ("j", [.control, .option]),
    ("k", [.control, .function]), ("j", []), ("k", []), ("d", .control),
  ]
  for (key, modifiers) in otherChords {
    let press = ShortcutPress(key: key, characters: String(key.character), modifiers: modifiers)
    #expect(temporary.keymap.action(for: press, in: .palette) == nil)
  }
}

@Test func anIDMatchBeatsATitleWithTheSameDigits() {
  let entries = [
    taskEntry("KAN-3", "Bump the timeout to 12 seconds"),
    taskEntry("KAN-120", "Tidy the sidebar"),
    taskEntry("KAN-12", "Fix the login redirect"),
  ]
  #expect(PaletteSearch.results(for: "12", in: entries).map(\.detail) == ["KAN-12", "KAN-3", "KAN-120"])
  #expect(PaletteSearch.results(for: "kan-12", in: entries).map(\.detail) == ["KAN-12", "KAN-120"])
  #expect(PaletteSearch.results(for: "KAN-12", in: entries).map(\.detail) == ["KAN-12", "KAN-120"])
}

@Test func prefixBeatsWordStartBeatsSubstringBeatsSubsequenceAndTiesKeepTableOrder() {
  let entries = [
    commandEntry("Backlog cleanup"),
    commandEntry("Large old graphs"),
    commandEntry("Logs viewer"),
    commandEntry("Fix the login redirect"),
    commandEntry("Write docs"),
    commandEntry("Logging for hooks"),
  ]
  let ranked = [
    "Logs viewer", "Logging for hooks", "Fix the login redirect", "Backlog cleanup", "Large old graphs",
  ]
  #expect(PaletteSearch.results(for: "log", in: entries).map(\.title) == ranked)
  #expect(PaletteSearch.results(for: "  LOG ", in: entries).map(\.title) == ranked)
  #expect(PaletteSearch.results(for: "zzz", in: entries).isEmpty)
}

@Test func matchingFoldsCaseBeyondLowercasing() {
  let entries = [taskEntry("KAN-7", "Νέος χρήστης"), taskEntry("KAN-8", "Add login")]
  #expect(PaletteSearch.results(for: "ΧΡΉΣΤΗΣ", in: entries).map(\.detail) == ["KAN-7"])
}

@Test func anEmptyQueryReturnsTheTableUnchanged() {
  let entries = [commandEntry("New Task"), taskEntry("KAN-2", "Draft docs"), taskEntry("KAN-1", "Add login")]
  #expect(PaletteSearch.results(for: "", in: entries) == entries)
  #expect(PaletteSearch.results(for: "   ", in: entries) == entries)
}

@MainActor
@Test func commandsComeFirstThenTasksInBoardOrderWithoutTheCurrentSection() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }

  let tasks = ["task:KAN-1", "task:KAN-3", "task:KAN-2", "task:KAN-4"]
  #expect(
    model.paletteEntries.map(\.id)
      == [
        "command:newTask", "command:refresh", "command:keyboardShortcuts", "section:needsYou", "section:working",
        "section:waiting", "section:done",
      ] + tasks)
  let keymap = try TemporaryKeymap()
  defer { keymap.remove() }
  #expect(
    model.paletteEntries.map { $0.keyAction.flatMap(keymap.keymap.display) }
      == ["⌘N", "⌘R", nil, "⌘2", "⌘3", "⌘4", "⌘5", nil, nil, nil, nil])
  keymap.keymap.clear(.refresh)
  #expect(keymap.keymap.bind(KeyChord("t", [.shift, .command]), to: .newTask) == nil)
  #expect(
    model.paletteEntries.prefix(3).map { $0.keyAction.flatMap(keymap.keymap.display) } == ["⇧⌘T", nil, nil])
  #expect(model.paletteEntries.suffix(4).map(\.status) == [.needsYou, .working, .waiting, .done])

  model.section = .needsYou
  #expect(
    model.paletteEntries.map(\.id)
      == [
        "command:newTask", "command:refresh", "command:keyboardShortcuts", "command:goBack", "section:board",
        "section:working", "section:waiting", "section:done",
      ] + tasks)

  model.goBack()
  #expect(
    model.paletteEntries.map(\.id)
      == [
        "command:newTask", "command:refresh", "command:keyboardShortcuts", "command:goForward", "section:needsYou",
        "section:working", "section:waiting", "section:done",
      ] + tasks)
}

@MainActor
@Test func voiceOverHearsATaskRowsStatus() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  let labels = Dictionary(uniqueKeysWithValues: model.paletteEntries.map { ($0.id, $0.accessibilityLabel) })

  #expect(labels["task:KAN-1"] == "Task KAN-1, KAN-1, Needs you")
  #expect(labels["task:KAN-2"] == "Task KAN-2, KAN-2, Waiting for next")
  #expect(labels["task:KAN-4"] == "Task KAN-4, KAN-4, Done")
  #expect(labels["command:newTask"] == "New Task")
}

@MainActor
@Test func markDoneAndReopenAppearOnlyForAnOpenDetailThatCanAct() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  let finishing: Set<PaletteAction> = [.markDone("KAN-2"), .reopen("KAN-2"), .markDone("KAN-4"), .reopen("KAN-4")]
  #expect(!model.paletteEntries.contains { finishing.contains($0.action) })

  await model.open("KAN-2")
  #expect(model.paletteEntries.first?.action == .markDone("KAN-2"))
  #expect(model.paletteEntries.first?.title == "Mark done")

  model.beginEditing(.intent)
  #expect(!model.paletteEntries.contains { finishing.contains($0.action) }, "an open edit holds the task")
  model.cancelEditing()

  await model.open("KAN-4")
  #expect(model.paletteEntries.first?.action == .reopen("KAN-4"))
  #expect(model.paletteEntries.first?.title == "Reopen")

  await model.open("KAN-99")
  #expect(model.detailError != nil)
  #expect(model.paletteEntries.first?.id == "command:newTask", "a detail that was never read cannot act")
}

@MainActor
@Test func everyDoneTaskIsListedNotOnlyTheColumnsTen() async throws {
  let done = (1...12).map { task("D-\($0)", .done, updated: 0, done: UInt64($0)) }
  let (model, directory) = try await makeModel(done)
  defer { try? FileManager.default.removeItem(at: directory) }
  #expect(model.projection?.cards(in: .done).count == 10)

  let newestFirst = (1...12).reversed().map { "task:D-\($0)" }
  #expect(model.paletteEntries.filter { $0.id.hasPrefix("task:") }.map(\.id) == newestFirst)
}

@MainActor
@Test func openingATaskFromAnotherSectionShowsItOnTheBoardAndBackReturns() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .done
  model.paletteOpen = true

  await model.perform(.openTask("KAN-2"))
  #expect(!model.paletteOpen)
  #expect(model.section == .board)
  #expect(model.page == .task("KAN-2"))
  #expect(model.detail?.task.id == "KAN-2")

  await model.goBack()?.value
  #expect(model.page == .done)
}

@MainActor
@Test func theKeyboardShortcutsCommandReplacesThePaletteWithoutLeavingTheDetail() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("KAN-2")
  model.paletteOpen = true

  let entry = try #require(model.paletteEntries.first { $0.title == "Keyboard Shortcuts" })
  await model.perform(entry.action)

  #expect(!model.paletteOpen)
  #expect(model.shortcutsOpen)
  #expect(model.pagesCovered)
  #expect(model.page == .task("KAN-2"))
  #expect(model.backHistory.map(\.page) == [.board])
}

@MainActor
@Test func changingPagesClosesKeyboardShortcuts() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }

  model.shortcutsOpen = true
  model.section = .working
  #expect(model.page == .working)
  #expect(!model.shortcutsOpen)

  model.shortcutsOpen = true
  model.goBack()
  #expect(model.page == .board)
  #expect(!model.shortcutsOpen)

  model.shortcutsOpen = true
  model.goForward()
  #expect(model.page == .working)
  #expect(!model.shortcutsOpen)
}

@MainActor
@Test func openingThePaletteOrNewTaskSheetClosesKeyboardShortcuts() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }

  model.shortcutsOpen = true
  model.paletteOpen = true
  #expect(!model.shortcutsOpen)
  model.paletteOpen = false

  model.shortcutsOpen = true
  model.newTaskRequested = true
  #expect(!model.shortcutsOpen)
}

@MainActor
@Test func newTaskFromThePaletteOpensTheSheet() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.paletteOpen = true

  await model.perform(.newTask)
  #expect(!model.paletteOpen)
  #expect(model.newTaskRequested)
}
