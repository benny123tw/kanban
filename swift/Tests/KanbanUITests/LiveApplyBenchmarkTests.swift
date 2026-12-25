import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Run with `KANBAN_BENCH=1`. `KANBAN_BENCH_ROUNDS` sets the number of rounds per case, `KANBAN_BENCH_TIMELINE` the
/// length of the open task's timeline, and `KANBAN_BENCH_CASE` keeps only the cases whose name contains it.
extension PaletteWindowTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["KANBAN_BENCH"] != nil))
  func applyLiveRevisionBenchmark() async throws {
    _ = NSApplication.shared
    let environment = ProcessInfo.processInfo.environment
    let rounds = Int(environment["KANBAN_BENCH_ROUNDS"] ?? "") ?? 5
    let only = environment["KANBAN_BENCH_CASE"]
    let board = LiveBenchBoard(start: wallMs(), timeline: Int(environment["KANBAN_BENCH_TIMELINE"] ?? "") ?? 300)
    let directory = try TemporaryDirectory().url
    defer { try? FileManager.default.removeItem(at: directory) }

    func cpuTime() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }
    func milliseconds(_ duration: Duration) -> Double {
      Double(duration.components.seconds) * 1e3 + Double(duration.components.attoseconds) / 1e15
    }

    let projectionCosts = board.round().map { snapshot in
      let (start, startInstructions) = (cpuTime(), retiredInstructions())
      let whole = BoardProjection(snapshot: snapshot)
      let (middle, middleInstructions) = (cpuTime(), retiredInstructions())
      _ = BoardProjection(snapshot: snapshot.narrowed(to: LiveBenchBoard.scope, in: whole.index))
      return (
        whole: LiveBenchCost(
          wall: 0, cpu: middle - start, instructions: Double(middleInstructions - startInstructions) / 1e6),
        scoped: LiveBenchCost(
          wall: 0, cpu: cpuTime() - middle, instructions: Double(retiredInstructions() - middleInstructions) / 1e6)
      )
    }
    print(
      "Live apply projection: whole board \(LiveBenchCost.format(median(projectionCosts.map(\.whole.cpu))))"
        + ", \(String(format: "%.1f", median(projectionCosts.map(\.whole.instructions)))) M instructions"
        + "; scoped \(LiveBenchCost.format(median(projectionCosts.map(\.scoped.cpu))))"
        + ", \(String(format: "%.1f", median(projectionCosts.map(\.scoped.instructions)))) M instructions")

    for hosted in [false, true] {
      let model = BoardModel(
        dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.published(at: 0) },
        readLiveDetail: { _, target, revision in try board.detail(of: target, at: revision) },
        notificationSink: FakeNotificationSink(), defaults: MemoryDefaults())
      await model.startLive()
      let observer = try #require(model.liveObserver)
      let keymap = TemporaryKeymap()
      let window = SwitchingWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1_440, height: 900), styleMask: [.titled, .fullSizeContentView],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      let host = NSHostingView(rootView: BoardWindowView(model: model).environment(keymap.keymap))
      host.sizingOptions = []
      if hosted { window.contentView = host }

      let clock = ContinuousClock()
      func render() {
        guard hosted else { return }
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()
        CATransaction.flush()
      }
      /// Counts the main thread's CPU from the start of `change` until the window has drawn what it changed.
      func measure(_ change: () async throws -> Void) async throws -> LiveBenchCost {
        let instructions = retiredInstructions()
        let cpu = cpuTime()
        let start = clock.now
        try await change()
        if hosted { await window.update() }
        render()
        return LiveBenchCost(
          wall: milliseconds(clock.now - start), cpu: cpuTime() - cpu,
          instructions: Double(retiredInstructions() - instructions) / 1e6)
      }
      /// Ends once the model shows the revision and has read the open detail at it. The detail is read off the main
      /// thread, so the wait for it costs the main thread nothing.
      func apply(_ snapshot: BoardSnapshot) async throws -> LiveBenchCost {
        let revision = board.publish(snapshot)
        return try await measure {
          try observer.onChange(revision: revision, snapshot: snapshot)
          let deadline = clock.now + .seconds(10)
          while model.projection?.nowMs != snapshot.nowMs
            || (model.openTaskID != nil && !board.readDetail(at: revision))
          {
            try #require(clock.now < deadline, "revision \(revision) was not applied")
            try await Task.sleep(for: .microseconds(100))
          }
          // The model takes the read on the main actor after the read returns.
          if model.openTaskID != nil { try await Task.sleep(for: .microseconds(500)) }
        }
      }

      _ = try await apply(board.base())
      if hosted {
        await window.update()
        render()
      }
      for scope in [nil, LiveBenchBoard.scope] {
        model.choose(scope)
        for openTask in [nil, LiveBenchBoard.openTask] {
          let name =
            "\(hosted ? "window" : "model only"), \(scope == nil ? "all projects" : "one project"),"
            + " \(openTask == nil ? "board" : "task detail")"
          if let only, !name.contains(only) { continue }
          if let openTask { await model.open(openTask) } else { model.closeDetail() }
          for _ in 0..<5 { _ = try await apply(board.base()) }
          var floors: [LiveBenchCost] = []
          var touches: [LiveBenchCost] = []
          var moves: [LiveBenchCost] = []
          var roundMedians: [Double] = []
          for _ in 0..<rounds {
            var round: [LiveBenchCost] = []
            for (kind, snapshot) in zip(board.kinds, board.round()) {
              let cost = try await apply(snapshot)
              #expect(LiveBenchBoard.shows(snapshot, in: model))
              switch kind {
              case .touch: round.append(cost)
              case .move: moves.append(cost)
              }
            }
            touches += round
            roundMedians.append(median(round.map(\.cpu)))
            floors.append(try await measure {})
          }
          print(
            "Live apply \(name): touch CPU \(LiveBenchCost.format(median(touches.map(\.cpu))))"
              + ", \(String(format: "%.1f", median(touches.map(\.instructions)))) M instructions"
              + " (round medians \(LiveBenchCost.format(roundMedians.min() ?? 0))–\(LiveBenchCost.format(roundMedians.max() ?? 0)))"
              + ", wall \(LiveBenchCost.format(median(touches.map(\.wall))))"
              + "; move CPU \(LiveBenchCost.format(median(moves.map(\.cpu))))"
              + ", \(String(format: "%.1f", median(moves.map(\.instructions)))) M instructions"
              + ", wall \(LiveBenchCost.format(median(moves.map(\.wall))))"
              + "; floor CPU \(LiveBenchCost.format(median(floors.map(\.cpu))))")
        }
      }
      await model.stopLive()
      window.close()
    }
  }
}

