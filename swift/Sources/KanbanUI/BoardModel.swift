import Darwin
import Foundation
import KanbanBindings
import Observation

public enum BoardSection: Hashable, Sendable {
  case board, needsYou
}

public enum ActionOutcome: Equatable, Sendable {
  case created(taskID: String)
  case failed(String)
}

/// The single model shared by the menu bar popover and the board window.
@MainActor
@Observable
public final class BoardModel {
  public enum Phase: Equatable, Sendable {
    case loading
    case ready
    case failed(String)
  }

  public private(set) var phase: Phase = .loading
  public private(set) var projection: BoardProjection?
  public private(set) var isRefreshing = false
  public let dataDirectory: String

  public var section: BoardSection = .board {
    didSet { if section != oldValue { navigation += 1 } }
  }
  public var selectedTaskID: String?
  public var unassignedExpanded = false
  public var newTaskRequested = false
  public var unassignedNotice: String?

  public private(set) var openTaskID: String?
  public private(set) var detail: TaskDetail?
  public private(set) var detailError: String?

  @ObservationIgnored private let board: Board?
  @ObservationIgnored private let explicitDirectory: String?
  @ObservationIgnored private let readSnapshot: @Sendable (Board) throws -> BoardSnapshot
  @ObservationIgnored private let readDetail: @Sendable (Board, String) throws -> TaskDetail
  /// Bumped per detail load, so a slower load for an earlier selection is discarded.
  @ObservationIgnored private var detailGeneration = 0
  /// Reads asked for, and the newest request the last applied snapshot started after.
  @ObservationIgnored private var requestedReads = 0
  /// Refreshes leave this unchanged so they can serve a pending J or K press.
  @ObservationIgnored private var navigation = 0
  @ObservationIgnored private var completedReads = 0
  @ObservationIgnored private var reader: Task<Void, Never>?

  /// Opens the logs in `dataDirectory`, or the core default when it is nil.
  /// A `launchError` (malformed arguments) is shown instead of reading anything.
  public convenience init(dataDirectory: String?, launchError: String? = nil, loadNow: Bool = true) {
    self.init(
      dataDirectory: dataDirectory, launchError: launchError, loadNow: loadNow,
      readSnapshot: { try $0.snapshot() }, readDetail: { try $0.taskDetail(taskId: $1) })
  }

  init(
    dataDirectory: String?, launchError: String?, loadNow: Bool,
    readSnapshot: @escaping @Sendable (Board) throws -> BoardSnapshot,
    readDetail: @escaping @Sendable (Board, String) throws -> TaskDetail = { try $0.taskDetail(taskId: $1) }
  ) {
    explicitDirectory = dataDirectory
    self.readSnapshot = readSnapshot
    self.readDetail = readDetail
    if let launchError {
      board = nil
      self.dataDirectory = dataDirectory ?? ""
      phase = .failed(launchError)
      return
    }
    do {
      let board = try Board(dataDir: dataDirectory)
      self.board = board
      self.dataDirectory = board.dataDir()
    } catch {
      board = nil
      self.dataDirectory = dataDirectory ?? ""
      phase = .failed(Self.message(for: error))
      return
    }
    if loadNow {
      Task { await self.refresh() }
    }
  }

  /// Returns once a snapshot that started after this call has been applied.
  /// Calls made while a read is running queue one more read instead of being dropped.
  public func refresh() async {
    guard board != nil else { return }
    requestedReads += 1
    if reader == nil {
      reader = Task { await self.readUntilCurrent() }
    }
    await reader?.value
  }

  private func readUntilCurrent() async {
    guard let board else { return }
    isRefreshing = true
    var catchUps = 0
    // Refresh requests arriving during loadDetail join this reader, so recheck before exiting.
    repeat {
      while completedReads < requestedReads {
        let generation = requestedReads
        let directory = explicitDirectory
        let read = readSnapshot
        let result = await Task.detached(priority: .userInitiated) {
          Result {
            if let directory {
              try DataDirectory.require(directory)
            }
            return try read(board)
          }
        }.value
        apply(result)
        completedReads = generation
      }
      if openTaskID != nil, case .ready = phase, await loadDetail(), catchUps < 2 {
        // J and K use the board’s column, which must agree with the detail’s status.
        catchUps += 1
        requestedReads += 1
      }
    } while completedReads < requestedReads
    isRefreshing = false
    reader = nil
  }

  private func apply(_ result: Result<BoardSnapshot, any Error>) {
    switch result {
    case .success(let snapshot):
      projection = BoardProjection(snapshot: snapshot)
      phase = .ready
      if let selectedTaskID, !snapshot.tasks.contains(where: { $0.id == selectedTaskID }) {
        self.selectedTaskID = nil
      }
    case .failure(let error):
      phase = .failed(Self.message(for: error))
    }
  }

