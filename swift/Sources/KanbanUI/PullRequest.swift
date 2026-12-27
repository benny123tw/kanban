import Foundation
import KanbanBindings

public struct PullRequest: Hashable, Sendable {
  /// As Kanban shows it, which a pull request on the other host can share
  let key: String
  /// What tells it from all others
  let id: String
  let system: PullHost
  let number: UInt64
  /// The task has the same number on the other host too.
  let sharesNumber: Bool
  let values: PullValues?
  let statuses: [PullStatus]
  private let sinceMs: UInt64?
  private let lastTry: IssueTry?
  private let address: String?
  let host: String?

  init(_ pull: TaskPull) {
    key = pull.key
    id = pull.id
    system = pull.system
    number = pull.number
    sharesNumber = pull.sharesNumber
    values = pull.values
    statuses = pull.statuses
    sinceMs = pull.sinceMs
    lastTry = pull.lastTry
    address = pull.url
    host = pull.host
  }

  var page: URL? { address.flatMap(LinkedIssue.webPage) }

  var shortKey: String { Self.shortKey(number, on: system, sharesNumber: sharesNumber) }

  static func shortKey(_ number: UInt64, on host: PullHost, sharesNumber: Bool) -> String {
    sharesNumber ? "\(host.name) #\(number)" : "#\(number)"
  }

  var openTitle: String { "Open \(key) in \(system.name)" }

  var isGone: Bool { problem == .notFound }

  var checksFailed: Bool { !isGone && statuses.first == .checksFailed }

  var tag: String? { tag(short: false) }

  /// For a card too narrow for `tag`. It keeps the words, so a color never says it alone.
  var shortTag: String? { tag(short: true) }

  private func tag(short: Bool) -> String? {
    if isGone { return "Not found" }
    guard let status = statuses.first, values != nil else { return nil }
    return switch status {
    case .checksFailed: (short ? "\(failedChecks.count)" : Self.count(failedChecks.count, "check")) + " failed"
    case .changesRequested: short ? "Changes" : "Changes requested"
    case .conflicts: "Conflicts"
    case .checksRunning: short ? "Running" : "Checks running"
    case .waitingForReview: short ? "Waiting" : "Waiting for review"
    case .approved: "Approved"
    case .merged: "Merged"
    case .closed: "Closed"
    }
  }

  func tagHover(now: UInt64) -> String {
    guard !isGone else { return reason ?? "" }
    var lines: [String] = []
    if let status = statuses.first, let values {
      switch status {
      case .checksFailed:
        lines.append(Self.list(values.checks.filter { $0.state == .failed }.map(\.name)) + " failed")
      case .changesRequested, .approved:
        let verdict: Verdict = status == .approved ? .approved : .changesRequested
        lines += values.reviewers.filter { $0.verdict == verdict }.map(Self.review)
      case .conflicts:
        lines.append("Conflicts with \(values.targetBranch)")
      case .checksRunning, .waitingForReview:
        lines += reviewLines.map(\.text)
      case .merged, .closed:
        lines.append(stateLine)
      }
      if let checks = checksLine, status != .checksFailed { lines.append("Checks: \(checks)") }
      if let checksNote { lines.append(checksNote) }
    }
    if let sinceMs { lines.append("First seen \(RelativeTime.ago(sinceMs, now: now)).") }
    return lines.joined(separator: "\n")
  }

  var stateWord: String {
    guard let values else { return "Not read yet" }
    return switch values.state {
    case .open: values.draft ? "Draft" : "Open"
    case .merged: "Merged"
    case .closed: "Closed"
    }
  }

  var stateLine: String {
    guard let values else { return "" }
    let fork = values.fromFork ? "from a fork " : ""
    return "\(fork)into \(values.targetBranch)"
  }

  var checksLine: String? {
    guard let checks = values?.checks, !checks.isEmpty else { return nil }
    let count = { (state: CheckState) in checks.count { $0.state == state } }
    let (failed, running, skipped) = (count(.failed), count(.running), count(.skipped))
    if failed > 0 { return "\(failed) of \(checks.count) failed" }
    if running > 0 { return "\(running) of \(checks.count) running" }
    if skipped > 0 { return "\(checks.count - skipped) passed, \(skipped) skipped" }
    return checks.count == 1 ? "Passed" : "All \(checks.count) passed"
  }

  /// GitHub doesn't let a fine-grained token read check runs, and the checks are then only the statuses.
  var checksNote: String? {
    guard values?.checksUnreadable == true else { return nil }
    return "This token can’t read check runs. Use a classic token with the repo scope."
  }

  var failedChecks: [PullCheck] { values?.checks.filter { $0.state == .failed } ?? [] }

