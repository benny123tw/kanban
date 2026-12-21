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
  /// The agent whose mark to draw; nil for an agent Kanban has no mark for.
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
  /// Idle, Stale, or Open for Waiting-for-next cards.
  public let label: String?
  /// Shown only on Blocked cards.
  public let blockedReason: String?
  public let agents: [AgentBadge]
  public let sessionCount: Int
  public let branch: String?
  /// Where the newest session that ran in a known repository ran.
  public let repositoryID: String?
  public let updatedMs: UInt64
  public let note: String?
  public let resumeCommand: String?
  public let finishedMs: UInt64?
  public let pinned: Bool
  public let snoozedUntilMs: UInt64?
  public let issue: LinkedIssue?
  /// The issue that the branch names, until the task has one
  let suggestion: IssueSuggestion?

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
  }

  /// A done task has no next step to take, so it shows only what it was for. Core already falls
  /// back from a next step to the newest note, so the source decides the prefix.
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

  /// Board cards show the issue and the last update; the Done list shows when the task finished.
  public func accessibilityLabel(
    now: UInt64, speakingFinish: Bool = false, speakingIssue: Bool = false, times: SnoozeTimes = SnoozeTimes()
  ) -> String {
    var parts = [id, title, label ?? column.title]
    parts += spokenMarks(pinned: pinned, snoozedUntilMs: snoozedUntilMs, now: now, times: times)
    if let blockedReason { parts.append(blockedReason) }
    if speakingIssue {
      parts += issue?.spoken(now: now) ?? []
      if let suggestion { parts.append("suggested \(suggestion.system.name) issue \(suggestion.key)") }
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

/// A task that asks for you, or one that you snoozed.
public struct AttentionItem: Identifiable, Hashable, Sendable {
  public let id: String
  public let title: String
  public let status: StatusKind
  public let text: String
  public let agent: AgentBadge?
  public let resumeCommand: String?
  public let updatedMs: UInt64
  public let pinned: Bool
  public let snoozedUntilMs: UInt64?
  /// The project or repository the task is from, which the rows under Needs you show.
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
  /// The session key passed to `createTaskFromSession`, `assignSession`, and `dismissSessions`.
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

/// Where a session is: in one of the sidebar's two lists, or assigned to a task.
enum SessionPlace: Hashable, Sendable {
  case unassigned, dismissed
  case task(String)
}

/// Without the snoozed tasks, as the popover's sections and the groups under Needs you are.
public struct BoardCounts: Hashable, Sendable {
  public var needsYou = 0
  public var blocked = 0
  public var working = 0

  /// Needs you plus blocked: the menu bar number and the sidebar count.
  public var attention: Int { needsYou + blocked }
}

/// Everything the board and popover show, computed once per snapshot.
public struct BoardProjection: Sendable {
  public static let doneLimit = 10
  public static let popoverAttentionLimit = 5
  public static let halfDoneLimit = 3
  public static let popoverWorkingLimit = 5

  public let nowMs: UInt64
  public let doneOverflow: Int
  public let attention: [AttentionItem]
  /// Every snoozed task whatever its state, the first to end first.
  public let snoozed: [AttentionItem]
  public let halfDone: [HalfDoneItem]
  public let unassigned: [UnassignedItem]
  public let dismissed: [UnassignedItem]
  public let counts: BoardCounts
  public let openTaskCount: Int
  public let taskCount: Int
  public let skippedLines: UInt64
  /// In the order the core found them, empty groups left out.
  public let catchUp: [CatchUpRowGroup]
  /// Kanban could not read what the user has seen, so nothing can be called new.
  public let catchUpUnavailable: Bool
  public let index: ProjectIndex
  let linkedTasks: [IssueSystem: UInt64]
  /// The connected servers
  let issueServers: [IssueServer]
  /// Every done task, newest first. Cards for all of them are built only when asked for, so a
  /// long Done list slows neither a live publish nor a palette keystroke. The Done column keeps
  /// only `doneLimit`.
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

  /// An empty board, shown while the first snapshot loads.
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

  /// The tasks a session can be assigned to: every open task, in board order.
  public var assignableTasks: [TaskCard] {
    BoardColumn.allCases.filter { $0 != .done }.flatMap { cards(in: $0) }
  }

  public var doneCount: Int { doneTasks.count }
  public var doneCards: [TaskCard] { doneTasks.map(TaskCard.init) }
  var archivedCount: Int { archivedTasks.count }
  var archivedCards: [TaskCard] { archivedTasks.map(TaskCard.init) }

  /// The order J and K walk: the board's column, except Done, which walks the whole Done list.
  public func navigableCards(in column: BoardColumn) -> [TaskCard] {
    column == .done ? doneCards : cards(in: column)
  }

  public func column(of taskID: String) -> BoardColumn? {
    BoardColumn.allCases.first { column in cards(in: column).contains { $0.id == taskID } }
      ?? (doneTasks.contains { $0.id == taskID } ? .done : nil)
  }

  /// Only drawn cards: unlike J and K in the detail, the cursor never reaches the Done overflow.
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

  /// Done tasks by the calendar day they finished, in the given calendar's time zone. `now` is
  /// the live clock: the snapshot's time stops while nothing changes, even across midnight.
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
        case .task(let id): tasksByID[taskKey(id)].map { CatchUpRow(entry, task: $0) }
        case .session(let key): sessions[key].map { CatchUpRow(entry, session: $0) }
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
  /// None for a done task. A task that needs you takes only the waiting session's command, because
  /// another session's would resume the wrong conversation.
  var resumeCommand: String? {
    switch rollup {
    case .done: nil
    case .needsYou: sessions.newestFirst.first { $0.state == .needsInput }?.resumeCommand
    default: sessions.newestFirst.lazy.compactMap(\.resumeCommand).first
    }
  }
}

extension Sequence {
  /// Pinned tasks lead, and both halves keep their order.
  func pinnedFirst(_ pinned: (Element) -> Bool) -> [Element] {
    filter(pinned) + filter { !pinned($0) }
  }
}

extension [SessionView] {
  /// Newest activity first; ties keep log order.
  var newestFirst: [SessionView] {
    enumerated().sorted { ($0.element.lastEventMs, $1.offset) > ($1.element.lastEventMs, $0.offset) }
      .map(\.element)
  }
}

extension Date {
  /// The form that `RelativeTime` and the core use
  var ms: UInt64 { UInt64(max(timeIntervalSince1970, 0) * 1_000) }
}

public enum RelativeTime {
  public static func short(_ ms: UInt64, now: UInt64) -> String {
    let seconds = age(ms, now: now)
    switch seconds {
    case ..<10: return "now"
    case ..<60: return "\(seconds)s"
    case ..<3_600: return "\(seconds / 60)m"
    case ..<86_400: return "\(seconds / 3_600)h"
    case ..<(7 * 86_400): return "\(seconds / 86_400)d"
    default: return shortDate(ms)
    }
  }

  /// For labels such as “edited 3m ago”. Past a week it is the date alone.
  public static func ago(_ ms: UInt64, now: UInt64) -> String {
    switch age(ms, now: now) {
    case ..<10: return "just now"
    case ..<(7 * 86_400): return "\(short(ms, now: now)) ago"
    default: return shortDate(ms)
    }
  }

  public static func spoken(_ ms: UInt64, now: UInt64) -> String {
    let seconds = age(ms, now: now)
    func unit(_ value: UInt64, _ name: String) -> String {
      "\(value) \(name)\(value == 1 ? "" : "s") ago"
    }
    switch seconds {
    case ..<10: return "just now"
    case ..<60: return unit(seconds, "second")
    case ..<3_600: return unit(seconds / 60, "minute")
    case ..<86_400: return unit(seconds / 3_600, "hour")
    case ..<(7 * 86_400): return unit(seconds / 86_400, "day")
    default: return "on \(shortDate(ms))"
    }
  }

  private static func age(_ ms: UInt64, now: UInt64) -> UInt64 {
    now > ms ? (now - ms) / 1_000 : 0
  }

  private static func shortDate(_ ms: UInt64) -> String {
    Date(timeIntervalSince1970: Double(ms) / 1_000)
      .formatted(.dateTime.month(.abbreviated).day().locale(Locale(identifier: "en_US_POSIX")))
  }
}
