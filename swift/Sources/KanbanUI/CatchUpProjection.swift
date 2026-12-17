import Foundation
import KanbanBindings

/// A task, or a session without one, that changed since the user last looked at it.
public struct CatchUpRow: Identifiable, Hashable, Sendable {
  public let id: DetailTarget
  public let title: String
  public let status: StatusKind
  /// Nil for a task, whose row shows its ID instead.
  public let agent: AgentBadge?
  public let changedMs: UInt64
  /// What happened, newest first, then how much more did, then the next step.
  public let lines: [String]
  let marks: [SeenMark]

  public func accessibilityLabel(now: UInt64) -> String {
    let name = if case .task(let id) = id { id } else { agent?.name ?? "Session" }
    return ([name, title, status.name] + lines + ["changed \(RelativeTime.spoken(changedMs, now: now))"])
      .joined(separator: ", ")
  }
}

public struct CatchUpRowGroup: Identifiable, Hashable, Sendable {
  public let id: CatchUpGroup
  public let rows: [CatchUpRow]
}

extension CatchUpGroup {
  static let displayOrder: [Self] = [.needsYou, .finished, .working, .other]

  var title: String {
    switch self {
    case .needsYou: "Needs you"
    case .finished: "Finished"
    case .working: "Still working"
    case .other: "Other changes"
    }
  }

  var status: StatusKind? {
    switch self {
    case .needsYou: .needsYou
    case .finished: .done
    case .working: .working
    case .other: nil
    }
  }
}

extension CatchUpRow {
  init(_ entry: CatchUpEntry, task: TaskView) {
    self.init(
      entry, title: task.title, status: BoardColumn(rollup: task.rollup).status, agent: nil,
      nextStep: entry.group == .finished ? TaskCard.nextStep(task) : nil)
  }

  init(_ entry: CatchUpEntry, session: SessionView) {
    self.init(
      entry, title: session.title, status: DetailProjection.status(session.state),
      agent: AgentBadge(agent: session.agent), nextStep: nil)
  }

  private init(
    _ entry: CatchUpEntry, title: String, status: StatusKind, agent: AgentBadge?, nextStep: String?
  ) {
    id = DetailTarget(entry.subject)
    self.title = title
    // The board calls a session stale while its question is still open, but the row sits under Needs you.
    self.status = entry.group == .needsYou && status != .blocked ? .needsYou : status
    self.agent = agent
    changedMs = entry.changedMs
    lines =
      entry.changes.map(Self.line)
      + (entry.moreChanges == 0 ? [] : ["\(entry.moreChanges) more changes"])
      + [nextStep].compactMap(\.self)
    marks = entry.marks
  }

  static func line(_ change: CatchUpChange) -> String {
    let agent = change.agent.map { AgentBadge(agent: $0).name }
    let text = change.text.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    func op(_ byAgent: String, _ alone: String) -> String {
      (agent.map { "\($0) \(byAgent)" } ?? alone) + (text.map { ": \($0)" } ?? "")
    }
    let session = agent ?? "A session"
    return switch change.kind {
    case .created: op("created the task", "Created")
    case .noted: op("noted", "Noted")
    case .blocked: op("blocked it", "Blocked")
    case .unblocked: op("unblocked it", "Unblocked")
    case .done: op("marked it done", "Marked done")
    case .reopened: op("reopened it", "Reopened")
    case .sessionWorking: "\(session) started working"
    case .sessionWaiting: text.map { "\(session) is waiting: \($0)" } ?? "\(session) is waiting for your input"
    case .turnEnded: "\(session) finished its turn"
    case .turnStopped: "\(session) stopped before its turn ended"
    case .snoozeEnded: "Snooze ended"
    }
  }
}

extension DetailTarget {
  init(_ subject: SeenSubject) {
    switch subject {
    case .task(let id): self = .task(id)
    case .session(let key): self = .session(key)
    }
  }
}
