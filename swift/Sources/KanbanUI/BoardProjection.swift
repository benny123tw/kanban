import Foundation
import KanbanBindings

public enum StatusKind: Hashable, Sendable {
  case needsYou, blocked, working, waiting, done

  public var name: String {
    switch self {
    case .needsYou: "Needs you"
    case .blocked: "Blocked"
    case .working: "Working"
    case .waiting: "Waiting for next"
    case .done: "Done"
    }
  }
}

public enum BoardColumn: CaseIterable, Hashable, Identifiable, Sendable {
  case needsYou, blocked, working, waiting, done

  public var id: Self { self }
  public var title: String { status.name }

  public var status: StatusKind {
    switch self {
    case .needsYou: .needsYou
    case .blocked: .blocked
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    }
  }

  init(rollup: TaskRollup) {
    switch rollup {
    case .needsYou: self = .needsYou
    case .blocked: self = .blocked
    case .working: self = .working
    case .stale, .idle, .open: self = .waiting
    case .done: self = .done
    }
  }
}

enum CursorMove {
  case down, up, left, right, first, last
}

public struct AgentBadge: Hashable, Sendable {
  public let name: String
  public let initial: String
  public let mark: HookAgent?

  public init(agent: String) {
    switch agent.lowercased() {
    case "claude":
      name = "Claude"
      initial = "C"
      mark = .claude
    case "codex":
      name = "Codex"
      initial = "X"
      mark = .codex
    default:
      let first = agent.first.map { String($0).uppercased() } ?? "?"
      name = first + agent.dropFirst()
      initial = first
      mark = nil
    }
  }
}

public struct TaskCard: Identifiable, Hashable, Sendable {
  public let id: String
  public let title: String
  public let column: BoardColumn
  public let label: String?
  public let blockedReason: String?
  public let agents: [AgentBadge]
  public let sessionCount: Int
  public let branch: String?
  public let repositoryID: String?
  public internal(set) var updatedMs: UInt64
  public let note: String?
  public let resumeCommand: String?
  public let finishedMs: UInt64?
  public let pinned: Bool
  public let snoozedUntilMs: UInt64?
  public let issue: LinkedIssue?
  let suggestion: IssueSuggestion?
  let pull: PullRequest?
  let otherPulls: Int
  /// Newest first, so this is the most recent
  let warning: TaskWarning?
  let otherWarnings: Int

  init(task: TaskView) {
    id = task.id
    title = task.title
    column = BoardColumn(rollup: task.rollup)
    label =
      switch (task.rollup, task.archivedMs) {
      case (_, .some): "Archived"
      case (.idle, _): "Idle"
      case (.stale, _): "Stale"
      case (.open, _): "Open"
      default: nil
      }
    blockedReason = column == .blocked ? task.blockedReason : nil
    agents = Self.agents(task.sessions)
    sessionCount = task.sessions.count
    branch =
      task.sessions.newestFirst.lazy.compactMap(\.branch).first { !$0.isEmpty }
      ?? task.bindings.max { $0.boundMs < $1.boundMs }?.branch
    repositoryID = task.sessions.newestFirst.lazy.compactMap(\.repoId).first
    updatedMs = task.updatedMs
    note = Self.note(task)
    resumeCommand = task.resumeCommand
    finishedMs = task.rollup == .done ? task.doneMs ?? task.updatedMs : nil
    pinned = task.pinned
    snoozedUntilMs = task.snoozedUntilMs
    issue = task.issue.map(LinkedIssue.init)
    suggestion = task.suggestion
    pull = task.pulls.first.map(PullRequest.init)
    otherPulls = max(task.pulls.count - 1, 0)
    warning = task.warnings.first
    otherWarnings = max(task.warnings.count - 1, 0)
  }

  /// Core already falls back from a next step to the newest note, so the source decides the prefix.
  private static func note(_ task: TaskView) -> String? {
    let intent = task.intent.map(\.text).flatMap(nonEmpty).flatMap { $0 == nonEmpty(task.title) ? nil : $0 }
    guard task.rollup != .done else { return intent }
    if let next = nextStep(task) { return next }
    return task.nextStep.map(\.text).flatMap(nonEmpty).map { "Note: \($0)" } ?? intent
  }

