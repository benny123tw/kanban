import Foundation
import KanbanBindings

/// The issue of a task, as the card, the detail, and the palette show it.
public struct LinkedIssue: Hashable, Sendable {
  let system: IssueSystem
  let key: String
  /// The server's last answer, which stays while later tries fail. Nil before the first one.
  let values: IssueValues?
  private let lastTry: IssueTry?
  private let address: String?
  /// The connected server. Nil without one, when nothing reads the issue.
  let host: String?

  init(_ issue: TaskIssue) {
    system = issue.system
    key = issue.key
    values = issue.values
    lastTry = issue.lastTry
    address = issue.url
    host = issue.host
  }

  /// Nil unless the address is http or https, so nothing else is ever opened.
  var page: URL? { address.flatMap(Self.webPage) }

  static func webPage(_ address: String) -> URL? {
    guard let page = URL(string: address), ["http", "https"].contains(page.scheme?.lowercased()),
      page.host()?.isEmpty == false
    else { return nil }
    return page
  }

  var openTitle: String { "Open \(key) in \(system.name)" }

  var isGone: Bool { problem == .notFound }

  /// The server's own word, or that the issue is gone
  var status: String? { isGone ? "Not found" : values?.status }

  /// When the shown status was read. For an issue that is gone, that was the last try.
  var checkedMs: UInt64? { isGone ? lastTry?.tsMs : values?.readMs }

  /// Why the values could not be refreshed. Nil after a good try, for an issue that is gone, and without a server.
  var staleReason: String? { isGone ? nil : reason }

  /// Why the last try gave no values
  var reason: String? {
    guard let host, let problem else { return nil }
    return switch problem {
    case .noAnswer: "\(host) didn’t answer."
    case .unavailable: "\(host) can’t answer right now. It may be restarting or busy."
    case .untrustedCertificate: "Your Mac doesn’t trust the certificate of \(host), so Kanban sent it nothing."
    case .certificateChanged: "The certificate of \(host) changed, so Kanban sent it nothing."
    case .tokenRefused: "\(system.name) refused the token."
    case .noPermission: "\(system.name) accepted the token, but it can’t read this issue."
    case .notFound: "Deleted, or your token can’t see it."
    case .pullRequest: "\(key) is a pull request, not an issue."
    case .unexpectedAnswer: "\(host) didn’t answer like a \(system.name) server. It may ask for a sign-in first."
    case .noToken: "Kanban couldn’t read the token for \(host) from the macOS keychain."
    }
  }

  /// What the detail says below the values. They stay there, so it says so when a later try can bring newer ones.
  var note: String? {
    guard let text = notConnected ?? reason else { return nil }
    let areOld = values != nil && !isGone && (host == nil || !needsSettings)
    return areOld ? "\(text) These are the last known values." : text
  }

  /// Whether Settings › Issues can end the problem
  var needsSettings: Bool {
    guard host != nil else { return true }
    return switch problem {
    case .tokenRefused, .noPermission, .noToken, .untrustedCertificate, .certificateChanged: true
    default: false
    }
  }

  var notConnected: String? { host == nil ? "Kanban isn’t connected to \(system.name)." : nil }

  /// What the key says under the pointer: the title and the assignee, which don't fit on a card.
  func hover(now: UInt64) -> String {
    var lines = values.map { [$0.title, $0.assignee ?? "No assignee"] } ?? []
    if let notConnected {
      lines.append("\(age(now: now, RelativeTime.ago)) \(notConnected)")
    } else if values == nil, reason == nil {
      lines.append("Not read yet.")
    }
    return lines.isEmpty ? key : lines.joined(separator: "\n")
  }

  /// What the triangle says under the pointer: how old the values are, and why.
  func staleHover(now: UInt64) -> String? {
    staleReason.map { "\(age(now: now, RelativeTime.ago)) \($0)" }
  }

  func spoken(now: UInt64) -> [String] {
    ["\(system.name) issue \(key)"] + [status].compactMap(\.self)
      + [staleReason.map { "\(age(now: now, RelativeTime.spoken)) \($0)" }].compactMap(\.self)
  }

  private func age(now: UInt64, _ text: (UInt64, UInt64) -> String) -> String {
    values.map { "Last read \(text($0.readMs, now))." } ?? "Not read yet."
  }

  private var problem: IssueProblem? { host == nil ? nil : lastTry?.problem }
}
