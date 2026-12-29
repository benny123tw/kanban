import Foundation
import KanbanBindings

/// Words with paths and branch names in them, which the detail and the Done sheet set in a monospaced font
struct CodeText: Hashable, Sendable, ExpressibleByStringInterpolation {
  enum Part: Hashable, Sendable {
    case words(String)
    case code(String)
  }

  struct StringInterpolation: StringInterpolationProtocol {
    var parts: [Part] = []

    init(literalCapacity: Int, interpolationCount: Int) {}

    mutating func appendLiteral(_ literal: String) {
      if !literal.isEmpty { parts.append(.words(literal)) }
    }

    mutating func appendInterpolation(_ words: String) { parts.append(.words(words)) }

    mutating func appendInterpolation(code: String) { parts.append(.code(code)) }
  }

  let parts: [Part]

  init(stringLiteral value: String) { parts = [.words(value)] }

  init(stringInterpolation: StringInterpolation) { parts = stringInterpolation.parts }

  var plain: String {
    parts.map {
      switch $0 {
      case .words(let text), .code(let text): text
      }
    }.joined()
  }
}

struct ChangedFileList: Hashable, Sendable {
  struct Line: Hashable, Sendable {
    let marker: String
    let path: String
  }

  static let limit = 5

  let lines: [Line]
  let more: String?

  init(_ files: [ChangedFile]) {
    lines = files.prefix(Self.limit).map { Line(marker: $0.change.marker, path: $0.path) }
    more = files.count > Self.limit ? "and \(files.count - Self.limit) more" : nil
  }
}

extension FileChange {
  var marker: String {
    switch self {
    case .changed: "M"
    case .new: "?"
    case .deleted: "D"
    }
  }
}

/// Never says who switched a branch: Kanban can't tell the agent, the user, and another session apart.
enum WarningWords {
  static func agent(_ agent: String) -> String { AgentBadge(agent: agent).name }

  static func path(_ worktree: String) -> String { DetailProjection.abbreviatingHome(worktree) }

  static func folder(_ worktree: String) -> String { URL(fileURLWithPath: worktree).lastPathComponent }

  static func branch(_ name: String?) -> String { name ?? "a detached HEAD" }

  static func count(_ count: Int, _ noun: String) -> String { "\(count) \(noun)\(count == 1 ? "" : "s")" }

  static func files(_ files: [ChangedFile]?, recorded: UInt32) -> String {
    count(files?.count ?? Int(recorded), "uncommitted file")
  }

  static func session(_ session: WarningSession) -> String {
    session.taskId.map { "\(agent(session.agent)) on \($0)" } ?? "an unassigned \(agent(session.agent)) session"
  }

  /// The other session that the card and the aside name, one of a task before one of none
  static func named(_ others: [WarningSession]) -> WarningSession? {
    others.first { $0.taskId != nil } ?? others.first
  }

  static func sentence(_ text: String) -> String { text.prefix(1).uppercased() + text.dropFirst() }

  /// Only for a folder that no other session shares
  static func together(_ sessions: [WarningSession]) -> (subject: String, pair: Bool) {
    guard sessions.count == 2 else { return ("\(sessions.count) sessions", false) }
    let (first, second) = (agent(sessions[0].agent), agent(sessions[1].agent))
    return first == second ? ("Two \(first) sessions", false) : ("\(first) and \(second)", true)
  }

  static func turns(_ count: Int) -> (open: String, clears: String) {
    count == 2
      ? ("Both turns", "one of them finishes its turn")
      : ("\(count) turns", "all but one of them finish their turns")
  }
}

extension TaskWarning {
  var sinceMs: UInt64 {
    switch self {
    case .sharedWorktree(_, _, _, let sinceMs), .branchChanged(_, _, _, _, _, let sinceMs, _),
      .uncommitted(_, _, _, _, let sinceMs):
      sinceMs
    }
  }

  var worktree: String {
    switch self {
    case .sharedWorktree(let worktree, _, _, _), .branchChanged(let worktree, _, _, _, _, _, _),
      .uncommitted(let worktree, _, _, _, _):
      worktree
    }
  }

  /// The task of the other session that shares the folder, which the card's line and the detail's button open
  var otherTask: String? {
    guard case .sharedWorktree(_, _, let others, _) = self else { return nil }
    return WarningWords.named(others)?.taskId
  }

