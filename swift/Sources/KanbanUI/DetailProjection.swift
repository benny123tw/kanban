import Foundation
import KanbanBindings

public struct DetailProjection: Sendable {
  public struct NextStepLine: Hashable, Sendable {
    public let text: String
    public let source: String
  }

  public struct RecapLine: Hashable, Sendable {
    public let text: String
    public let heading: String
  }

  public struct SessionRow: Identifiable, Hashable, Sendable {
    public let id: String
    public let status: StatusKind
    public let agent: String
    public let state: String
    public let lastActive: String
    public let resumeCommand: String?
    public let tags: [String]
  }

  public enum Marker: Hashable, Sendable {
    case session, working, needsYou, idle, note, op, blocked, done
  }

  /// Stays with its event when the timeline gains earlier events, such as those of an older session claimed later.
  public struct ActivityRowID: Hashable, Sendable {
    public let tsMs: UInt64
    public let sessionKey: String?
    public let ordinal: Int
  }

  public struct ActivityRow: Identifiable, Hashable, Sendable {
    public let id: ActivityRowID
    public let marker: Marker
    public let who: String
    public let action: String
    public let text: String?
    public let time: String
  }

  public let id: String
  public let title: String
  public let status: StatusKind
  public let statusLabel: String
  public let blockedReason: String?
  public let nextStep: NextStepLine?
  public let nextStepEdited: Bool
  public let intent: String?
  public let intentSource: String?
  public let recap: RecapLine?
  public let isDone: Bool
  let isArchived: Bool
  let pinned: Bool
  let snoozedUntilMs: UInt64?
  let issue: LinkedIssue?
  let suggestion: IssueSuggestion?
  let pulls: [PullRequest]
  let keptByPull: KeptByPull?
  public let warnings: [WarningBox]
  var archiveButtonTitle: String? { isDone ? (isArchived ? "Unarchive" : "Archive") : nil }
  public let sessions: [SessionRow]
  public let activity: [ActivityRow]
  public let isLoadingActivity: Bool
  public let branch: String?
  public let worktrees: [WorktreeLine]
  public let agents: String?
  public let latestNote: String?
  public let latestNoteSource: String?
  public let updated: String
  public let created: String

  public init(detail: TaskDetail, now: UInt64? = nil, timeZone: TimeZone = .current) {
    self.init(
      task: detail.task, resume: detail.resume, timeline: detail.timeline,
      now: max(now ?? 0, detail.nowMs), timeZone: timeZone)
  }

  init(task: TaskView, now: UInt64, timeZone: TimeZone = .current) {
    let note = task.activity.reversed().lazy.compactMap { note -> LatestNote? in
      guard note.op == .note, let text = note.text,
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      else { return nil }
      return LatestNote(tsMs: note.tsMs, text: text, sessionKey: note.session)
    }.max { $0.tsMs < $1.tsMs }
    let resume = ResumeContext(
      intent: task.intent, latestNote: note, nextStep: task.nextStep,
      branch: task.sessions.lazy.compactMap(\.branch).first { !$0.isEmpty }
        ?? task.bindings.reversed().max { $0.boundMs < $1.boundMs }?.branch,
      worktree: task.sessions.lazy.compactMap(\.worktree).first { !$0.isEmpty },
      sessions: task.sessions)
    self.init(task: task, resume: resume, timeline: nil, now: now, timeZone: timeZone)
  }