  var reviewLines: [(text: String, waiting: Bool)] {
    guard let reviewers = values?.reviewers else { return [] }
    let order: [Verdict] = [.changesRequested, .approved, .waiting]
    return order.flatMap { verdict in
      reviewers.filter { $0.verdict == verdict }.map { (Self.review($0), verdict == .waiting) }
    }
  }

  var conflicts: String? {
    guard let values, statuses.contains(.conflicts) else { return nil }
    return "Conflicts with \(values.targetBranch)"
  }

  var checkedMs: UInt64? { isGone ? lastTry?.tsMs : values?.readMs }

  var staleReason: String? { isGone ? nil : reason }

  var reason: String? {
    guard let host, let problem else { return nil }
    return switch problem {
    case .noAnswer: "\(host) didn’t answer."
    case .unavailable: "\(host) can’t answer right now. It may be restarting or busy."
    case .untrustedCertificate: "Your Mac doesn’t trust the certificate of \(host), so Kanban sent it nothing."
    case .certificateChanged: "The certificate of \(host) changed, so Kanban sent it nothing."
    case .tokenRefused: "\(system.name) refused the token."
    case .noPermission: "\(system.noPermission.problem). \(system.noPermission.remedy)."
    case .notFound: "Deleted, or your token can’t see it."
    case .pullRequest, .unexpectedAnswer:
      switch system {
      case .gitea: "\(host) didn’t answer like a Gitea server. It may ask for a sign-in first."
      case .github: "\(host) gave an answer that Kanban doesn’t know."
      }
    case .noToken: "Kanban couldn’t read the token for \(host) from the macOS keychain."
    }
  }

  var note: String? {
    guard let text = notConnected ?? reason else { return nil }
    let areOld = values != nil && !isGone && (host == nil || !needsSettings)
    return areOld ? "\(text) These are the last known values." : text
  }

  var needsSettings: Bool {
    guard host != nil else { return true }
    return switch problem {
    case .tokenRefused, .noPermission, .noToken, .untrustedCertificate, .certificateChanged: true
    default: false
    }
  }

  var notConnected: String? { host == nil ? "Kanban isn’t connected to \(system.name)." : nil }

  /// A reason of the server or the token, the same for each pull request that it kept from being read
  var sharedReason: String? { notConnected ?? staleReason }

  /// What a section says when one above it gives the same reason in full
  func repeatedNote(now: UInt64) -> String { age(now: now, RelativeTime.spoken) }

  /// For each one, whether one before it has the same `sharedReason`
  static func repeatsReason(_ pulls: [PullRequest]) -> [Bool] {
    pulls.indices.map { index in
      pulls[index].sharedReason.map { reason in pulls[..<index].contains { $0.sharedReason == reason } } ?? false
    }
  }

  func hover(now: UInt64) -> String {
    var lines = values.map { [$0.title] } ?? []
    if let notConnected {
      lines.append("\(age(now: now, RelativeTime.ago)) \(notConnected)")
    } else if values == nil, reason == nil {
      lines.append("Not read yet.")
    }
    return lines.isEmpty ? key : lines.joined(separator: "\n")
  }

  func staleHover(now: UInt64) -> String? {
    staleReason.map { "\(age(now: now, RelativeTime.ago)) \($0)" }
  }

  func spoken(now: UInt64, others: Int = 0) -> [String] {
    let more = others > 0 ? ["and \(Self.count(others, "more pull request"))"] : []
    return ["pull request \(shortKey)"] + [tag].compactMap(\.self) + more
      + [staleReason.map { "\(age(now: now, RelativeTime.spoken)) \($0)" }].compactMap(\.self)
  }

  /// The texts above read `now` only through these steps.
  func ageSteps(now: UInt64) -> [RelativeTime.Step?] {
    [values.map { RelativeTime.step($0.readMs, now: now) }, sinceMs.map { RelativeTime.step($0, now: now) }]
  }

  private func age(now: UInt64, _ text: (UInt64, UInt64) -> String) -> String {
    values.map { "Last read \(text($0.readMs, now))." } ?? "Not read yet."
  }

  private var problem: IssueProblem? { host == nil ? nil : lastTry?.problem }

  private static func review(_ reviewer: PullReviewer) -> String {
    switch reviewer.verdict {
    case .approved: "\(reviewer.name) approved"
    case .changesRequested: "\(reviewer.name) asked for changes"
    case .waiting: "\(reviewer.name) hasn’t reviewed"
    }
  }

  private static func count(_ count: Int, _ noun: String) -> String {
    "\(count) \(noun)\(count == 1 ? "" : "s")"
  }

  private static func list(_ names: [String]) -> String {
    ListFormatter.localizedString(byJoining: names)
  }
}
