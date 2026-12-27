import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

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
    let system: ServerSystem
    let address: String
    let token: String
    var trusted: TrustedCertificate?
  }

  private let lock = NSLock()
  private var saved: [ServerSystem: IssueServer] = [:]
  private var nextID = 0
  private var checked: [ServerSystem] = []
  private var answeredConnects = 0
  private var sent: [Sent] = []
  private var disconnects = 0
  private var certificates: [TrustedCertificate] = []
  private var showsPullsFromBranches = true
  nonisolated(unsafe) var pullsSettingError: IssueConnectionError?
  nonisolated(unsafe) var readError: IssueConnectionError?
  nonisolated(unsafe) var checkErrors: [ServerSystem: IssueConnectionError] = [:]
  nonisolated(unsafe) var connectError: IssueConnectionError?
  nonisolated(unsafe) var saveError: IssueConnectionError?
  nonisolated(unsafe) var disconnectError: IssueConnectionError?
  nonisolated(unsafe) var certificateError: IssueConnectionError?
  nonisolated(unsafe) var stopTrustingError: IssueConnectionError?
  nonisolated(unsafe) var checks: Hold?
  nonisolated(unsafe) var connects: Hold?
  nonisolated(unsafe) var saves: Hold?
  nonisolated(unsafe) var disconnections: Hold?

  var checkedSystems: [ServerSystem] { lock.withLock { checked } }
  var sentTokens: [Sent] { lock.withLock { sent } }
  var disconnectCalls: Int { lock.withLock { disconnects } }
  var savedPullsFromBranches: Bool { lock.withLock { showsPullsFromBranches } }
  var checkedCertificates: [TrustedCertificate] { lock.withLock { certificates } }
  var connectAnswers: Int { lock.withLock { answeredConnects } }

  func server(_ system: ServerSystem) -> IssueServer? { lock.withLock { saved[system] } }

  @discardableResult
  func add(_ system: ServerSystem, _ address: String, trusting trusted: TrustedCertificate? = nil) -> IssueServer {
    lock.withLock {
      let server = newServer(system, address, trusted)
      saved[system] = server
      return server
    }
  }

  private func newServer(_ system: ServerSystem, _ address: String, _ trusted: TrustedCertificate?) -> IssueServer {
    guard let address = issueServerAddress(system: system, text: address) else { fatalError("no address: \(address)") }
    nextID += 1
    return IssueServer(id: "\(nextID)", system: system, address: address, trustedCertificate: trusted)
  }

  func servers() throws -> [IssueServer] {
    if let readError { throw readError }
    return lock.withLock { Array(saved.values) }
  }

  func check(system: ServerSystem) throws {
    let error = lock.withLock {
      checked.append(system)
      return checkErrors[system]
    }
    checks?.wait()
    if let error { throw error }
  }

  func connect(
    system: ServerSystem, address: String, token: String, trusted: TrustedCertificate?
  ) throws -> CheckedIssueServer {
    lock.withLock { sent.append(Sent(system: system, address: address, token: token, trusted: trusted)) }
    connects?.wait()
    defer { lock.withLock { answeredConnects += 1 } }
    if let connectError { throw connectError }
    return Checked(lock.withLock { newServer(system, address, trusted) })
  }

  func checkCertificate(
    system: ServerSystem, reviewedServerId id: String, certificate: TrustedCertificate
  ) throws -> CheckedIssueServer {
    let server = lock.withLock {
      certificates.append(certificate)
      return saved[system]
    }
    if let certificateError { throw certificateError }
    guard let server else { throw IssueConnectionError.Other(message: "Kanban isn’t connected to \(system.name).") }
    guard server.id == id else {
      throw IssueConnectionError.Other(
        message: "The connection to \(system.name) changed while you reviewed the certificate.")
    }
    return Checked(lock.withLock { newServer(system, server.address.url, certificate) })
  }

  func stopTrusting(system: ServerSystem) throws {
    if let stopTrustingError { throw stopTrustingError }
    lock.withLock { saved[system]?.trustedCertificate = nil }
  }

  func save(checked: CheckedIssueServer) throws -> IssueServer {
    saves?.wait()
    if let saveError { throw saveError }
    guard let server = (checked as? Checked)?.server else { fatalError("not from this stand-in") }
    lock.withLock { saved[server.system] = server }
    return server
  }

  func pullsFromBranches() throws -> Bool {
    if let readError { throw readError }
    return lock.withLock { showsPullsFromBranches }
  }

  func setPullsFromBranches(on: Bool) throws {
    if let pullsSettingError { throw pullsSettingError }
    lock.withLock { showsPullsFromBranches = on }
  }

  func disconnect(system: ServerSystem) throws {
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

  init(
    tasks: @escaping @Sendable () -> [TaskView] = { [] }, linked: [IssueSystem: UInt64] = [:],
    pullProblems: [PullHost: IssueProblem] = [:]
  ) throws {
    directory = try TemporaryDirectory()
    board = BoardModel(
      dataDirectory: directory.url.path, launchError: nil, loadNow: false,
      readSnapshot: { _ in
        var board = snapshot(tasks: tasks())
        board.linkedTasks = linked
        board.pullProblems = pullProblems
        return board
      }, defaults: MemoryDefaults())
    servers = IssueServersModel(connections: fake, board: board) { [announced] in announced.texts.append($0) }
    servers.trustDelay = .zero
  }

  func filledSheet(_ system: ServerSystem, _ address: String) -> IssueServerSheetModel {
    let sheet = IssueServerSheetModel(system, servers: servers)
    sheet.address = address
    sheet.token = Self.typed
    return sheet
  }

  func problem(_ system: ServerSystem) -> String? {
    servers.servers?[system].flatMap(servers.lastCheck(of:))?.problem
  }

  /// 1 Mar 2024 to 1 Mar 2029, at noon
  nonisolated static func certificate(_ digit: Character = "a") -> TrustedCertificate {
    TrustedCertificate(
      sha256: "3fa2910c" + String(repeating: digit, count: 52) + "2a9c", notBeforeMs: 1_709_294_400_000,
      notAfterMs: 1_867_060_800_000)
  }

  nonisolated static func refused(_ digit: Character = "a") -> RefusedCertificate {
    RefusedCertificate(issuedTo: ["jira.acme.test"], issuedBy: "Acme Internal CA", certificate: certificate(digit))
  }

  nonisolated static let untrusted =
    "Your Mac doesn’t trust the certificate of jira.acme.test: it is valid for longer than macOS allows. Kanban sent it nothing."
  nonisolated static let changed = "The certificate of jira.acme.test changed, so Kanban sent it nothing."
}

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

  @Test func gitHubAsksOnlyForATokenAndIsAlwaysGitHubCom() async throws {
    let f = try Fixture(pullProblems: [.gitea: .noPermission])
    defer { f.directory.remove() }
    let sheet = IssueServerSheetModel(.github, servers: f.servers)
    #expect(sheet.neededField == .token)
    #expect(sheet.emptyField == .token)
    #expect(sheet.parsedAddress?.url == "https://github.com")
    #expect(sheet.parsedAddress?.tokenPage == "https://github.com/settings/tokens/new?description=Kanban&scopes=repo")
    sheet.token = Fixture.typed
    #expect(await sheet.connect())
    #expect(f.fake.sentTokens == [.init(system: .github, address: "https://github.com", token: Fixture.typed)])
    #expect(f.servers.servers?[.github]?.address.host == "github.com")

    await f.board.refresh()
    #expect(f.servers.linkedTasks(.github) == nil, "GitHub links no issues")
    #expect(f.servers.cannotReadPulls(.gitea))
    #expect(!f.servers.cannotReadPulls(.github), "each host has its own warning")
    #expect(!f.servers.cannotReadPulls(.jira))
  }

  @Test(arguments: [ServerSystem.jira, .gitea])
  func connectSavesTheServerItCheckedAndForgetsTheToken(system: ServerSystem) async throws {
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

  @Test func connectTrustsARefusedCertificateOnlyWhenTheConnectionThenWorks() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let refused = Fixture.refused()
    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: refused)
    #expect(!(await sheet.connect(from: .token)))
    #expect(sheet.error == Fixture.untrusted)
    #expect(sheet.offered == refused)
    #expect(sheet.neededField == .token)
    #expect(f.fake.sentTokens.map(\.trusted) == [nil])
    #expect(!(await sheet.connect()), "a Connect that saw no certificate, such as Return, trusts none")
    #expect(!(await sheet.connect(trusting: Fixture.refused("b"))))
    #expect(f.fake.sentTokens.count == 1)

    f.fake.connectError = .Token(message: "Jira refused the token.")
    #expect(!(await sheet.connect(trusting: refused)))
    #expect(f.fake.sentTokens.last?.trusted == refused.certificate)
    #expect(sheet.offered == nil, "only a refused certificate is offered")
    #expect(f.fake.server(.jira) == nil)

    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: refused)
    #expect(!(await sheet.connect()))
    f.fake.connectError = nil
    #expect(await sheet.connect(trusting: refused))
    #expect(f.fake.sentTokens.last?.trusted == refused.certificate)
    #expect(try #require(f.fake.server(.jira)).trustedCertificate == refused.certificate)
  }

  @Test func trustWaitsUntilTheCertificateOnOfferWasOnScreen() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    f.servers.trustDelay = .milliseconds(300)
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let (first, second) = (Fixture.refused("a"), Fixture.refused("b"))
    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: first)
    #expect(!(await sheet.connect()))
    #expect(sheet.offered == first && !sheet.canConnect)
    #expect(!(await sheet.connect(trusting: first)))
    #expect(f.fake.sentTokens.count == 1)
    #expect(await eventually { sheet.canConnect })

    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: second)
    #expect(!(await sheet.connect(trusting: first)))
    #expect(sheet.offered == second && !sheet.canConnect)
    #expect(await eventually { sheet.canConnect })
    #expect(!(await sheet.connect(trusting: first)), "the click was meant for the certificate before")
    #expect(f.fake.sentTokens.map(\.trusted) == [nil, first.certificate])
    f.fake.connectError = nil
    #expect(await sheet.connect(trusting: second))
    #expect(f.fake.server(.jira)?.trustedCertificate == second.certificate)
  }

  @Test func anOfferBelongsToItsAddress() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.jira, Fixture.jira)
    let refused = Fixture.refused()
    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: refused)
    #expect(!(await sheet.connect()))
    sheet.address = "https://other.acme.test"
    #expect(sheet.offered == nil)
    f.fake.connectError = nil
    #expect(await sheet.connect())
    #expect(f.fake.sentTokens.last?.trusted == nil)
    #expect(f.fake.server(.jira)?.trustedCertificate == nil)
  }

  @Test func cancelAfterARefusedCertificateSavesNothing() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let sheet = f.filledSheet(.jira, Fixture.jira)
    f.fake.connectError = .UntrustedCertificate(message: Fixture.untrusted, certificate: Fixture.refused())
    #expect(!(await sheet.connect()))
    sheet.close()
    f.fake.connectError = nil
    #expect(!(await sheet.connect()))
    #expect(f.fake.sentTokens.count == 1)
    #expect(f.fake.server(.jira) == nil)
  }

  @Test func changeTokenKeepsTheTrustedCertificateOfTheSameAddress() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let pinned = Fixture.certificate()
    let before = f.fake.add(.jira, Fixture.jira, trusting: pinned)
    let sheet = IssueServerSheetModel(
      .jira, address: before.address.url, trusted: before.trustedCertificate, servers: f.servers)
    sheet.token = Fixture.typed
    #expect(sheet.offered == nil)
    #expect(await sheet.connect())
    #expect(f.fake.sentTokens.last?.trusted == pinned)
    let after = try #require(f.fake.server(.jira))
    #expect(after.id != before.id && after.trustedCertificate == pinned)

    let moved = IssueServerSheetModel(.jira, address: after.address.url, trusted: pinned, servers: f.servers)
    moved.address = "https://jira.acme.test:8443"
    moved.token = Fixture.typed
    #expect(await moved.connect())
    #expect(f.fake.sentTokens.last?.trusted == nil, "the certificate is one of the old address")
  }

  @Test func aCheckTellsOfAChangedCertificate() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira, trusting: Fixture.certificate())
    let shown = Fixture.refused("b")
    f.fake.checkErrors[.jira] = .CertificateChanged(message: Fixture.changed, certificate: shown)
    await f.servers.check()
    let check = try #require(f.servers.lastCheck(of: jira))
    #expect(check.problem == Fixture.changed)
    #expect(check.offeredCertificate == shown && check.certificateChanged)

    f.fake.checkErrors[.jira] = .UntrustedCertificate(message: Fixture.untrusted, certificate: shown)
    await f.servers.check()
    let untrusted = try #require(f.servers.lastCheck(of: jira))
    #expect(untrusted.offeredCertificate == shown && !untrusted.certificateChanged)

    f.fake.checkErrors[.jira] = .Other(message: "jira.acme.test didn’t answer.")
    await f.servers.check()
    #expect(f.servers.lastCheck(of: jira)?.offeredCertificate == nil)
  }

  @Test func trustNewCertificateMakesANewConnectionOnceTheServerShowsIt() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let old = f.fake.add(.jira, Fixture.jira, trusting: Fixture.certificate())
    await f.servers.read()
    let review = CertificateReviewModel(old, shown: Fixture.refused("b"), servers: f.servers)

    #expect(review.isChange)
    let another = Fixture.refused("c")
    f.fake.certificateError = .CertificateChanged(message: Fixture.changed, certificate: another)
    #expect(!(await review.trust(Fixture.refused("b"))))
    #expect(review.error == Fixture.changed)
    #expect(review.shown == another, "the review shows what the server shows now")
    #expect(f.announced.texts == [Fixture.changed])
    #expect(f.fake.server(.jira) == old)

    f.fake.certificateError = nil
    #expect(!(await review.trust(Fixture.refused("b"))), "the click was meant for the certificate before")
    #expect(await review.trust(another))
    #expect(f.fake.checkedCertificates == [Fixture.certificate("b"), another.certificate])
    let new = try #require(f.servers.servers?[.jira])
    #expect(new.id != old.id && new.trustedCertificate == another.certificate)
    #expect(f.servers.lastCheck(of: new)?.problem == nil)
  }

  @Test func aCertificateIsTrustedAgainWithTheTokenThatTheConnectionHas() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira)
    f.fake.checkErrors[.jira] = .UntrustedCertificate(message: Fixture.untrusted, certificate: Fixture.refused())
    await f.servers.check()
    let check = try #require(f.servers.lastCheck(of: jira))
    let review = CertificateReviewModel(
      jira, shown: try #require(check.offeredCertificate), reason: check.problem, servers: f.servers)
    #expect(!review.isChange && review.reason == Fixture.untrusted)

    let replaced = f.fake.add(.jira, Fixture.jira)
    #expect(!(await review.trust(Fixture.refused())))
    #expect(review.error == "The connection to Jira changed while you reviewed the certificate.")
    #expect(f.fake.server(.jira) == replaced)

    let again = CertificateReviewModel(replaced, shown: Fixture.refused(), servers: f.servers)
    #expect(await again.trust(Fixture.refused()))
    let trusted = try #require(f.fake.server(.jira))
    #expect(trusted.id != replaced.id && trusted.trustedCertificate == Fixture.certificate())
    #expect(f.fake.sentTokens.isEmpty, "no new token")
  }

  @Test func stopTrustingKeepsTheConnectionAndChecksItAgain() async throws {
    let f = try Fixture()
    defer { f.directory.remove() }
    let jira = f.fake.add(.jira, Fixture.jira, trusting: Fixture.certificate())
    await f.servers.check()
    #expect(f.fake.checkedSystems == [.jira])

    f.fake.stopTrustingError = .Other(message: "The disk is full (/data).")
    await f.servers.stopTrusting(.jira)
    #expect(f.servers.stopTrustingErrors == [.jira: "Still trusted. The disk is full (/data)."])
    #expect(f.announced.texts == ["Still trusted. The disk is full (/data)."])
    #expect(f.servers.servers?[.jira] == jira)
    #expect(f.fake.checkedSystems == [.jira])

    f.fake.stopTrustingError = nil
    f.fake.checkErrors[.jira] = .Other(message: Fixture.untrusted)
    await f.servers.stopTrusting(.jira)
    #expect(f.servers.stopTrustingErrors.isEmpty)
    let kept = try #require(f.servers.servers?[.jira])
    #expect(kept.id == jira.id && kept.trustedCertificate == nil)
    #expect(f.fake.checkedSystems == [.jira, .jira])
    #expect(f.problem(.jira) == Fixture.untrusted)
  }

  @Test func aCertificateReadsAsBrowsersShowIt() {
    let certificate = IssueServersFixture.certificate()
    #expect(certificate.validity == "1 Mar 2024 to 1 Mar 2029")
    #expect(certificate.lastDay == "1 Mar 2029")
    #expect(certificate.shortFingerprint == "3F A2 91 … 2A 9C")
    #expect(certificate.fingerprint.hasPrefix("3F A2 91 0C AA AA"))
    #expect(certificate.fingerprint.count == 32 * 3 - 1)
    let rows = CertificateBox.rows(of: IssueServersFixture.refused())
    #expect(rows.map(\.label) == ["Issued to", "Issued by", "Valid", "SHA-256"])
    let unnamed = RefusedCertificate(issuedTo: ["a.test", "10.0.0.5"], issuedBy: "", certificate: certificate)
    #expect(CertificateBox.rows(of: unnamed).map(\.value).first == "a.test, 10.0.0.5")
    #expect(!CertificateBox.rows(of: unnamed).map(\.label).contains("Issued by"))
    let many = ["a.test", "b.test", "c.test", "d.test", "e.test"]
    #expect(CertificateBox.listed(many) == "a.test, b.test, c.test and 2 more")
    #expect(CertificateBox.listed(Array(many.prefix(3))) == "a.test, b.test, c.test")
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
    for query in ["suggest a link", "suggestions"] {
      #expect(found(query, issues: nil).isEmpty)
      #expect(found(query, issues: f.servers) == ["Suggest a link from the branch name"], "\(query)")
    }
    let pulls = "Show pull requests from the task’s branches"
    #expect(found("branch", issues: f.servers) == ["Suggest a link from the branch name", pulls])
    #expect(found("pull requests", issues: f.servers) == [pulls])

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
    #expect(found("certificate", issues: f.servers).isEmpty)
    f.fake.add(.gitea, Fixture.gitea, trusting: Fixture.certificate())
    await f.servers.read()
    #expect(found("certificate", issues: f.servers) == ["Gitea"])
    #expect(found("stop trusting", issues: f.servers) == ["Gitea"])
    #expect(found("pull requests", issues: f.servers) == ["Gitea", "GitHub", pulls])
    for query in ["token", "issues", "server"] {
      #expect(found(query, issues: f.servers).starts(with: ["Jira"]), "\(query)")
    }
    #expect(found("github", issues: f.servers) == ["GitHub"])
    #expect(found("checks", issues: f.servers) == ["GitHub"])
    #expect(!found("issues", issues: f.servers).contains("GitHub"), "GitHub shows pull requests only")
    f.fake.add(.github, "https://github.com")
    await f.servers.read()
    #expect(found("github.com", issues: f.servers) == ["GitHub"])
    #expect(found("disconnect", issues: f.servers) == ["Jira", "Gitea", "GitHub"])
    #expect(!found("linked", issues: f.servers).contains("Tasks linked to GitHub"))
  }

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
