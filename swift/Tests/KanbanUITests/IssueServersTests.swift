import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// Stands in for the servers, the settings file, and the keychain.
final class FakeIssueConnections: IssueConnectionsProtocol, @unchecked Sendable {
  private final class Checked: CheckedIssueServer, @unchecked Sendable {
    let server: IssueServer

    init(_ server: IssueServer) {
      self.server = server
      super.init(noHandle: .init())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("this stands in for a handle") }
  }

  struct Sent: Equatable {
    let system: IssueSystem
    let address: String
    let token: String
  }

  private let lock = NSLock()
  private var saved: [IssueSystem: IssueServer] = [:]
  private var nextID = 0
  private var checked: [IssueSystem] = []
  private var answeredConnects = 0
  private var sent: [Sent] = []
  private var disconnects = 0
  nonisolated(unsafe) var readError: IssueConnectionError?
  nonisolated(unsafe) var checkErrors: [IssueSystem: IssueConnectionError] = [:]
  nonisolated(unsafe) var connectError: IssueConnectionError?
  nonisolated(unsafe) var saveError: IssueConnectionError?
  nonisolated(unsafe) var disconnectError: IssueConnectionError?
  /// Each holds its call on the way back, once the server or the keychain has answered.
  nonisolated(unsafe) var checks: Hold?
  nonisolated(unsafe) var connects: Hold?
  nonisolated(unsafe) var saves: Hold?
  nonisolated(unsafe) var disconnections: Hold?

  /// The systems of every `check`, in order
  var checkedSystems: [IssueSystem] { lock.withLock { checked } }
  /// What every `connect` got, in order
  var sentTokens: [Sent] { lock.withLock { sent } }
  var disconnectCalls: Int { lock.withLock { disconnects } }
  /// How many calls of `connect` have an answer
  var connectAnswers: Int { lock.withLock { answeredConnects } }

  func server(_ system: IssueSystem) -> IssueServer? { lock.withLock { saved[system] } }

  @discardableResult
  func add(_ system: IssueSystem, _ address: String) -> IssueServer {
    lock.withLock {
      let server = newServer(system, address)
      saved[system] = server
      return server
    }
  }

  private func newServer(_ system: IssueSystem, _ address: String) -> IssueServer {
    guard let address = issueServerAddress(system: system, text: address) else { fatalError("no address: \(address)") }
    nextID += 1
    return IssueServer(id: "\(nextID)", system: system, address: address)
  }

  func servers() throws -> [IssueServer] {
    if let readError { throw readError }
    return lock.withLock { Array(saved.values) }
  }

  func check(system: IssueSystem) throws {
    let error = lock.withLock {
      checked.append(system)
      return checkErrors[system]
    }
    checks?.wait()
    if let error { throw error }
  }

  func connect(system: IssueSystem, address: String, token: String) throws -> CheckedIssueServer {
    lock.withLock { sent.append(Sent(system: system, address: address, token: token)) }
    connects?.wait()
    defer { lock.withLock { answeredConnects += 1 } }
    if let connectError { throw connectError }
    return Checked(lock.withLock { newServer(system, address) })
  }

  func save(checked: CheckedIssueServer) throws -> IssueServer {
    saves?.wait()
    if let saveError { throw saveError }
    guard let server = (checked as? Checked)?.server else { fatalError("not from this stand-in") }
    lock.withLock { saved[server.system] = server }
    return server
  }

  func disconnect(system: IssueSystem) throws {
    lock.withLock { disconnects += 1 }
    disconnections?.wait()
    if let disconnectError { throw disconnectError }
    lock.withLock { saved[system] = nil }
  }
}

@MainActor
struct IssueServersFixture {
  nonisolated static let jira = "https://jira.acme.test"
  nonisolated static let gitea = "http://git.acme.test:3000"
  nonisolated static let typed = "fake-token-for-tests"

  let fake = FakeIssueConnections()
  let directory: TemporaryDirectory
  let board: BoardModel
  let servers: IssueServersModel
  let announced = Announcements()

  final class Announcements {
    fileprivate(set) var texts: [String] = []
  }

