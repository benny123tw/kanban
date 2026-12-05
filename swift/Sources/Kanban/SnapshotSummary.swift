import Foundation
import KanbanBindings

struct SnapshotSummary: Encodable, Sendable {
  let dataDirectory: String
  let taskCount: Int
  let unassignedSessionCount: Int

  static func read(arguments: ArraySlice<String>) throws -> Self {
    let dataDirectory: String?
    if arguments.isEmpty {
      dataDirectory = nil
    } else {
      guard arguments.count == 2, arguments.first == "--data-dir",
        let path = arguments.last, !path.isEmpty
      else {
        throw LaunchError.invalidArguments
      }
      dataDirectory = path
    }

    let board = try Board(dataDir: dataDirectory)
    let snapshot = try board.snapshot()
    return Self(
      dataDirectory: board.dataDir(),
      taskCount: snapshot.tasks.count,
      unassignedSessionCount: snapshot.unassigned.count
    )
  }
}

private enum LaunchError: LocalizedError {
  case invalidArguments

  var errorDescription: String? {
    "Expected --data-dir followed by an absolute directory path."
  }
}
