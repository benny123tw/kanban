import Foundation
import KanbanBindings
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

// A Swift implementation must compile before the live worker subscribes it.
private final class SwiftObserver: BoardObserver {
  func onChange(revision: UInt64, snapshot: BoardSnapshot) throws {}
  func onNotification(notification: BoardNotification) throws {}
  func onError(issue: BoardIssue) throws {}
}
