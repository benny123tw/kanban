import Foundation
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private func taskEntry(_ id: String, _ title: String) -> PaletteEntry {
  PaletteEntry(
    id: "task:\(id)", title: title, kind: .task(id: id, status: .waiting, resumeCommand: nil), action: .openTask(id))
}

private func commandEntry(_ title: String) -> PaletteEntry {
  PaletteEntry(id: "command:\(title)", title: title, kind: .action(shortcut: nil), action: .refresh)
}

@MainActor
private func actions(_ model: BoardModel) -> [PaletteEntry] {
  model.paletteEntries.filter { $0.section == .actions }
}

private func detail(_ task: TaskView) -> TaskDetail {
  TaskDetail(
    nowMs: 0, task: task,
    resume: ResumeContext(
      taskId: task.id, intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
    timeline: [], handoff: "Continue \(task.id)")
}

/// A pull model over a fixed snapshot. The directory only has to exist; nothing is written to it.
@MainActor
private func makeModel(
  _ tasks: [TaskView], archived: [TaskView] = [], copied: CopiedText = CopiedText()
) async throws -> (BoardModel, URL) {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  let board = snapshot(tasks: tasks, archived: archived)
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board },
    readDetail: taskReads { _, taskID in
      guard let task = board.tasks.first(where: { $0.id == taskID }) else {
        throw BoardError.NotFound(message: "task \(taskID)")
      }
      return detail(task)
    }, copyText: copied.copy)
  await model.refresh()
  return (model, directory)
}

private let mixedBoard = [
  task("KAN-1", .needsYou, updated: 5),
  task("KAN-2", .idle, updated: 9),
  task("KAN-3", .working, updated: 3),
  task("KAN-4", .done, updated: 1, done: 1),
]

/// KAN-2 has a session without a resume command, and done KAN-4 has nothing left to resume.
private let resumableBoard = [
  task("KAN-1", .needsYou, updated: 5, sessions: [session("a1", state: .needsInput, resume: "claude --resume a1")]),
  task("KAN-2", .idle, updated: 9, sessions: [session("b2")]),
  task("KAN-3", .working, updated: 3, sessions: [session("c3", state: .working, resume: "codex resume c3")]),
  task("KAN-4", .done, updated: 1, sessions: [session("d4", resume: "codex resume d4")], done: 1),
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
  #expect(PaletteSearch.results(for: "12", in: entries).map(\.taskID) == ["KAN-12", "KAN-3", "KAN-120"])
  #expect(PaletteSearch.results(for: "kan-12", in: entries).map(\.taskID) == ["KAN-12", "KAN-120"])
  #expect(PaletteSearch.results(for: "KAN-12", in: entries).map(\.taskID) == ["KAN-12", "KAN-120"])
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
  #expect(PaletteSearch.results(for: "ΧΡΉΣΤΗΣ", in: entries).map(\.taskID) == ["KAN-7"])
}

@Test func eachSectionRanksItsOwnMatchesAndTasksComeFirst() {
  let entries = [
    commandEntry("Backlog cleanup"),
    taskEntry("KAN-1", "Fix the login redirect"),
    commandEntry("Logs viewer"),
    taskEntry("KAN-2", "Log rotation"),
    commandEntry("Write docs"),
  ]
  let results = PaletteResults(query: "log", entries: entries)
  #expect(results.sections.map(\.kind) == [.tasks, .actions])
  #expect(results.sections.map(\.kind.title) == ["Tasks", "Actions"])
  #expect(results.rows.map(\.title) == ["Log rotation", "Fix the login redirect", "Logs viewer", "Backlog cleanup"])

  #expect(PaletteResults(query: "docs", entries: entries).sections.map(\.kind) == [.actions])
  #expect(PaletteResults(query: "rotation", entries: entries).sections.map(\.kind) == [.tasks])
  #expect(PaletteResults(query: "zzz", entries: entries).sections.isEmpty)
}

@Test func theFirstRowIsSelectedFirstAndATaskWhenOneMatches() {
  let entries = [commandEntry("New Task"), taskEntry("KAN-1", "Add login"), taskEntry("KAN-2", "Draft docs")]
  #expect(PaletteResults(query: "", entries: entries).selection(nil)?.id == "task:KAN-1")
  #expect(PaletteResults(query: "new", entries: entries).selection(nil)?.id == "command:New Task")
  #expect(
    PaletteResults(query: "", entries: entries).selection("task:KAN-9") == nil,
    "a row that a refresh removed leaves no selection for Return to run")
  #expect(PaletteResults(query: "", entries: entries).id(movingFrom: "task:KAN-9", by: 1) == "task:KAN-1")
  #expect(PaletteResults(query: "", entries: entries).id(movingFrom: "task:KAN-9", by: -1) == "task:KAN-1")
  #expect(PaletteResults(query: "zzz", entries: entries).selection(nil) == nil)
  #expect(PaletteResults(query: "zzz", entries: entries).id(movingFrom: nil, by: 1) == nil)
}