  static func nextStep(_ task: TaskView) -> String? {
    guard task.rollup != .done, let next = task.nextStep, next.source != .latestNote else { return nil }
    return nonEmpty(next.text).map { "Next: \($0)" }
  }

  private static func nonEmpty(_ text: String) -> String? {
    let trimmed = text.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(.init(charactersIn: "\u{200B}\u{FEFF}")))
    return trimmed.isEmpty ? nil : trimmed
  }

  public var sessionsText: String {
    switch sessionCount {
    case 0: "No sessions"
    case 1: "1 session"
    default: "\(sessionCount) sessions"
    }
  }

  public func accessibilityLabel(
    now: UInt64, speakingFinish: Bool = false, speakingIssue: Bool = false, times: SnoozeTimes = SnoozeTimes()
  ) -> String {
    var parts = [id, title, label ?? column.title]
    parts += spokenMarks(pinned: pinned, snoozedUntilMs: snoozedUntilMs, now: now, times: times)
    if let blockedReason { parts.append(blockedReason) }
    if speakingIssue {
      parts += spokenWarning()
      parts += issue?.spoken(now: now) ?? []
      if let suggestion { parts.append("suggested \(suggestion.system.name) issue \(suggestion.key)") }
      parts += pull?.spoken(now: now, others: otherPulls) ?? []
    }
    if !agents.isEmpty {
      parts.append(ListFormatter.localizedString(byJoining: agents.map(\.name)))
    }
    parts.append(sessionsText)
    if speakingFinish, let finishedMs {
      parts.append("finished \(RelativeTime.spoken(finishedMs, now: now))")
    } else {
      parts.append("updated \(RelativeTime.spoken(updatedMs, now: now))")
    }
    return parts.joined(separator: ", ")
  }

  static func agents(_ sessions: [SessionView]) -> [AgentBadge] {
    var seen = Set<AgentBadge>()
    return sessions.map { AgentBadge(agent: $0.agent) }.filter { seen.insert($0).inserted }
  }
}

func spokenMarks(pinned: Bool, snoozedUntilMs: UInt64?, now: UInt64, times: SnoozeTimes) -> [String] {
  (pinned ? ["pinned"] : []) + (snoozedUntilMs.map { ["snoozed until \(times.until($0, now: now))"] } ?? [])
}

public struct TaskGroup: Identifiable, Hashable, Sendable {
  public let title: String
  public let cards: [TaskCard]
  public var id: String { title }
}

public struct AttentionItem: Identifiable, Hashable, Sendable {
  public let id: String
  public let title: String
  public let status: StatusKind
  public let text: String
  public let agent: AgentBadge?
  public let resumeCommand: String?
  public internal(set) var updatedMs: UInt64
  public let pinned: Bool
  public let snoozedUntilMs: UInt64?
  public let tag: String?

  init(task: TaskView, status: StatusKind, text: String, agent: String?, tag: String?) {
    id = task.id
    title = task.title
    self.status = status
    self.text = text
    self.agent = agent.map(AgentBadge.init)
    resumeCommand = task.resumeCommand
    updatedMs = task.updatedMs
    pinned = task.pinned
    snoozedUntilMs = task.snoozedUntilMs
    self.tag = tag
  }

  func accessibilityLabel(now: UInt64, times: SnoozeTimes, tagged: Bool = false) -> String {
    ([id, title, status.name]
      + spokenMarks(pinned: pinned, snoozedUntilMs: snoozedUntilMs, now: now, times: times)
      + (text.isEmpty ? [] : [text]) + (tagged ? [tag].compactMap { $0 } : [])
      + ["updated \(RelativeTime.spoken(updatedMs, now: now))"])
      .joined(separator: ", ")
  }
}

public struct HalfDoneItem: Identifiable, Hashable, Sendable {
  public let id: String
  public let title: String
  public let label: String
  public let next: String?
  public let updatedMs: UInt64
  public let pinned: Bool
}

public struct UnassignedItem: Identifiable, Hashable, Sendable {
  public let id: String
  public let title: String
  public let agent: AgentBadge
  public let state: String
  public let ended: Bool
  public let lastEventMs: UInt64