  init(tasks: @escaping @Sendable () -> [TaskView] = { [] }, linked: [IssueSystem: UInt64] = [:]) throws {
    directory = try TemporaryDirectory()
    board = BoardModel(
      dataDirectory: directory.url.path, launchError: nil, loadNow: false,
      readSnapshot: { _ in
        var board = snapshot(tasks: tasks())
        board.linkedTasks = linked
        return board
      }, defaults: MemoryDefaults())
    servers = IssueServersModel(connections: fake, board: board) { [announced] in announced.texts.append($0) }
  }

  /// A sheet with both fields filled in
  func filledSheet(_ system: IssueSystem, _ address: String) -> IssueServerSheetModel {
    let sheet = IssueServerSheetModel(system, servers: servers)
    sheet.address = address
    sheet.token = Self.typed
    return sheet
  }

  func problem(_ system: IssueSystem) -> String? {
    servers.servers?[system].flatMap(servers.lastCheck(of:))?.problem
  }
}

/// Settings › Issues and its sheet, without their views.
@MainActor
@Suite(.endsHangs, .opensHolds) struct IssueServersTests {
  private typealias Fixture = IssueServersFixture

  @Test func eachConnectedServerIsCheckedAndSaysWhatIsWrong() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    #expect(f.servers.servers == nil)
    await f.servers.check()
    #expect(f.servers.servers?.isEmpty == true)
    #expect(f.fake.checkedSystems.isEmpty)

    let jira = f.fake.add(.jira, Fixture.jira)
    let gitea = f.fake.add(.gitea, Fixture.gitea)
    f.fake.checkErrors[.gitea] = .Token(message: "Gitea refused the token.")
    await f.servers.read()
    #expect(f.servers.servers == [.jira: jira, .gitea: gitea])
    #expect(f.servers.lastCheck(of: jira) == nil, "reading the settings asks no server")

    await f.servers.check()
    #expect(Set(f.fake.checkedSystems) == [.jira, .gitea])
    let check = try #require(f.servers.lastCheck(of: jira))
    #expect(check.problem == nil && check.atMs > 0)
    #expect(f.problem(.gitea) == "Gitea refused the token.")