private func median(_ values: [Double]) -> Double {
  let sorted = values.sorted()
  return sorted.isEmpty ? 0 : sorted[sorted.count / 2]
}

/// The instructions the calling thread has retired. Unlike its CPU time, other work on a busy machine does not inflate
/// this count.
private func retiredInstructions() -> UInt64 {
  var counts: (instructions: UInt64, cycles: UInt64) = (0, 0)
  _ = withUnsafeMutableBytes(of: &counts) { threadSelfCounts(1, $0.baseAddress!, $0.count) }
  return counts.instructions
}

@_silgen_name("thread_selfcounts")
private func threadSelfCounts(_ kind: Int32, _ counts: UnsafeMutableRawPointer, _ size: Int) -> Int32

private struct LiveBenchCost {
  let wall: Double
  let cpu: Double
  let instructions: Double

  static func format(_ milliseconds: Double) -> String { String(format: "%.2f ms", milliseconds) }
}

/// 150 tasks and 40 sessions in three projects. Most revisions move only one working session's last event, as each tool
/// call of a running agent does; a few move another task between columns.
private final class LiveBenchBoard: @unchecked Sendable {
  enum Kind { case touch, move }

  static let scope = BoardScope.project(id: "acme")
  static let openTask = "KAN-20"
  static let touchedTask = "KAN-12"
  static let movedTask = "KAN-16"
  private static let projects = ["acme", "tools", "docs"]
  private static let repositories = [
    Repository(id: "/src/acme/web/.git", name: "web", folder: "/src/acme/web", projectId: "acme"),
    Repository(id: "/src/acme/api/.git", name: "api", folder: "/src/acme/api", projectId: "acme"),
    Repository(id: "/src/tools/.git", name: "tools", folder: "/src/tools", projectId: "tools"),
    Repository(id: "/src/infra/.git", name: "infra", folder: "/src/infra", projectId: "tools"),
    Repository(id: "/src/docs/.git", name: "docs", folder: "/src/docs", projectId: "docs"),
    Repository(id: "/src/dotfiles/.git", name: "dotfiles", folder: "/src/dotfiles", projectId: nil),
  ]

