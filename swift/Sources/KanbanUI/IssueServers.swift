import Foundation
import KanbanBindings
import Observation
import SwiftUI

extension IssueSystem {
  var name: String { ServerSystem(self).name }
}

extension ServerSystem {
  static let all: [Self] = [.jira, .gitea, .github]

  init(_ system: IssueSystem) {
    self =
      switch system {
      case .jira: .jira
      case .gitea: .gitea
      }
  }

  var name: String {
    switch self {
    case .jira: "Jira"
    case .gitea: "Gitea"
    case .github: "GitHub"
    }
  }

  /// GitHub has pull requests only.
  var issueSystem: IssueSystem? {
    switch self {
    case .jira: .jira
    case .gitea: .gitea
    case .github: nil
    }
  }

  var pullHost: PullHost? {
    switch self {
    case .jira: nil
    case .gitea: .gitea
    case .github: .github
    }
  }
}

extension PullHost {
  var name: String {
    switch self {
    case .gitea: "Gitea"
    case .github: "GitHub"
    }
  }

  var noPermission: (problem: String, remedy: String) {
    switch self {
    case .gitea: ("This token can’t read pull requests", "Give a new token repository: Read as well as issue: Read")
    case .github:
      (
        "This token can’t read some pull requests or their checks",
        "Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it"
      )
    }
  }
}

extension IssueConnectionError {
  var message: String {
    switch self {
    case .Address(let message), .Token(let message), .Other(let message), .UntrustedCertificate(let message, _),
      .CertificateChanged(let message, _):
      message
    }
  }

  var offeredCertificate: RefusedCertificate? {
    switch self {
    case .UntrustedCertificate(_, let certificate), .CertificateChanged(_, let certificate): certificate
    case .Address, .Token, .Other: nil
    }
  }
}

@MainActor @Observable
public final class IssueServersModel {
  struct Check: Equatable {
    let atMs: UInt64
    let problem: String?
    var offeredCertificate: RefusedCertificate?
    var certificateChanged = false
  }

  var servers: [ServerSystem: IssueServer]? { try? reading.value?.get() }
  var readError: String? { reading.value?.failure.map(Self.message) }
  private(set) var disconnecting: Set<ServerSystem> = []
  private(set) var disconnectErrors: [ServerSystem: String] = [:]
  private(set) var stopTrustingErrors: [ServerSystem: String] = [:]
  private(set) var pullsFromBranches = true
  private(set) var pullsSettingError: String?
  @ObservationIgnored private var pullsSettingWrites = 0

  /// By server ID, which is new for each connection, so a late result for a replaced server never shows.
  private var checks: [String: Check] = [:]
  private var checking: Set<String> = []
  private var outdated: Set<String> = []
  private var reading = LatestReading<Result<[ServerSystem: IssueServer], any Error>>()
  @ObservationIgnored private let connections: any IssueConnectionsProtocol
  @ObservationIgnored private let board: BoardModel
  @ObservationIgnored let announce: @MainActor (String) -> Void
  @ObservationIgnored var trustDelay: Duration = .seconds(1)

  public convenience init?(board: BoardModel) {
    guard let connections = board.issueConnections else { return nil }
    self.init(connections: connections, board: board)
  }

  init(
    connections: any IssueConnectionsProtocol, board: BoardModel,
    announce: @escaping @MainActor (String) -> Void = IssueServersModel.announceError
  ) {
    self.connections = connections
    self.board = board
    self.announce = announce
  }

  /// The keyboard moves to a field at the same time, and VoiceOver reads that field over an announcement of the default
  /// priority.
  static func announceError(_ text: String) {
    var announcement = AttributedString(text)
    announcement.accessibilitySpeechAnnouncementPriority = .high
    AccessibilityNotification.Announcement(announcement).post()
  }

  func lastCheck(of server: IssueServer) -> Check? { checks[server.id] }

  func cannotReadPulls(_ system: ServerSystem) -> Bool {
    guard let host = system.pullHost else { return false }
    return board.projection?.pullProblems[host] == .noPermission
  }

  func linkedTasks(_ system: ServerSystem) -> UInt64? {
    guard board.phase == .ready, let system = system.issueSystem else { return nil }
    return board.projection.map { $0.linkedTasks[system] ?? 0 }
  }

  func read() async {
    let read = reading.start()
    let connections = connections
    let servers = await board.readLedger {
      Dictionary(uniqueKeysWithValues: try connections.servers().map { ($0.system, $0) })
    }
    reading.show(servers, from: read)
    let writes = pullsSettingWrites
    let setting = await board.readLedger { try connections.pullsFromBranches() }
    if case .success(let on) = setting, writes == pullsSettingWrites { pullsFromBranches = on }
  }

