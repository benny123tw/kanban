import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let day: UInt64 = 86_400_000
private let now: UInt64 = 1_000_000_000_000

/// Needs input N-1 and N-2, then Blocked B-1, although B-1 changed after N-2. Working W-1 and W-2. Waiting has one
/// task in each group, and the group order differs from the order they changed in. Done D-2 today and D-1 a month
/// ago, with A-1 archived.
private let tasks = [
  task("N-1", .needsYou, updated: now - 1),
  task("N-2", .needsYou, updated: now - 5),
  task("B-1", .blocked, updated: now - 3),
  task("W-1", .working, updated: now - 2),
  task("W-2", .working, updated: now - 4),
  task("O-1", .open, updated: now - 6),
  task("S-1", .stale, updated: now - 7),
  task("I-1", .idle, updated: now - 8),
  task("D-1", .done, updated: now - 30 * day, done: now - 30 * day),
  task("D-2", .done, updated: now - 9, done: now - 9),
]
private let archived = [task("A-1", .done, updated: now - 40 * day, done: now - 40 * day)]
private let projection = BoardProjection(snapshot: snapshot(now: now, tasks: tasks, archived: archived))

@Test func eachListPageOrdersItsRowsAsItsGroupsDrawThemWithoutTheHeaders() {
  #expect(projection.listOrder(.needsYou, showingArchived: false) == [.task("N-1"), .task("N-2"), .task("B-1")])
  #expect(projection.listOrder(.working, showingArchived: false) == [.task("W-1"), .task("W-2")])
  #expect(projection.waitingGroups.map(\.title) == ["Idle", "Stale", "Open"])
  #expect(projection.listOrder(.waiting, showingArchived: false) == [.task("I-1"), .task("S-1"), .task("O-1")])
  #expect(projection.doneGroups(now: now).map(\.title) == ["Today", "Older"])
  #expect(projection.listOrder(.done, showingArchived: false) == [.task("D-2"), .task("D-1")])
  #expect(projection.listOrder(.done, showingArchived: true) == [.task("D-2"), .task("D-1"), .task("A-1")])
}

/// Ties on the finish time, a done task with no finish time, one changed long after it finished, and one finished
/// after the snapshot's clock, read at clocks and in time zones that move the day boundaries.
@Test func theDoneOrderIsTheOrderTheDonePageDrawsItsRows() throws {
  let hour: UInt64 = 3_600_000
  let done = [
    task("D-1", .done, updated: now - 2 * hour, done: now - 2 * hour),
    task("D-2", .done, updated: now - 2 * hour, done: now - 2 * hour),
    task("D-3", .done, updated: now - 20 * hour),
    task("D-4", .done, updated: now - 30 * hour, done: now - 30 * hour),
    task("D-5", .done, updated: now - 5 * day, done: now - 5 * day),
    task("D-6", .done, updated: now - 9 * day, done: now - 9 * day),
    task("D-7", .done, updated: now + hour, done: now + hour),
    task("D-8", .done, updated: now - hour, done: now - 3 * day),
  ]
  let archived = [task("A-2", .done, done: now - day), task("A-1", .done, done: now - 2 * day)]
  let projection = BoardProjection(snapshot: snapshot(now: now, tasks: done, archived: archived))

  for zone in ["UTC", "Pacific/Kiritimati", "Pacific/Pago_Pago"] {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = try #require(TimeZone(identifier: zone))
    for clock in [now, now + 12 * hour, now + 3 * day] {
      let groups = projection.doneGroups(now: clock, calendar: calendar)
      #expect(groups.count > 1, "\(zone) at \(clock)")
      let drawn = groups.flatMap(\.cards).map { DetailTarget.task($0.id) }
      #expect(projection.listOrder(.done, showingArchived: false) == drawn, "\(zone) at \(clock)")
      #expect(
        projection.listOrder(.done, showingArchived: true) == drawn + projection.archivedCards.map { .task($0.id) },
        "\(zone) at \(clock)")
    }
  }
}

