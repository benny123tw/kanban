import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// Polls until `condition` holds or the deadline passes. Live updates arrive from FSEvents or the
/// worker's two-second safety check, so the bound covers both.
@MainActor
func eventually(seconds: Double = 8, _ condition: () -> Bool) async -> Bool {
  let deadline = ContinuousClock.now + .seconds(seconds)
  while !condition() {
    guard ContinuousClock.now < deadline else { return false }
    try? await Task.sleep(for: .milliseconds(10))
  }
  return true
}

func wallMs() -> UInt64 {
  UInt64(Date().timeIntervalSince1970 * 1_000)
}

func append(_ line: String, to url: URL) throws {
  let handle = try FileHandle(forWritingTo: url)
  defer { try? handle.close() }
  try handle.seekToEnd()
  try handle.write(contentsOf: Data((line + "\n").utf8))
}

func blockLine(_ taskID: String, reason: String = "Need a label") -> String {
  #"{"ts_ms":\#(wallMs()),"op":"block","task":"\#(taskID)","text":"\#(reason)"}"#
}

@MainActor
private func allCardIDs(_ model: BoardModel) -> [String] {
  BoardColumn.allCases.flatMap { model.projection?.cards(in: $0) ?? [] }.map(\.id)
}

/// Pauses the first pull read and then returns `stale`, as a read that began before a live session.
private final class HeldSnapshot: @unchecked Sendable {
  private let lock = NSLock()
  private var held = true
  private let stale: BoardSnapshot
  private let started = DispatchSemaphore(value: 0)
  private let gate = DispatchSemaphore(value: 0)

  init(stale: BoardSnapshot) { self.stale = stale }

  func waitForHeldRead() -> Bool { started.wait(timeout: .now() + 10) == .success }

  func release() { gate.signal() }

  func read(_ board: Board) throws -> BoardSnapshot {
    let hold = lock.withLock {
      defer { held = false }
      return held
    }
    guard hold else { return try board.snapshot() }
    started.signal()
    _ = gate.wait(timeout: .now() + 10)
    return stale
  }
}

/// Reads a live detail while its revision is current, then pauses before returning it.
private final class HeldLiveDetail: @unchecked Sendable {
  private let lock = NSLock()
  private var held: String?
  private let started = DispatchSemaphore(value: 0)
  private let gate = DispatchSemaphore(value: 0)

  func hold(_ taskID: String) { lock.withLock { held = taskID } }

  func waitForHeldRead() -> Bool { started.wait(timeout: .now() + 10) == .success }

  func release() { gate.signal() }

  func read(_ board: Board, _ taskID: String, _ revision: UInt64) throws -> TaskDetail {
    let result = Result { try board.taskDetailAt(taskId: taskID, revision: revision) }
    let hold = lock.withLock {
      defer { if held == taskID { held = nil } }
      return held == taskID
    }
    if hold {
      started.signal()
      _ = gate.wait(timeout: .now() + 10)
    }
    return try result.get()
  }
}

/// Pauses the worker stop, as a board that keeps serving its last publication while it stops, and
/// records whether each pull detail read began after the stop finished.
private final class HeldStop: @unchecked Sendable {
  private let lock = NSLock()
  private var started = false
  private var stopped = false
  private var reads: [(taskID: String, afterStop: Bool)] = []
  private let gate = AsyncStream<Void>.makeStream()

  var hasStarted: Bool { lock.withLock { started } }
  var detailReads: [(taskID: String, afterStop: Bool)] { lock.withLock { reads } }

  func release() { gate.continuation.finish() }

  func stop(_ board: Board) async {
    lock.withLock { started = true }
    var release = gate.stream.makeAsyncIterator()
    _ = await release.next()
    board.stop()
    lock.withLock { stopped = true }
  }

  func readDetail(_ board: Board, _ taskID: String) throws -> TaskDetail {
    lock.withLock { reads.append((taskID, stopped)) }
    return try board.taskDetail(taskId: taskID)
  }
}