  func setPullsFromBranches(_ on: Bool) async {
    pullsSettingWrites += 1
    pullsFromBranches = on
    pullsSettingError = nil
    let connections = connections
    let failure: String? =
      switch await board.writeLedger({ try connections.setPullsFromBranches(on: on) }) {
      case .failure(let error): Self.message(for: error)
      case nil: "Kanban is quitting."
      case .success: nil
      }
    guard let failure else {
      await board.pullsFromBranchesChanged(on: on)
      return
    }
    pullsFromBranches = !on
    pullsSettingError = "Not changed. \(failure)"
    announce(failure)
  }

  func paneOpened() async {
    disconnectErrors = [:]
    stopTrustingErrors = [:]
    await check()
  }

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
    var result: Result<Void, any Error>
    repeat {
      outdated.remove(server.id)
      result = await board.readLedger { try connections.check(system: server.system) }
    } while outdated.contains(server.id)
    checking.remove(server.id)
    let failure = result.failure as? IssueConnectionError
    let changed = if case .CertificateChanged = failure { true } else { false }
    checks[server.id] = Check(
      atMs: Date().ms, problem: result.failure.map(Self.message), offeredCertificate: failure?.offeredCertificate,
      certificateChanged: changed)
  }

  func connect(
    _ system: ServerSystem, address: String, token: String, trusting trusted: TrustedCertificate?
  ) async -> Result<CheckedIssueServer, IssueConnectionError> {
    let connections = connections
    return await board.readLedger {
      try connections.connect(system: system, address: address, token: token, trusted: trusted)
    }
    .mapError(Self.connectionError)
  }

  func trust(_ certificate: TrustedCertificate, of server: IssueServer) async -> IssueConnectionError? {
    let connections = connections
    let checked = await board.readLedger {
      try connections.checkCertificate(
        system: server.system, reviewedServerId: server.id, certificate: certificate)
    }
    switch checked.mapError(Self.connectionError) {
    case .success(let checked): return await save(checked)
    case .failure(let error): return error
    }
  }

  func stopTrusting(_ system: ServerSystem) async {
    stopTrustingErrors[system] = nil
    let connections = connections
    let result = await board.writeLedger { try connections.stopTrusting(system: system) }
    let failure: String? =
      switch result {
      case .failure(let error): Self.message(for: error)
      case nil: "Kanban is quitting."
      case .success: nil
      }
    if let failure {
      let message = "Still trusted. \(failure)"
      stopTrustingErrors[system] = message
      announce(message)
    }
    await read()
    guard let server = servers?[system], server.trustedCertificate == nil else { return }
    // A check on the way may still trust the certificate, so it asks again.
    checks[server.id] = nil
    outdated.insert(server.id)
    await check(server)
  }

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

  func disconnect(_ system: ServerSystem) async {
    guard disconnecting.insert(system).inserted else { return }
    disconnectErrors[system] = nil
    let connections = connections
    let result = await board.writeLedger { try connections.disconnect(system: system) }
    // A disconnect that failed can have deleted the token already, so what the last check said is in doubt.
    var doubtful: IssueServer?
    if case .failure(let error) = result {
      let message = "Not disconnected. \(Self.message(for: error))"
      disconnectErrors[system] = message
      announce(message)
      doubtful = servers?[system]
      if let doubtful {
        checks[doubtful.id] = nil
        outdated.insert(doubtful.id)
      }
    }
    await read()
    disconnecting.remove(system)
    if let doubtful, servers?[system] == doubtful { await check(doubtful) }
  }

  private static func connectionError(_ error: any Error) -> IssueConnectionError {
    error as? IssueConnectionError ?? .Other(message: message(for: error))
  }

  private static func message(for error: any Error) -> String {
    (error as? IssueConnectionError)?.message ?? BoardModel.message(for: error)
  }
}

@MainActor @Observable
final class IssueServerSheetModel {
  enum Field { case address, token }
  private enum Work { case checking, saving }

  let system: ServerSystem
  var address: String
  var token = ""
  private(set) var error: String?
  private(set) var neededField: Field?
  private var work: Work?
  private var closed = false
  private var offer: (address: String, certificate: RefusedCertificate)?
  let pause: TrustPause
  @ObservationIgnored private let kept: (address: String, certificate: TrustedCertificate)?
  @ObservationIgnored private let servers: IssueServersModel