  public func createTask(title: String) async -> ActionOutcome {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let board else { return .failed("The board is not available.") }
    guard !title.isEmpty else { return .failed("Enter a title.") }
    let directory = explicitDirectory
    let result = await Task.detached(priority: .userInitiated) {
      Result {
        try DirectoryUnavailable.check(directory)
        return try board.createTask(title: title)
      }
    }.value
    return await finish(result)
  }

  public func createTask(fromSession sessionKey: String, title: String) async -> ActionOutcome {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let board else { return .failed("The board is not available.") }
    guard !title.isEmpty else { return .failed("Enter a title.") }
    unassignedNotice = nil
    let directory = explicitDirectory
    let result = await Task.detached(priority: .userInitiated) {
      Result {
        try DirectoryUnavailable.check(directory)
        return try board.createTaskFromSession(sessionKey: sessionKey, title: title)
      }
    }.value
    let outcome = await finish(result)
    if case .failed(let message) = outcome {
      unassignedNotice = message
    }
    return outcome
  }

  public func select(_ taskID: String) {
    selectedTaskID = taskID
    section = .board
  }

  public func open(_ taskID: String) async {
    select(taskID)
    if openTaskID != taskID {
      navigation += 1
      openTaskID = taskID
      if detail?.task.id != taskID { detail = nil }
      detailError = nil
    }
    if await loadDetail() { await refresh() }
  }

  public func closeDetail() {
    navigation += 1
    detailGeneration += 1
    openTaskID = nil
    detail = nil
    detailError = nil
  }

  /// A key press that waits for a refresh applies only to the same detail and page.
  public func openNeighbor(_ offset: Int) async {
    if !boardMatchesDetail {
      let pressedOn = navigation
      await refresh()
      guard navigation == pressedOn else { return }
    }
    guard boardMatchesDetail, let openTaskID, let projection, let column = column(of: openTaskID)
    else { return }
    let cards = projection.cards(in: column)
    guard let index = cards.firstIndex(where: { $0.id == openTaskID }),
      cards.indices.contains(index + offset)
    else { return }
    await open(cards[index + offset].id)
  }

  /// Returns true when the detail puts the task in a different column than the board shows, that
  /// is, the logs changed between the two reads and the board is behind.
  @discardableResult
  private func loadDetail() async -> Bool {
    guard let board, let taskID = openTaskID else { return false }
    detailGeneration += 1
    let generation = detailGeneration
    let directory = explicitDirectory
    let read = readDetail
    let result = await Task.detached(priority: .userInitiated) {
      Result {
        if let directory {
          try DataDirectory.require(directory)
        }
        return try read(board, taskID)
      }
    }.value
    guard generation == detailGeneration, openTaskID == taskID else { return false }
    switch result {
    case .success(let loaded):
      detail = loaded
      detailError = nil
      guard let shown = column(of: taskID) else { return false }
      return shown != TaskCard(task: loaded.task).column
    case .failure(let error):
      detail = nil
      detailError = Self.message(for: error)
      return false
    }
  }

  private var boardMatchesDetail: Bool {
    guard let openTaskID, let detail, detail.task.id == openTaskID else { return true }
    return column(of: openTaskID) == TaskCard(task: detail.task).column
  }

  private func column(of taskID: String) -> BoardColumn? {
    guard let projection else { return nil }
    return BoardColumn.allCases.first { column in
      projection.cards(in: column).contains { $0.id == taskID }
    }
  }

  private func finish(_ result: Result<String, any Error>) async -> ActionOutcome {
    switch result {
    case .success(let taskID):
      closeDetail()
      await refresh()
      select(taskID)
      return .created(taskID: taskID)
    case .failure(let error):
      let message: String
      if let error = error as? DirectoryUnavailable {
        return .failed(error.message)
      }
      switch error as? BoardError {
      case .Conflict(_, let taskID):
        message = "Already assigned to \(taskID)"
        await refresh()
      case .NotFound:
        message = "This session no longer exists"
        await refresh()
      default:
        message = Self.message(for: error)
      }
      return .failed(message)
    }
  }

  public nonisolated static func message(for error: any Error) -> String {
    guard let error = error as? BoardError else { return error.localizedDescription }
    switch error {
    case .Io(let path, let message): return "\(message) (\(path))"
    case .NotFound(let message), .Invalid(let message), .Unavailable(let message):
      return message
    case .Ambiguous(let message, _), .Conflict(let message, _):
      return message
    }
  }
}

/// An explicit data directory went missing. Writing anyway would make Rust create it.
struct DirectoryUnavailable: Error {
  let message: String

  static func check(_ directory: String?) throws {
    guard let directory else { return }
    do {
      try DataDirectory.require(directory)
    } catch {
      throw DirectoryUnavailable(message: BoardModel.message(for: error))
    }
  }
}

public enum DataDirectory {
  /// Throws a typed `BoardError` unless `path` is an existing directory.
  public static func require(_ path: String) throws {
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