  func detail(now: UInt64) -> String {
    "\(agent.name) · \(state) · \(RelativeTime.short(lastEventMs, now: now))"
  }
}

enum SessionPlace: Hashable, Sendable {
  case unassigned, dismissed
  case task(String)
}

/// Without the snoozed tasks.
public struct BoardCounts: Hashable, Sendable {
  public var needsYou = 0
  public var blocked = 0
  public var working = 0

  public var attention: Int { needsYou + blocked }
}

public struct BoardProjection: Sendable {
  public static let doneLimit = 10
  public static let popoverAttentionLimit = 5
  public static let halfDoneLimit = 3
  public static let popoverWorkingLimit = 5

  public let nowMs: UInt64
  public let doneOverflow: Int
  public let attention: [AttentionItem]
  public let snoozed: [AttentionItem]
  public let halfDone: [HalfDoneItem]
  public let unassigned: [UnassignedItem]
  public let dismissed: [UnassignedItem]
  public let counts: BoardCounts
  public let openTaskCount: Int
  public let taskCount: Int
  public let skippedLines: UInt64
  public let catchUp: [CatchUpRowGroup]
  public let catchUpUnavailable: Bool
  public let index: ProjectIndex
  let linkedTasks: [IssueSystem: UInt64]
  let issueServers: [IssueServer]
  let pullProblems: [PullHost: IssueProblem]
  /// Cards for all of them are built only when asked for, so a long Done list slows neither a live publish nor a
  /// palette keystroke.
  let doneTasks: [TaskView]
  let archivedTasks: [TaskView]
  private let tasksByID: [[UInt8]: TaskView]
  private let columns: [BoardColumn: [TaskCard]]
  private let unassignedSessions: [SessionView]
  private let dismissedSessions: [SessionView]

  public init(snapshot: BoardSnapshot) {
    nowMs = snapshot.nowMs
    taskCount = snapshot.tasks.count
    archivedTasks = snapshot.archivedTasks
    skippedLines = snapshot.badEventLines + snapshot.badTaskLines
    let tasksByID = Dictionary(
      snapshot.tasks.map { (Self.taskKey($0.id), $0) }
        + snapshot.archivedTasks.map { (Self.taskKey($0.id), $0) },
      uniquingKeysWith: { first, _ in first })
    self.tasksByID = tasksByID
    catchUp = Self.catchUp(snapshot, tasksByID: tasksByID)
    catchUpUnavailable = snapshot.catchUpUnavailable
    linkedTasks = snapshot.linkedTasks
    issueServers = snapshot.issueServers
    pullProblems = snapshot.pullProblems
    let index = ProjectIndex(snapshot)
    self.index = index

    let ordered = snapshot.tasks.sorted { ($0.updatedMs, $0.id) > ($1.updatedMs, $1.id) }.pinnedFirst(\.pinned)
    var columns: [BoardColumn: [TaskCard]] = [:]
    for task in ordered where task.rollup != .done {
      let card = TaskCard(task: task)
      columns[card.column, default: []].append(card)
    }
    let done = snapshot.tasks.filter { $0.rollup == .done }.sorted {
      ($0.doneMs ?? $0.updatedMs, $0.id) > ($1.doneMs ?? $1.updatedMs, $1.id)
    }
    doneTasks = done
    columns[.done] = done.prefix(Self.doneLimit).map(TaskCard.init)
    doneOverflow = max(0, done.count - Self.doneLimit)
    self.columns = columns

    let unfinished = ordered.filter { $0.status != .done }
    let awake = unfinished.filter { $0.snoozedUntilMs == nil }
    attention =
      awake.filter { $0.rollup == .needsYou }.map { Self.needsYouItem($0, in: index) }
      + awake.filter { $0.rollup == .blocked }.map { Self.blockedItem($0, in: index) }
    snoozed = unfinished.compactMap { task in task.snoozedUntilMs.map { (until: $0, task: task) } }
      .sorted { ($0.until, $0.task.id) < ($1.until, $1.task.id) }
      .map { Self.snoozedItem($0.task, in: index) }
    halfDone = Array(awake.compactMap(Self.halfDoneItem).prefix(Self.halfDoneLimit))
    unassignedSessions = snapshot.unassigned.newestFirst
    dismissedSessions = snapshot.dismissed.newestFirst
    unassigned = unassignedSessions.map(Self.unassignedItem)
    dismissed = dismissedSessions.map(Self.unassignedItem)
    openTaskCount = unfinished.count

    var counts = BoardCounts()
    for task in awake {
      switch task.rollup {
      case .needsYou: counts.needsYou += 1
      case .blocked: counts.blocked += 1
      case .working: counts.working += 1
      default: break
      }
    }
    self.counts = counts
  }

