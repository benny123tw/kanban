import Foundation
import KanbanBindings

protocol IssueService: Sendable {
  func readIssue(text: String) throws -> IssuePreview
  func linkIssue(taskId: String, issue: ReadIssue) throws -> String
  func unlinkIssue(taskId: String) throws -> String
  func linkSuggestedIssue(taskId: String, key: String) throws -> String
  func declineSuggestedIssue(taskId: String, key: String) throws -> String
  func setSuggestsIssues(on: Bool)
  func refreshIssues(which: IssuesToRefresh) throws -> Bool
  /// Returns the pull request as Kanban shows it.
  func addPull(taskId: String, address: String) throws -> String
  func declinePull(taskId: String, key: String) throws -> String
  func refreshPulls(which: PullsToRefresh) throws -> Bool
  func stopRefreshingIssues()
}

extension Board: IssueService {}

extension IssuesToRefresh {
  /// A round reads the pull requests after the issues. Refresh Issue reads none.
  var pulls: PullsToRefresh? {
    switch self {
    case .all, .openTasks: .all
    case .unanswered: .unanswered
    case .task: nil
    }
  }
}

@MainActor
final class IssueRefreshSchedule {
  static let interval: Duration = .seconds(5 * 60)
  static let tolerance: Duration = .seconds(30)
  /// Changing an issue in the browser takes longer than this, and switching between two apps does not.
  static let returnGap: Duration = .seconds(30)
  /// Right after the Mac wakes, the network may not be up yet.
  static let retryDelay: Duration = .seconds(15)

  /// True when a server did not answer at all.
  var round: (@MainActor (IssuesToRefresh) async -> Bool)?
  private let sleep: @Sendable (Duration) async throws -> Void
  private let now: @MainActor () -> ContinuousClock.Instant
  private var servers: Set<String> = []
  private var readsPulls = false
  private var hasIssues = false
  private var running: (round: Task<Void, Never>, which: IssuesToRefresh)?
  private var timer: Task<Void, Never>?
  private var lastEnd: ContinuousClock.Instant?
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

  func boardChanged(
    servers: [IssueServer], linkedTasks: [IssueSystem: UInt64], candidateTasks: [IssueSystem: UInt64] = [:],
    readsPulls: Bool = false
  ) {
    let withIssues = servers.filter {
      linkedTasks[$0.system, default: 0] + candidateTasks[$0.system, default: 0] > 0
        || ($0.system == .gitea && readsPulls)
    }
    // Also when a Gitea server finds pull requests to read the first time, such as after the setting is turned on.
    let startsReadingPulls = readsPulls && !self.readsPulls && servers.contains { $0.system == .gitea }
    let isNew = startsReadingPulls || withIssues.contains { !self.servers.contains($0.id) }
    self.servers = Set(servers.map(\.id))
    self.readsPulls = readsPulls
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

  func appBecameActive() {
    if let lastEnd, now() - lastEnd < Self.returnGap { return }
    start(.openTasks)
  }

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
