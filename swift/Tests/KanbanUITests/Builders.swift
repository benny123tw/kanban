import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

func session(
  _ id: String,
  agent: String = "codex",
  state: SessionState = .idle,
  last: UInt64 = 0,
  branch: String? = nil,
  blocked: String? = nil,
  resume: String? = nil,
  halfDone: Bool = false,
  next: String? = nil,
  cwd: String? = nil,
  ended: Bool = false,
  task: String? = nil
) -> SessionView {
  SessionView(
    key: "\(agent):\(id)", agent: agent, cwd: cwd ?? "/tmp/\(id)", repo: nil,
    worktree: nil, branch: branch, state: state, ended: ended, halfDone: halfDone, title: "Session \(id)",
    intent: nil, nextStep: next, blockedReason: blocked, startedMs: 0, lastEventMs: last,
    resumeCommand: resume, taskId: task, assignment: task == nil ? .unassigned : .claimed
  )
}

func task(
  _ id: String,
  _ rollup: TaskRollup,
  updated: UInt64 = 0,
  created: UInt64 = 0,
  sessions: [SessionView] = [],
  blocked: String? = nil,
  done: UInt64? = nil,
  bindings: [TaskBinding] = [],
  activity: [TaskNote] = [],
  next: NextStep? = nil,
  intent: String? = nil,
  pinned: Bool = false,
  snoozedUntil: UInt64? = nil,
  issue: TaskIssue? = nil,
  suggestion: IssueSuggestion? = nil
) -> TaskView {
  let status: TaskStatus =
    switch rollup {
    case .done: .done
    case .blocked: .blocked
    default: .open
    }
  return TaskView(
    id: id, title: "Task \(id)", status: status, rollup: rollup, blockedReason: blocked, createdMs: created,
    updatedMs: updated, doneMs: done, bindings: bindings, activity: activity, sessions: sessions,
    intent: intent.map { Intent(text: $0, source: .firstPrompt, tsMs: created) }, nextStep: next,
    pinned: pinned, snoozedUntilMs: snoozedUntil, issue: issue, suggestion: suggestion
  )
}

func snapshot(
  now: UInt64 = 1_000_000_000, tasks: [TaskView], archived: [TaskView] = [], unassigned: [SessionView] = [],
  dismissed: [SessionView] = [], bad: UInt64 = 0, catchUp: [CatchUpEntry] = [], issueServers: [IssueServer] = []
) -> BoardSnapshot {
  BoardSnapshot(
    nowMs: now, tasks: tasks, unassigned: unassigned, badEventLines: bad, badTaskLines: 0, archivedTasks: archived,
    dismissed: dismissed, catchUp: catchUp,
    linkedTasks: Dictionary(tasks.compactMap { $0.issue.map { ($0.system, 1) } }, uniquingKeysWith: +),
    candidateTasks: Dictionary(tasks.compactMap { $0.suggestion.map { ($0.system, 1) } }, uniquingKeysWith: +),
    issueServers: issueServers)
}

func detail(
  _ task: TaskView, now: UInt64 = 0, timeline: [TimelineEntry] = [], intent: String? = nil,
  note: LatestNote? = nil, next: NextStep? = nil, branch: String? = nil, worktree: String? = nil,
  recap: Recap? = nil, sessions: [SessionView]? = nil, handoff: String = ""
) -> TaskDetail {
  TaskDetail(
    nowMs: now, task: task,
    resume: ResumeContext(
      intent: intent.map { Intent(text: $0, source: .firstPrompt, tsMs: 0) },
      latestNote: note, nextStep: next, branch: branch, worktree: worktree,
      sessions: sessions ?? [], recap: recap),
    timeline: timeline, handoff: handoff)
}

/// A pull-mode model that has refreshed once. The directory only has to exist unless a reader uses its logs.
@MainActor
func makeModel(
  in existing: URL? = nil, defaults: UserDefaults = .standard,
  copyText: (@MainActor (String) -> Void)? = nil,
  readSnapshot: @escaping @Sendable (Board) throws -> BoardSnapshot = { try $0.snapshot() },
  readDetail: @escaping @Sendable (Board, DetailTarget) throws -> LoadedDetail = { try $0.detail(of: $1) }
) async throws -> (BoardModel, URL) {
  let directory: URL
  if let existing {
    directory = existing
  } else {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  }
  let model: BoardModel
  if let copyText {
    model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: readSnapshot,
      readDetail: readDetail, copyText: copyText, defaults: defaults)
  } else {
    model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: readSnapshot,
      readDetail: readDetail, defaults: defaults)
  }
  await model.refresh()
  return (model, directory)
}

@MainActor
final class Flag {
  var isSet = false
}

func times(_ zone: String = "America/New_York", locale: String = "en_US") throws -> SnoozeTimes {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: zone))
  return SnoozeTimes(calendar: calendar, locale: Locale(identifier: locale))
}

/// The space before AM and the word between a date and its time depend on the version of macOS.
func plain(_ text: String) -> String {
  text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{A0}", with: " ")
    .replacingOccurrences(of: " at ", with: ", ")
}

func catchUpEntry(
  _ subject: SeenSubject, _ group: CatchUpGroup, changed: UInt64 = 1, _ changes: [CatchUpChange] = [], more: UInt64 = 0
) -> CatchUpEntry {
  CatchUpEntry(
    subject: subject, group: group, changedMs: changed, changes: changes, moreChanges: more,
    marks: [SeenMark(source: source(of: subject), throughMs: changed)])
}

