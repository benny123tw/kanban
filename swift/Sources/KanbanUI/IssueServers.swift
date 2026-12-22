import Foundation
import KanbanBindings
import Observation
import SwiftUI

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
    case .Address(let message), .Token(let message), .Other(let message), .UntrustedCertificate(let message, _),
      .CertificateChanged(let message, _):
      message
    }
  }

  /// The certificate that macOS refused and the user can trust for the connection
  var offeredCertificate: RefusedCertificate? {
    switch self {
    case .UntrustedCertificate(_, let certificate), .CertificateChanged(_, let certificate): certificate
    case .Address, .Token, .Other: nil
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
    /// The certificate that macOS refused and the user can trust, with the token that the connection has
    var offeredCertificate: RefusedCertificate?
    /// The server showed it in place of the trusted one.
    var certificateChanged = false
  }

  /// Nil until the settings file was read, and while it can't be read.
  var servers: [IssueSystem: IssueServer]? { try? reading.value?.get() }
  /// Why the settings file can't be read
  var readError: String? { reading.value?.failure.map(Self.message) }
  private(set) var disconnecting: Set<IssueSystem> = []
  private(set) var disconnectErrors: [IssueSystem: String] = [:]
  private(set) var stopTrustingErrors: [IssueSystem: String] = [:]

  /// By the ID of the server, which is new for each connection. A result that comes after its server was disconnected or
  /// replaced therefore never shows.
  private var checks: [String: Check] = [:]
  private var checking: Set<String> = []
  /// The servers whose check on the way may have used a token that is gone since. Its answer no longer counts.
  private var outdated: Set<String> = []
  private var reading = LatestReading<Result<[IssueSystem: IssueServer], any Error>>()
  @ObservationIgnored private let connections: any IssueConnectionsProtocol
  @ObservationIgnored private let board: BoardModel
  /// Tells VoiceOver about an error that appears without the focus moving to it.
  @ObservationIgnored let announce: @MainActor (String) -> Void
  /// How long Trust stays off after a certificate appears or changes on screen
  @ObservationIgnored var trustDelay: Duration = .seconds(1)

  /// Nil when the board can't be opened, so there is no data folder.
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

  /// The unarchived tasks with an issue of `system`. Nil while the board can't be read.
  func linkedTasks(_ system: IssueSystem) -> UInt64? {
    guard board.phase == .ready else { return nil }
    return board.projection.map { $0.linkedTasks[system] ?? 0 }
  }

  /// Reads the settings file, and asks no server.
  func read() async {
    let read = reading.start()
    let connections = connections
    let servers = await board.readLedger {
      Dictionary(uniqueKeysWithValues: try connections.servers().map { ($0.system, $0) })
    }
    reading.show(servers, from: read)
  }

  func paneOpened() async {
    disconnectErrors = [:]
    stopTrustingErrors = [:]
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

  /// Asks the server, and saves nothing. The connection accepts `trusted` beside the certificates that macOS trusts.
  func connect(
    _ system: IssueSystem, address: String, token: String, trusting trusted: TrustedCertificate?
  ) async -> Result<CheckedIssueServer, IssueConnectionError> {
    let connections = connections
    return await board.readLedger {
      try connections.connect(system: system, address: address, token: token, trusted: trusted)
    }
    .mapError(Self.connectionError)
  }

  /// Asks the connected server with its token whether it shows `certificate`, then saves a new connection that trusts
  /// it. Nil once it is saved. Nothing is trusted once `server` is no longer the connection.
  func trust(_ certificate: TrustedCertificate, of server: IssueServer) async -> IssueConnectionError? {
    let connections = connections
    let checked = await board.readLedger {
      try connections.checkCertificate(system: server.system, server: server.id, certificate: certificate)
    }
    switch checked.mapError(Self.connectionError) {
    case .success(let checked): return await save(checked)
    case .failure(let error): return error
    }
  }

  /// The connection keeps its token and trusts only what macOS trusts. It is checked again at once.
  func stopTrusting(_ system: IssueSystem) async {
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
  /// The field that gets the keyboard next
  private(set) var neededField: Field?
  private var work: Work?
  private var closed = false
  /// The certificate that the server at that address showed and macOS refused
  private var offer: (address: String, certificate: RefusedCertificate)?
  /// Keeps Trust and Connect off for a moment after a certificate appears
  let pause: TrustPause
  /// The certificate that the connection trusts, which a new token for the same address keeps
  @ObservationIgnored private let kept: (address: String, certificate: TrustedCertificate)?
  @ObservationIgnored private let servers: IssueServersModel

  init(
    _ system: IssueSystem, address: String = "", trusted: TrustedCertificate? = nil, servers: IssueServersModel
  ) {
    self.system = system
    self.address = address
    self.servers = servers
    pause = TrustPause(servers.trustDelay)
    kept = trusted.map { (address, $0) }
    neededField = address.isEmpty ? .address : .token
  }

  /// Nil while `address` is not the address of a server.
  var parsedAddress: IssueServerAddress? { issueServerAddress(system: system, text: address) }

  /// The certificate that Connect trusts, shown until the address changes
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

  /// Nil when both fields have a text.
  var emptyField: Field? { Self.isBlank(address) ? .address : Self.isBlank(token) ? .token : nil }

  var canConnect: Bool { emptyField == nil && !pending && (offered == nil || pause.isOver) }

  /// Whether the server is connected. The check can't be stopped, so the save is a step of its own that a closed sheet
  /// never takes. Both happen on the main actor, so no close can come between the two.
  /// An error about neither field gives the keyboard back to `field`. `shown` is the certificate on screen when the user
  /// asked, which has to be the one on offer still.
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

  /// Forgets the token. A check on the way then ends without saving anything.
  func close() {
    closed = true
    token = ""
  }

  private static func isBlank(_ text: String) -> Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
}

/// The review of a certificate that macOS refused for a connection: one that the server showed in place of the trusted
/// one, or one after the user stopped trusting it
@MainActor @Observable
final class CertificateReviewModel: Identifiable {
  let server: IssueServer
  /// Why macOS refused it, from the last check
  let reason: String?
  /// Changes when the server shows yet another certificate during the review
  private(set) var shown: RefusedCertificate
  private(set) var error: String?
  private(set) var pending = false
  /// Keeps Trust off for a moment after a certificate appears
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

  /// The connection trusts another certificate.
  var isChange: Bool { server.trustedCertificate != nil }

  var canTrust: Bool { !pending && pause.isOver }

  /// Whether a new connection that trusts the shown certificate is saved. `seen` is the certificate on screen when the
  /// user asked, which has to be the one shown still.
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
  /// `1 Mar 2024 to 1 Mar 2029`
  var validity: String { "\(Self.day(notBeforeMs)) to \(Self.day(notAfterMs))" }

  var lastDay: String { Self.day(notAfterMs) }

  /// `3F A2 91 … 2A 9C`, as browsers show it
  var fingerprint: String { pairs.joined(separator: " ") }

  /// The first three and the last two pairs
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
