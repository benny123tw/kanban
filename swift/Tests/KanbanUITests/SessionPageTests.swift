import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let loose = "codex:loose"
private let alpha = "claude:alpha-1"
private let beta = "claude:beta-1"

/// The live fixture plus two idle sessions, so Unassigned lists loose, alpha, and beta from the newest.
func makeSessionPageDirectory() throws -> URL {
  let directory = try LiveFixture.makeDirectory()
  let now = wallMs()
  for (id, secondsAgo, prompt) in [("beta-1", UInt64(50), "Tidy the README"), ("alpha-1", 30, "Why does login loop?")] {
    let start = now - secondsAgo * 1_000
    for line in [
      #"{"ts_ms":\#(start),"agent":"claude","session_id":"\#(id)","event":"SessionStart","cwd":"/tmp"}"#,
      #"{"ts_ms":\#(start + 1),"agent":"claude","session_id":"\#(id)","event":"UserPromptSubmit","detail":{"prompt":"\#(prompt)"}}"#,
      #"{"ts_ms":\#(start + 2),"agent":"claude","session_id":"\#(id)","event":"Stop","detail":{"last_message":"Looked.\nNEXT: try \#(id)"}}"#,
    ] {
      try append(line, to: directory.appendingPathComponent("events.jsonl"))
    }
  }
  return directory
}

@MainActor
private func readyModel(holdingWritesAt hold: Hold? = nil) async throws -> (BoardModel, URL) {
  let directory = try makeSessionPageDirectory()
  let model =
    if let hold {
      BoardModel(in: directory, holdingWritesAt: hold)
    } else {
      BoardModel(dataDirectory: directory.path, loadNow: false)
    }
  await model.refresh()
  #expect(model.projection?.unassigned.map(\.id) == [loose, alpha, beta])
  return (model, directory)
}

@MainActor
private func loaded(_ model: BoardModel, _ key: String) throws -> SessionDetail {
  guard case .loaded(let detail) = model.sessionPage(for: key) else {
    throw BoardError.NotFound(message: "\(key) is not loaded: \(model.sessionPage(for: key))")
  }
  return detail
}

@MainActor
@Test func openingASessionShowsItsDetailOverThePageAndLeavesTheSelectedTaskAlone() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.select("KAN-5")
  model.section = .waiting

  await model.open(.session(alpha))
  #expect(model.page == .session(alpha))
  #expect(model.openTaskID == nil)
  #expect(model.detail == nil)
  #expect(model.section == .waiting)
  #expect(model.selectedTaskID == "KAN-5")
  let page = SessionDetailProjection(detail: try loaded(model, alpha))
  #expect(page.title == "Why does login loop?")
  #expect(page.nextStep?.text == "try alpha-1")
  #expect(page.activity.map(\.action) == ["went idle", "started working", "started"])

  model.closeDetail()
  #expect(model.page == .waiting)
  #expect(model.selectedTaskID == "KAN-5")
}

/// A session has no card, so the board comes back with nothing selected.
@MainActor
@Test func returningFromASessionOverTheBoardLeavesNoCardSelected() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.select("KAN-5")
  await model.open(.session(alpha))
  model.closeDetail()
  #expect(model.page == .board)
  #expect(model.selectedTaskID == nil)

  model.select("KAN-5")
  await model.open(.session(alpha))
  await model.goBack()?.value
  #expect(model.page == .board)
  #expect(model.selectedTaskID == nil)
}