  var cardText: String {
    typealias W = WarningWords
    switch self {
    case .sharedWorktree(let worktree, let sessions, let others, _):
      let folder = W.folder(worktree)
      guard let other = W.named(others) else {
        let together = W.together(sessions)
        return "\(together.subject) \(together.pair ? "both " : "")working in \(folder)"
      }
      return "\(W.sentence(other.taskId ?? W.session(other))) is also working in \(folder)"
    case .branchChanged(_, _, let agent, _, let to, _, _):
      return "\(W.agent(agent))’s folder is now on \(W.branch(to))"
    case .uncommitted(let worktree, _, let files, let recorded, _):
      return "\(W.files(files, recorded: recorded)) in \(W.folder(worktree))"
    }
  }

  func cardHelp(now: UInt64) -> String {
    typealias W = WarningWords
    let at = AbsoluteTime.withTime(sinceMs, now: now)
    switch self {
    case .sharedWorktree(let worktree, let sessions, let others, _):
      let count = sessions.count + others.count
      let clears = count == 2 ? "one finishes its turn" : "all but one finish their turns"
      return "\(W.turns(count).open) are open in \(W.path(worktree)), so they may change the same files.\n"
        + "Since \(at) · clears when \(clears)"
    case .branchChanged(let worktree, _, let agent, let from, let to, _, _):
      return "The branch in \(W.path(worktree)) changed from \(from) to \(W.branch(to)) during "
        + "\(W.agent(agent))’s turn.\nAt \(at) · Kanban can’t tell who switched it"
    case .uncommitted(let worktree, let branch, let files, let recorded, _):
      let count = W.files(files, recorded: recorded)
      let first =
        files == nil
        ? "\(W.path(worktree)) had \(count) on \(branch) when the task was marked done. The folder didn’t answer, so "
          + "Kanban couldn’t check them again."
        : "\(W.path(worktree)) still has \(count) on \(branch)."
      return "\(first)\nSince \(at) · clears when the folder is clean"
    }
  }

  var worktreeNote: String {
    typealias W = WarningWords
    switch self {
    case .sharedWorktree(_, let sessions, let others, _):
      guard let other = W.named(others) else {
        let together = W.together(sessions)
        return "\(together.subject) \(together.pair ? "both " : "")working"
      }
      return other.taskId.map { "also \($0), \(W.agent(other.agent)) working" } ?? "also \(W.session(other))"
    case .branchChanged(_, _, _, _, let to, _, _):
      return "now on \(W.branch(to))"
    case .uncommitted(_, _, let files, let recorded, _):
      return W.files(files, recorded: recorded) + (files == nil ? ", not checked again" : "")
    }
  }
}

extension TaskCard {
  func spokenWarning() -> [String] {
    guard let warning else { return [] }
    let more = otherWarnings > 0 ? ["and \(WarningWords.count(otherWarnings, "more warning"))"] : []
    return ["warning: \(warning.cardText)"] + more
  }
}

extension DetailProjection {
  public struct WarningBox: Identifiable, Hashable, Sendable {
    public let id: Int
    let title: CodeText
    let body: CodeText
    let files: ChangedFileList?
    let openTask: String?
  }

  public struct WorktreeLine: Hashable, Sendable {
    public let path: String
    public let notes: [String]
  }

  static func warningBoxes(
    _ warnings: [TaskWarning], sessions: [SessionView], dates: AbsoluteTime.Formatter
  ) -> [WarningBox] {
    typealias W = WarningWords
    return warnings.enumerated().map { index, warning in
      let at = dates.withTime(warning.sinceMs)
      let path = W.path(warning.worktree)
      switch warning {
      case .sharedWorktree(_, let mine, let others, _):
        let title: CodeText
        if others.isEmpty {
          let together = W.together(mine)
          let subject = mine.count > 2 ? "\(together.subject) of this task" : together.subject
          title = "\(subject) are \(together.pair ? "both " : "")working in \(code: path)"
        } else {
          let names = W.sentence(ListFormatter.localizedString(byJoining: others.map(W.session)))
          title = "\(names) \(others.count == 1 ? "is" : "are") also working in \(code: path)"
        }
        let turns = W.turns(mine.count + others.count)
        let body: CodeText = """
          \(turns.open) have been open since \(at), so they may change the same files. \
          This clears when \(turns.clears).
          """
        return WarningBox(id: index, title: title, body: body, files: nil, openTask: warning.otherTask)
      case .branchChanged(_, let key, let agent, let from, let to, _, _):
        let title: CodeText =
          to.map { "The branch in \(code: path) changed to \(code: $0)" }
          ?? "The branch in \(code: path) changed to a detached HEAD"
        let during = sessionName(key, agent: agent, among: sessions)
        return WarningBox(
          id: index, title: title,
          body: "It was \(code: from) until \(at), during \(during). Kanban can’t tell who switched it.",
          files: nil, openTask: nil)
      case .uncommitted(_, let branch, let files, let recorded, _):
        let body: CodeText =
          files == nil
          ? """
            That many were there when the task was marked done at \(at), on \(code: branch). \
            The folder didn’t answer, so Kanban couldn’t check them again.
            """
          : """
            The task was marked done at \(at) with changes on \(code: branch) that are still not committed. \
            This clears when the folder is clean, on another branch or gone, after a commit, or once a turn starts \
            there.
            """
        return WarningBox(
          id: index, title: "\(W.files(files, recorded: recorded)) in \(code: path)", body: body,
          files: files.map(ChangedFileList.init), openTask: nil)
      }
    }
  }