  private init(
    task: TaskView, resume: ResumeContext, timeline: [TimelineEntry]?,
    now: UInt64, timeZone: TimeZone
  ) {
    let card = TaskCard(task: task)
    let agentNames = Dictionary(
      task.sessions.map { ($0.key, AgentBadge(agent: $0.agent).name) }, uniquingKeysWith: { first, _ in first })

    id = task.id
    title = task.title
    status = card.column.status
    statusLabel = card.label ?? card.column.title
    blockedReason = task.blockedReason

    nextStep = resume.nextStep.map { NextStepLine($0, now: now) }
    nextStepEdited = resume.nextStep?.source == .edited
    intent = resume.intent.flatMap { $0.text.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    intentSource = resume.intent.flatMap { intent in
      intent.source == .edited ? Self.ago("edited", intent.tsMs, now: now) : nil
    }
    recap = resume.recap.map { RecapLine($0, now: now) }
    isDone = task.status == .done
    isArchived = task.archivedMs != nil
    pinned = task.pinned
    snoozedUntilMs = task.snoozedUntilMs
    issue = card.issue
    suggestion = card.suggestion
    pulls = task.pulls.map(PullRequest.init)
    keptByPull = task.keptByPull

    let dates = AbsoluteTime.Formatter(now: now, timeZone: timeZone)
    warnings = Self.warningBoxes(task.warnings, sessions: task.sessions, dates: dates)
    let tags = Self.sessionTags(task.warnings)
    sessions = resume.sessions.map { session in
      SessionRow(
        id: session.key,
        status: Self.status(session.state),
        agent: AgentBadge(agent: session.agent).name,
        state: session.state.word,
        lastActive: RelativeTime.spoken(session.lastEventMs, now: now),
        resumeCommand: session.resumeCommand,
        tags: tags[session.key] ?? []
      )
    }

    isLoadingActivity = timeline == nil
    let timeline = timeline ?? []
    activity = Self.activity(timeline, agentNames: agentNames, dates: dates)

    branch = resume.branch
    worktrees = Self.worktreeLines(resume: resume.worktree, warnings: task.warnings)
    agents = card.agents.isEmpty ? nil : ListFormatter.localizedString(byJoining: card.agents.map(\.name))
    latestNote = resume.latestNote?.text
    latestNoteSource = resume.latestNote.map { note in
      let who = note.sessionKey.flatMap { agentNames[$0] ?? Self.agentName(fromKey: $0) } ?? "You"
      return "\(who) · \(RelativeTime.short(note.tsMs, now: now))"
    }
    updated = RelativeTime.spoken(task.updatedMs, now: now)
    let creator = timeline.first { $0.kind == .created }
      .map { Self.who($0, agentNames: agentNames) }
    created =
      dates.withTime(task.createdMs) + (creator.map { " by \($0 == "You" ? "you" : $0)" } ?? "")
  }

  static func activity(
    _ timeline: [TimelineEntry], agentNames: [String: String], dates: AbsoluteTime.Formatter
  ) -> [ActivityRow] {
    var seen: [ActivityRowID: Int] = [:]
    let ids = timeline.map { entry in
      let first = ActivityRowID(tsMs: entry.tsMs, sessionKey: entry.sessionKey, ordinal: 0)
      defer { seen[first, default: 0] += 1 }
      return ActivityRowID(tsMs: entry.tsMs, sessionKey: entry.sessionKey, ordinal: seen[first, default: 0])
    }
    return zip(ids, timeline).reversed().map { id, entry in
      ActivityRow(
        id: id,
        marker: marker(entry.kind),
        who: who(entry, agentNames: agentNames),
        action: action(entry),
        text: text(entry),
        time: dates.short(entry.tsMs)
      )
    }
  }

  static func status(_ state: SessionState) -> StatusKind {
    switch state {
    case .working: .working
    case .needsInput: .needsYou
    case .idle, .stale: .waiting
    case .completed: .done
    }
  }

  static func marker(_ kind: TimelineEntryKind) -> Marker {
    switch kind {
    case .sessionStarted, .sessionEnded, .lastActivity: .session
    case .sessionWorking: .working
    case .sessionNeedsInput: .needsYou
    case .sessionIdle: .idle
    case .note: .note
    case .blocked: .blocked
    case .done: .done
    case .created, .claimed, .released, .unblocked, .reopened, .archived, .unarchived, .intentEdited,
      .nextStepEdited, .issueLinked, .issueUnlinked: .op
    }
  }

  static func action(_ entry: TimelineEntry) -> String {
    let cleared = entry.text?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty == nil
    return switch entry.kind {
    case .created: "created the task"
    case .claimed: "claimed the task"
    case .released: "released the task"
    case .note: "added a note"
    case .blocked: "blocked"
    case .unblocked: "unblocked"
    case .done: "marked it done"
    case .reopened: "reopened"
    case .archived: "archived"
    case .unarchived: "unarchived"
    case .intentEdited: cleared ? "cleared the intent" : "set the intent"
    case .nextStepEdited: cleared ? "cleared the next step" : "set the next step"
    case .issueLinked: "linked \(entry.text ?? "an issue")"
    case .issueUnlinked: "unlinked \(entry.text ?? "the issue")"
    case .sessionStarted: "started"
    case .sessionWorking: "started working"
    case .sessionNeedsInput: "needed your input"
    case .sessionIdle: "went idle"
    case .sessionEnded: "ended"
    case .lastActivity: "was last active"
    }
  }

  static func who(_ entry: TimelineEntry, agentNames: [String: String]) -> String {
    let agent = entry.agent.map { AgentBadge(agent: $0).name }
      ?? entry.sessionKey.flatMap { agentNames[$0] ?? agentName(fromKey: $0) }
    switch entry.kind {
    case .sessionStarted, .sessionWorking, .sessionNeedsInput, .sessionIdle, .sessionEnded, .lastActivity:
      return entry.sessionKey.map { sessionName($0, agent: agent) } ?? agent ?? "Session"
    default:
      switch entry.by {
      case "user": return "You"
      case "auto": return "Kanban"
      default: return agent ?? (entry.sessionKey == nil ? "You" : "An agent")
      }
    }
  }

  static func text(_ entry: TimelineEntry) -> String? {
    switch entry.kind {
    case .sessionEnded, .lastActivity, .sessionWorking, .sessionIdle, .created, .claimed, .released, .unblocked,
      .done, .reopened, .archived, .unarchived, .issueLinked, .issueUnlinked:
      return nil
    case .sessionStarted, .sessionNeedsInput, .note, .blocked, .intentEdited, .nextStepEdited:
      return entry.text.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    }
  }

  static func keptLine(_ kept: KeptByPull, now: UInt64) -> String {
    let checked = kept.staleReadMs.map { " (last checked \(RelativeTime.spoken($0, now: now)))" } ?? ""
    return "Kept on the board while #\(kept.number) is open\(checked)."
  }

  static func ago(_ prefix: String, _ ms: UInt64, now: UInt64) -> String {
    "\(prefix) \(RelativeTime.ago(ms, now: now))"
  }

  static func sessionName(_ key: String, agent: String? = nil) -> String {
    let id = key.split(separator: ":", maxSplits: 1).last ?? ""
    return [agent ?? agentName(fromKey: key) ?? "Session", String(id.prefix(4))].filter { !$0.isEmpty }
      .joined(separator: " ")
  }

  static func agentName(fromKey key: String) -> String? {
    key.split(separator: ":", maxSplits: 1).first.map { AgentBadge(agent: String($0)).name }
  }

  static func abbreviatingHome(_ path: String) -> String {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    return path == home || path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
  }
}

extension DetailProjection.NextStepLine {
  init(_ step: NextStep, now: UInt64) {
    let age = RelativeTime.ago(step.tsMs, now: now)
    let source =
      switch step.source {
      case .sessionTurn:
        "from \(step.agent.map { AgentBadge(agent: $0).name } ?? "the agent")’s last turn, \(age)"
      case .latestNote:
        "from the latest note, \(age)"
      case .edited:
        "edited \(age)"
      }
    self.init(text: step.text, source: source)
  }
}

extension DetailProjection.RecapLine {
  init(_ recap: Recap, now: UInt64) {
    let agent = DetailProjection.agentName(fromKey: recap.sessionKey) ?? "the agent"
    let source =
      switch recap.source {
      case .claudeRecap: "from \(agent)"
      case .codexThreadTitle: "\(agent) thread title"
      }
    let heading = recap.tsMs.map { DetailProjection.ago("Recap · \(source),", $0, now: now) } ?? "Recap · \(source)"
    self.init(text: recap.text, heading: heading)
  }
}

public enum AbsoluteTime {
  public static func short(_ ms: UInt64, now: UInt64, timeZone: TimeZone = .current) -> String {
    Formatter(now: now, timeZone: timeZone).short(ms)
  }