@MainActor
@Test(.endsHangs, .opensHolds)
func aSessionShowsTheSnapshotUntilItsLiveReadAndThenFollowsTheLog() async throws {
  let directory = try makeSessionPageDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let hold = Hold()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
    readLiveDetail: { board, target, revision in
      let detail = Result { try board.detail(of: target, at: revision) }
      hold.wait()
      return try detail.get()
    })
  await model.startLive()
  try #require(await eventually { model.phase == .ready }, "the first live snapshot never arrived")

  let opening = Task { await model.open(.session(alpha)) }
  try #require(await eventually { hold.arrivals > 0 })
  guard case .partial(let session) = model.sessionPage(for: alpha) else {
    Issue.record("expected the snapshot's session, got \(model.sessionPage(for: alpha))")
    return
  }
  let partial = SessionDetailProjection(session: session, now: model.nowMs)
  hold.open()
  await opening.value
  let read = SessionDetailProjection(detail: try loaded(model, alpha), now: model.nowMs)
  #expect(partial.title == read.title)
  #expect(partial.firstPrompt == read.firstPrompt)
  #expect(partial.nextStep?.text == read.nextStep?.text)
  #expect(partial.resumeCommand == read.resumeCommand)
  #expect(partial.isLoadingActivity && !read.isLoadingActivity)

  try append(
    #"{"ts_ms":\#(wallMs()),"agent":"claude","session_id":"alpha-1","event":"SessionEnd"}"#,
    to: directory.appendingPathComponent("events.jsonl"))
  #expect(await eventually { (try? loaded(model, alpha))?.timeline.last?.kind == .sessionEnded })
  #expect(model.page == .session(alpha))
  await model.stopLive()
}

@MainActor
@Test func backAndForwardKeepASessionsDetailAndScrollForTheSwipe() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))
  let detail = try loaded(model, alpha)
  model.scroll[.detailMain] = ScrollSpot(offset: CGPoint(x: 0, y: 120))
  await model.open("KAN-5")
  #expect(model.scroll[.detailMain] == nil)

  let previous = try #require(model.backHistory.last)
  #expect(previous.page == .session(alpha))
  #expect(model.sessionPage(for: alpha, revealing: previous) == .loaded(detail))

  let returning = model.goBack()
  #expect(model.page == .session(alpha))
  #expect(model.sessionPage(for: alpha) == .loaded(detail), "the cached copy stands in until the read")
  #expect(model.scroll[.detailMain]?.offset.y == 120)
  await returning?.value
  await model.goForward()?.value
  #expect(model.page == .task("KAN-5"))
  #expect(model.detail?.task.id == "KAN-5")
}

@MainActor
@Test func neighborsFollowTheListThatHoldsTheSession() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open(.session(loose))
  for (offset, expected) in [(-1, loose), (1, alpha), (1, beta), (1, beta), (-1, alpha)] {
    await model.openNeighbor(offset)
    #expect(model.page == .session(expected))
  }
  #expect(model.backHistory.map(\.page) == [.board], "J and K add no page")

  await model.dismiss(sessions: [loose, beta]).value
  #expect(model.page == .session(alpha), "dismissing other sessions leaves the page alone")
  await model.openNeighbor(1)
  #expect(model.page == .session(alpha), "only one session is left in Unassigned")
  await model.open(.session(loose))
  await model.openNeighbor(1)
  #expect(model.page == .session(beta))
  await model.openNeighbor(1)
  #expect(model.page == .session(beta), "Dismissed ends here")

  _ = await model.assign(session: alpha, to: "KAN-5")
  await model.open(.session(alpha))
  await model.openNeighbor(1)
  #expect(model.page == .session(alpha), "an assigned session is in neither list")
}

enum Filing: CaseIterable, Sendable {
  case assign, newTask

  @MainActor
  func file(_ key: String, in model: BoardModel) async -> ActionOutcome {
    switch self {
    case .assign: await model.assign(session: key, to: "KAN-4")
    case .newTask: await model.createTask(fromSession: key, title: "Fix the login loop")
    }
  }

  var taskID: String { self == .assign ? "KAN-4" : "KAN-8" }
}

@MainActor
@Test(arguments: Filing.allCases)
func filingTheOpenSessionShowsItsTaskInPlaceOfThePage(filing: Filing) async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .working
  await model.open(.session(alpha))

  _ = await filing.file(alpha, in: model)
  #expect(model.page == .task(filing.taskID))
  #expect(model.detail?.task.sessions.map(\.key).contains(alpha) == true)
  #expect(model.selectedTaskID == filing.taskID)
  #expect(model.section == .working)
  #expect(model.unassignedNotice == nil)
  await model.goBack()?.value
  #expect(model.page == .working, "Back does not return to the session that moved")
}