  /// GitHub is always at the same address, so its sheet asks only for a token.
  init(
    _ system: ServerSystem, address: String = "", trusted: TrustedCertificate? = nil, servers: IssueServersModel
  ) {
    self.system = system
    let address = system == .github ? (issueServerAddress(system: system, text: "")?.url ?? address) : address
    self.address = address
    self.servers = servers
    pause = TrustPause(servers.trustDelay)
    kept = trusted.map { (address, $0) }
    neededField = address.isEmpty ? .address : .token
  }

  var parsedAddress: IssueServerAddress? { issueServerAddress(system: system, text: address) }

  var offered: RefusedCertificate? {
    guard let offer, offer.address == parsedAddress?.url else { return nil }
    return offer.certificate
  }

  private var trusted: TrustedCertificate? {
    if let offered { return offered.certificate }
    guard let kept, issueServerAddress(system: system, text: kept.address)?.url == parsedAddress?.url else {
      return nil
    }
    return kept.certificate
  }

  var pending: Bool { work != nil }

  /// The write finishes even without the sheet, so the sheet stays until it knows how the write went.
  var saving: Bool { work == .saving }

  var emptyField: Field? { Self.isBlank(address) ? .address : Self.isBlank(token) ? .token : nil }

  var canConnect: Bool { emptyField == nil && !pending && (offered == nil || pause.isOver) }

  /// The check can't be stopped, so a closed sheet skips the save. The main actor lets no close come between them.
  func connect(from field: Field? = nil, trusting shown: RefusedCertificate? = nil) async -> Bool {
    guard canConnect, !closed, shown == offered else { return false }
    work = .checking
    error = nil
    let url = parsedAddress?.url
    let result = await servers.connect(system, address: address, token: token, trusting: trusted)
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
    let before = offered
    offer = nil
    if let url, let offered = failure.offeredCertificate { offer = (url, offered) }
    if let offered, offered != before { pause.start() }
    servers.announce(failure.message)
    neededField =
      switch failure {
      case .Address: .address
      case .Token: .token
      case .Other, .UntrustedCertificate, .CertificateChanged: field
      }
    return false
  }

  func close() {
    closed = true
    token = ""
  }

  private static func isBlank(_ text: String) -> Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
}

@MainActor @Observable
final class CertificateReviewModel: Identifiable {
  let server: IssueServer
  let reason: String?
  private(set) var shown: RefusedCertificate
  private(set) var error: String?
  private(set) var pending = false
  let pause: TrustPause
  @ObservationIgnored private let servers: IssueServersModel

  init(_ server: IssueServer, shown: RefusedCertificate, reason: String? = nil, servers: IssueServersModel) {
    self.server = server
    self.reason = reason
    self.shown = shown
    self.servers = servers
    pause = TrustPause(servers.trustDelay)
    pause.start()
  }

  var isChange: Bool { server.trustedCertificate != nil }

  var canTrust: Bool { !pending && pause.isOver }

  func trust(_ seen: RefusedCertificate) async -> Bool {
    guard canTrust, seen == shown else { return false }
    pending = true
    error = nil
    let failure = await servers.trust(shown.certificate, of: server)
    pending = false
    guard let failure else { return true }
    error = failure.message
    if let offered = failure.offeredCertificate, offered != shown {
      shown = offered
      pause.start()
    }
    servers.announce(failure.message)
    return false
  }
}

/// Keeps a Trust button off for a moment after a certificate appears or changes on screen, so that a click meant for
/// what was there before can't trust it.
@MainActor @Observable
final class TrustPause {
  private(set) var isOver = true
  @ObservationIgnored private var started = 0
  @ObservationIgnored private let delay: Duration

  init(_ delay: Duration) {
    self.delay = delay
  }

  func start() {
    started += 1
    guard delay > .zero else { return }
    isOver = false
    let this = started
    Task { [weak self, delay] in
      try? await Task.sleep(for: delay)
      guard let self, started == this else { return }
      isOver = true
    }
  }
}

extension TrustedCertificate {
  var validity: String { "\(Self.day(notBeforeMs)) to \(Self.day(notAfterMs))" }

  var lastDay: String { Self.day(notAfterMs) }

  var fingerprint: String { pairs.joined(separator: " ") }

  var shortFingerprint: String { (pairs.prefix(3) + ["…"] + pairs.suffix(2)).joined(separator: " ") }

  private var pairs: [String] {
    let digits = Array(sha256.uppercased())
    return stride(from: 0, to: digits.count, by: 2).map { String(digits[$0..<min($0 + 2, digits.count)]) }
  }

  private static func day(_ ms: UInt64) -> String {
    Date(timeIntervalSince1970: Double(ms) / 1_000)
      .formatted(.dateTime.day().month(.abbreviated).year().locale(Locale(identifier: "en_GB")))
  }
}