@MainActor
@Test func tasksInBoardOrderComeBeforeActionsAndTheSelectionMovesAcrossTheHeaders() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }

  let tasks = ["task:KAN-1", "task:KAN-3", "task:KAN-2", "task:KAN-4"]
  let results = PaletteResults(query: "", entries: model.paletteEntries)
  #expect(results.sections.map(\.kind) == [.tasks, .actions])
  #expect(
    results.rows.map(\.id)
      == tasks + [
        "command:newTask", "command:refresh", "command:keyboardShortcuts", "section:needsYou", "section:working",
        "section:waiting", "section:done", "section:catchUp",
      ])
  #expect(results.rows.prefix(4).map(\.accessibilityLabel).map { $0.components(separatedBy: ", ").last } == [
    "Needs you", "Working", "Waiting for next", "Done",
  ])

  #expect(results.id(movingFrom: nil, by: 1) == "task:KAN-3")
  #expect(results.id(movingFrom: "task:KAN-4", by: 1) == "command:newTask")
  #expect(results.id(movingFrom: "command:newTask", by: -1) == "task:KAN-4")
  #expect(results.id(movingFrom: "task:KAN-1", by: -1) == "task:KAN-1")
  #expect(results.id(movingFrom: "section:catchUp", by: 1) == "section:catchUp")

  let keymap = try TemporaryKeymap()
  defer { keymap.remove() }
  func keys(_ entries: [PaletteEntry]) -> [String?] {
    entries.map { entry in
      guard case .action(let shortcut) = entry.kind else { return nil }
      return shortcut.flatMap(keymap.keymap.display)
    }
  }
  #expect(keys(actions(model)) == ["⌘N", "⌘R", nil, "⌘2", "⌘3", "⌘4", "⌘5", "⌘6"])
  keymap.keymap.clear(.refresh)
  #expect(keymap.keymap.bind(KeyChord("t", [.shift, .command]), to: .newTask) == nil)
  #expect(keys(Array(actions(model).prefix(3))) == ["⇧⌘T", nil, nil])

  model.section = .needsYou
  #expect(
    actions(model).map(\.id) == [
      "command:newTask", "command:refresh", "command:keyboardShortcuts", "command:goBack", "section:board",
      "section:working", "section:waiting", "section:done", "section:catchUp",
    ])

  model.goBack()
  #expect(
    actions(model).map(\.id) == [
      "command:newTask", "command:refresh", "command:keyboardShortcuts", "command:goForward", "section:needsYou",
      "section:working", "section:waiting", "section:done", "section:catchUp",
    ])
  #expect(model.paletteEntries.filter { $0.section == .tasks }.map(\.id) == tasks)
}

@MainActor
@Test func commandReturnCopiesOnlyFromATaskRowWithAResumeCommand() async throws {
  let copied = CopiedText()
  let (model, directory) = try await makeModel(resumableBoard, copied: copied)
  defer { try? FileManager.default.removeItem(at: directory) }
  let results = PaletteResults(query: "", entries: model.paletteEntries)

  #expect(results.sections.first?.entries.map(\.id) == ["task:KAN-1", "task:KAN-3", "task:KAN-2", "task:KAN-4"])
  #expect(
    results.sections.first?.entries.map(\.alternateAction) == [
      .copyResumeCommand("claude --resume a1"), .copyResumeCommand("codex resume c3"), nil, nil,
    ])
  #expect(results.sections.last?.entries.allSatisfy { $0.alternateAction == nil } == true)

  model.paletteOpen = true
  let row = try #require(results.rows.first { $0.id == "task:KAN-3" }?.alternateAction)
  await model.perform(row)
  #expect(copied.latest == "codex resume c3")
  #expect(!model.paletteOpen)
  #expect(model.page == .board, "copying opens nothing")
}