@MainActor
private func startLiveModel(liveDetail: HeldLiveDetail? = nil) async throws -> (BoardModel, URL) {
  let directory = try LiveFixture.makeDirectory()
  let model =
    if let liveDetail {
      BoardModel(
        dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
        readLiveDetail: taskReads(liveDetail.read))
    } else {
      BoardModel(dataDirectory: directory.path, loadNow: false)
    }
  await model.startLive()
  try #require(await eventually { model.phase == .ready }, "the first live snapshot never arrived")
  return (model, directory)
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func liveModelFollowsAppendsToBothLogsWithoutARefresh() async throws {
  let wall = wallMs()
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  #expect(model.isLive)
  #expect(model.nowMs >= wall)

  let written = try Board(dataDir: directory.path).createTask(title: "Written by kan")
  #expect(await eventually { model.projection?.cards(in: .waiting).contains { $0.id == written } == true })

  let events = directory.appendingPathComponent("events.jsonl")
  try append(
    #"{"ts_ms":\#(wallMs()),"agent":"codex","session_id":"idle","event":"PermissionRequest","detail":{"tool_description":"Push"}}"#,
    to: events)
  #expect(await eventually { model.projection?.cards(in: .needsYou).contains { $0.id == "KAN-5" } == true })

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func liveDismissAndUndoShowTheirWritesWhenTheyReturn() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.dismiss(sessions: ["codex:loose"]).value
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(model.projection?.dismissed.map(\.id) == ["codex:loose"])
  #expect(model.unassignedNotice == .dismissed(["codex:loose"]))

  await model.undismiss(sessions: ["codex:loose"]).value
  #expect(model.projection?.unassigned.map(\.id) == ["codex:loose"])
  #expect(model.projection?.dismissed.isEmpty == true)

  _ = try Board(dataDir: directory.path).dismissSessions(sessionKeys: ["codex:loose"])
  #expect(await eventually { model.projection?.dismissed.map(\.id) == ["codex:loose"] })
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func liveCreateAndRefreshShowTheirWritesWhenTheyReturn() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  #expect(await model.createTask(title: "Fresh") == .created(taskID: "KAN-8"))
  #expect(model.selectedTaskID == "KAN-8")
  #expect(model.projection?.cards(in: .waiting).contains { $0.id == "KAN-8" } == true)
  #expect(!model.isRefreshing)

  #expect(await model.createTask(fromSession: "codex:loose", title: "Loose ends") == .created(taskID: "KAN-9"))
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(await model.createTask(fromSession: "codex:loose", title: "Again") == .failed("Already assigned to KAN-9"))
  #expect(model.unassignedNotice == .failed("Already assigned to KAN-9"))

  let external = try Board(dataDir: directory.path).createTask(title: "Written by kan")
  await model.refresh()
  #expect(allCardIDs(model).contains(external))
  #expect(model.issue == nil)

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func theOpenDetailFollowsTheBoardRevisionAndKeepsTheSelection() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open("KAN-5")
  #expect(model.detail?.task.id == "KAN-5")
  #expect(model.detail?.task.status == .open)

  try append(blockLine("KAN-5"), to: directory.appendingPathComponent("tasks.jsonl"))
  #expect(
    await eventually {
      model.detail?.task.status == .blocked
        && model.projection?.cards(in: .blocked).contains { $0.id == "KAN-5" } == true
    })
  #expect(model.openTaskID == "KAN-5")
  #expect(model.selectedTaskID == "KAN-5")

  let blocked = try #require(model.projection?.cards(in: .blocked).map(\.id))
  let index = try #require(blocked.firstIndex(of: "KAN-5"))
  await model.openNeighbor(index == 0 ? 1 : -1)
  let neighbor = try #require(model.openTaskID)
  #expect(neighbor != "KAN-5")
  #expect(blocked.contains(neighbor))
  #expect(model.detail?.task.id == neighbor)

  model.closeDetail()
  let written = try Board(dataDir: directory.path).createTask(title: "After closing")
  #expect(await eventually { allCardIDs(model).contains(written) })
  #expect(model.openTaskID == nil)
  #expect(model.detail == nil)
  #expect(model.selectedTaskID == neighbor)

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func refreshRereadsTheOpenDetailWhenOnlyAnAgentsFileChanged() async throws {
  let fixture = try RecapFixture(recap: "Fixed the redirect.")
  defer { try? FileManager.default.removeItem(at: fixture.root) }
  let model = BoardModel(dataDirectory: fixture.data.path, loadNow: false)
  await model.startLive()
  try #require(await eventually { model.phase == .ready }, "the first live snapshot never arrived")
  await model.open("KAN-1")
  #expect(model.detail?.resume.recap?.text == "Fixed the redirect.")

  try fixture.writeRecap("Tests pass now.")
  await model.refresh()
  #expect(model.detail?.resume.recap?.text == "Tests pass now.")

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func stoppedAndObsoleteSubscriptionsCannotChangeTheBoard() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let first = try #require(model.liveObserver)

  await model.stopLive()
  await model.stopLive()
  #expect(!model.isLive)
  try first.onChange(revision: .max, snapshot: snapshot(tasks: []))
  try first.onError(issue: BoardIssue(code: "io", message: "from a stopped subscription"))

  let whileStopped = try Board(dataDir: directory.path).createTask(title: "While stopped")
  await model.refresh()
  #expect(allCardIDs(model).contains(whileStopped))
  #expect(model.issue == nil)

  await model.startLive()
  let second = try #require(model.liveObserver)
  #expect(second !== first)
  try first.onChange(revision: .max, snapshot: snapshot(tasks: []))

  // Queued ahead of the refresh's own revision, so the refresh returns after it is handled.
  try second.onChange(revision: 0, snapshot: snapshot(tasks: []))
  let afterRestart = try Board(dataDir: directory.path).createTask(title: "After restart")
  await model.refresh()
  #expect(allCardIDs(model).contains(afterRestart))
  #expect(allCardIDs(model).contains(whileStopped))
  #expect(model.phase == .ready)

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aStoppedWorkerFallsBackToReadsAndKeepsTheBoard() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let observer = try #require(model.liveObserver)
  let shown = model.projection?.taskCount

  try observer.onError(issue: BoardIssue(code: "worker_stopped", message: "Live updates stopped."))
  #expect(await eventually { !model.isLive })
  #expect(model.issue == "Live updates stopped.")
  #expect(model.phase == .ready)
  #expect(model.projection?.taskCount == shown)

  let written = try Board(dataDir: directory.path).createTask(title: "Read on refresh")
  await model.refresh()
  #expect(allCardIDs(model).contains(written))

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func anUnreadableLogKeepsTheLastBoardUntilItRecovers() async throws {
  let (model, directory) = try await startLiveModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let tasks = directory.appendingPathComponent("tasks.jsonl")
  let shown = model.projection?.taskCount

  try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: tasks.path)
  defer { try? FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: tasks.path) }
  guard !FileManager.default.isReadableFile(atPath: tasks.path) else {
    // File permissions do not apply to this user, for example root.
    await model.stopLive()
    return
  }

  await model.refresh()
  #expect(await eventually { model.issue != nil })
  #expect(model.phase == .ready)
  #expect(model.projection?.taskCount == shown)

  try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: tasks.path)
  await model.refresh()
  #expect(model.issue == nil)
  #expect(model.projection?.taskCount == shown)

  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aMissingExplicitDirectoryFailsBeforeTheFirstSnapshot() async {
  let model = BoardModel(dataDirectory: "/nonexistent/kanban-\(UUID().uuidString)", loadNow: false)
  await model.startLive()
  #expect(
    await eventually {
      if case .failed = model.phase { return true }
      return false
    })
  #expect(model.projection == nil)
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aPullReadThatFinishesAfterLiveStartsIsDiscarded() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let held = HeldSnapshot(stale: snapshot(tasks: []))
  let model = BoardModel(dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: held.read)

  let pull = Task { await model.refresh() }
  try #require(await runBlocking { held.waitForHeldRead() }, "the pull read never started")
  await model.startLive()
  #expect(await eventually { model.projection?.taskCount == 7 })
  held.release()
  await pull.value

  #expect(model.isLive)
  #expect(model.projection?.taskCount == 7)
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func openingShowsSnapshotFieldsBeforeTheLiveDetailCanBeUsed() async throws {
  let held = HeldLiveDetail()
  let (model, directory) = try await startLiveModel(liveDetail: held)
  defer { try? FileManager.default.removeItem(at: directory) }
  defer { held.release() }
  let tasks = directory.appendingPathComponent("tasks.jsonl")
  let before = try Data(contentsOf: tasks)

  held.hold("KAN-5")
  let opening = Task { await model.open("KAN-5") }
  try #require(await runBlocking { held.waitForHeldRead() }, "the detail read never started")

  #expect(model.page == .task("KAN-5"))
  #expect(model.detail == nil)
  guard case .partial(let task) = model.detailPage(for: "KAN-5") else {
    Issue.record("Expected a snapshot-backed detail while the read was held")
    return
  }
  let partial = DetailProjection(task: task, now: model.nowMs)
  #expect(partial.title == "Idle task")
  #expect(partial.statusLabel == "Idle")
  #expect(partial.nextStep?.text == "write docs")
  #expect(partial.intent == "Draft docs")
  #expect(partial.sessions.map(\.id) == ["codex:idle"])
  #expect(partial.sessions.first?.resumeCommand != nil)
  #expect(partial.isLoadingActivity)
  #expect(partial.activity.isEmpty)
  #expect(!model.canActOnDetail)
  model.beginEditing(.nextStep)
  #expect(model.draft == nil)
  await model.markDone()
  #expect(try Data(contentsOf: tasks) == before)

  held.release()
  await opening.value

  let detail = try #require(model.detail)
  #expect(model.detailPage(for: "KAN-5") == .loaded(detail))
  let loaded = DetailProjection(detail: detail, now: model.nowMs)
  #expect(!loaded.isLoadingActivity)
  #expect(loaded.activity.contains { $0.action == "created the task" })
  #expect(partial.nextStep?.text == loaded.nextStep?.text)
  #expect(model.canActOnDetail)
  model.beginEditing(.nextStep)
  #expect(model.draft?.text == "write docs")
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aLiveDetailReadForAnOlderRevisionIsDiscarded() async throws {
  let held = HeldLiveDetail()
  let (model, directory) = try await startLiveModel(liveDetail: held)
  defer { try? FileManager.default.removeItem(at: directory) }

  held.hold("KAN-5")
  let opening = Task { await model.open("KAN-5") }
  try #require(await runBlocking { held.waitForHeldRead() }, "the detail read never started")
  try append(blockLine("KAN-5"), to: directory.appendingPathComponent("tasks.jsonl"))
  #expect(await eventually { model.detail?.task.status == .blocked })
  held.release()
  await opening.value

  #expect(model.openTaskID == "KAN-5")
  #expect(model.detail?.task.status == .blocked)
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aLiveDetailReadThatFinishesAfterStopFallsBackToPull() async throws {
  let held = HeldLiveDetail()
  let (model, directory) = try await startLiveModel(liveDetail: held)
  defer { try? FileManager.default.removeItem(at: directory) }
  defer { held.release() }

  held.hold("KAN-5")
  let opening = Task { await model.open("KAN-5") }
  try #require(await runBlocking { held.waitForHeldRead() }, "the detail read never started")
  await model.stopLive()
  #expect(!model.canActOnDetail)
  try append(
    #"{"ts_ms":\#(wallMs()),"op":"note","task":"KAN-5","text":"Written after live stopped"}"#,
    to: directory.appendingPathComponent("tasks.jsonl"))
  held.release()
  await opening.value

  #expect(model.openTaskID == "KAN-5")
  let detail = try #require(model.detail)
  #expect(detail.resume.latestNote?.text == "Written after live stopped")
  #expect(model.detailPage(for: "KAN-5") == .loaded(detail))
  #expect(model.detailError == nil)
  #expect(model.canActOnDetail)
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aLiveDetailReadFromAnEarlierVisitDoesNotStartAPullRead() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let live = HeldLiveDetail()
  let stop = HeldStop()
  defer { live.release() }
  defer { stop.release() }
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false,
    readSnapshot: { try $0.snapshot() }, readDetail: taskReads(stop.readDetail),
    readLiveDetail: taskReads(live.read), stopBoard: stop.stop)
  await model.startLive()
  try #require(await eventually { model.phase == .ready }, "the first live snapshot never arrived")

  live.hold("KAN-5")
  var firstVisitFinished = false
  let firstVisit = Task {
    await model.open("KAN-5")
    firstVisitFinished = true
  }
  try #require(await runBlocking { live.waitForHeldRead() }, "the detail read never started")
  let stopping = Task { await model.stopLive() }
  try #require(await eventually { stop.hasStarted }, "the worker stop never started")
  model.closeDetail()
  let secondVisit = Task { await model.open("KAN-5") }
  try #require(await eventually { model.openTaskID == "KAN-5" })

  live.release()
  #expect(await eventually { firstVisitFinished })
  stop.release()
  await stopping.value
  await firstVisit.value
  await secondVisit.value

  #expect(stop.detailReads.map(\.taskID) == ["KAN-5"])
  #expect(model.detail?.task.id == "KAN-5")
  #expect(model.canActOnDetail)
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func reopeningATaskWhileAnotherDetailLoadsReadsItAgain() async throws {
  let held = HeldLiveDetail()
  let (model, directory) = try await startLiveModel(liveDetail: held)
  defer { try? FileManager.default.removeItem(at: directory) }
  defer { held.release() }

  await model.open("KAN-5")
  #expect(model.detail?.task.id == "KAN-5")

  held.hold("KAN-6")
  let other = Task { await model.open("KAN-6") }
  try #require(await runBlocking { held.waitForHeldRead() }, "the detail read never started")
  await model.open("KAN-5")
  #expect(model.openTaskID == "KAN-5")
  #expect(model.detail?.task.id == "KAN-5")

  held.release()
  await other.value
  #expect(model.openTaskID == "KAN-5")
  #expect(model.detail?.task.id == "KAN-5")
  #expect(model.detailError == nil)
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aPullDetailWaitsForTheWorkerToStopBeforeReading() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let held = HeldStop()
  defer { held.release() }
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
    readDetail: taskReads(held.readDetail), stopBoard: held.stop)
  await model.startLive()
  try #require(await eventually { model.phase == .ready }, "the first live snapshot never arrived")
  let observer = try #require(model.liveObserver)

  try observer.onError(issue: BoardIssue(code: "worker_stopped", message: "Live updates stopped."))
  try #require(await eventually { !model.isLive })
  try #require(await eventually { held.hasStarted }, "the worker stop never started")
  try append(
    #"{"ts_ms":\#(wallMs()),"op":"note","task":"KAN-6","text":"Written while stopping"}"#,
    to: directory.appendingPathComponent("tasks.jsonl"))

  let preempted = Task { await model.open("KAN-5") }
  try #require(await eventually { model.openTaskID == "KAN-5" })
  let opening = Task { await model.open("KAN-6") }
  try #require(await eventually { model.openTaskID == "KAN-6" })
  held.release()
  await preempted.value
  await opening.value

  #expect(held.detailReads.allSatisfy { $0.afterStop })
  #expect(!held.detailReads.contains { $0.taskID == "KAN-5" })
  #expect(model.openTaskID == "KAN-6")
  #expect(model.detail?.task.id == "KAN-6")
  #expect(model.detail?.resume.latestNote?.text == "Written while stopping")
  await model.stopLive()
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func shutdownPreventsTheStartScheduledAtLaunch() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, live: true)

  await model.shutdown()
  await model.startLive()
  #expect(!model.isLive)
}

@MainActor
@Test(.timeLimit(.minutes(1)))
func aReleasedLiveModelIsDeallocated() async throws {
  weak var released: BoardModel?
  var directory: URL?
  defer { if let directory { try? FileManager.default.removeItem(at: directory) } }
  do {
    let (model, liveDirectory) = try await startLiveModel()
    released = model
    directory = liveDirectory
  }
  #expect(await eventually { released == nil })
}

@MainActor
@Test func pullModeTimesComeFromTheSnapshot() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  #expect(model.nowMs == model.projection?.nowMs)
}

@Test func detailRelativeTimesUseTheLaterClock() {
  let read: UInt64 = 1_000_000_000
  let view = task("KAN-1", .idle, updated: read)
  let detail = TaskDetail(
    nowMs: read, task: view,
    resume: ResumeContext(
      taskId: view.id, intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
    timeline: [], handoff: "")

  #expect(DetailProjection(detail: detail).updated == "just now")
  #expect(DetailProjection(detail: detail, now: read + 120_000).updated == "2 minutes ago")
  #expect(DetailProjection(detail: detail, now: 0).updated == "just now")
}