@MainActor
@Test(.endsHangs, .opensHolds, arguments: Filing.allCases)
func leavingThePageDuringTheWriteLeavesTheNewPageAlone(filing: Filing) async throws {
  let hold = Hold()
  let (model, directory) = try await readyModel(holdingWritesAt: hold)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))

  let writing = Task { await filing.file(alpha, in: model) }
  try #require(await eventually { hold.arrivals == 1 })
  #expect(model.claimingSessions == [alpha])
  await model.open(.session(beta))
  hold.open()
  _ = await writing.value

  #expect(model.page == .session(beta))
  #expect(model.projection?.session(alpha)?.place == .task(filing.taskID))
}

@MainActor
@Test(.endsHangs, .opensHolds)
func returningToThePageDuringADismissalDoesNotMoveItOn() async throws {
  let hold = Hold()
  let (model, directory) = try await readyModel(holdingWritesAt: hold)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))

  let dismissing = model.dismiss(sessions: [alpha])
  try #require(await eventually { hold.arrivals == 1 })
  await model.open(.session(beta))
  await model.goBack()?.value
  hold.open()
  await dismissing.value

  #expect(model.page == .session(alpha))
  #expect(model.projection?.session(alpha)?.place == .dismissed)
  #expect(model.unassignedNotice == .dismissed([alpha]))
}

@MainActor
@Test func anAssignmentFromElsewhereKeepsThePageAndNamesTheTask() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))
  #expect(model.projection?.session(alpha)?.place == .unassigned)

  _ = try Board(dataDir: directory.path).assignSession(sessionKey: alpha, taskId: "KAN-4", choice: .undecided)
  await model.refresh()
  #expect(model.page == .session(alpha))
  #expect(model.projection?.session(alpha)?.place == .task("KAN-4"))
  #expect(try loaded(model, alpha).session.taskId == "KAN-4")
}

/// Pulled, the board and the detail are two reads, so the detail can be the first to show an assignment.
@MainActor
@Test func openingASessionThatWasJustAssignedCatchesTheBoardUp() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  _ = try Board(dataDir: directory.path).assignSession(sessionKey: alpha, taskId: "KAN-4", choice: .undecided)

  await model.open(.session(alpha))
  #expect(model.page == .session(alpha))
  #expect(model.projection?.session(alpha)?.place == .task("KAN-4"))
}

@MainActor
@Test func openingASessionThatWasJustDismissedOrRestoredCatchesTheBoardUp() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  _ = try board.dismissSessions(sessionKeys: [alpha])

  await model.open(.session(alpha))
  #expect(model.projection?.session(alpha)?.place == .dismissed)
  await model.openNeighbor(1)
  #expect(model.page == .session(alpha), "alpha is the only dismissed session")

  model.closeDetail()
  _ = try board.undismissSessions(sessionKeys: [alpha])
  await model.open(.session(alpha))
  #expect(model.projection?.session(alpha)?.place == .unassigned)
}

@MainActor
@Test func aRefusedAssignmentStaysOnThePageAndSaysWhy() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))
  _ = try Board(dataDir: directory.path).assignSession(sessionKey: alpha, taskId: "KAN-5", choice: .undecided)

  _ = await model.assign(session: alpha, to: "KAN-4")
  #expect(model.page == .session(alpha))
  #expect(model.unassignedNotice == .failed("Already assigned to KAN-5"))
}