@MainActor
@Test func copyResumeCommandActsOnTheTaskThePaletteOpenedOver() async throws {
  let copied = CopiedText()
  let (model, directory) = try await makeModel(resumableBoard, copied: copied)
  defer { try? FileManager.default.removeItem(at: directory) }
  func copyAction() -> PaletteAction? { actions(model).first { $0.title == "Copy resume command" }?.action }

  #expect(copyAction() == nil, "no card is selected")
  model.selectedTaskID = "KAN-2"
  #expect(copyAction() == nil, "KAN-2 has no resume command")
  model.selectedTaskID = "KAN-3"
  #expect(copyAction() == .copyResumeCommand("codex resume c3"))
  #expect(actions(model).first?.title == "Copy resume command")

  await model.open("KAN-1")
  #expect(actions(model).prefix(3).map(\.title) == ["Mark done", "Copy handoff", "Copy resume command"])
  model.paletteOpen = true
  await model.perform(try #require(copyAction()))
  #expect(copied.latest == "claude --resume a1")
  #expect(!model.paletteOpen)
  #expect(model.page == .task("KAN-1"))

  model.section = .needsYou
  #expect(copyAction() == nil, "a list page has no selected task")
}

/// Pull-mode logs where one task changes between reads. The board and the detail are separate reads,
/// so the detail can be newer than the board's snapshot.
private final class ChangingLogs: @unchecked Sendable {
  private let lock = NSLock()
  private var board: TaskView
  private let unchanged: TaskView
  private var detailRead: TaskView?
  private var held = false
  private let gate = DispatchSemaphore(value: 0)

  init(_ task: TaskView, beside unchanged: TaskView) {
    board = task
    self.unchanged = unchanged
  }

  func update(board: TaskView, detail: TaskView, holdingTheNextRead: Bool) {
    lock.withLock { (self.board, detailRead, held) = (board, detail, holdingTheNextRead) }
  }

  func release() { gate.signal() }

  func snapshot() -> BoardSnapshot { lock.withLock { KanbanUITests.snapshot(tasks: [board, unchanged]) } }

  func detail() -> TaskDetail {
    let (task, hold) = lock.withLock {
      defer { held = false }
      return (detailRead ?? board, held)
    }
    if hold { _ = gate.wait(timeout: .now() + 10) }
    return KanbanUITests.detail(task)
  }
}

@MainActor
@Test func copyingTheOpenTasksCommandTakesItsDetailOnceThisVisitHasReadIt() async throws {
  func needsYou(_ sessions: SessionView...) -> TaskView { task("KAN-1", .needsYou, sessions: sessions) }
  let logs = ChangingLogs(
    needsYou(session("s1", state: .needsInput, last: 1, resume: "claude --resume s1")),
    beside: task("KAN-2", .idle, sessions: [session("b1", resume: "codex resume b1")]))
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in logs.snapshot() },
    readDetail: taskReads { _, _ in logs.detail() })
  await model.refresh()
  func copyAction() -> PaletteAction? { actions(model).first { $0.title == "Copy resume command" }?.action }
  func commandReturn(on taskID: String) -> PaletteAction? {
    model.paletteEntries.first { $0.taskID == taskID }?.alternateAction
  }

  await model.open("KAN-1")
  await model.goBack()?.value
  logs.update(
    board: needsYou(
      session("s1", last: 1, resume: "claude --resume s1"),
      session("s2", state: .needsInput, last: 2, resume: "claude --resume s2")),
    detail: needsYou(
      session("s1", last: 1, resume: "claude --resume s1"),
      session("s2", last: 2, resume: "claude --resume s2"),
      session("s3", state: .needsInput, last: 3, resume: "claude --resume s3"),
      session("s4", state: .working, last: 4, resume: "codex resume s4")),
    holdingTheNextRead: true)
  await model.refresh()

  let reading = model.goForward()
  #expect(model.page == .task("KAN-1"))
  #expect(copyAction() == .copyResumeCommand("claude --resume s2"), "the snapshot's, not the copy cached in history")
  #expect(commandReturn(on: "KAN-1") == copyAction())

  logs.release()
  await reading?.value
  #expect(copyAction() == .copyResumeCommand("claude --resume s3"), "the detail's waiting session, not its newest")
  #expect(commandReturn(on: "KAN-1") == copyAction())
  #expect(commandReturn(on: "KAN-2") == .copyResumeCommand("codex resume b1"))
}

