import AppKit
import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@Test func rowsFollowTheCoresGroupsWithoutTheEmptyOnes() {
  let tasks = [task("KAN-1", .stale), task("KAN-2", .blocked), task("KAN-3", .done), task("KAN-4", .open)]
  let projection = BoardProjection(
    snapshot: snapshot(
      tasks: tasks, archived: [task("KAN-5", .done)], unassigned: [session("loose", agent: "claude")],
      catchUp: [
        catchUpEntry(.task(id: "KAN-2"), .needsYou), catchUpEntry(.task(id: "KAN-1"), .needsYou),
        catchUpEntry(.task(id: "KAN-5"), .finished), catchUpEntry(.task(id: "KAN-3"), .finished),
        catchUpEntry(.session(key: "claude:loose"), .finished), catchUpEntry(.task(id: "KAN-4"), .other),
      ]))

  #expect(projection.catchUp.map(\.id.title) == ["Needs you", "Finished", "Other changes"])
  #expect(
    projection.catchUp.map { $0.rows.map(\.id) } == [
      [.task("KAN-2"), .task("KAN-1")], [.task("KAN-5"), .task("KAN-3"), .session("claude:loose")], [.task("KAN-4")],
    ])
  let rows = projection.catchUpRows
  #expect(
    rows.map(\.status) == [.blocked, .needsYou, .done, .done, .waiting, .waiting],
    "a question the board calls stale still needs you")
  #expect(rows.map(\.title) == ["Task KAN-2", "Task KAN-1", "Task KAN-5", "Task KAN-3", "Session loose", "Task KAN-4"])
  #expect(rows.map(\.agent?.name) == [nil, nil, nil, nil, "Claude", nil])
  #expect(CatchUpGroup.working.title == "Still working")
}

@Test func eachChangeSaysWhoDidWhat() {
  typealias Wording = (change: CatchUpChange, byAgent: String, alone: String)
  let wordings: [Wording] = [
    (catchUpChange(.created), "Claude created the task", "Created"),
    (catchUpChange(.noted, " Fixed it\n"), "Claude noted: Fixed it", "Noted: Fixed it"),
    (catchUpChange(.blocked, "Need a label"), "Claude blocked it: Need a label", "Blocked: Need a label"),
    (catchUpChange(.unblocked), "Claude unblocked it", "Unblocked"),
    (catchUpChange(.done), "Claude marked it done", "Marked done"),
    (catchUpChange(.reopened), "Claude reopened it", "Reopened"),
    (catchUpChange(.sessionWorking), "Claude started working", "A session started working"),
    (catchUpChange(.sessionWaiting, "Install browsers"), "Claude is waiting: Install browsers",
      "A session is waiting: Install browsers"),
    (catchUpChange(.sessionWaiting), "Claude is waiting for your input", "A session is waiting for your input"),
    (catchUpChange(.turnEnded), "Claude finished its turn", "A session finished its turn"),
    (catchUpChange(.turnStopped), "Claude stopped before its turn ended", "A session stopped before its turn ended"),
    (catchUpChange(.snoozeEnded), "Snooze ended", "Snooze ended"),
  ]
  for wording in wordings {
    var alone = wording.change
    alone.agent = nil
    #expect(CatchUpRow.line(wording.change) == wording.byAgent)
    #expect(CatchUpRow.line(alone) == wording.alone)
  }
}

@Test func aRowCountsTheChangesItLeavesOutAndShowsTheNextStepOfAFinishedTask() throws {
  func next(_ source: NextStepSource) -> NextStep {
    NextStep(text: "Ship it", source: source, sessionKey: nil, agent: nil, tsMs: 1)
  }
  func lines(_ task: TaskView, _ group: CatchUpGroup, more: UInt64 = 0) throws -> [String] {
    let entry = catchUpEntry(.task(id: task.id), group, [catchUpChange(.turnEnded)], more: more)
    let projection = BoardProjection(snapshot: snapshot(tasks: [task], catchUp: [entry]))
    return try #require(projection.catchUpRows.first).lines
  }
  let turnEnded = "Claude finished its turn"

  let finished = task("KAN-1", .idle, next: next(.sessionTurn))
  #expect(try lines(finished, .finished, more: 2) == [turnEnded, "2 more changes", "Next: Ship it"])
  #expect(try lines(finished, .finished) == [turnEnded, "Next: Ship it"])
  #expect(try lines(finished, .working) == [turnEnded], "the next step is for a finished task")
  #expect(try lines(task("KAN-1", .idle, next: next(.latestNote)), .finished) == [turnEnded], "a note is a change")
  #expect(try lines(task("KAN-1", .done, next: next(.sessionTurn)), .finished) == [turnEnded])
}

