import Foundation

public enum AutoArchive: Int, CaseIterable, Sendable {
  case off = 0
  case oneDay = 1
  case sevenDays = 7
  case thirtyDays = 30

  public var days: UInt32? { self == .off ? nil : UInt32(rawValue) }

  var title: String {
    switch self {
    case .off: "Off"
    case .oneDay: "1 day"
    case .sevenDays: "7 days"
    case .thirtyDays: "30 days"
    }
  }

  var explanation: String {
    switch self {
    case .off: "Done tasks stay until you archive them."
    default: "Archives tasks finished more than \(title) ago. You can unarchive them later."
    }
  }
}

@MainActor
public final class AutoArchiveSchedule {
  static let interval: Duration = .seconds(24 * 60 * 60)

  private let sleep: @Sendable (Duration) async throws -> Void
  private let pass: @MainActor (UInt32) async -> Void
  private var loop: Task<Void, Never>?

  public convenience init(model: BoardModel) {
    self.init { [weak model] days in await model?.archiveDone(olderThanDays: days) }
  }

  init(
    sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
    pass: @escaping @MainActor (UInt32) async -> Void
  ) {
    self.sleep = sleep
    self.pass = pass
  }

  public func apply(_ setting: AutoArchive) {
    loop?.cancel()
    loop = setting.days.map { days in
      Task { [sleep, pass] in
        while !Task.isCancelled {
          await pass(days)
          do { try await sleep(Self.interval) } catch { return }
        }
      }
    }
  }
}
