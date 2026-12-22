import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

func issueServer(_ system: IssueSystem, id: String? = nil) -> IssueServer {
  let address = system == .jira ? "https://jira.acme.test" : "https://git.acme.test"
  guard let parsed = issueServerAddress(system: system, text: address) else { fatalError("no address: \(address)") }
  return IssueServer(id: id ?? system.name, system: system, address: parsed, trustedCertificate: nil)
}

/// An issue as the core reports it, with the address that it builds. A key with a `#` is Gitea's.
func taskIssue(
  _ key: String, title: String = "Login redirect drops the query string", status: String? = "In Progress",
  assignee: String? = "Dana Reyes", readMs: UInt64 = 0, tried: UInt64? = nil, problem: IssueProblem? = nil,
  connected: Bool = true
) -> TaskIssue {
  let system: IssueSystem = key.contains("#") ? .gitea : .jira
  let server = issueServer(system)
  let path = system == .jira ? "browse/\(key)" : key.replacingOccurrences(of: "#", with: "/issues/")
  return TaskIssue(
    system: system, key: key,
    values: status.map { IssueValues(title: title, status: $0, assignee: assignee, readMs: readMs) },
    lastTry: status == nil && problem == nil ? nil : IssueTry(tsMs: tried ?? readMs, problem: problem),
    url: "\(server.address.url)/\(path)", host: connected ? server.address.host : nil)
}

func issueSuggestion(
  _ key: String, branch: String, title: String = "Move buttons to the new tokens", status: String = "Open",
  assignee: String? = nil
) -> IssueSuggestion {
  let values = IssueValues(title: title, status: status, assignee: assignee, readMs: 0)
  return IssueSuggestion(system: key.contains("#") ? .gitea : .jira, key: key, values: values, branch: branch)
}

/// Stands in for the servers and the keychain.
final class FakeIssueService: IssueService, @unchecked Sendable {
  private final class Read: ReadIssue, @unchecked Sendable {
    let issue: TaskIssue

    init(_ issue: TaskIssue) {
      self.issue = issue
      super.init(noHandle: .init())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("this stands in for a handle") }
  }

  enum Call: Equatable {
    case read(String)
    case link(task: String, issue: String)
    case unlink(String)
    case linkSuggested(task: String, key: String)
    case decline(task: String, key: String)
    case suggest(Bool)
    case refresh(IssuesToRefresh)
    case stop
  }

  private let lock = NSLock()
  private var allCalls: [Call] = []
  private var answered = 0
  /// By the typed text. Another text gives an error as the core does for one that names no issue.
  nonisolated(unsafe) var issues: [String: Result<TaskIssue, IssueReadError>] = [:]
  nonisolated(unsafe) var writeError: BoardError?
  nonisolated(unsafe) var refreshError: BoardError?
  /// What a refresh returns: whether a server did not answer at all
  nonisolated(unsafe) var unanswered = false
  /// Changes the board that the model reads, as a write to the logs does.
  nonisolated(unsafe) var onLink: @Sendable (String, TaskIssue?) -> Void = { _, _ in }
  /// The key when the task got the suggested issue, and nil when it was not this one
  nonisolated(unsafe) var onAnswer: @Sendable (String, String?) -> Void = { _, _ in }
  nonisolated(unsafe) var onRefresh: @Sendable (IssuesToRefresh) -> Void = { _ in }
  /// Each holds its call before the answer.
  nonisolated(unsafe) var reads: Hold?
  nonisolated(unsafe) var refreshes: Hold?
  nonisolated(unsafe) var stops: Hold?

  var calls: [Call] { lock.withLock { allCalls } }
  /// The refreshes of more than one task's issue
  var rounds: Int {
    calls.count {
      guard case .refresh(let which) = $0 else { return false }
      if case .task = which { return false }
      return true
    }
  }
  /// How many calls of `readIssue` have an answer
  var readAnswers: Int { lock.withLock { answered } }

  private func note(_ call: Call) { lock.withLock { allCalls.append(call) } }

  func readIssue(text: String) throws -> IssuePreview {
    note(.read(text))
    reads?.wait()
    defer { lock.withLock { answered += 1 } }
    let issue = try (issues[text] ?? .failure(.Typed(message: "“\(text)” names no issue."))).get()
    guard let values = issue.values else { fatalError("an issue that was read has values") }
    return IssuePreview(system: issue.system, key: issue.key, values: values, read: Read(issue))
  }

  func linkIssue(taskId: String, issue: ReadIssue) throws -> String {
    guard let issue = (issue as? Read)?.issue else { fatalError("not from this stand-in") }
    note(.link(task: taskId, issue: issue.key))
    if let writeError { throw writeError }
    onLink(taskId, issue)
    return taskId
  }

  func unlinkIssue(taskId: String) throws -> String {
    note(.unlink(taskId))
    if let writeError { throw writeError }
    onLink(taskId, nil)
    return taskId
  }

  func linkSuggestedIssue(taskId: String, key: String) throws -> String {
    note(.linkSuggested(task: taskId, key: key))
    if let writeError { throw writeError }
    onAnswer(taskId, key)
    return taskId
  }

