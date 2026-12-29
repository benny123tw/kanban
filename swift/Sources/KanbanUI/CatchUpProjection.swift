import Foundation
import KanbanBindings

public struct CatchUpRow: Identifiable, Hashable, Sendable {
  public let id: DetailTarget
  public let title: String
  public let status: StatusKind
  public let agent: AgentBadge?
  public let changedMs: UInt64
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
  init(_ entry: CatchUpEntry, task: TaskView, now: UInt64) {
    self.init(
      entry, title: task.title, status: BoardColumn(rollup: task.rollup).status, agent: nil,
      nextStep: entry.group == .finished ? TaskCard.nextStep(task) : nil, now: now)
  }

  init(_ entry: CatchUpEntry, session: SessionView, now: UInt64) {
    self.init(
      entry, title: session.title, status: DetailProjection.status(session.state),
      agent: AgentBadge(agent: session.agent), nextStep: nil, now: now)
  }

  private init(
    _ entry: CatchUpEntry, title: String, status: StatusKind, agent: AgentBadge?, nextStep: String?, now: UInt64
  ) {
    id = DetailTarget(entry.subject)
    self.title = title
    // The board calls a session stale while its question is still open, but the row sits under Needs you.
    self.status = entry.group == .needsYou && status != .blocked ? .needsYou : status
    self.agent = agent
    changedMs = entry.changedMs
    let taskID: String? = if case .task(let id) = entry.subject { id } else { nil }
    lines =
      entry.changes.map { Self.line($0, task: taskID, now: now) }
      + (entry.moreChanges == 0 ? [] : ["\(entry.moreChanges) more changes"])
      + [nextStep].compactMap(\.self)
    marks = entry.marks
  }

  /// `task` is the row's, which decides who a shared worktree's line names.
  static func line(_ change: CatchUpChange, task: String? = nil, now: UInt64) -> String {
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
    case .pull: change.pull.map(line) ?? ""
    case .warning: change.warning.map { line($0, agent: agent, task: task, now: now) } ?? ""
    }
  }

  static func line(_ news: WarningNews, agent: String?, task: String?, now: UInt64) -> String {
    typealias W = WarningWords
    switch news {
    case .sharedWorktree(let worktree, let started, let working):
      let path = W.path(worktree)
      guard task != nil, started.taskId == task else {
        return "\(W.sentence(W.session(started))) started working in the same worktree, \(path)"
      }
      let other =
        working.taskId == task
        ? W.agent(working.agent)
        : working.taskId.map { "\($0)’s \(W.agent(working.agent))" } ?? W.session(working)
      return "\(W.agent(started.agent)) started working where \(other) is working, \(path)"
    case .sharedWorktreeEnded(let worktree, let first, let second, let startMs, let endMs):
      let who = first == second ? "Two \(W.agent(first)) sessions" : "\(W.agent(first)) and \(W.agent(second))"
      return "\(who) worked in \(W.path(worktree)) at the same time, \(AbsoluteTime.span(startMs, endMs, now: now))"
    case .branchChanged(let worktree, let agent, let from, let to):
      return "The branch in \(W.path(worktree)) changed from \(from) to \(W.branch(to)) during "
        + "\(W.agent(agent))’s turn"
    case .doneUncommitted(let worktree, let files, let moreWorktrees):
      let more = moreWorktrees == 0 ? "" : ", and more in \(W.count(Int(moreWorktrees), "other worktree"))"
      let what = "with \(W.count(Int(files), "uncommitted file")) in \(W.path(worktree))\(more)"
      return agent.map { "\($0) marked it done \(what)" } ?? "Marked done \(what)"
    }
  }

  static func line(_ change: PullChange) -> String {
    let pull = PullRequest.shortKey(change.number, on: change.host, sharesNumber: change.sharesNumber)
    return switch change.news {
    case .checksFailed(let checks):
      "\(pull): \(checks.count) \(checks.count == 1 ? "check" : "checks") failed: \(checks.joined(separator: ", "))"
    case .changesRequested(let reviewer): "\(reviewer) asked for changes on \(pull)"
    case .conflicts(let targetBranch): "\(pull): conflicts with \(targetBranch)"
    case .merged: "\(pull) was merged"
    case .closed: "\(pull) was closed"
    case .approved(let reviewer): "\(reviewer) approved \(pull)"
    case .checksPassed: "\(pull): every check passed"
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
