import Darwin
import KanbanBindings

struct SnapshotSummary: Encodable, Sendable {
  let dataDirectory: String
  let taskCount: Int
  let unassignedSessionCount: Int

  static func read(dataDirectory: String?) throws -> Self {
    let board = try Board(dataDir: dataDirectory)
    if let dataDirectory {
      try requireDirectory(at: dataDirectory)
    }
    let snapshot = try board.snapshot()
    return Self(
      dataDirectory: board.dataDir(),
      taskCount: snapshot.tasks.count,
      unassignedSessionCount: snapshot.unassigned.count
    )
  }

  private static func requireDirectory(at path: String) throws {
    var info = stat()
    guard stat(path, &info) == 0 else {
      let code = errno
      if code == ENOENT || code == ENOTDIR {
        throw BoardError.NotFound(message: "data directory does not exist: \(path)")
      }
      throw BoardError.Io(path: path, message: String(cString: strerror(code)))
    }
    guard info.st_mode & mode_t(S_IFMT) == mode_t(S_IFDIR) else {
      throw BoardError.Invalid(message: "data path is not a directory: \(path)")
    }
  }
}