  let kinds: [Kind] = Array(repeating: .touch, count: 6) + [.move] + Array(repeating: .touch, count: 6) + [.move]
  private let start: UInt64
  private let timeline: Int
  private let lock = NSLock()
  private var revision: UInt64 = 1_000_000
  private var step: UInt64 = 0
  private var moved = false
  private var snapshots: [UInt64: BoardSnapshot] = [:]
  private var detailRead: UInt64 = 0

  init(start: UInt64, timeline: Int) {
    self.start = start
    self.timeline = timeline
  }

  func base() -> BoardSnapshot {
    lock.withLock {
      step += 1
      return snapshot(step: step, moved: moved)
    }
  }

  func round() -> [BoardSnapshot] {
    lock.withLock {
      kinds.map { kind in
        step += 1
        if kind == .move { moved.toggle() }
        return snapshot(step: step, moved: moved)
      }
    }
  }

  func publish(_ snapshot: BoardSnapshot) -> UInt64 {
    lock.withLock {
      revision += 1
      snapshots[revision] = snapshot
      return revision
    }
  }

  func published(at revision: UInt64) -> BoardSnapshot {
    lock.withLock { snapshots[revision] ?? snapshot(step: 0, moved: false) }
  }

  func detail(of target: DetailTarget, at revision: UInt64) throws -> LoadedDetail {
    guard case .task(let taskID) = target, let snapshot = lock.withLock({ snapshots[revision] }),
      let task = snapshot.tasks.first(where: { $0.id == taskID })
    else { throw BoardError.NotFound(message: "\(target) at \(revision)") }
    let kinds: [TimelineEntryKind] = [.sessionWorking, .sessionIdle, .note, .sessionNeedsInput]
    let entries = (0..<timeline).map { index in
      TimelineEntry(
        tsMs: start - UInt64(index) * 30_000, kind: kinds[index % kinds.count],
        text: "Entry \(index) of \(taskID), with a prompt or a reply that runs on for a while.",
        sessionKey: task.sessions.isEmpty ? nil : task.sessions[index % task.sessions.count].key, agent: "claude",
        by: nil)
    }
    let detail = KanbanUITests.detail(
      task, now: snapshot.nowMs, timeline: entries, intent: task.intent?.text, next: task.nextStep,
      branch: "feat/\(taskID)", sessions: task.sessions, handoff: "Continue \(taskID)")
    lock.withLock { detailRead = max(detailRead, revision) }
    return .task(detail)
  }

  func readDetail(at revision: UInt64) -> Bool {
    lock.withLock { detailRead >= revision }
  }

  @MainActor
  static func shows(_ snapshot: BoardSnapshot, in model: BoardModel) -> Bool {
    let touched = snapshot.tasks.first { $0.id == touchedTask }
    let card = model.projection?.cards(in: .working).first { $0.id == touchedTask }
    let moved = snapshot.tasks.first { $0.id == movedTask }.map { BoardColumn(rollup: $0.rollup) }
    return card?.updatedMs == touched?.updatedMs && model.projection?.column(of: movedTask) == moved
  }

