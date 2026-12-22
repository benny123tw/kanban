import Foundation
import Observation

@MainActor @Observable
public final class UpdateStatus {
  public var availableVersion: String?
  public var canCheck = false
  public var lastCheck: UpdateCheck?
  public let check: @MainActor () -> Void

  public init(check: @escaping @MainActor () -> Void) {
    self.check = check
  }
}

extension UpdateStatus {
  var actionTitle: String { availableVersion == nil ? "Check for Updates…" : "Install…" }
}

public struct UpdateCheck: Equatable, Sendable {
  public let date: Date
  public let upToDate: Bool

  public init(date: Date, upToDate: Bool) {
    self.date = date
    self.upToDate = upToDate
  }
}