@Test func voiceOverReadsTheWholeRow() throws {
  let projection = BoardProjection(
    snapshot: snapshot(
      now: 200_000, tasks: [task("KAN-1", .idle)], unassigned: [session("s-1", state: .needsInput)],
      catchUp: [
        catchUpEntry(.task(id: "KAN-1"), .finished, changed: 20_000, [catchUpChange(.turnEnded)], more: 2),
        catchUpEntry(.session(key: "codex:s-1"), .needsYou, changed: 200_000, [catchUpChange(.sessionWaiting)]),
      ]))
  #expect(
    projection.catchUpRows.map { $0.accessibilityLabel(now: 200_000) } == [
      "Codex, Session s-1, Needs you, Claude is waiting for your input, changed just now",
      "KAN-1, Task KAN-1, Waiting for next, Claude finished its turn, 2 more changes, changed 3 minutes ago",
    ])
}

/// Every task of `LiveFixture` and the sessions alpha and beta are new here, because the user saw nothing yet. The
/// session loose only started, which is no change.
@MainActor
private struct Away {
  let directory: URL
  let model: BoardModel

  static let everything: [DetailTarget] = [
    .task("KAN-1"), .task("KAN-2"), .task("KAN-5"), .task("KAN-7"), .session("claude:alpha-1"),
    .session("claude:beta-1"), .task("KAN-3"), .task("KAN-4"), .task("KAN-6"),
  ]

  init(live: Bool = false) async throws {
    directory = try makeSessionPageDirectory()
    try Data(#"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{}}"#.utf8)
      .write(to: directory.appendingPathComponent("seen.json"))
    model = BoardModel(dataDirectory: directory.path, loadNow: false)
    if live {
      await model.startLive()
      try #require(await eventually { model.phase == .ready })
    } else {
      await model.refresh()
    }
    model.setPagePresentationActive(true)
    #expect(rows == Self.everything)
  }

  var rows: [DetailTarget] { model.projection?.catchUpRows.map(\.id) ?? [] }
  var seenFile: URL { directory.appendingPathComponent("seen.json") }

  func everythingBut(_ seen: DetailTarget...) -> [DetailTarget] { Self.everything.filter { !seen.contains($0) } }

  /// What another program writes while the app runs, shown by the model once this returns.
  func note(_ text: String, on taskID: String) async throws {
    try append(
      #"{"ts_ms":\#(wallMs() + 1),"op":"note","task":"\#(taskID)","text":"\#(text)"}"#,
      to: directory.appendingPathComponent("tasks.jsonl"))
    await model.refresh()
    #expect(lines(of: .task(taskID))?.first == "Noted: \(text)")
  }

  func lines(of target: DetailTarget) -> [String]? {
    model.projection?.catchUpRows.first { $0.id == target }?.lines
  }

  /// Marks are written in the background, so one that should not happen gets the time to.
  func settle() async {
    try? await Task.sleep(for: .milliseconds(200))
    await model.refresh()
  }

  func close() async {
    await model.shutdown()
    try? FileManager.default.removeItem(at: directory)
  }
}

@MainActor
@Suite(.endsHangs)
struct CatchUpModelTests {
  @Test func rowsComeFromTheLogsWithWhatHappened() async throws {
    let away = try await Away()
    #expect(away.lines(of: .task("KAN-1")) == ["Codex is waiting: Run tests", "Created"])
    #expect(away.lines(of: .task("KAN-2")) == ["Codex finished its turn", "Blocked: Need a runner label", "Created"])
    #expect(away.lines(of: .task("KAN-5")) == ["Codex finished its turn", "Created", "Next: write docs"])
    #expect(away.lines(of: .session("claude:alpha-1")) == ["Claude finished its turn"])
    await away.close()
  }