  public static func empty(now: UInt64) -> Self {
    Self(snapshot: BoardSnapshot(nowMs: now, tasks: [], unassigned: [], badEventLines: 0, badTaskLines: 0))
  }

  var endedUnassigned: [String] {
    unassigned.filter(\.ended).map(\.id)
  }

  public func cards(in column: BoardColumn) -> [TaskCard] {
    columns[column] ?? []
  }

  func task(_ id: String) -> TaskView? {
    tasksByID[Self.taskKey(id)]
  }

  func session(_ key: String) -> (view: SessionView, place: SessionPlace)? {
    func find(_ sessions: [SessionView], _ place: SessionPlace) -> (view: SessionView, place: SessionPlace)? {
      sessions.first { $0.key == key }.map { ($0, place) }
    }
    return find(unassignedSessions, .unassigned) ?? find(dismissedSessions, .dismissed)
      ?? tasksByID.values.lazy.compactMap { find($0.sessions, .task($0.id)) }.first
  }

  private static func taskKey(_ id: String) -> [UInt8] {
    id.utf8.map { (97...122).contains($0) ? $0 - 32 : $0 }
  }

  /// One list for needs you and blocked, so that its limit drops no pinned task before another.
  var popoverAttention: [AttentionItem] {
    Array(attention.pinnedFirst(\.pinned).prefix(Self.popoverAttentionLimit))
  }

  var popoverWorking: [TaskCard] {
    Array(cards(in: .working).filter { $0.snoozedUntilMs == nil }.prefix(Self.popoverWorkingLimit))
  }

  public var assignableTasks: [TaskCard] {
    BoardColumn.allCases.filter { $0 != .done }.flatMap { cards(in: $0) }
  }

  public var doneCount: Int { doneTasks.count }
  public var doneCards: [TaskCard] { doneTasks.map(TaskCard.init) }
  var archivedCount: Int { archivedTasks.count }
  var archivedCards: [TaskCard] { archivedTasks.map(TaskCard.init) }

  public func navigableCards(in column: BoardColumn) -> [TaskCard] {
    column == .done ? doneCards : cards(in: column)
  }

  public func column(of taskID: String) -> BoardColumn? {
    BoardColumn.allCases.first { column in cards(in: column).contains { $0.id == taskID } }
      ?? (doneTasks.contains { $0.id == taskID } ? .done : nil)
  }

  func cursorTarget(_ move: CursorMove, from taskID: String?) -> String? {
    let columns = BoardColumn.allCases.map(cards(in:)).filter { !$0.isEmpty }
    guard let column = columns.firstIndex(where: { $0.contains { $0.id == taskID } }),
      let row = columns[column].firstIndex(where: { $0.id == taskID })
    else { return move == .last ? columns.first?.last?.id : columns.first?.first?.id }
    switch move {
    case .first: return columns[column].first?.id
    case .last: return columns[column].last?.id
    case .down, .up:
      let cards = columns[column]
      let next = row + (move == .down ? 1 : -1)
      return cards.indices.contains(next) ? cards[next].id : taskID
    case .left, .right:
      let next = column + (move == .right ? 1 : -1)
      guard columns.indices.contains(next) else { return taskID }
      let cards = columns[next]
      return cards[min(row, cards.count - 1)].id
    }
  }

  func drawsCard(_ taskID: String) -> Bool {
    BoardColumn.allCases.contains { cards(in: $0).contains { $0.id == taskID } }
  }