    f.fake.checkErrors[.gitea] = nil
    await f.servers.check()
    #expect(f.problem(.gitea) == nil)
  }

  @Test func oneServerIsAskedOnceAtATime() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    let answers = Hold()
    f.fake.checks = answers
    let first = Task { await f.servers.check() }
    #expect(await eventually { answers.arrivals == 1 })

    await f.servers.check()
    #expect(f.fake.checkedSystems == [.jira])
    #expect(f.servers.lastCheck(of: jira) == nil)

    answers.open()
    await first.value
    #expect(f.servers.lastCheck(of: jira) != nil)
    await f.servers.check()
    #expect(f.fake.checkedSystems == [.jira, .jira])
  }

  @Test(arguments: [true, false])
  func aLateAnswerIsNotOneOfTheNextConnection(reconnects: Bool) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.checkErrors[.jira] = .Token(message: "Jira refused the token.")
    let answers = Hold()
    f.fake.checks = answers
    let late = Task { await f.servers.check() }
    #expect(await eventually { answers.arrivals == 1 })

    if reconnects {
      #expect(await f.filledSheet(.jira, Fixture.jira).connect())
    } else {
      await f.servers.disconnect(.jira)
      #expect(f.servers.servers?.isEmpty == true)
    }
    answers.open()
    await late.value
    #expect((f.servers.servers?[.jira] != nil) == reconnects)
    #expect(f.problem(.jira) == nil)

    f.fake.add(.jira, Fixture.jira)
    await f.servers.read()
    let next = try #require(f.servers.servers?[.jira])
    #expect(f.servers.lastCheck(of: next) == nil)
  }

  @Test func aSettingsFileThatCannotBeReadShowsNoServers() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.readError = .Other(message: "The file comes from a newer version of Kanban.")
    await f.servers.check()
    #expect(f.servers.servers == nil)
    #expect(f.servers.readError == "The file comes from a newer version of Kanban.")
    #expect(f.fake.checkedSystems.isEmpty)

    f.fake.readError = nil
    await f.servers.check()
    #expect(f.servers.servers?.count == 1)
    #expect(f.servers.readError == nil)

    f.directory.remove()
    await f.servers.check()
    #expect(f.servers.servers == nil, "a folder that is gone is not one without servers")
    #expect(f.servers.readError == "data directory does not exist: \(f.directory.url.path)")
    #expect(f.fake.checkedSystems == [.jira])
  }

  @Test func disconnectKeepsAServerWhoseTokenStays() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.add(.gitea, Fixture.gitea)
    await f.servers.check()

    f.fake.disconnectError = .Other(message: "The keychain is locked.")
    await f.servers.disconnect(.jira)
    #expect(f.servers.servers?.count == 2)
    #expect(f.servers.disconnectErrors == [.jira: "Not disconnected. The keychain is locked."])
    #expect(f.announced.texts == ["Not disconnected. The keychain is locked."])
    await f.servers.check()
    #expect(f.servers.disconnectErrors.count == 1, "the app becomes active when the keychain’s dialog closes")
    await f.servers.paneOpened()
    #expect(f.servers.disconnectErrors.isEmpty)

    f.fake.disconnectError = nil
    await f.servers.disconnect(.jira)
    #expect(f.servers.servers?.keys.map(\.self) == [.gitea])
    #expect(f.servers.disconnecting.isEmpty)
  }

  /// The token goes first, so a failure after that leaves a server without one.
  @Test(arguments: [false, true])
  func aDisconnectThatFailsHalfwayChecksTheServerAgain(duringACheck: Bool) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    await f.servers.check()
    #expect(try #require(f.servers.lastCheck(of: jira)).problem == nil)
    let answers = Hold()
    if duringACheck { f.fake.checks = answers }
    let before = duringACheck ? Task { await f.servers.check() } : nil
    if duringACheck { #expect(await eventually { answers.arrivals == 1 }) }

    f.fake.checkErrors[.jira] = .Token(message: "Kanban has no Jira token.")
    f.fake.disconnectError = .Other(message: "The disk is full (/data).")
    let disconnect = Task { await f.servers.disconnect(.jira) }
    if duringACheck {
      #expect(await eventually { f.servers.lastCheck(of: jira) == nil && f.servers.disconnecting.isEmpty })
    }
    answers.open()
    await disconnect.value
    await before?.value
    #expect(f.problem(.jira) == "Kanban has no Jira token.")
    #expect(f.servers.disconnectErrors[.jira] == "Not disconnected. The disk is full (/data).")
  }

  @Test func noServerIsAskedOnceTheFolderIsGone() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    let answers = Hold()
    f.fake.checks = answers
    let check = Task { await f.servers.check() }
    #expect(await eventually { answers.arrivals == 1 })
    f.directory.remove()
    await f.servers.disconnect(.jira)
    #expect(f.fake.disconnectCalls == 0)
    let gone = "data directory does not exist: \(f.directory.url.path)"
    #expect(f.servers.disconnectErrors[.jira] == "Not disconnected. \(gone)")
    #expect(f.servers.readError == gone)
    answers.open()
    await check.value
    #expect(f.fake.checkedSystems == [.jira], "the failed disconnect asks for another check")
    #expect(try #require(f.servers.lastCheck(of: jira)).problem == gone)
  }

  @Test func quittingWaitsForADisconnectAndStartsNone() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.fake.add(.jira, Fixture.jira)
    f.fake.add(.gitea, Fixture.gitea)
    await f.servers.read()
    let keychain = Hold()
    f.fake.disconnections = keychain
    let disconnect = Task { await f.servers.disconnect(.jira) }
    #expect(await eventually { keychain.arrivals == 1 })
    var quit = false
    let shutdown = Task {
      await f.board.shutdown()
      quit = true
    }
    await Task.yield()
    await f.servers.disconnect(.gitea)
    #expect(f.fake.disconnectCalls == 1)
    #expect(!quit)
    keychain.open()
    await disconnect.value
    await shutdown.value
    #expect(f.fake.server(.jira) == nil)
    #expect(f.fake.server(.gitea) != nil)
  }

  @Test func linkedTasksAreUnknownUntilTheBoardIsRead() async throws {
    let f = try Fixture(linked: [.jira: 4])
    defer { f.directory.remove() }
    #expect(f.servers.linkedTasks(.jira) == nil)
    await f.board.refresh()
    #expect(f.servers.linkedTasks(.jira) == 4)
    #expect(f.servers.linkedTasks(.gitea) == 0)

    f.directory.remove()
    await f.board.refresh()
    #expect(f.servers.linkedTasks(.jira) == nil)
  }

  @Test(arguments: IssueSystem.all)
  func connectSavesTheServerItCheckedAndForgetsTheToken(system: IssueSystem) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = IssueServerSheetModel(system, servers: f.servers)
    #expect(sheet.neededField == .address)
    #expect(!sheet.canConnect)
    sheet.address = "acme.test"
    #expect(sheet.emptyField == .token)
    #expect(sheet.parsedAddress?.url == "https://acme.test")
    sheet.token = Fixture.typed
    #expect(sheet.canConnect)

    #expect(await sheet.connect())
    #expect(sheet.token.isEmpty)
    #expect(f.fake.sentTokens == [.init(system: system, address: "acme.test", token: Fixture.typed)])
    let server = try #require(f.servers.servers?[system])
    #expect(server == f.fake.server(system))
    #expect(server.address.host == "acme.test")
    let check = try #require(f.servers.lastCheck(of: server))
    #expect(check.problem == nil)
    #expect(f.fake.checkedSystems.isEmpty, "Connect has just checked the token")
  }

  @Test func changeTokenStartsWithTheAddressAndAnEmptyToken() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let before = f.fake.add(.jira, Fixture.jira)
    f.fake.checkErrors[.jira] = .Token(message: "Jira refused the token.")
    await f.servers.check()
    let sheet = IssueServerSheetModel(.jira, address: before.address.url, servers: f.servers)
    #expect(sheet.address == Fixture.jira)
    #expect(sheet.token.isEmpty)
    #expect(sheet.neededField == .token)

    sheet.token = Fixture.typed
    #expect(await sheet.connect())
    #expect(f.servers.servers?[.jira]?.id != before.id)
    #expect(f.problem(.jira) == nil)
  }

  /// The keyboard was in `from`, and an error that is about neither field leaves it there.
  @Test(arguments: [
    (
      IssueConnectionError.Address(message: "git.acme.test:3000 didn’t answer like a Gitea server."),
      IssueServerSheetModel.Field.token, IssueServerSheetModel.Field.address
    ),
    (.Token(message: "Gitea refused the token."), .address, .token),
    (.Other(message: "git.acme.test:3000 didn’t answer."), .address, .address),
    (.Other(message: "git.acme.test:3000 didn’t answer."), .token, .token),
  ])
  func aFailedCheckSavesNothingAndAsksForTheFieldToChange(
    error: IssueConnectionError, from: IssueServerSheetModel.Field, field: IssueServerSheetModel.Field
  ) async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.gitea, Fixture.gitea)
    f.fake.connectError = error
    #expect(!(await sheet.connect(from: from)))
    #expect(sheet.error == error.message)
    #expect(f.announced.texts == [error.message])
    #expect(sheet.neededField == field)
    #expect(sheet.token == Fixture.typed, "the user can try again")
    #expect(!sheet.pending)
    #expect(f.fake.server(.gitea) == nil)

    f.fake.connectError = nil
    #expect(await sheet.connect())
    #expect(sheet.error == nil)
  }

  @Test func aTokenThatCannotBeSavedLeavesTheOldConnection() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let before = f.fake.add(.jira, Fixture.jira)
    await f.servers.check()
    let sheet = f.filledSheet(.jira, "https://other.acme.test")
    f.fake.saveError = .Other(message: "The keychain is locked.")
    #expect(!(await sheet.connect()))
    #expect(sheet.error == "The keychain is locked.")
    #expect(f.servers.servers == [.jira: before])
  }

  @Test func cancelDuringACheckSavesNothing() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let answers = Hold()
    f.fake.connects = answers
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let connect = Task { await sheet.connect() }
    #expect(await eventually { answers.arrivals == 1 })
    #expect(sheet.pending && !sheet.saving)

    sheet.close()
    #expect(sheet.token.isEmpty)
    answers.open()
    #expect(!(await connect.value))
    #expect(f.fake.server(.jira) == nil)
    await f.servers.read()
    #expect(f.servers.servers?.isEmpty == true)
  }

  @Test func theSheetStaysWhileTheTokenIsSaved() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let keychain = Hold()
    f.fake.saves = keychain
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let connect = Task { await sheet.connect() }
    #expect(await eventually { sheet.saving })
    keychain.open()
    #expect(await connect.value)
    #expect(!sheet.saving)
  }

  @Test func nothingIsSavedOnceKanbanQuitsOrItsFolderIsGone() async throws {
    let missing = try Fixture()
    missing.directory.remove()
    let gone = "data directory does not exist: \(missing.directory.url.path)"
    let lost = missing.filledSheet(.jira, Fixture.jira)
    #expect(!(await lost.connect()))
    #expect(lost.error == gone)
    #expect(missing.fake.sentTokens.isEmpty, "the token stays here")
    #expect(missing.fake.server(.jira) == nil)

    let f = try Fixture()
    defer { f.directory.remove() }
    await f.board.shutdown()
    let late = f.filledSheet(.jira, Fixture.jira)
    #expect(!(await late.connect()))
    #expect(late.error == "Kanban is quitting.")
    #expect(f.fake.server(.jira) == nil)
  }

  @Test func theSettingsSearchFindsWhatThePaneShows() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    let keymap = TemporaryKeymap()
    func found(_ query: String, issues: IssueServersModel?) -> [String] {
      let entries = SettingsSearch.entries(settings: settings, keymap: keymap.keymap, updateStatus: nil, issues: issues)
      return SettingsSearch.results(query, in: entries).first { $0.pane == .issues }?.entries.map(\.label) ?? []
    }
    #expect(found("jira", issues: nil).isEmpty)
    #expect(found("jira", issues: f.servers).isEmpty, "the settings were not read yet")
    for query in ["suggest a link", "suggestions", "branch"] {
      #expect(found(query, issues: nil).isEmpty)
      #expect(found(query, issues: f.servers) == ["Suggest a link from the branch name"], "\(query)")
    }

    f.fake.add(.jira, Fixture.jira)
    await f.servers.read()
    #expect(found("jira", issues: f.servers) == ["Jira"], "the board was not read yet")
    await f.board.refresh()
    #expect(found("jira", issues: f.servers) == ["Jira", "Tasks linked to Jira"])
    #expect(found("jira.acme.test", issues: f.servers) == ["Jira"])
    #expect(found("disconnect", issues: f.servers) == ["Jira"])
    #expect(found("linked tasks", issues: f.servers) == ["Tasks linked to Jira"])
    #expect(found("connect…", issues: f.servers).isEmpty)
    #expect(found("gitea", issues: f.servers) == ["Gitea"])
    for query in ["token", "issues", "server"] {
      #expect(found(query, issues: f.servers).starts(with: ["Jira"]), "\(query)")
    }
  }

  /// Without a stand-in: each board reads the settings file of its own folder.
  @Test func eachDataFolderHasItsOwnServers() async throws {
    let (one, other) = (try TemporaryDirectory(), try TemporaryDirectory())
    defer {
      one.remove()
      other.remove()
    }
    try #"{"version":1,"jira":{"id":"a","address":"\#(Fixture.jira)"}}"#
      .write(to: one.url.appendingPathComponent("issue-servers.json"), atomically: true, encoding: .utf8)
    for (directory, address) in [(one, Fixture.jira), (other, nil)] {
      let board = BoardModel(dataDirectory: directory.url.path, loadNow: false, defaults: MemoryDefaults())
      let servers = try #require(IssueServersModel(board: board))
      await servers.read()
      #expect(try #require(servers.servers)[.jira]?.address.url == address)
    }
    let unopened = BoardModel(dataDirectory: one.url.path, launchError: "--data-dir needs a path", loadNow: false)
    #expect(IssueServersModel(board: unopened) == nil)
  }
  /// Also without a stand-in. Both texts are refused before any request.
  @Test(arguments: [
    ("two words", Fixture.typed, IssueServerSheetModel.Field.address, "“two words” isn’t the address of a server."),
    (Fixture.jira, "fake token", .token, "This isn’t an access token."),
  ])
  func whatCannotBeAnAddressOrATokenSaysSo(
    address: String, token: String, field: IssueServerSheetModel.Field, reason: String
  ) async throws {
    let directory = try TemporaryDirectory()
    defer { directory.remove() }
    let board = BoardModel(dataDirectory: directory.url.path, loadNow: false, defaults: MemoryDefaults())
    let sheet = IssueServerSheetModel(.jira, servers: try #require(IssueServersModel(board: board)))
    sheet.address = address
    sheet.token = token
    #expect(!(await sheet.connect()))
    let error = try #require(sheet.error)
    #expect(error.hasPrefix(reason))
    #expect(!error.contains(token))
    #expect(sheet.neededField == field)
    #expect(try FileManager.default.contentsOfDirectory(atPath: directory.url.path).isEmpty)
  }
}