  @Test(arguments: [false, true])
  func openingAPageMarksItsSubjectOnly(live: Bool) async throws {
    let away = try await Away(live: live)
    await away.model.open("KAN-5")
    #expect(await eventually { away.rows == away.everythingBut(.task("KAN-5")) })
    await away.model.open(.session("claude:alpha-1"))
    #expect(await eventually { away.rows == away.everythingBut(.task("KAN-5"), .session("claude:alpha-1")) })
    await away.close()
  }

  @Test func theBoardTheListsAndThePaletteMarkNothing() async throws {
    let away = try await Away()
    let seen = try Data(contentsOf: away.seenFile)
    for section in BoardSection.allCases {
      away.model.section = section
      away.model.moveCursor(.down)
      away.model.paletteOpen = true
      _ = away.model.paletteEntries
    }
    await away.settle()
    #expect(try Data(contentsOf: away.seenFile) == seen)
    await away.close()
  }

  @Test(arguments: [false, true])
  func aChangeWhileAPageStaysOpenIsNewUntilTheUserLeavesIt(live: Bool) async throws {
    let away = try await Away(live: live)
    await away.model.open("KAN-5")
    #expect(await eventually { away.lines(of: .task("KAN-5")) == nil })

    try await away.note("While away", on: "KAN-5")
    await away.settle()
    #expect(away.lines(of: .task("KAN-5")) == ["Noted: While away", "Next: write docs"])

    away.model.closeDetail()
    #expect(await eventually { away.lines(of: .task("KAN-5")) == nil })
    await away.close()
  }

  @Test(arguments: [false, true])
  func jKBackAndForwardMarkThePagesTheyShow(live: Bool) async throws {
    let away = try await Away(live: live)
    let model = away.model
    await model.open("KAN-5")
    await model.openNeighbor(1)
    let neighbor = try #require(model.openTaskID)
    #expect(neighbor != "KAN-5")
    #expect(await eventually { away.rows == away.everythingBut(.task("KAN-5"), .task(neighbor)) })

    model.closeDetail()
    await away.settle()
    try await away.note("After the visit", on: neighbor)
    await model.goBack()?.value
    #expect(model.openTaskID == neighbor)
    #expect(await eventually { away.lines(of: .task(neighbor)) == nil })

    await model.goBack()?.value
    await away.settle()
    try await away.note("Again", on: neighbor)
    await model.goForward()?.value
    #expect(await eventually { away.lines(of: .task(neighbor)) == nil })
    await away.close()
  }

  /// A notification or a popover row can open the detail that is already open.
  @Test(arguments: [false, true])
  func openingTheOpenPageAgainIsAVisit(live: Bool) async throws {
    let away = try await Away(live: live)
    await away.model.open("KAN-5")
    #expect(await eventually { away.lines(of: .task("KAN-5")) == nil })
    try await away.note("While away", on: "KAN-5")
    await away.model.open("KAN-5")
    #expect(await eventually { away.lines(of: .task("KAN-5")) == nil })
    await away.close()
  }

  /// The model opens and reads a detail whether or not the window shows the pages.
  @Test(arguments: [false, true])
  func aPageIsSeenOnlyWhileTheWindowShowsThePages(live: Bool) async throws {
    let away = try await Away(live: live)
    let model = away.model
    await model.open("KAN-5")
    try await away.note("On screen", on: "KAN-5")
    model.setPagePresentationActive(false)
    #expect(await eventually { away.lines(of: .task("KAN-5")) == nil }, "the user leaves the page with the pages")

    try await away.note("Behind a closed window", on: "KAN-5")
    await model.open("KAN-6")
    await away.settle()
    #expect(away.lines(of: .task("KAN-5"))?.first == "Noted: Behind a closed window")
    #expect(away.lines(of: .task("KAN-6")) != nil)

    model.setPagePresentationActive(true)
    #expect(await eventually { away.lines(of: .task("KAN-6")) == nil })
    #expect(away.lines(of: .task("KAN-5")) != nil)
    await away.close()
  }

  @Test(arguments: [false, true])
  func markAllAsSeenCoversOnlyTheRowsThatWereOnScreen(live: Bool) async throws {
    let away = try await Away(live: live)
    away.model.section = .catchUp
    let onScreen = try #require(away.model.projection?.catchUpMarks)
    try await away.note("Just now", on: "KAN-6")

    await away.model.markSeen(onScreen)
    #expect(away.rows == [.task("KAN-6")], "the page shows it as soon as the call returns")
    #expect(away.lines(of: .task("KAN-6")) == ["Noted: Just now"])
    await away.close()
  }