  public var waitingGroups: [TaskGroup] {
    let waiting = cards(in: .waiting)
    return ["Idle", "Stale", "Open"].compactMap { label in
      let cards = waiting.filter { $0.label == label }
      return cards.isEmpty ? nil : TaskGroup(title: label, cards: cards)
    }
  }

  /// `now` is the live clock: the snapshot's time stops while nothing changes, even across midnight.
  public func doneGroups(now nowMs: UInt64, calendar: Calendar = .current) -> [TaskGroup] {
    let now = Date(timeIntervalSince1970: TimeInterval(nowMs) / 1000)
    // Each boundary is its own day's start: a day that begins at 01:00 after a DST change must not
    // shift the others.
    func startOfDay(daysAgo: Int) -> Date {
      calendar.startOfDay(for: calendar.date(byAdding: .day, value: -daysAgo, to: now) ?? now)
    }
    let today = startOfDay(daysAgo: 0)
    let yesterday = startOfDay(daysAgo: 1)
    let weekAgo = startOfDay(daysAgo: 6)
    var buckets: [(String, [TaskCard])] = [("Today", []), ("Yesterday", []), ("Last 7 days", []), ("Older", [])]
    for card in doneCards {
      let finished = Date(timeIntervalSince1970: TimeInterval(card.finishedMs ?? card.updatedMs) / 1000)
      let index = finished >= today ? 0 : finished >= yesterday ? 1 : finished >= weekAgo ? 2 : 3
      buckets[index].1.append(card)
    }
    return buckets.compactMap { $0.1.isEmpty ? nil : TaskGroup(title: $0.0, cards: $0.1) }
  }

  public var needsInput: [AttentionItem] { attention.filter { $0.status == .needsYou } }
  public var blockedAttention: [AttentionItem] { attention.filter { $0.status == .blocked } }

  var catchUpRows: [CatchUpRow] { catchUp.flatMap(\.rows) }
  var catchUpMarks: [SeenMark] { catchUpRows.flatMap(\.marks) }

  private static func catchUp(
    _ snapshot: BoardSnapshot, tasksByID: [[UInt8]: TaskView]
  ) -> [CatchUpRowGroup] {
    guard !snapshot.catchUp.isEmpty else { return [] }
    let sessions = Dictionary(snapshot.unassigned.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
    let rows = Dictionary(grouping: snapshot.catchUp, by: \.group).mapValues { entries in
      entries.compactMap { entry in
        switch entry.subject {
        case .task(let id): tasksByID[taskKey(id)].map { CatchUpRow(entry, task: $0, now: snapshot.nowMs) }
        case .session(let key): sessions[key].map { CatchUpRow(entry, session: $0, now: snapshot.nowMs) }
        }
      }
    }
    return CatchUpGroup.displayOrder.compactMap { group in
      rows[group].flatMap { $0.isEmpty ? nil : CatchUpRowGroup(id: group, rows: $0) }
    }
  }

  private static func needsYouItem(_ task: TaskView, in index: ProjectIndex) -> AttentionItem {
    let session = task.sessions.newestFirst.first { $0.state == .needsInput }
    return AttentionItem(
      task: task, status: .needsYou, text: session?.blockedReason ?? "Waiting for your input", agent: session?.agent,
      tag: index.tag(for: task))
  }

  private static func blockedItem(_ task: TaskView, in index: ProjectIndex) -> AttentionItem {
    AttentionItem(
      task: task, status: .blocked, text: task.blockedReason ?? "Blocked", agent: task.sessions.newestFirst.first?.agent,
      tag: index.tag(for: task))
  }

  private static func snoozedItem(_ task: TaskView, in index: ProjectIndex) -> AttentionItem {
    switch task.rollup {
    case .needsYou: return needsYouItem(task, in: index)
    case .blocked: return blockedItem(task, in: index)
    default:
      let card = TaskCard(task: task)
      return AttentionItem(
        task: task, status: card.column.status, text: card.note ?? "", agent: task.sessions.newestFirst.first?.agent,
        tag: index.tag(for: task))
    }
  }

  private static func halfDoneItem(_ task: TaskView) -> HalfDoneItem? {
    let label: String
    switch task.rollup {
    case .idle: label = "idle"
    case .stale: label = "stale"
    case .open: label = "open"
    default: return nil
    }
    guard task.sessions.contains(where: \.halfDone) || task.nextStep != nil else { return nil }
    let next = task.nextStep?.text
    return HalfDoneItem(
      id: task.id, title: task.title, label: label, next: next, updatedMs: task.updatedMs,
      pinned: task.pinned)
  }

  private static func unassignedItem(_ session: SessionView) -> UnassignedItem {
    UnassignedItem(
      id: session.key,
      title: session.title,
      agent: AgentBadge(agent: session.agent),
      state: session.state.word,
      ended: session.ended,
      lastEventMs: session.lastEventMs
    )
  }
}

extension SessionState {
  public var word: String {
    switch self {
    case .working: "working"
    case .needsInput: "needs input"
    case .idle: "idle"
    case .completed: "completed"
    case .stale: "stale"
    }
  }
}

extension TaskView {
  /// A task that needs you takes only the waiting session's command, because another session's would resume the wrong
  /// conversation.
  var resumeCommand: String? {
    switch rollup {
    case .done: nil
    case .needsYou: sessions.newestFirst.first { $0.state == .needsInput }?.resumeCommand
    default: sessions.newestFirst.lazy.compactMap(\.resumeCommand).first
    }
  }
}

extension Sequence {
  func pinnedFirst(_ pinned: (Element) -> Bool) -> [Element] {
    filter(pinned) + filter { !pinned($0) }
  }
}

extension [SessionView] {
  var newestFirst: [SessionView] {
    enumerated().sorted { ($0.element.lastEventMs, $1.offset) > ($1.element.lastEventMs, $0.offset) }
      .map(\.element)
  }
}

extension Date {
  var ms: UInt64 { UInt64(max(timeIntervalSince1970, 0) * 1_000) }
}

public enum RelativeTime {
  /// Every text below depends on the time and `now` only through their step, so a view can compare steps to tell
  /// whether a new `now` changes what it shows.
  enum Step: Equatable {
    case now
    case seconds(UInt64)
    case minutes(UInt64)
    case hours(UInt64)
    case days(UInt64)
    case date(UInt64)
  }