@MainActor
@Test func theFooterShowsTheArrowsAndAddsReboundMoveKeys() throws {
  let temporary = try TemporaryKeymap()
  defer { temporary.remove() }
  let keymap = temporary.keymap
  func footer(copyEnabled: Bool = true) -> [String] {
    PaletteFooter.hints(keymap: keymap, copyEnabled: copyEnabled).map { hint in
      ([hint.title] + hint.keys).joined(separator: " ") + (hint.dimmed ? " (dimmed)" : "")
    }
  }

  #expect(footer() == ["move ↑ ↓", "open ↩", "copy resume command ⌘ ↩"])
  #expect(footer(copyEnabled: false) == ["move ↑ ↓", "open ↩", "copy resume command ⌘ ↩ (dimmed)"])

  #expect(keymap.bind(KeyChord("j", [.control, .shift]), to: .paletteDown) == nil)
  #expect(footer() == ["move ↑ ↓", "move down ⌃⇧J", "open ↩", "copy resume command ⌘ ↩"])
  #expect(keymap.bind(KeyChord("k", [.control, .shift]), to: .paletteUp) == nil)
  #expect(footer() == ["move ↑ ↓", "move up ⌃⇧K", "move down ⌃⇧J", "open ↩", "copy resume command ⌘ ↩"])
  keymap.resetAll()
  #expect(footer() == ["move ↑ ↓", "open ↩", "copy resume command ⌘ ↩"])
  keymap.clear(.paletteDown)
  #expect(footer() == ["move ↑ ↓", "open ↩", "copy resume command ⌘ ↩"], "a cleared key adds no hint")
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
  #expect(actions(model).first?.action == .markDone("KAN-2"))
  #expect(actions(model).first?.title == "Mark done")

  model.beginEditing(.intent)
  #expect(!model.paletteEntries.contains { finishing.contains($0.action) }, "an open edit holds the task")
  model.cancelEditing()

  await model.open("KAN-4")
  #expect(actions(model).first?.action == .reopen("KAN-4"))
  #expect(actions(model).first?.title == "Reopen")

  await model.open("KAN-99")
  #expect(model.detailError != nil)
  #expect(actions(model).first?.id == "command:newTask", "a detail that was never read cannot act")
}

