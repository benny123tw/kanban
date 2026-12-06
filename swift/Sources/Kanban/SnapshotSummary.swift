import KanbanBindings
import KanbanUI

struct SnapshotSummary: Encodable, Sendable {
  let dataDirectory: String
  let taskCount: Int
  let unassignedSessionCount: Int

  static func read(dataDirectory: String?) throws -> Self {
    let board = try Board(dataDir: dataDirectory)
    if let dataDirectory {
      try DataDirectory.require(dataDirectory)
    }
    let snapshot = try board.snapshot()
    return Self(
      dataDirectory: board.dataDir(),
      taskCount: snapshot.tasks.count,
      unassignedSessionCount: snapshot.unassigned.count
    )
  }
}