  @Test func thePaletteOffersMarkAllAsSeenOnlyWhileCatchUpShowsRows() async throws {
    let away = try await Away()
    let model = away.model
    func markAll() -> PaletteEntry? { model.paletteEntries.first { $0.title == "Mark All as Seen" } }
    #expect(markAll() == nil)
    model.section = .catchUp
    let entry = try #require(markAll())

    model.paletteOpen = true
    await model.perform(entry.action)
    #expect(away.rows.isEmpty)
    #expect(markAll() == nil)
    #expect(model.page == .catchUp)
    await away.close()
  }

  @Test func theSelectionMovesOnAsRowsAreRead() async throws {
    let away = try await Away()
    let model = away.model
    model.section = .catchUp
    for _ in 0..<5 { model.moveCursor(.down) }
    #expect(model.listSelection(on: .catchUp) == .session("claude:alpha-1"))
    await model.openCursor()
    #expect(model.page == .session("claude:alpha-1"))
    #expect(await eventually { away.rows == away.everythingBut(.session("claude:alpha-1")) })

    model.closeDetail()
    #expect(model.page == .catchUp)
    #expect(model.listSelection(on: .catchUp) == .session("claude:beta-1"))
    await away.close()
  }

  @Test func clickingASessionsRowSelectsIt() async throws {
    let away = try await Away()
    let model = away.model
    model.section = .catchUp
    model.moveCursor(.down)
    await model.open(.session("claude:alpha-1"))
    #expect(await eventually { away.rows == away.everythingBut(.session("claude:alpha-1")) })

    model.closeDetail()
    #expect(model.listSelection(on: .catchUp) == .session("claude:beta-1"), "the row in its place")
    await away.close()
  }

  @Test func aFileFromANewerVersionSaysSoInsteadOfCaughtUp() async throws {
    let away = try await Away()
    let newer = Data(#"{"version":2}"#.utf8)
    try newer.write(to: away.seenFile)
    await away.model.refresh()
    #expect(away.rows.isEmpty)
    #expect(away.model.projection?.catchUpUnavailable == true)

    await away.model.markSeen([SeenMark(source: .task(id: "KAN-5"), throughMs: 1)])
    #expect(away.model.markSeenError?.contains("newer version") == true)
    #expect(try Data(contentsOf: away.seenFile) == newer)
    await away.close()
  }

  /// Reading `seen.json` from a FIFO holds the write inside kanban-core until the test fills it.
  @Test func quittingWaitsForAMarkInFlightAndStartsNoOther() async throws {
    let away = try await Away()
    let model = away.model
    let marks = try #require(model.projection?.catchUpMarks)
    let before = try Data(contentsOf: away.seenFile)
    try FileManager.default.removeItem(at: away.seenFile)
    try #require(mkfifo(away.seenFile.path, 0o600) == 0)

    let mark = Task { await model.markSeen(Array(marks.prefix(1))) }
    // Opening a FIFO to write without blocking succeeds only once someone reads it.
    var end: Int32 = -1
    #expect(
      await eventually {
        end = open(away.seenFile.path, O_WRONLY | O_NONBLOCK)
        return end >= 0
      })
    var quit = false
    let quitting = Task {
      await model.shutdown()
      quit = true
    }
    try? await Task.sleep(for: .milliseconds(200))
    #expect(!quit)

    let writer = FileHandle(fileDescriptor: end)
    try writer.write(contentsOf: before)
    try writer.close()
    await quitting.value
    let written = try Data(contentsOf: away.seenFile)
    #expect(written != before)
    #expect(!FileManager.default.fileExists(atPath: away.seenFile.path + ".kanban-tmp"))
    await mark.value

    await model.markSeen(marks)
    #expect(try Data(contentsOf: away.seenFile) == written, "nothing is written once quitting begins")
    await away.close()
  }
}

/// Part of the serialized `PaletteWindowTests`, because these tests host the board window.
extension PaletteWindowTests {
  enum Cover: CaseIterable {
    case closedWindow, setupGuide
  }