@MainActor
@Test func dismissingTheOpenSessionShowsTheNextOneAndClosesAfterTheLast() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .done
  await model.open(.session(alpha))

  await model.dismiss(sessions: [alpha]).value
  #expect(model.page == .session(beta), "the session below takes its place")
  #expect(model.unassignedNotice == .dismissed([alpha]))
  #expect(model.claimingSessions.isEmpty)
  await model.dismiss(sessions: [beta]).value
  #expect(model.page == .session(loose), "nothing is below, so the one above shows")
  #expect(model.backHistory.map(\.page) == [.board, .done])
  await model.dismiss(sessions: [loose]).value
  #expect(model.page == .done)
  #expect(model.unassignedNotice == .dismissed([loose]))
  await model.goBack()?.value
  #expect(model.page == .session(loose), "closing the last one adds a page, as Escape does")
  #expect(model.projection?.session(loose)?.place == .dismissed)
}

@MainActor
@Test func dismissingSeveralSessionsPassesOverTheOnesThatLeftWithTheOpenOne() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))

  await model.dismiss(sessions: [alpha, beta]).value
  #expect(model.page == .session(loose))
  #expect(model.unassignedNotice == .dismissed([alpha, beta]))
}

@MainActor
@Test func restoringTheOpenSessionStaysOnItAndReturnsItToUnassigned() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.dismiss(sessions: [alpha, beta]).value
  await model.open(.session(alpha))

  await model.undismiss(sessions: [alpha]).value
  #expect(model.page == .session(alpha))
  #expect(model.projection?.session(alpha)?.place == .unassigned)
  await model.openNeighbor(-1)
  #expect(model.page == .session(loose))
}

@MainActor
@Test func aSessionThatLeavesTheLogShowsTheFailureView() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open(.session(alpha))

  let log = directory.appendingPathComponent("events.jsonl")
  let kept = try String(contentsOf: log, encoding: .utf8).split(separator: "\n").filter { !$0.contains("alpha-1") }
  try (kept.joined(separator: "\n") + "\n").write(to: log, atomically: true, encoding: .utf8)
  await model.refresh()
  #expect(model.page == .session(alpha))
  #expect(model.sessionPage(for: alpha).failure?.contains(alpha) == true)
}

@MainActor
@Test func thePaletteOffersNothingForTheTaskSelectedUnderASession() async throws {
  let (model, directory) = try await readyModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let commands: Set<String> = ["Mark done", "Reopen", "Archive", "Unarchive", "Copy resume command"]
  model.select("KAN-5")
  #expect(model.paletteEntries.contains { $0.title == "Copy resume command" })

  await model.open(.session(alpha))
  #expect(model.paletteEntries.allSatisfy { !commands.contains($0.title) })
  await model.markDone()
  #expect(model.projection?.column(of: "KAN-5") == .waiting)
}

@Test func thePageNamesWhatTheSessionHasAndLeavesOutTheRest() {
  let home = FileManager.default.homeDirectoryForCurrentUser.path
  let bare = SessionDetailProjection(session: session("7f3a91", agent: "claude", state: .needsInput), now: 0)
  #expect(bare.name == "Claude 7f3a")
  #expect(bare.statusLabel == "Needs input")
  #expect(bare.firstPrompt == nil && bare.nextStep == nil && bare.resumeCommand == nil)
  #expect(bare.repo == nil && bare.branch == nil && bare.worktree == nil)

  func view(worktree: String, next: String?, halfDone: Bool) -> SessionView {
    var view = session("7f3a91", agent: "claude", branch: "fix/login", halfDone: halfDone, next: next, cwd: "\(home)/app")
    view.worktree = worktree
    return view
  }
  let atRoot = SessionDetailProjection(session: view(worktree: "\(home)/app", next: "done", halfDone: false), now: 0)
  #expect(atRoot.folder == "~/app")
  #expect(atRoot.worktree == nil, "the folder already says it")
  #expect(atRoot.nextStep == nil, "a finished session has no next step")
  let inside = SessionDetailProjection(session: view(worktree: "\(home)/wt", next: "Run it", halfDone: true), now: 0)
  #expect(inside.worktree == "~/wt")
  #expect(inside.nextStep == .init(text: "Run it", source: "from Claude’s last turn"))
}
