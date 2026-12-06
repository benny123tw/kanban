import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@Test func liveFixturePopulatesEveryColumnAndAttentionRow() throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }

  let projection = BoardProjection(snapshot: try Board(dataDir: directory.path).snapshot())

  #expect(projection.cards(in: .needsYou).map(\.id) == ["KAN-1"])
  #expect(projection.cards(in: .blocked).map(\.id) == ["KAN-2"])
  #expect(projection.cards(in: .working).map(\.id) == ["KAN-3"])
  #expect(Set(projection.cards(in: .waiting).map(\.id)) == ["KAN-4", "KAN-5", "KAN-6"])
  #expect(projection.cards(in: .done).map(\.id) == ["KAN-7"])
  #expect(projection.attention.map(\.id) == ["KAN-1", "KAN-2"])
  #expect(projection.attention[0].text == "PermissionRequest: Run tests")
  #expect(projection.attention[1].text == "Need a runner label")
  #expect(projection.halfDone.map(\.id).contains("KAN-5"))
  #expect(projection.halfDone.first { $0.id == "KAN-5" }?.next == "write docs")
  #expect(projection.unassigned.map(\.id) == ["codex:loose"])
}

@MainActor
@Test func modelCreatesTasksThroughRustAndSelectsThem() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }

  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  #expect(model.phase == .ready)
  #expect(model.dataDirectory == directory.path)
  #expect(model.unassignedExpanded == false)

  let fromSession = await model.createTask(fromSession: "codex:loose", title: "  Loose ends ")
  #expect(fromSession == .created(taskID: "KAN-8"))
  #expect(model.selectedTaskID == "KAN-8")
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(model.projection?.cards(in: .waiting).contains { $0.id == "KAN-8" } == true)

  let duplicate = await model.createTask(fromSession: "codex:loose", title: "Again")
  #expect(duplicate == .failed("Already assigned to KAN-8"))
  #expect(model.unassignedNotice == "Already assigned to KAN-8")

  let missing = await model.createTask(fromSession: "codex:nobody", title: "Ghost")
  #expect(missing == .failed("This session no longer exists"))

  let plain = await model.createTask(title: "Plan the popover")
  #expect(plain == .created(taskID: "KAN-9"))
  #expect(model.selectedTaskID == "KAN-9")
  let log = try String(contentsOf: directory.appendingPathComponent("tasks.jsonl"), encoding: .utf8)
  #expect(log.contains(#""task":"KAN-9""#))

  #expect(await model.createTask(title: "   ") == .failed("Enter a title."))
}

@MainActor
@Test func modelReportsAMissingDataDirectory() async {
  let model = BoardModel(dataDirectory: "/nonexistent/kanban-\(UUID().uuidString)", loadNow: false)
  await model.refresh()
  guard case .failed(let message) = model.phase else {
    Issue.record("expected a failure, got \(model.phase)")
    return
  }
  #expect(message.hasPrefix("data directory does not exist"))
}

@MainActor
@Test func modelShowsLaunchErrorsWithoutReading() async {
  let model = BoardModel(dataDirectory: nil, launchError: "Expected --data-dir", loadNow: false)
  await model.refresh()
  #expect(model.phase == .failed("Expected --data-dir"))
  #expect(model.projection == nil)
}

@MainActor
@Test func createRefusesToWriteToAMissingExplicitDirectory() async throws {
  let directory = try LiveFixture.makeDirectory()
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  try FileManager.default.removeItem(at: directory)

  let plain = await model.createTask(title: "Lost")
  let fromSession = await model.createTask(fromSession: "codex:loose", title: "Lost")

  guard case .failed(let message) = plain, case .failed = fromSession else {
    Issue.record("expected failures, got \(plain) and \(fromSession)")
    return
  }
  #expect(message.hasPrefix("data directory does not exist"))
  #expect(model.unassignedNotice?.hasPrefix("data directory does not exist") == true)
  #expect(!FileManager.default.fileExists(atPath: directory.path))
}

/// Holds the first snapshot read until the test releases it. Every wait has a time limit,
/// so a failing test reports instead of hanging.
private final class ReadGate: @unchecked Sendable {
  static let limit: DispatchTimeInterval = .seconds(10)
  private let lock = NSLock()
  private var reads = 0
  private let firstStarted = DispatchSemaphore(value: 0)
  private let gate = DispatchSemaphore(value: 0)

  /// False if the first read never started within the limit.
  func waitForFirstRead() -> Bool { firstStarted.wait(timeout: .now() + Self.limit) == .success }

  func release() { gate.signal() }

  func read(_ board: Board) throws -> BoardSnapshot {
    lock.lock()
    reads += 1
    let first = reads == 1
    lock.unlock()
    guard first else { return try board.snapshot() }
    // Signal and pause even when the read throws.
    defer {
      firstStarted.signal()
      _ = gate.wait(timeout: .now() + Self.limit)
    }
    return try board.snapshot()
  }
}

@MainActor
@Test func createAfterAnInFlightRefreshShowsAndSelectsTheNewCard() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let gate = ReadGate()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: gate.read)

  // The first read takes its snapshot of the old log, then stalls.
  let stale = Task { await model.refresh() }
  let started = await Task.detached { gate.waitForFirstRead() }.value
  try #require(started, "the first read never started")
  #expect(model.isRefreshing)

  let create = Task { await model.createTask(title: "Fresh") }
  // Let the create write before the stale snapshot comes back, but give up if it never does
  // (for example, a failed write); the paused read is released either way.
  let log = directory.appendingPathComponent("tasks.jsonl")
  let deadline = ContinuousClock.now + .seconds(5)
  while (try? String(contentsOf: log, encoding: .utf8))?.contains("Fresh") != true,
    ContinuousClock.now < deadline
  {
    try? await Task.sleep(for: .milliseconds(5))
  }
  gate.release()

  #expect(await create.value == .created(taskID: "KAN-8"))
  await stale.value
  #expect(model.selectedTaskID == "KAN-8")
  #expect(model.projection?.cards(in: .waiting).contains { $0.id == "KAN-8" } == true)
  #expect(!model.isRefreshing)
}

@MainActor
@Test func aConflictOnTheLastUnassignedSessionKeepsItsNotice() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  // Another client claims the only unassigned session first.
  _ = try Board(dataDir: directory.path).createTaskFromSession(sessionKey: "codex:loose", title: "CLI")

  let outcome = await model.createTask(fromSession: "codex:loose", title: "Mine")

  #expect(outcome == .failed("Already assigned to KAN-8"))
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(model.unassignedNotice == "Already assigned to KAN-8")
}