@Test func downAndUpStopAtTheEndsAndFirstAndLastJumpToThem() throws {
  let rows: [DetailTarget] = [.task("A"), .task("B"), .task("C")]
  let b = try #require(ListSelection(.task("B"), in: rows))
  #expect(ListSelection.target(.down, from: b, in: rows)?.target == .task("C"))
  #expect(ListSelection.target(.up, from: b, in: rows)?.target == .task("A"))
  #expect(ListSelection.target(.first, from: b, in: rows)?.target == .task("A"))
  #expect(ListSelection.target(.last, from: b, in: rows)?.target == .task("C"))
  #expect(ListSelection.target(.left, from: b, in: rows) == b, "a list has no columns")
  #expect(ListSelection.target(.right, from: b, in: rows) == b)

  let c = try #require(ListSelection(.task("C"), in: rows))
  #expect(ListSelection.target(.down, from: c, in: rows) == c)
  let a = try #require(ListSelection(.task("A"), in: rows))
  #expect(ListSelection.target(.up, from: a, in: rows) == a)
}

@Test func theFirstMoveSelectsTheFirstRowWithoutMovingPastIt() {
  let rows: [DetailTarget] = [.task("A"), .task("B"), .task("C")]
  for move in [CursorMove.down, .up, .first, .left, .right] {
    #expect(ListSelection.target(move, from: nil, in: rows)?.target == .task("A"), "\(move)")
  }
  #expect(ListSelection.target(.last, from: nil, in: rows)?.target == .task("C"))
  #expect(ListSelection.target(.down, from: nil, in: []) == nil)
}

@Test func aSelectedTaskThatLeavesHandsTheSelectionToTheRowInItsPlace() throws {
  let b = try #require(ListSelection(.task("B"), in: [.task("A"), .task("B"), .task("C"), .task("D")]))
  #expect(b.resolved(in: [.task("B"), .task("A"), .task("C")]) == ListSelection(.task("B"), in: [.task("B"), .task("A"), .task("C")]), "it follows its task")
  #expect(b.resolved(in: [.task("A"), .task("C"), .task("D")])?.target == .task("C"))
  #expect(b.resolved(in: [.task("A")])?.target == .task("A"), "past the end, the last row")
  #expect(b.resolved(in: []) == nil)

  let moved = try #require(b.resolved(in: [.task("X"), .task("Y"), .task("Z"), .task("B")]))
  #expect(moved.resolved(in: [.task("X"), .task("Y"), .task("Z")])?.target == .task("Z"), "the place it was last drawn at counts")
}

/// A pull model whose reads return `board.snapshot`, so a test can change what the next refresh finds.
@MainActor
private func makeModel(_ board: PaletteWindowTests.Snapshots) async throws -> (BoardModel, URL) {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.snapshot },
    readDetail: taskReads { _, taskID in
      guard let task = board.snapshot.tasks.first(where: { $0.id == taskID }) else {
        throw BoardError.NotFound(message: "task \(taskID)")
      }
      return TaskDetail(
        nowMs: now, task: task,
        resume: ResumeContext(
          taskId: taskID, intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
        timeline: [], handoff: "")
    })
  await model.refresh()
  return (model, directory)
}

@MainActor
@Test func eachListPageKeepsItsOwnSelectionApartFromTheBoards() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .needsYou
  model.moveCursor(.down)
  #expect(model.listSelection(on: .needsYou) == .task("N-1"), "the first move selects the first row")
  model.moveCursor(.down)
  model.moveCursor(.down)
  #expect(model.listSelection(on: .needsYou) == .task("B-1"), "the move crosses into the Blocked group")
  model.section = .waiting
  #expect(model.listSelection(on: .waiting) == nil)
  model.moveCursor(.last)
  model.section = .board
  model.moveCursor(.down)
  #expect(model.selectedTaskID == "N-1", "the board's cursor is its own")

  await model.goBack()?.value
  #expect(model.page == .waiting)
  #expect(model.listSelection(on: .waiting) == .task("O-1"))
  await model.goBack()?.value
  #expect(model.page == .needsYou)
  #expect(model.listSelection(on: .needsYou) == .task("B-1"))
  await model.goForward()?.value
  await model.goForward()?.value
  #expect(model.page == .board)
  #expect(model.selectedTaskID == "N-1")
}