  func declineSuggestedIssue(taskId: String, key: String) throws -> String {
    note(.decline(task: taskId, key: key))
    if let writeError { throw writeError }
    onAnswer(taskId, nil)
    return taskId
  }

  func setSuggestsIssues(on: Bool) { note(.suggest(on)) }

  func refreshIssues(which: IssuesToRefresh) throws -> Bool {
    note(.refresh(which))
    refreshes?.wait()
    if let refreshError { throw refreshError }
    onRefresh(which)
    return unanswered
  }

  func stopRefreshingIssues() {
    note(.stop)
    stops?.wait()
  }
}

/// Counts calls from any thread
final class CallCount: @unchecked Sendable {
  private let lock = NSLock()
  private var value = 0

  var count: Int { lock.withLock { value } }

  func add() { lock.withLock { value += 1 } }
}

/// A time to wait, which passes only when a test says so
final class RoundTimer: @unchecked Sendable {
  private let lock = NSLock()
  private var sleepers: [Int: CheckedContinuation<Void, any Error>] = [:]
  private var asked: [Duration] = []
  private var cancelled = 0

  /// The sleeps that are on
  var sleeping: Int { lock.withLock { sleepers.count } }
  var durations: [Duration] { lock.withLock { asked } }
  /// How many sleeps were cut short
  var cancellations: Int { lock.withLock { cancelled } }

  @Sendable func sleep(_ duration: Duration) async throws {
    let id = lock.withLock {
      asked.append(duration)
      return asked.count
    }
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { sleeper in
        lock.withLock { sleepers[id] = sleeper }
        // The handler may have run before there was anything to end.
        if Task.isCancelled { cancel(id) }
      }
    } onCancel: {
      cancel(id)
    }
  }

  func pass() {
    let all = lock.withLock {
      defer { sleepers = [:] }
      return sleepers.values
    }
    all.forEach { $0.resume() }
  }

  private func cancel(_ id: Int) {
    let sleeper = lock.withLock {
      let sleeper = sleepers.removeValue(forKey: id)
      if sleeper != nil { cancelled += 1 }
      return sleeper
    }
    sleeper?.resume(throwing: CancellationError())
  }
}

/// A pull-mode board whose tasks a test sets, with the issues, the browser, and the clock replaced.
@MainActor
final class IssueBoard {
  private final class Time { var now = ContinuousClock.now }

  let service = FakeIssueService()
  let board: PaletteWindowTests.Snapshots
  let timer = RoundTimer()
  let copied = CopiedText()
  let directory: TemporaryDirectory
  let model: BoardModel
  /// The pages the browser was asked to show
  var opened: [String] { browser.pages }
  /// What VoiceOver was told
  var announced: [String] { voice.texts }
  private let browser: Browser
  private let voice: Voice
  private let time: Time

  private final class Browser { var pages: [String] = [] }
  private final class Voice { var texts: [String] = [] }

  init(_ tasks: [TaskView], servers: [IssueSystem] = [.jira, .gitea], now: UInt64 = 1_000_000_000) throws {
    directory = try TemporaryDirectory()
    let board = PaletteWindowTests.Snapshots(
      snapshot(now: now, tasks: tasks, issueServers: servers.map { issueServer($0) }))
    let (browser, voice, time) = (Browser(), Voice(), Time())
    (self.board, self.browser, self.voice, self.time) = (board, browser, voice, time)
    model = BoardModel(
      dataDirectory: directory.url.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.snapshot },
      readDetail: taskReads { _, taskID in
        let read = board.snapshot
        guard let task = read.tasks.first(where: { $0.id == taskID }) else {
          throw BoardError.NotFound(message: taskID)
        }
        return detail(task, now: read.nowMs)
      }, copyText: copied.copy, openInBrowser: { browser.pages.append($0.absoluteString) },
      announce: { voice.texts.append($0) }, issueService: service,
      issueRefresh: IssueRefreshSchedule(sleep: timer.sleep, now: { time.now }),
      clock: { Date(timeIntervalSince1970: TimeInterval(now) / 1_000) }, defaults: MemoryDefaults())
    service.onLink = { taskID, issue in board.link(taskID, issue) }
    service.onAnswer = { taskID, key in board.link(taskID, key.map { taskIssue($0) }) }
  }

  func pass(_ duration: Duration) { time.now += duration }
}

extension PaletteWindowTests.Snapshots {
  func link(_ taskID: String, _ issue: TaskIssue?) {
    var changed = snapshot
    guard let index = changed.tasks.firstIndex(where: { $0.id == taskID }) else { return }
    changed.tasks[index].issue = issue
    changed.tasks[index].suggestion = nil
    changed.linkedTasks = Dictionary(
      changed.tasks.compactMap { $0.issue.map { ($0.system, 1) } }, uniquingKeysWith: +)
    changed.candidateTasks = Dictionary(
      changed.tasks.compactMap { $0.suggestion.map { ($0.system, 1) } }, uniquingKeysWith: +)
    snapshot = changed
  }
}
