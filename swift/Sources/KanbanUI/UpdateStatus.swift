import Foundation
import Observation

@MainActor @Observable
public final class UpdateStatus {
  public var availableVersion: String?
  public var canCheck = false
  /// The last check that reached the update feed. Checks that fail leave it as it was.
  public var lastCheck: UpdateCheck?
  public let check: @MainActor () -> Void

  public init(check: @escaping @MainActor () -> Void) {
    self.check = check
  }
}

extension UpdateStatus {
  /// The update card's button, which Settings search also lists.
  var actionTitle: String { availableVersion == nil ? "Check for Updates…" : "Install…" }
}

public struct UpdateCheck: Equatable, Sendable {
  public let date: Date
  /// The feed had nothing newer than this app.
  public let upToDate: Bool

  public init(date: Date, upToDate: Bool) {
    self.date = date
    self.upToDate = upToDate
  }
}