@MainActor
@Test func aRefreshThatTakesTheSelectedTaskOffItsPageSelectsTheRowInItsPlace() async throws {
  let working = (1...3).map { task("W-\($0)", .working, updated: now - UInt64($0)) }
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: working))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .working
  model.moveCursor(.down)
  model.moveCursor(.down)
  #expect(model.listSelection(on: .working) == .task("W-2"))

  model.section = .done
  board.snapshot = snapshot(now: now, tasks: [working[0], task("W-2", .done, done: now), working[2]])
  await model.refresh()
  await model.goBack()?.value
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-3"), "also when the row left while another page showed")

  board.snapshot = snapshot(now: now, tasks: [working[0]])
  await model.refresh()
  #expect(model.listSelection(on: .working) == .task("W-1"), "past the end, the last row")

  board.snapshot = snapshot(now: now, tasks: [])
  await model.refresh()
  #expect(model.listSelection(on: .working) == nil)
}

@MainActor
@Test func hidingArchivedTasksMovesASelectionOffTheirRows() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks, archived: archived))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .done
  model.showsArchivedTasks = true
  model.moveCursor(.last)
  #expect(model.listSelection(on: .done) == .task("A-1"))

  model.showsArchivedTasks = false
  #expect(model.listSelection(on: .done) == .task("D-1"))
}

@MainActor
@Test func returnOpensTheSelectedRowAndEscReturnsToItsListWithTheRowSelected() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .working
  await model.openCursor()
  #expect(model.page == .working, "Return opens nothing before a row is selected")

  model.moveCursor(.down)
  await model.openCursor()
  #expect(model.page == .task("W-1"))
  #expect(model.section == .working, "the detail opens over its list")
  #expect(model.backHistory.map(\.page) == [.board, .working])

  await model.openNeighbor(1)
  #expect(model.page == .task("W-2"), "J still walks the board column")
  model.closeDetail()
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-2"), "the row of the task on screen")

  await model.open("W-1")
  model.closeDetail()
  #expect(model.listSelection(on: .working) == .task("W-1"), "a click selects the row it opens")
}

/// As from the palette.
@MainActor
@Test func aTaskOpenedOverAListThatDoesNotDrawItLeavesNoRowSelected() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .done
  model.moveCursor(.down)
  await model.open("W-1")
  #expect(model.page == .task("W-1"))
  model.closeDetail()
  #expect(model.page == .done)
  #expect(model.listSelection(on: .done) == nil)

  model.moveCursor(.down)
  await model.open("W-1")
  await model.goBack()?.value
  #expect(model.page == .done)
  #expect(model.listSelection(on: .done) == nil, "Back too")
}

/// The menu bar popover and a notification open a task before the window shows it, so the window opening must not
/// take the task's row away.
@MainActor
@Test func returningFromADetailSelectsItsRowWhateverOpenedIt() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .working
  model.moveCursor(.down)

  await model.open("W-2")
  model.setPagePresentationActive(true)
  model.closeDetail()
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-2"))

  model.setPagePresentationActive(false)
  await model.open("W-1")
  model.setPagePresentationActive(true)
  await model.goBack()?.value
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-1"))

  await model.open("W-1")
  await model.open("W-2")
  model.closeDetail()
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-2"), "a task opened over another detail")
}

/// History saves a list's selection with the page, as it saves the board's.
@MainActor
@Test func backAndForwardReturnToAListWithTheSelectionItWasLeftWith() async throws {
  let board = PaletteWindowTests.Snapshots(snapshot(now: now, tasks: tasks))
  let (model, directory) = try await makeModel(board)
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .working
  model.moveCursor(.last)
  model.section = .done
  model.section = .working
  #expect(model.listSelection(on: .working) == nil)
  model.moveCursor(.down)

  await model.goBack()?.value
  #expect(model.page == .done)
  #expect(model.listSelection(on: .done) == nil)
  await model.goBack()?.value
  #expect(model.page == .working)
  #expect(model.listSelection(on: .working) == .task("W-2"))
  await model.goForward()?.value
  await model.goForward()?.value
  #expect(model.listSelection(on: .working) == .task("W-1"))
}
