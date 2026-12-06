import Foundation
import KanbanBindings
import Synchronization
import Testing

@Test func readsBoardFixtureThroughSwiftBindings() throws {
  let fixtures = try #require(Bundle.module.url(forResource: "Fixtures", withExtension: nil))
  let board = try Board(dataDir: fixtures.path)
  let snapshot = try board.snapshot()

  #expect(board.dataDir() == fixtures.path)
  #expect(snapshot.tasks.map(\.id) == ["KAN-1"])
  #expect(snapshot.tasks.map(\.title) == ["Verify Swift bindings"])
  #expect(snapshot.unassigned.map(\.key) == ["codex:swift-fixture"])
  #expect(snapshot.unassigned.map(\.assignment) == [.unassigned])
  #expect(snapshot.badEventLines == 0)
  #expect(snapshot.badTaskLines == 0)
}

@Test func rejectsRelativeDataDirectoryWithTypedError() {
  let expected = BoardError.Invalid(message: "data directory must be an absolute path: relative")
  #expect(throws: expected) {
    _ = try Board(dataDir: "relative")
  }
}

@Test func createsAndClaimsATaskThroughSwiftBindings() throws {
  let fixtures = try #require(Bundle.module.url(forResource: "Fixtures", withExtension: nil))
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.copyItem(at: fixtures, to: directory)
  defer { try? FileManager.default.removeItem(at: directory) }

  let board = try Board(dataDir: directory.path)
  let sessionKey = "codex:swift-fixture"
  let taskID = try board.createTaskFromSession(sessionKey: sessionKey, title: "Follow up")
  let snapshot = try board.snapshot()
  let task = try #require(snapshot.tasks.first { $0.id == taskID })
  #expect(taskID == "KAN-2")
  #expect(task.title == "Follow up")
  #expect(task.sessions.map(\.key) == [sessionKey])
  #expect(task.sessions.map(\.assignment) == [.claimed])
  #expect(snapshot.unassigned.isEmpty)

  let conflict = BoardError.Conflict(
    message: "session \(sessionKey) is already assigned to \(taskID)", taskId: taskID
  )
  #expect(throws: conflict) {
    _ = try board.createTaskFromSession(sessionKey: sessionKey, title: "Duplicate")
  }
}

private final class RecordingObserver: BoardObserver {
  private struct State {
    var revisions: [UInt64] = []
    var snapshot: BoardSnapshot?
  }
  private let state = Mutex(State())

  var revisions: [UInt64] { state.withLock { $0.revisions } }
  var snapshot: BoardSnapshot? { state.withLock { $0.snapshot } }

  func onChange(revision: UInt64, snapshot: BoardSnapshot) throws {
    state.withLock {
      $0.revisions.append(revision)
      $0.snapshot = snapshot
    }
  }

  func onNotification(notification: BoardNotification) throws {}
  func onError(issue: BoardIssue) throws {}
}

/// Polls until `condition` holds or the deadline passes.
private func eventually(seconds: Double = 8, _ condition: () -> Bool) async -> Bool {
  let deadline = ContinuousClock.now + .seconds(seconds)
  while !condition() {
    guard ContinuousClock.now < deadline else { return false }
    try? await Task.sleep(for: .milliseconds(10))
  }
  return true
}

@Test(.timeLimit(.minutes(1)))
func liveBoardDeliversRevisionsThroughSwiftAndStops() async throws {
  let fixtures = try #require(Bundle.module.url(forResource: "Fixtures", withExtension: nil))
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.copyItem(at: fixtures, to: directory)
  defer { try? FileManager.default.removeItem(at: directory) }

  let board = try Board(dataDir: directory.path)
  let observer = RecordingObserver()
  try board.start(observer: observer)
  defer { board.stop() }
  #expect(throws: BoardError.self) { try board.start(observer: RecordingObserver()) }
  try #require(await eventually { !observer.revisions.isEmpty }, "the baseline never arrived")
  let baseline = try #require(observer.revisions.last)

  let created = try board.createTask(title: "Live")
  let revision = try board.refresh()
  #expect(revision > baseline)
  #expect(observer.revisions.last == revision)
  #expect(observer.snapshot?.tasks.contains { $0.id == created } == true)
  #expect(observer.revisions == observer.revisions.sorted())
  #expect(try board.taskDetailAt(taskId: created, revision: revision).task.id == created)

  _ = try board.createTask(title: "Newer")
  let newer = try board.refresh()
  #expect(throws: BoardError.Superseded(current: newer)) {
    try board.taskDetailAt(taskId: created, revision: revision)
  }

  board.stop()
  board.stop()
  let delivered = observer.revisions.count
  do {
    _ = try board.refresh()
    Issue.record("refresh succeeded without a running worker")
  } catch BoardError.Unavailable {
  } catch {
    Issue.record("expected Unavailable, got \(error)")
  }
  let afterStop = try board.createTask(title: "After stop")
  #expect(try board.snapshot().tasks.contains { $0.id == afterStop })
  #expect(observer.revisions.count == delivered)
}