  public static func withTime(_ ms: UInt64, now: UInt64, timeZone: TimeZone = .current) -> String {
    Formatter(now: now, timeZone: timeZone).withTime(ms)
  }

  /// "13:05–13:12" today, and with the day before it on another day
  static func span(_ startMs: UInt64, _ endMs: UInt64, now: UInt64, timeZone: TimeZone = .current) -> String {
    let dates = Formatter(now: now, timeZone: timeZone)
    let end = dates.sameDay(startMs, endMs) ? dates.clock(endMs) : dates.withTime(endMs)
    return "\(dates.withTime(startMs))–\(end)"
  }

  struct Formatter {
    private let calendar: Calendar
    private let now: Date
    private let clock: DateFormatter
    private let weekday: DateFormatter
    private let monthDay: DateFormatter

    init(now: UInt64, timeZone: TimeZone) {
      var calendar = Calendar(identifier: .gregorian)
      calendar.timeZone = timeZone
      self.calendar = calendar
      self.now = Self.date(now)
      clock = Self.formatter("HH:mm", timeZone: timeZone)
      weekday = Self.formatter("EEE", timeZone: timeZone)
      monthDay = Self.formatter("MMM d", timeZone: timeZone)
    }

    func short(_ ms: UInt64) -> String {
      let date = Self.date(ms)
      if calendar.isDate(date, inSameDayAs: now) { return clock.string(from: date) }
      return dayLabel(date)
    }