  /// Each step is one pass of the live worker, 150 ms after the one before.
  private func snapshot(step: UInt64, moved: Bool) -> BoardSnapshot {
    let now = start + step * 150
    var tasks: [TaskView] = []
    var archived: [TaskView] = []
    var members: [String: (tasks: [String], sessions: [String])] = [:]
    var sessionCount = 0
    for number in 1...170 {
      let id = "KAN-\(number)"
      let project = number % 4 == 3 ? nil : Self.projects[number % 4]
      let repository = Self.repositories.first { $0.projectId == project } ?? Self.repositories[5]
      var rollup: TaskRollup =
        switch number {
        case 1...4: .needsYou
        case 5...8: .blocked
        case 9...16: .working
        case 17...40: .idle
        case 41...55: .stale
        case 56...90: .open
        default: .done
        }
      if id == Self.movedTask, moved { rollup = .needsYou }
      var sessions: [SessionView] = []
      if number <= 50, sessionCount < 30 {
        sessionCount += 1
        let state: SessionState =
          switch rollup {
          case .needsYou: .needsInput
          case .working: .working
          case .stale: .stale
          default: .idle
          }
        let last = id == Self.touchedTask ? now : start - UInt64(number) * 45_000
        var view = session(
          "s\(number)", agent: number.isMultiple(of: 2) ? "claude" : "codex", state: state, last: last,
          branch: "feat/\(number)", blocked: rollup == .needsYou ? "Allow the build to run?" : nil,
          resume: "claude --resume s\(number)", task: id)
        view.repoId = repository.id
        sessions.append(view)
      }
      let updated = sessions.map(\.lastEventMs).max() ?? start - UInt64(number) * 60_000
      var view = task(
        id, rollup, updated: updated, created: start - 86_400_000, sessions: sessions,
        blocked: rollup == .blocked ? "Waiting for the API keys" : nil,
        done: rollup == .done ? start - UInt64(number) * 3_600_000 : nil,
        next: NextStep(text: "Next step for \(id)", source: .sessionTurn, agent: "claude", tsMs: start),
        intent: "What \(id) sets out to do, in a sentence of ordinary length.")
      view.title = "Task \(number) with a title of ordinary length"
      view.projectIds = project.map { [$0] } ?? []
      switch number {
      case 2, 60: view.snoozedUntilMs = start + UInt64(number) * 3_600_000
      case 10: view.issue = taskIssue("ACME-10", readMs: start - 1_200_000, problem: .noAnswer)
      case 30, 120: view.issue = taskIssue("ACME-\(number)", readMs: start - 7_200_000)
      default: break
      }
      if number > 150 {
        view.archivedMs = start - 86_400_000
        archived.append(view)
      } else {
        tasks.append(view)
      }
      for scope in project.map({ [$0] }) ?? Self.projects {
        members[scope, default: ([], [])].tasks.append(id)
      }
    }
    func loose(_ prefix: String, _ count: Int) -> [SessionView] {
      (0..<count).map { index in
        var view = session(
          "\(prefix)\(index)", agent: "claude", state: .idle, last: start - UInt64(index) * 300_000,
          branch: "spike/\(index)", ended: index.isMultiple(of: 2))
        view.repoId = Self.repositories[index % Self.repositories.count].id
        if let project = Self.repositories[index % Self.repositories.count].projectId {
          members[project, default: ([], [])].sessions.append(view.key)
        }
        return view
      }
    }
    let unassigned = loose("u", 6)
    let dismissed = loose("d", 4)
    let catchUp = (1...15).map { number in
      catchUpEntry(
        .task(id: "KAN-\(number * 3)"), [.needsYou, .working, .finished, .other][number % 4], changed: start,
        [catchUpChange(.noted, "Changed \(number)")])
    }
    var board = KanbanUITests.snapshot(
      now: now, tasks: tasks, archived: archived, unassigned: unassigned, dismissed: dismissed, catchUp: catchUp)
    board.projects = [
      Project(id: "acme", name: "Acme web", favorite: true), Project(id: "tools", name: "Internal tools", favorite: false),
      Project(id: "docs", name: "Docs", favorite: false),
    ]
    board.repositories = Self.repositories
    board.scopes =
      members.map { ScopeMembers(scope: .project(id: $0.key), taskIds: $0.value.tasks, sessionKeys: $0.value.sessions) }
      + Self.repositories.map { repository in
        let members = repository.projectId.flatMap { members[$0] } ?? ([], [])
        return ScopeMembers(scope: .repository(id: repository.id), taskIds: members.tasks, sessionKeys: members.sessions)
      }
    board.notificationIds = tasks.filter { $0.rollup == .needsYou }.map { "task-needs-input:\($0.id)" }
    return board
  }
}