  /// A notification can open a detail at any time, also when the window has nothing to show it in.
  @Test(arguments: Cover.allCases)
  func aPageOpenedWhereNobodySeesItIsNewUntilItShows(_ cover: Cover) async throws {
    let defaults = try TemporaryDefaults()
    defer { defaults.remove() }
    let gate = SetupGate(defaults: defaults.defaults) { SetupModel(service: FakeSetupService(), finish: $0) }
    let hosted = try await host(showing: .setupRoot(gate), fromLogs: true)
    defer { hosted.close() }
    let model = hosted.model
    try Data(#"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{}}"#.utf8)
      .write(to: hosted.directory.appendingPathComponent("seen.json"))
    await model.refresh()
    func isNew(_ taskID: String) -> Bool { model.projection?.catchUpRows.contains { $0.id == .task(taskID) } == true }
    hosted.window.reportShown()
    await model.open("KAN-5")
    #expect(await eventually(in: hosted.window) { !isNew("KAN-5") })

    switch cover {
    case .closedWindow: hosted.window.close()
    case .setupGuide: gate.open()
    }
    #expect(await eventually(in: hosted.window) { !model.presentsPages })
    try append(blockLine("KAN-5"), to: hosted.directory.appendingPathComponent("tasks.jsonl"))
    await model.refresh()
    #expect(isNew("KAN-5"))
    await model.open("KAN-6")
    try? await Task.sleep(for: .milliseconds(200))
    await model.refresh()
    #expect(isNew("KAN-5"), "the change came while the page was not on screen")
    #expect(isNew("KAN-6"), "nobody saw this page open")

    switch cover {
    case .closedWindow: hosted.window.reportShown()
    case .setupGuide: try #require(gate.guide).setUpLater()
    }
    #expect(await eventually(in: hosted.window) { !isNew("KAN-6") })
    #expect(isNew("KAN-5"))
  }

  /// Pages can also arrive in a window that is not on screen, such as when a failed read recovers.
  @Test func pagesThatArriveInAHiddenWindowAreNotSeen() async throws {
    let defaults = try TemporaryDefaults()
    defer { defaults.remove() }
    let gate = SetupGate(defaults: defaults.defaults) { SetupModel(service: FakeSetupService(), finish: $0) }
    gate.open()
    let hosted = try await host(showing: .setupRoot(gate), fromLogs: true)
    defer { hosted.close() }
    try Data(#"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{}}"#.utf8)
      .write(to: hosted.directory.appendingPathComponent("seen.json"))
    await hosted.model.open("KAN-6")
    try #require(gate.guide).setUpLater()
    try await hosted.waitForTheBoardToTakeKeys()
    try? await Task.sleep(for: .milliseconds(200))
    await hosted.model.refresh()
    #expect(hosted.model.projection?.catchUpRows.contains { $0.id == .task("KAN-6") } == true)
  }

  @Test func catchUpScrollsLikeTheOtherLists() async throws {
    let hosted = try await host(showing: .board(reduceMotion: true))
    defer { hosted.close() }
    let tasks = (1...40).map { task("KAN-\($0)", .idle) }
    hosted.board.snapshot = snapshot(
      tasks: tasks, catchUp: tasks.map { catchUpEntry(.task(id: $0.id), .finished, [catchUpChange(.turnEnded)]) })
    await hosted.model.refresh()
    hosted.model.section = .catchUp
    try await hosted.waitForTheBoardToTakeKeys()

    try await hosted.press(Self.shiftG)
    #expect(hosted.model.listSelection(on: .catchUp) == .task("KAN-40"))
    func offset() -> CGFloat { hosted.model.scroll[.catchUp]?.offset.y ?? 0 }
    #expect(
      await eventually(in: hosted.window) { offset() > Theme.Metric.windowMinimum.height },
      "G scrolled only to \(offset())")

    let bottom = offset()
    try await hosted.press(Self.controlU)
    #expect(
      await eventually(in: hosted.window) { offset() < bottom - Theme.Metric.windowMinimum.height / 4 },
      "⌃U scrolled only to \(offset())")
    let halfUp = offset()

    hosted.model.section = .board
    hosted.model.scroll[.catchUp] = nil
    await hosted.model.goBack()?.value
    #expect(offset() == halfUp, "Back returns to the row the page was left at")
  }
}