    func withTime(_ ms: UInt64) -> String {
      let date = Self.date(ms)
      let time = clock.string(from: date)
      return calendar.isDate(date, inSameDayAs: now) ? time : "\(dayLabel(date)) \(time)"
    }

    func clock(_ ms: UInt64) -> String { clock.string(from: Self.date(ms)) }

    func sameDay(_ first: UInt64, _ second: UInt64) -> Bool {
      calendar.isDate(Self.date(first), inSameDayAs: Self.date(second))
    }

    private func dayLabel(_ date: Date) -> String {
      if let days = calendar.dateComponents([.day], from: date, to: now).day, days < 7, days >= 0 {
        return weekday.string(from: date)
      }
      return monthDay.string(from: date)
    }

    fileprivate static func date(_ ms: UInt64) -> Date {
      Date(timeIntervalSince1970: Double(ms) / 1_000)
    }

    private static let made = Formatters()

    fileprivate static func formatter(_ pattern: String, timeZone: TimeZone) -> DateFormatter {
      made.formatter(pattern, timeZone: timeZone)
    }
  }

  /// Cards ask for their times each time SwiftUI compares them, and a DateFormatter is slow to make. One is shared
  /// across threads, which DateFormatter allows on macOS.
  private final class Formatters: @unchecked Sendable {
    private let lock = NSLock()
    private var made: [String: DateFormatter] = [:]

    func formatter(_ pattern: String, timeZone: TimeZone) -> DateFormatter {
      lock.withLock {
        let key = "\(pattern) \(timeZone.identifier)"
        if let formatter = made[key] { return formatter }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = pattern
        made[key] = formatter
        return formatter
      }
    }
  }
}

extension String {
  var nilIfEmpty: String? { isEmpty ? nil : self }
}
