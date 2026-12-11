import Foundation
import KanbanBindings

public struct DetailProjection: Sendable {
  public struct NextStepLine: Hashable, Sendable {
    public let text: String
    /// "from Claude’s last turn, 12s ago" or "from the latest note, 5m ago"
    public let source: String
  }

  public struct SessionRow: Identifiable, Hashable, Sendable {
    public let id: String
    public let status: StatusKind
    public let agent: String
    public let state: String
    public let lastActive: String
    public let resumeCommand: String?
  }

  public enum Marker: Hashable, Sendable {
    case session, working, needsYou, idle, note, op, blocked, done
  }

  /// Stays with its event when the timeline gains earlier events, such as those of an older
  /// session claimed later, which shift every position after them.
  public struct ActivityRowID: Hashable, Sendable {
    public let tsMs: UInt64
    public let sessionKey: String?
    /// The event's place among the events with the same time and session.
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
  /// Idle, Stale, or Open for waiting tasks; otherwise the column name.
  public let statusLabel: String
  public let blockedReason: String?
  public let nextStep: NextStepLine?
  public let nextStepEdited: Bool
  public let intent: String?
  /// "edited 20m ago" for your edit; nil for the first prompt.
  public let intentSource: String?
  public let isDone: Bool
  public let sessions: [SessionRow]
  /// Newest first.
  public let activity: [ActivityRow]
  public let branch: String?
  public let worktree: String?
  public let agents: String?
  public let latestNote: String?
  /// "Codex · 6m" under the latest note.
  public let latestNoteSource: String?
  public let updated: String
  public let created: String

  /// `now` advances relative times past the detail's own read time.
  public init(detail: TaskDetail, now: UInt64? = nil, timeZone: TimeZone = .current) {
    let task = detail.task
    let resume = detail.resume
    let now = max(now ?? 0, detail.nowMs)
    let card = TaskCard(task: task)
    let agentNames = Dictionary(
      task.sessions.map { ($0.key, AgentBadge(agent: $0.agent).name) }, uniquingKeysWith: { first, _ in first })

    id = task.id
    title = task.title
    status = card.column.status
    statusLabel = card.label ?? card.column.title
    blockedReason = task.blockedReason

    nextStep = resume.nextStep.map { step in
      let age = RelativeTime.short(step.tsMs, now: now)
      let source =
        switch step.source {
        case .sessionTurn:
          "from \(step.agent.map { AgentBadge(agent: $0).name } ?? "the agent")’s last turn, \(age) ago"
        case .latestNote:
          "from the latest note, \(age) ago"
        case .edited:
          "edited \(age) ago"
        }
      return NextStepLine(text: step.text, source: source.replacingOccurrences(of: "now ago", with: "just now"))
    }
    nextStepEdited = resume.nextStep?.source == .edited
    intent = resume.intent.flatMap { $0.text.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    intentSource = resume.intent.flatMap { intent in
      intent.source == .edited ? Self.ago("edited", intent.tsMs, now: now) : nil
    }
    isDone = task.status == .done

    sessions = resume.sessions.map { session in
      SessionRow(
        id: session.key,
        status: Self.status(session.state),
        agent: AgentBadge(agent: session.agent).name,
        state: session.state.word,
        lastActive: RelativeTime.spoken(session.lastEventMs, now: now),
        resumeCommand: session.resumeCommand
      )
    }

    var seen: [ActivityRowID: Int] = [:]
    let ids = detail.timeline.map { entry in
      let first = ActivityRowID(tsMs: entry.tsMs, sessionKey: entry.sessionKey, ordinal: 0)
      defer { seen[first, default: 0] += 1 }
      return ActivityRowID(tsMs: entry.tsMs, sessionKey: entry.sessionKey, ordinal: seen[first, default: 0])
    }
    activity = zip(ids, detail.timeline).reversed().map { id, entry in
      ActivityRow(
        id: id,
        marker: Self.marker(entry.kind),
        who: Self.who(entry, agentNames: agentNames),
        action: Self.action(entry),
        text: Self.text(entry),
        time: AbsoluteTime.short(entry.tsMs, now: now, timeZone: timeZone)
      )
    }

    branch = resume.branch
    worktree = resume.worktree.map(Self.abbreviatingHome)
    agents = card.agents.isEmpty ? nil : ListFormatter.localizedString(byJoining: card.agents.map(\.name))
    latestNote = resume.latestNote?.text
    latestNoteSource = resume.latestNote.map { note in
      let who = note.sessionKey.flatMap { agentNames[$0] ?? Self.agentName(fromKey: $0) } ?? "You"
      return "\(who) · \(RelativeTime.short(note.tsMs, now: now))"
    }
    updated = RelativeTime.spoken(task.updatedMs, now: now)
    let creator = detail.timeline.first { $0.kind == .created }.map { Self.who($0, agentNames: agentNames) }
    created =
      AbsoluteTime.withTime(task.createdMs, now: now, timeZone: timeZone)
      + (creator.map { " by \($0 == "You" ? "you" : $0)" } ?? "")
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
    case .created, .claimed, .released, .unblocked, .reopened, .intentEdited, .nextStepEdited: .op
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
    case .intentEdited: cleared ? "cleared the intent" : "set the intent"
    case .nextStepEdited: cleared ? "cleared the next step" : "set the next step"
    case .sessionStarted: "started"
    case .sessionWorking: "started working"
    case .sessionNeedsInput: "needed your input"
    case .sessionIdle: "went idle"
    case .sessionEnded: "ended"
    case .lastActivity: "was last active"
    }
  }