private func source(of subject: SeenSubject) -> SeenSource {
  switch subject {
  case .task(let id): .task(id: id)
  case .session(let key): .session(key: key)
  }
}

func catchUpChange(_ kind: CatchUpChangeKind, _ text: String? = nil, agent: String? = "claude") -> CatchUpChange {
  CatchUpChange(kind: kind, text: text, agent: agent)
}

/// Adapts a read of one task to the model's. Sessions are read from the logs.
func taskReads(
  _ read: @escaping @Sendable (Board, String) throws -> TaskDetail
) -> @Sendable (Board, DetailTarget) throws -> LoadedDetail {
  { board, target in
    switch target {
    case .task(let taskID): .task(try read(board, taskID))
    case .session: try board.detail(of: target)
    }
  }
}

func taskReads(
  _ read: @escaping @Sendable (Board, String, UInt64) throws -> TaskDetail
) -> @Sendable (Board, DetailTarget, UInt64) throws -> LoadedDetail {
  { board, target, revision in
    switch target {
    case .task(let taskID): .task(try read(board, taskID, revision))
    case .session: try board.detail(of: target, at: revision)
    }
  }
}

/// Writes logs whose timestamps are relative to now, so working and needs-input sessions stay live.
enum LiveFixture {
  static func write(to directory: URL) throws {
    let now = UInt64(Date().timeIntervalSince1970 * 1_000)
    func at(_ secondsAgo: UInt64) -> UInt64 { now - secondsAgo * 1_000 }
    let events = [
      #"{"ts_ms":\#(at(30)),"agent":"codex","session_id":"needs","event":"UserPromptSubmit","detail":{"prompt":"Run the suite"}}"#,
      #"{"ts_ms":\#(at(20)),"agent":"codex","session_id":"needs","event":"PermissionRequest","detail":{"tool_description":"Run tests"}}"#,
      #"{"ts_ms":\#(at(5)),"agent":"codex","session_id":"busy","event":"UserPromptSubmit","detail":{"prompt":"Build it"}}"#,
      #"{"ts_ms":\#(at(1_200)),"agent":"codex","session_id":"old","event":"UserPromptSubmit","detail":{"prompt":"Long job"}}"#,
      #"{"ts_ms":\#(at(120)),"agent":"codex","session_id":"idle","event":"UserPromptSubmit","detail":{"prompt":"Draft docs"}}"#,
      #"{"ts_ms":\#(at(60)),"agent":"codex","session_id":"idle","event":"Stop","detail":{"last_message":"Drafted.\nNEXT: write docs"}}"#,
      #"{"ts_ms":\#(at(200)),"agent":"codex","session_id":"blk","event":"UserPromptSubmit","detail":{"prompt":"Wire CI"}}"#,
      #"{"ts_ms":\#(at(190)),"agent":"codex","session_id":"blk","event":"Stop","detail":{"last_message":"Need a label."}}"#,
      #"{"ts_ms":\#(at(10)),"agent":"codex","session_id":"loose","event":"SessionStart"}"#,
    ]
    let t = at(300)
    let tasks = [
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-1","text":"Needs input task"}"#,
      #"{"ts_ms":\#(t),"op":"claim","task":"KAN-1","session":"codex:needs"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-2","text":"Blocked task"}"#,
      #"{"ts_ms":\#(t),"op":"claim","task":"KAN-2","session":"codex:blk"}"#,
      #"{"ts_ms":\#(t + 1),"op":"block","task":"KAN-2","text":"Need a runner label"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-3","text":"Working task"}"#,
      #"{"ts_ms":\#(t),"op":"claim","task":"KAN-3","session":"codex:busy"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-4","text":"Stale task"}"#,
      #"{"ts_ms":\#(t),"op":"claim","task":"KAN-4","session":"codex:old"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-5","text":"Idle task"}"#,
      #"{"ts_ms":\#(t),"op":"claim","task":"KAN-5","session":"codex:idle"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-6","text":"Open task"}"#,
      #"{"ts_ms":\#(t),"op":"create","task":"KAN-7","text":"Done task"}"#,
      #"{"ts_ms":\#(t + 1),"op":"done","task":"KAN-7"}"#,
    ]
    try (events.joined(separator: "\n") + "\n").write(
      to: directory.appendingPathComponent("events.jsonl"), atomically: true, encoding: .utf8)
    try (tasks.joined(separator: "\n") + "\n").write(
      to: directory.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
  }

  static func makeDirectory() throws -> URL {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    try write(to: directory)
    return directory
  }
}

/// A board whose KAN-1 has one Claude session. Its transcript sits outside the data directory, as
/// an agent's does, so rewriting it changes no Kanban log.
struct RecapFixture {
  let root: URL
  var data: URL { root.appendingPathComponent("data") }
  var transcript: URL { root.appendingPathComponent("s1.jsonl") }

  init(recap: String) throws {
    root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
    try writeRecap(recap)
    try #"{"ts_ms":10,"agent":"claude","session_id":"s1","event":"SessionStart","transcript_path":"\#(transcript.path)"}"#
      .write(to: data.appendingPathComponent("events.jsonl"), atomically: true, encoding: .utf8)
    try """
      {"ts_ms":1,"op":"create","task":"KAN-1","text":"Fix login"}
      {"ts_ms":2,"op":"claim","task":"KAN-1","session":"claude:s1"}
      """.write(to: data.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
  }

  func writeRecap(_ text: String) throws {
    try #"{"type":"system","subtype":"away_summary","content":"\#(text)","timestamp":"2026-12-04T08:00:00Z"}"#
      .write(to: transcript, atomically: true, encoding: .utf8)
  }
}
