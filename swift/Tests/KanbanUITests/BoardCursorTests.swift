import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// Needs you: N-1. Blocked: empty. Working: W-1, W-2, W-3. Waiting: empty. Done: D-12 to D-3
/// drawn, D-2 and D-1 in the overflow.
private let board =
  [
    task("N-1", .needsYou, updated: 5),
    task("W-1", .working, updated: 9),
    task("W-2", .working, updated: 8),
    task("W-3", .working, updated: 7),
  ] + (1...12).map { task("D-\($0)", .done, updated: 1, done: UInt64($0)) }

private let projection = BoardProjection(snapshot: snapshot(tasks: board))

private func detail(_ task: TaskView) -> TaskDetail {
  TaskDetail(
    nowMs: 0, task: task,
    resume: ResumeContext(
      taskId: task.id, intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
    timeline: [], handoff: "")
}

/// Serves `board` until told to fail every later read.
private final class BoardReads: @unchecked Sendable {
  private let lock = NSLock()
  private var failing = false

  func failFromNow() { lock.withLock { failing = true } }

  func read() throws -> BoardSnapshot {
    if lock.withLock({ failing }) { throw BoardError.Io(path: "tasks.jsonl", message: "Permission denied") }
    return snapshot(tasks: board)
  }
}

/// A pull model over `board`. The directory only has to exist; nothing is written to it.
@MainActor
private func makeModel(_ reads: BoardReads = BoardReads()) async throws -> (BoardModel, URL) {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  let snapshot = snapshot(tasks: board)
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in try reads.read() },
    readDetail: taskReads { _, taskID in
      guard let task = snapshot.tasks.first(where: { $0.id == taskID }) else {
        throw BoardError.NotFound(message: "task \(taskID)")
      }
      return detail(task)
    })
  await model.refresh()
  return (model, directory)
}

@Test func aCursorOnNoDrawnCardStartsAtTheFirstCardOfTheFirstNonEmptyColumn() {
  for move in [CursorMove.down, .up, .left, .right] {
    #expect(projection.cursorTarget(move, from: nil) == "N-1")
    #expect(projection.cursorTarget(move, from: "KAN-404") == "N-1")
    #expect(projection.cursorTarget(move, from: "D-1") == "N-1", "a Done overflow card is not drawn")
  }
  let noNeedsYou = BoardProjection(snapshot: snapshot(tasks: Array(board.dropFirst())))
  #expect(noNeedsYou.cursorTarget(.down, from: nil) == "W-1")
}

@Test func jAndKMoveWithinTheColumnAndStopAtTheEnds() {
  #expect(projection.cursorTarget(.down, from: "W-1") == "W-2")
  #expect(projection.cursorTarget(.down, from: "W-2") == "W-3")
  #expect(projection.cursorTarget(.down, from: "W-3") == "W-3")
  #expect(projection.cursorTarget(.up, from: "W-2") == "W-1")
  #expect(projection.cursorTarget(.up, from: "W-1") == "W-1")
}

@Test func hAndLSkipEmptyColumnsKeepTheRowAndClampItToTheColumn() {
  #expect(projection.cursorTarget(.right, from: "W-3") == "D-10", "skips Waiting and keeps row 3")
  #expect(projection.cursorTarget(.left, from: "W-3") == "N-1", "skips Blocked and clamps to its one card")
  #expect(projection.cursorTarget(.right, from: "N-1") == "W-1")
  #expect(projection.cursorTarget(.left, from: "D-5") == "W-3", "row 8 clamps to the last working card")
  #expect(projection.cursorTarget(.left, from: "N-1") == "N-1")
  #expect(projection.cursorTarget(.right, from: "D-12") == "D-12")
}

@Test func theCursorStopsAtTheLastDrawnDoneCard() {
  #expect(projection.cursorTarget(.down, from: "D-3") == "D-3")
  #expect(projection.drawsCard("D-3"))
  #expect(!projection.drawsCard("D-2"))
}