  static func sessionName(_ key: String, agent: String, among sessions: [SessionView]) -> String {
    let name = WarningWords.agent(agent)
    let same = sessions.filter { $0.agent == agent }.sorted { ($0.startedMs, $0.key) < ($1.startedMs, $1.key) }
    guard same.count > 1 else { return "\(name)’s session" }
    let ordinals = ["first", "second", "third", "fourth", "fifth"]
    guard let index = same.firstIndex(where: { $0.key == key }), index < ordinals.count else {
      return "a \(name) session"
    }
    return "\(name)’s \(ordinals[index]) session"
  }

  static func worktreeLines(resume: String?, warnings: [TaskWarning]) -> [WorktreeLine] {
    var order = [resume].compactMap { $0?.nilIfEmpty }
    var notes: [String: [String]] = [:]
    for warning in warnings {
      if !order.contains(warning.worktree) { order.append(warning.worktree) }
      notes[warning.worktree, default: []].appendOnce(warning.worktreeNote)
    }
    return order.map { WorktreeLine(path: WarningWords.path($0), notes: notes[$0] ?? []) }
  }

  static func sessionTags(_ warnings: [TaskWarning]) -> [String: [String]] {
    typealias W = WarningWords
    var tags: [String: [String]] = [:]
    for warning in warnings {
      switch warning {
      case .sharedWorktree(_, let mine, let others, _):
        for session in mine {
          let with: String
          if let other = W.named(others) {
            with = other.taskId ?? W.session(other)
          } else {
            let rest = mine.filter { $0.key != session.key }
            with =
              rest.count == 1
              ? (rest[0].agent == session.agent ? "another \(W.agent(session.agent)) session" : W.agent(rest[0].agent))
              : "\(rest.count) other sessions"
          }
          tags[session.key, default: []].appendOnce("Shares the folder with \(with)")
        }
      case .branchChanged(_, let key, _, _, let to, _, _):
        tags[key, default: []].appendOnce("Folder now on \(W.branch(to))")
      case .uncommitted:
        break
      }
    }
    return tags
  }
}

extension [String] {
  /// The views identify these by their text, so a repeat would break their lists.
  fileprivate mutating func appendOnce(_ text: String) {
    if !contains(text) { append(text) }
  }
}

/// The question before a task with uncommitted changes is marked done. `found` goes back to `markDone` as it came,
/// so the `done` op records what the check saw.
struct DoneQuestion: Identifiable, Hashable, Sendable {
  struct Folder: Identifiable, Hashable, Sendable {
    let id: String
    let lead: CodeText
    /// Nil when the folder didn't answer in time, which never reads as clean
    let files: ChangedFileList?
  }

  let taskID: String
  let found: [UncommittedWorktree]

  var id: String { taskID }

  var title: String { "Mark \(taskID) as done?" }

  var folders: [Folder] {
    found.map { worktree in
      let path = WarningWords.path(worktree.worktree)
      let lead: CodeText =
        worktree.files == nil
        ? "\(code: path) on \(code: worktree.branch) wasn’t checked, because it didn’t answer in time."
        : "\(code: path) has changes that are not committed, on \(code: worktree.branch):"
      return Folder(id: worktree.worktree, lead: lead, files: worktree.files.map(ChangedFileList.init))
    }
  }

  /// Only folders with files are recorded, and the card watches only those on a branch other than the default.
  var footnote: String? {
    switch found.count(where: { $0.files != nil && !isDefaultBranch(branch: $0.branch) }) {
    case 0: nil
    case 1: "The task’s card will say so until that folder is clean."
    default: "The task’s card will say so until those folders are clean."
    }
  }
}
