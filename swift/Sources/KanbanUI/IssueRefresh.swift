import Foundation
import KanbanBindings

/// The calls of `Board` that wait for a server or the keychain
protocol IssueService: Sendable {
  func readIssue(text: String) throws -> IssuePreview
  func linkIssue(taskId: String, issue: ReadIssue) throws -> String
  func unlinkIssue(taskId: String) throws -> String
  func refreshIssues(taskId: String?) throws
  func stopRefreshingIssues()
}

extension Board: IssueService {}

/// Decides when the linked issues are read again. It sleeps only while a connected server has linked tasks.
@MainActor
final class IssueRefreshSchedule {
  static let interval: Duration = .seconds(5 * 60)
  /// macOS may wake the app this much later, together with other timers.
  static let tolerance: Duration = .seconds(30)
  /// A return sooner after the last round starts none. Changing an issue in the browser takes longer than this, and
  /// switching between two apps does not.
  static let returnGap: Duration = .seconds(30)

  /// Reads every linked issue once.
  var round: (@MainActor () async -> Void)?
  private let sleep: @Sendable (Duration) async throws -> Void
  private let now: @MainActor () -> ContinuousClock.Instant
  private var servers: Set<String> = []
  private var hasLinkedIssues = false
  private var running: Task<Void, Never>?
  private var timer: Task<Void, Never>?
  private var lastEnd: ContinuousClock.Instant?
  /// A server came while a round was running, which may not ask it.
  private var needsAnotherRound = false
  private var stopped = false

  /// The default sleep leaves out the time the Mac sleeps, because right after it wakes no server can be reached yet.
  init(
    sleep: @escaping @Sendable (Duration) async throws -> Void = {
      try await Task.sleep(for: $0, tolerance: IssueRefreshSchedule.tolerance, clock: .suspending)
    },
    now: @escaping @MainActor () -> ContinuousClock.Instant = { .now }
  ) {
    self.sleep = sleep
    self.now = now
  }

  deinit { timer?.cancel() }

  /// Reads at once when a server is new, which at launch each one is.
  func boardChanged(servers: [IssueServer], linkedTasks: [IssueSystem: UInt64]) {
    let connected = Set(servers.map(\.id))
    let isNew = servers.contains { !self.servers.contains($0.id) && linkedTasks[$0.system, default: 0] > 0 }
    self.servers = connected
    hasLinkedIssues = servers.contains { linkedTasks[$0.system, default: 0] > 0 }
    guard hasLinkedIssues else {
      timer?.cancel()
      timer = nil
      return
    }
    if isNew {
      needsAnotherRound = running != nil
      start()
    } else if timer == nil, running == nil {
      startTimer()
    }
  }

  func appBecameActive() {
    if let lastEnd, now() - lastEnd < Self.returnGap { return }
    start()
  }

  /// Joins a round that is already running.
  func start() {
    guard hasLinkedIssues, !stopped, running == nil else { return }
    timer?.cancel()
    timer = nil
    running = Task { [weak self, round] in
      await round?()
      self?.ended()
    }
  }

  func stop() {
    stopped = true
    timer?.cancel()
    timer = nil
  }

  private func ended() {
    running = nil
    lastEnd = now()
    if needsAnotherRound {
      needsAnotherRound = false
      start()
    } else if hasLinkedIssues {
      startTimer()
    }
  }

  private func startTimer() {
    guard !stopped else { return }
    timer = Task { [weak self, sleep] in
      do { try await sleep(Self.interval) } catch { return }
      self?.start()
    }
  }
}