@MainActor
@Test func copyHandoffCopiesTheOpenDetailsText() async throws {
  let copied = CopiedText()
  let (model, directory) = try await makeModel(mixedBoard, copied: copied)
  defer { try? FileManager.default.removeItem(at: directory) }
  func entry() -> PaletteEntry? { actions(model).first { $0.title == "Copy handoff" } }

  model.selectedTaskID = "KAN-2"
  #expect(entry() == nil, "a card selected on the board has no handoff to copy")

  for (taskID, before) in [("KAN-2", ["Mark done"]), ("KAN-4", ["Reopen", "Archive"])] {
    await model.open(taskID)
    #expect(actions(model).prefix(before.count + 1).map(\.title) == before + ["Copy handoff"])
    model.paletteOpen = true
    await model.perform(try #require(entry()).action)
    #expect(copied.latest == "Continue \(taskID)")
    #expect(!model.paletteOpen)
    #expect(model.page == .task(taskID))
  }

  model.closeDetail()
  #expect(entry() == nil)
  await model.open("KAN-99")
  #expect(model.detailError != nil)
  #expect(entry() == nil, "a detail that was never read has no text")
}

private let threeOpen = Array(mixedBoard.prefix(3))

/// In board order, Needs you, Blocked, Working, then Waiting for next: O-7, O-4, O-2, O-5, O-1, O-3,
/// O-6. Each column lists its newest update first, so the order differs from the update order.
private let sevenOpen = [
  task("O-1", .idle, updated: 70), task("O-2", .working, updated: 60), task("O-3", .idle, updated: 50),
  task("O-4", .blocked, updated: 40, blocked: "Needs a label"), task("O-5", .working, updated: 30),
  task("O-6", .idle, updated: 20), task("O-7", .needsYou, updated: 10),
]

/// D-12 finished last and D-1 first, while their updates run the other way, so the order follows
/// when each finished. D-1 has the only title with “hook” in it.
private let twelveDone = (1...12).map { number in
  var done = task("D-\(number)", .done, updated: UInt64(100 - number), done: UInt64(number))
  if number == 1 { done.title = "Rotate the hook logs" }
  return done
}

@MainActor
@Test func anEmptyQueryListsFiveTasksOpenOnesFirstThenTheNewestDone() async throws {
  let boards: [(String, [TaskView], [String])] = [
    ("3 open", threeOpen + twelveDone, ["KAN-1", "KAN-3", "KAN-2", "D-12", "D-11"]),
    ("7 open", sevenOpen + twelveDone, ["O-7", "O-4", "O-2", "O-5", "O-1"]),
    ("0 open", twelveDone, ["D-12", "D-11", "D-10", "D-9", "D-8"]),
  ]
  for (name, tasks, listed) in boards {
    let (model, directory) = try await makeModel(tasks)
    defer { try? FileManager.default.removeItem(at: directory) }
    for query in ["", "   ", "\n\t"] {
      let section = PaletteResults(query: query, entries: model.paletteEntries).sections.first
      #expect(section?.kind == .tasks)
      #expect(section?.entries.compactMap(\.taskID) == listed, "\(name), query \(query.debugDescription)")
    }
  }
}

@MainActor
@Test func aQueryFindsTasksPastTheFirstFiveAndRunsThem() async throws {
  let (model, directory) = try await makeModel(sevenOpen + twelveDone)
  defer { try? FileManager.default.removeItem(at: directory) }

  let byID = PaletteResults(query: "d-1", entries: model.paletteEntries)
  #expect(byID.rows.compactMap(\.taskID) == ["D-1", "D-12", "D-11", "D-10"])
  let byTitleWord = PaletteResults(query: "hook", entries: model.paletteEntries)
  #expect(byTitleWord.rows.compactMap(\.taskID) == ["D-1"])

  for (query, taskID) in [("o-6", "O-6"), ("hook", "D-1")] {
    let row = try #require(PaletteResults(query: query, entries: model.paletteEntries).selection(nil))
    #expect(row.taskID == taskID)
    model.paletteOpen = true
    await model.perform(row.action)
    #expect(!model.paletteOpen)
    #expect(model.page == .task(taskID))
    #expect(model.detail?.task.id == taskID)
  }
}

@MainActor
@Test func archivedDoneTasksAreNeitherListedNorFound() async throws {
  let archived = twelveDone.map { done in
    var archived = done
    archived.archivedMs = 200
    return archived
  }
  let (model, directory) = try await makeModel(threeOpen, archived: archived)
  defer { try? FileManager.default.removeItem(at: directory) }

  func taskRows(_ query: String) -> [String] {
    PaletteResults(query: query, entries: model.paletteEntries).rows.compactMap(\.taskID)
  }
  #expect(taskRows("") == ["KAN-1", "KAN-3", "KAN-2"])
  #expect(taskRows("d-1").isEmpty)
  #expect(taskRows("hook").isEmpty)
}

/// The board still lists D-1 as done, past the first five rows, when its detail read finds it
/// reopened with a session to resume.
@MainActor
@Test func theOpenTaskPastTheFirstFiveIsOnlyFoundButKeepsItsResumeCommand() async throws {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = snapshot(tasks: threeOpen + twelveDone)
  let reopened = task("D-1", .idle, sessions: [session("r1", resume: "codex resume r1")])
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board },
    readDetail: taskReads { _, taskID in
      guard let task = taskID == "D-1" ? reopened : board.tasks.first(where: { $0.id == taskID }) else {
        throw BoardError.NotFound(message: "task \(taskID)")
      }
      return detail(task)
    })
  await model.refresh()
  await model.open("D-1")
  let copy = PaletteAction.copyResumeCommand("codex resume r1")

  let empty = PaletteResults(query: "", entries: model.paletteEntries)
  #expect(!empty.rows.contains { $0.taskID == "D-1" })
  #expect(empty.rows.contains { $0.action == copy })

  let found = try #require(PaletteResults(query: "d-1", entries: model.paletteEntries).selection(nil))
  #expect(found.taskID == "D-1")
  #expect(found.alternateAction == copy)
}

@MainActor
@Test func aTaskOpenedFromAListPageOpensOverItAndBothEscAndBackReturnThere() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .done
  model.paletteOpen = true

  await model.perform(.openTask("KAN-2"))
  #expect(!model.paletteOpen)
  #expect(model.section == .done)
  #expect(model.page == .task("KAN-2"))
  #expect(model.detail?.task.id == "KAN-2")

  await model.goBack()?.value
  #expect(model.page == .done)
  await model.goForward()?.value
  #expect(model.page == .task("KAN-2"))
  model.closeDetail()
  #expect(model.page == .done)
}

@MainActor
@Test func goToTheSectionUnderADetailClosesTheDetail() async throws {
  let (model, directory) = try await makeModel(mixedBoard)
  defer { try? FileManager.default.removeItem(at: directory) }
  func goTo() -> [String] { actions(model).map(\.id).filter { $0.hasPrefix("section:") } }
  let everySection = [
    "section:board", "section:needsYou", "section:working", "section:waiting", "section:done", "section:catchUp",
  ]

  model.section = .done
  #expect(goTo() == everySection.filter { $0 != "section:done" })
  await model.open("KAN-2")
  #expect(goTo() == everySection)
  model.paletteOpen = true
  await model.perform(.showSection(.done))
  #expect(model.page == .done)

  model.section = .board
  #expect(!goTo().contains("section:board"))
  await model.open("KAN-1")
  #expect(goTo() == everySection)
  await model.perform(.showSection(.board))
  #expect(model.page == .board)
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