  /// Session rows read "Claude 7f3a"; ops read "You" for the user or terminal, else the agent.
  static func who(_ entry: TimelineEntry, agentNames: [String: String]) -> String {
    let agent = entry.agent.map { AgentBadge(agent: $0).name }
      ?? entry.sessionKey.flatMap { agentNames[$0] ?? agentName(fromKey: $0) }
    switch entry.kind {
    case .sessionStarted, .sessionWorking, .sessionNeedsInput, .sessionIdle, .sessionEnded, .lastActivity:
      let short = entry.sessionKey.map { String($0.split(separator: ":", maxSplits: 1).last ?? "").prefix(4) }
      return [agent ?? "Session", short.map(String.init)].compactMap { $0 }.filter { !$0.isEmpty }
        .joined(separator: " ")
    default:
      if entry.by == "user" { return "You" }
      return agent ?? (entry.sessionKey == nil ? "You" : "An agent")
    }
  }

  /// Op text, the session title on a session's start row, or what a session waited on.
  static func text(_ entry: TimelineEntry) -> String? {
    switch entry.kind {
    case .sessionEnded, .lastActivity, .sessionWorking, .sessionIdle, .created, .claimed, .released, .unblocked,
      .done, .reopened:
      return nil
    case .sessionStarted, .sessionNeedsInput, .note, .blocked, .intentEdited, .nextStepEdited:
      return entry.text.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    }
  }

  static func ago(_ prefix: String, _ ms: UInt64, now: UInt64) -> String {
    "\(prefix) \(RelativeTime.short(ms, now: now)) ago".replacingOccurrences(of: "now ago", with: "just now")
  }

  static func agentName(fromKey key: String) -> String? {
    key.split(separator: ":", maxSplits: 1).first.map { AgentBadge(agent: String($0)).name }
  }

  static func abbreviatingHome(_ path: String) -> String {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    return path == home || path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
  }
}

public enum AbsoluteTime {
  public static func short(_ ms: UInt64, now: UInt64, timeZone: TimeZone = .current) -> String {
    let date = Date(timeIntervalSince1970: Double(ms) / 1_000)
    let calendar = calendar(timeZone)
    let nowDate = Date(timeIntervalSince1970: Double(now) / 1_000)
    if calendar.isDate(date, inSameDayAs: nowDate) { return format(date, "HH:mm", timeZone) }
    if let days = calendar.dateComponents([.day], from: date, to: nowDate).day, days < 7, days >= 0 {
      return format(date, "EEE", timeZone)
    }
    return format(date, "MMM d", timeZone)
  }

  /// "Thu 14:20" this week, "Dec 3 14:20" older, "14:20" today.
  public static func withTime(_ ms: UInt64, now: UInt64, timeZone: TimeZone = .current) -> String {
    let day = short(ms, now: now, timeZone: timeZone)
    let time = format(Date(timeIntervalSince1970: Double(ms) / 1_000), "HH:mm", timeZone)
    return day == time ? time : "\(day) \(time)"
  }

  private static func calendar(_ timeZone: TimeZone) -> Calendar {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = timeZone
    return calendar
  }

  private static func format(_ date: Date, _ pattern: String, _ timeZone: TimeZone) -> String {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.timeZone = timeZone
    formatter.dateFormat = pattern
    return formatter.string(from: date)
  }
}

extension String {
  var nilIfEmpty: String? { isEmpty ? nil : self }
}