@Test func ggAndGJumpToTheFirstAndLastDrawnCardsInTheColumn() {
  #expect(projection.cursorTarget(.first, from: "W-2") == "W-1")
  #expect(projection.cursorTarget(.last, from: "W-2") == "W-3")
  #expect(projection.cursorTarget(.first, from: "D-3") == "D-12")
  #expect(projection.cursorTarget(.last, from: "D-12") == "D-3")
}

@Test func ggAndGSeedInTheFirstNonEmptyColumnBeforeJumping() {
  let noNeedsYou = BoardProjection(snapshot: snapshot(tasks: Array(board.dropFirst())))
  for selection in [nil, "KAN-404", "D-1"] {
    #expect(noNeedsYou.cursorTarget(.first, from: selection) == "W-1")
    #expect(noNeedsYou.cursorTarget(.last, from: selection) == "W-3")
  }
}

@Test func aBoardWithoutCardsHasNoCursor() {
  let empty = BoardProjection(snapshot: snapshot(tasks: []))
  #expect(empty.cursorTarget(.down, from: nil) == nil)
  #expect(empty.cursorTarget(.right, from: "KAN-1") == nil)
  #expect(empty.cursorTarget(.first, from: nil) == nil)
  #expect(empty.cursorTarget(.last, from: nil) == nil)
}

@Test func twoGPressesWithinASecondCompleteTheSequenceAndConsumeThePrefix() {
  var prefix = BoardGPrefix()
  let start = ContinuousClock.now
  let first = prefix.press(at: start)
  let second = prefix.press(at: start + .milliseconds(999))
  let third = prefix.press(at: start + .milliseconds(999))
  #expect(!first)
  #expect(second)
  #expect(!third)
}

@Test func anotherKeyOrAOneSecondTimeoutClearsTheGPrefix() {
  var prefix = BoardGPrefix()
  let start = ContinuousClock.now
  _ = prefix.press(at: start)
  prefix.reset()
  let afterAnotherKey = prefix.press(at: start + .milliseconds(100))
  let afterTimeout = prefix.press(at: start + .milliseconds(1100))
  let next = prefix.press(at: start + .milliseconds(1200))
  #expect(!afterAnotherKey)
  #expect(!afterTimeout)
  #expect(next)
}

@MainActor
@Test func cursorMovesStayOnTheBoardAndAddNoHistory() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("W-2")
  await model.goBack()?.value
  let forward = model.forwardHistory.map(\.page)

  model.selectedTaskID = nil
  model.moveCursor(.down)
  #expect(model.selectedTaskID == "N-1")
  model.moveCursor(.right)
  model.moveCursor(.down)
  #expect(model.selectedTaskID == "W-2")
  model.moveCursor(.last)
  #expect(model.selectedTaskID == "W-3")
  model.moveCursor(.first)
  #expect(model.selectedTaskID == "W-1")

  #expect(model.page == .board)
  #expect(model.backHistory.isEmpty)
  #expect(model.forwardHistory.map(\.page) == forward)
}

@MainActor
@Test func returnOpensTheCursorCardAndBackReturnsToTheBoardWithIt() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.moveCursor(.down)
  model.moveCursor(.right)
  model.moveCursor(.down)

  await model.openCursor()
  #expect(model.page == .task("W-2"))
  #expect(model.detail?.task.id == "W-2")
  #expect(model.backHistory.map(\.page) == [.board])

  await model.goBack()?.value
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "W-2")
}

@MainActor
@Test func returnWithoutADrawnCursorCardOpensNothing() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.openCursor()
  model.selectedTaskID = "D-1"
  await model.openCursor()

  #expect(model.page == .board)
  #expect(model.backHistory.isEmpty)
}

@MainActor
@Test func openingACardFromTheBoardMovesTheCursorBeforeTheBoardIsRecorded() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.moveCursor(.down)

  await model.open("W-3")
  await model.goBack()?.value
  #expect(model.selectedTaskID == "W-3")

  await model.open("W-1")
  await model.open("N-1")
  await model.goBack()?.value
  #expect(model.page == .task("W-1"))
  model.closeDetail()
  #expect(model.selectedTaskID == "W-1", "a task opened over a detail leaves that detail's selection alone")
}

