import Foundation
import Observation

@MainActor @Observable
public final class UpdateStatus {
  public var availableVersion: String?
  public var canCheck = false
  public var lastChecked: Date?
  public let check: @MainActor () -> Void

  public init(check: @escaping @MainActor () -> Void) {
    self.check = check
  }
}
