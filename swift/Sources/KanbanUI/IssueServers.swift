import Foundation
import KanbanBindings
import Observation

extension IssueSystem {
  /// In the order Settings shows them
  static let all: [Self] = [.jira, .gitea]

  var name: String {
    switch self {
    case .jira: "Jira"
    case .gitea: "Gitea"
    }
  }
}

extension IssueConnectionError {
  var message: String {
    switch self {
    case .Address(let message), .Token(let message), .Other(let message): message
    }
  }
}

/// The Jira and Gitea servers of the board's data folder, for Settings › Issues.
@MainActor @Observable
public final class IssueServersModel {
  struct Check: Equatable {
    let atMs: UInt64
    /// Nil when the server took the token.
    let problem: String?
  }

  /// Nil until the settings file was read, and while it can't be read.
  var servers: [IssueSystem: IssueServer]? { try? reading.value?.get() }
  /// Why the settings file can't be read
  var readError: String? { reading.value?.failure.map(Self.message) }
  private(set) var disconnecting: Set<IssueSystem> = []
  private(set) var disconnectErrors: [IssueSystem: String] = [:]

  /// By the ID of the server, which is new for each connection. A result that comes after its server was disconnected or
  /// replaced therefore never shows.
  private var checks: [String: Check] = [:]
  private var checking: Set<String> = []
  private var reading = LatestReading<Result<[IssueSystem: IssueServer], any Error>>()
  @ObservationIgnored private let connections: any IssueConnectionsProtocol
  @ObservationIgnored private let board: BoardModel

  /// Nil when the board can't be opened, so there is no data folder.
  public convenience init?(board: BoardModel) {
    guard let connections = board.issueConnections else { return nil }
    self.init(connections: connections, board: board)
  }

  init(connections: any IssueConnectionsProtocol, board: BoardModel) {
    self.connections = connections
    self.board = board
  }

  func lastCheck(of server: IssueServer) -> Check? { checks[server.id] }

  /// The unarchived tasks with an issue of `system`
  func linkedTasks(_ system: IssueSystem) -> UInt64 { board.projection?.linkedTasks[system] ?? 0 }

  /// Reads the settings file, and asks no server.
  func read() async {
    let read = reading.start()
    let connections = connections
    let servers = await runBlocking {
      Result { Dictionary(uniqueKeysWithValues: try connections.servers().map { ($0.system, $0) }) }
    }
    reading.show(servers, from: read)
  }

  func paneOpened() async {
    disconnectErrors = [:]
    await check()
  }

  /// Asks each connected server whether it still takes its token.
  func check() async {
    await read()
    await withTaskGroup { group in
      for server in (servers ?? [:]).values {
        group.addTask { await self.check(server) }
      }
    }
  }

  private func check(_ server: IssueServer) async {
    guard checking.insert(server.id).inserted else { return }
    let connections = connections
    let result = await runBlocking { Result { try connections.check(system: server.system) } }
    checking.remove(server.id)
    checks[server.id] = Check(atMs: Date().ms, problem: result.failure.map(Self.message))
  }

  /// Asks the server, and saves nothing.
  func connect(
    _ system: IssueSystem, address: String, token: String
  ) async -> Result<CheckedIssueServer, IssueConnectionError> {
    let connections = connections
    return await runBlocking {
      Result { try connections.connect(system: system, address: address, token: token) }
    }
    .mapError(Self.connectionError)
  }

  /// Nil once the server and its token are saved.
  func save(_ checked: CheckedIssueServer) async -> IssueConnectionError? {
    let connections = connections
    switch await board.writeLedger({ try connections.save(checked: checked) }) {
    case .success(let server):
      checks[server.id] = Check(atMs: Date().ms, problem: nil)
      disconnectErrors[server.system] = nil
      await read()
      return nil
    case .failure(let error): return Self.connectionError(error)
    case nil: return .Other(message: "Kanban is quitting.")
    }
  }

  func disconnect(_ system: IssueSystem) async {
    guard disconnecting.insert(system).inserted else { return }
    defer { disconnecting.remove(system) }
    disconnectErrors[system] = nil
    let connections = connections
    switch await board.writeLedger({ try connections.disconnect(system: system) }) {
    case .success: await read()
    case .failure(let error): disconnectErrors[system] = Self.message(for: error)
    case nil: break
    }
  }

  private static func connectionError(_ error: any Error) -> IssueConnectionError {
    error as? IssueConnectionError ?? .Other(message: message(for: error))
  }

  private static func message(for error: any Error) -> String {
    switch error {
    case let error as IssueConnectionError: error.message
    case let error as DirectoryUnavailable: error.message
    default: BoardModel.message(for: error)
    }
  }
}

/// The sheet that connects a server, or changes its token. It alone holds the token that the user typed.
@MainActor @Observable
final class IssueServerSheetModel {
  enum Field { case address, token }
  private enum Work { case checking, saving }

  let system: IssueSystem
  var address: String
  var token = ""
  private(set) var error: String?
  /// The field that needs input next
  private(set) var neededField: Field
  private var work: Work?
  private var closed = false
  @ObservationIgnored private let servers: IssueServersModel

  init(_ system: IssueSystem, address: String = "", servers: IssueServersModel) {
    self.system = system
    self.address = address
    self.servers = servers
    neededField = address.isEmpty ? .address : .token
  }

  /// Nil while `address` is not the address of a server.
  var parsedAddress: IssueServerAddress? { issueServerAddress(system: system, text: address) }

  var pending: Bool { work != nil }

  /// The write finishes even without the sheet, so the sheet stays until it knows how the write went.
  var saving: Bool { work == .saving }

  /// Nil when both fields have a text.
  var emptyField: Field? { Self.isBlank(address) ? .address : Self.isBlank(token) ? .token : nil }

  var canConnect: Bool { emptyField == nil && !pending }

  /// Whether the server is connected. The check can't be stopped, so the save is a step of its own that a closed sheet
  /// never takes. Both happen on the main actor, so no close can come between the two.
  func connect() async -> Bool {
    guard canConnect, !closed else { return false }
    work = .checking
    error = nil
    let result = await servers.connect(system, address: address, token: token)
    guard !closed else { return false }
    var failure = result.failure
    if case .success(let checked) = result {
      work = .saving
      failure = await servers.save(checked)
    }
    work = nil
    guard let failure else {
      close()
      return true
    }
    error = failure.message
    neededField = if case .Address = failure { .address } else { .token }
    return false
  }

  /// Forgets the token. A check on the way then ends without saving anything.
  func close() {
    closed = true
    token = ""
  }

  private static func isBlank(_ text: String) -> Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
}