  static func step(_ ms: UInt64, now: UInt64) -> Step {
    let seconds = now > ms ? (now - ms) / 1_000 : 0
    switch seconds {
    case ..<10: return .now
    case ..<60: return .seconds(seconds)
    case ..<3_600: return .minutes(seconds / 60)
    case ..<86_400: return .hours(seconds / 3_600)
    case ..<(7 * 86_400): return .days(seconds / 86_400)
    default: return .date(ms)
    }
  }

  public static func short(_ ms: UInt64, now: UInt64) -> String {
    switch step(ms, now: now) {
    case .now: "now"
    case .seconds(let seconds): "\(seconds)s"
    case .minutes(let minutes): "\(minutes)m"
    case .hours(let hours): "\(hours)h"
    case .days(let days): "\(days)d"
    case .date(let ms): shortDate(ms)
    }
  }

  public static func ago(_ ms: UInt64, now: UInt64) -> String {
    switch step(ms, now: now) {
    case .now: "just now"
    case .date(let ms): shortDate(ms)
    case .seconds, .minutes, .hours, .days: "\(short(ms, now: now)) ago"
    }
  }

  public static func spoken(_ ms: UInt64, now: UInt64) -> String {
    func unit(_ value: UInt64, _ name: String) -> String {
      "\(value) \(name)\(value == 1 ? "" : "s") ago"
    }
    return switch step(ms, now: now) {
    case .now: "just now"
    case .seconds(let seconds): unit(seconds, "second")
    case .minutes(let minutes): unit(minutes, "minute")
    case .hours(let hours): unit(hours, "hour")
    case .days(let days): unit(days, "day")
    case .date(let ms): "on \(shortDate(ms))"
    }
  }

  private static func shortDate(_ ms: UInt64) -> String {
    Date(timeIntervalSince1970: Double(ms) / 1_000)
      .formatted(.dateTime.month(.abbreviated).day().locale(Locale(identifier: "en_US_POSIX")))
  }
}