@MainActor
@Test func cursorKeysDoNothingWhileAFailedReadReplacesTheBoard() async throws {
  let reads = BoardReads()
  let (model, directory) = try await makeModel(reads)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.moveCursor(.down)

  reads.failFromNow()
  await model.refresh()
  guard case .failed = model.phase else {
    Issue.record("expected the failure view, got \(model.phase)")
    return
  }
  #expect(model.projection?.drawsCard("N-1") == true, "the last board is kept behind Try again")

  model.moveCursor(.right)
  await model.openCursor()
  #expect(model.selectedTaskID == "N-1")
  #expect(model.page == .board)
  #expect(model.backHistory.isEmpty)
}

@MainActor
@Test func theBoardWindowOpensWithNothingSelectedOnTheBoardOrAList() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  // Filing a session from the menu bar popover selects its task before the window has ever opened.
  model.select("W-2")
  model.setPagePresentationActive(true)
  #expect(model.selectedTaskID == nil, "at launch")

  model.moveCursor(.down)
  model.setPagePresentationActive(true)
  #expect(model.selectedTaskID == "N-1", "a window that comes back into view was open all along")

  model.setPagePresentationActive(false)
  #expect(model.selectedTaskID == nil, "when it closes, so it opens again without the old ring")
  model.select("W-2")
  model.setPagePresentationActive(true)
  #expect(model.selectedTaskID == nil, "when it opens again after being closed")

  model.section = .working
  model.moveCursor(.down)
  model.setPagePresentationActive(false)
  #expect(model.listSelection(on: .working) == nil)
  model.moveCursor(.down)
  model.setPagePresentationActive(true)
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == nil)

  await model.open("W-2")
  model.setPagePresentationActive(false)
  model.setPagePresentationActive(true)
  model.closeDetail()
  #expect(model.listSelection(on: .working) == .task("W-2"), "the page under an open detail keeps its task")
}

/// A task in the Done overflow has no card to draw a ring on until the overflow shrinks.
@MainActor
@Test func escClearsASelectionTheBoardDoesNotDraw() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("D-1")
  model.closeDetail()
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "D-1")

  #expect(model.clearSelection() == false, "no ring was visible")
  #expect(model.selectedTaskID == nil)

  model.moveCursor(.down)
  #expect(model.clearSelection() == true)
  #expect(model.selectedTaskID == nil)
}

@MainActor
@Test func aPageChosenFromTheSidebarShowsNothingSelected() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.moveCursor(.down)
  model.section = .working
  model.moveCursor(.down)

  model.section = .board
  #expect(model.selectedTaskID == nil)
  model.moveCursor(.down)
  model.section = .working
  #expect(model.listSelection(on: .working) == nil)

  await model.open("W-2")
  model.section = .board
  #expect(model.page == .board)
  #expect(model.selectedTaskID == nil, "the sidebar over a detail is no return from it")

  model.moveCursor(.down)
  model.section = .board
  #expect(model.selectedTaskID == nil, "choosing the page on screen starts it anew too")
}

/// The menu bar popover and a notification open a task before the window shows it, so the window opening must not
/// take the task's card away.
@MainActor
@Test func returningFromADetailSelectsItsCardWhateverOpenedIt() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.moveCursor(.down)

  await model.open("W-2")
  model.setPagePresentationActive(true)
  model.closeDetail()
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "W-2")

  model.setPagePresentationActive(false)
  model.setPagePresentationActive(true)
  await model.open("W-3")
  await model.goBack()?.value
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "W-3", "Back returns to the board with the opened card selected")

  model.setPagePresentationActive(false)
  await model.open("W-1")
  model.setPagePresentationActive(true)
  await model.goBack()?.value
  #expect(model.selectedTaskID == "W-1")

  await model.open("W-2")
  await model.open("N-1")
  model.closeDetail()
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "N-1", "a task the palette opened over another detail")
}
