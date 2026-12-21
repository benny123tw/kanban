import Foundation
import KanbanBindings

/// The calls of `Board` about issues
protocol IssueService: Sendable {
  func readIssue(text: String) throws -> IssuePreview
  func linkIssue(taskId: String, issue: ReadIssue) throws -> String
  func unlinkIssue(taskId: String) throws -> String
  func linkSuggestedIssue(taskId: String, key: String) throws -> String
  func declineSuggestedIssue(taskId: String, key: String) throws -> String
  func setSuggestsIssues(on: Bool)
  func refreshIssues(which: IssuesToRefresh) throws -> Bool
  func stopRefreshingIssues()
}

extension Board: IssueService {}

/// Decides when the issues of tasks are read again. It sleeps only while a connected server has any, linked or named by
/// a branch.
@MainActor
final class IssueRefreshSchedule {
  static let interval: Duration = .seconds(5 * 60)
  /// macOS may wake the app this much later, together with other timers.
  static let tolerance: Duration = .seconds(30)
  /// A return sooner after the last round that got an answer starts none. Changing an issue in the browser takes
  /// longer than this, and switching between two apps does not.
  static let returnGap: Duration = .seconds(30)
  /// After a round that got no answer at all, such as right after the Mac wakes and before the network is up
  static let retryDelay: Duration = .seconds(15)

  /// Reads the issues once. True when a server did not answer at all.
  var round: (@MainActor (IssuesToRefresh) async -> Bool)?
  private let sleep: @Sendable (Duration) async throws -> Void
  private let now: @MainActor () -> ContinuousClock.Instant
  private var servers: Set<String> = []
  private var hasIssues = false
  private var running: (round: Task<Void, Never>, which: IssuesToRefresh)?
  private var timer: Task<Void, Never>?
  private var lastEnd: ContinuousClock.Instant?
  /// What the running round does not read, such as a server that came while it ran
  private var next: IssuesToRefresh?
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
  func boardChanged(
    servers: [IssueServer], linkedTasks: [IssueSystem: UInt64], candidateTasks: [IssueSystem: UInt64] = [:]
  ) {
    let withIssues = servers.filter {
      linkedTasks[$0.system, default: 0] + candidateTasks[$0.system, default: 0] > 0
    }
    let isNew = withIssues.contains { !self.servers.contains($0.id) }
    self.servers = Set(servers.map(\.id))
    hasIssues = !withIssues.isEmpty
    guard hasIssues else {
      timer?.cancel()
      timer = nil
      return
    }
    if isNew {
      if running != nil { next = .all }
      start()
    } else if timer == nil, running == nil {
      startTimer()
    }
  }

  /// The issues of done tasks wait for the five minutes, a launch, or Refresh.
  func appBecameActive() {
    if let lastEnd, now() - lastEnd < Self.returnGap { return }
    start(.openTasks)
  }

  /// Joins a round that is already running and reads those issues too, or else runs once it ends.
  func start(_ which: IssuesToRefresh = .all) {
    guard hasIssues, !stopped else { return }
    if let running {
      if running.which != .all, running.which != which { next = next.map { $0 == which ? which : .all } ?? which }
      return
    }
    timer?.cancel()
    timer = nil
    let round = Task { [weak self, round] in
      let unanswered = await round?(which) ?? false
      self?.ended(which, unanswered: unanswered)
    }
    running = (round, which)
  }

  func stop() {
    stopped = true
    timer?.cancel()
    timer = nil
  }

  private func ended(_ which: IssuesToRefresh, unanswered: Bool) {
    running = nil
    if !unanswered { lastEnd = now() }
    if let next {
      self.next = nil
      start(next)
    } else if unanswered, which != .unanswered {
      startTimer(Self.retryDelay, then: .unanswered)
    } else if hasIssues {
      startTimer()
    }
  }

  private func startTimer(_ delay: Duration = interval, then which: IssuesToRefresh = .all) {
    guard !stopped else { return }
    timer = Task { [weak self, sleep] in
      do { try await sleep(delay) } catch { return }
      self?.start(which)
    }
  }
}
