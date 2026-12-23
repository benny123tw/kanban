import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Run with `KANBAN_BENCH=1`. `KANBAN_BENCH_SESSIONS` and `KANBAN_BENCH_TIMELINE` set the size of each task's detail,
/// and `KANBAN_BENCH_ROUNDS` the number of times each measurement runs.
extension PaletteWindowTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["KANBAN_BENCH"] != nil))
  func swipeBetweenTaskDetailsBenchmark() async throws {
    _ = NSApplication.shared
    let environment = ProcessInfo.processInfo.environment
    let sessionCount = Int(environment["KANBAN_BENCH_SESSIONS"] ?? "") ?? 12
    let timelineCount = Int(environment["KANBAN_BENCH_TIMELINE"] ?? "") ?? 300
    let rounds = Int(environment["KANBAN_BENCH_ROUNDS"] ?? "") ?? 3
    let now: UInt64 = 1_796_378_400_000
    func sessions(of number: Int) -> [SessionView] {
      (0..<sessionCount).map { index in
        session(
          "t\(number)s\(index)", agent: index.isMultiple(of: 2) ? "claude" : "codex",
          state: index == 0 ? .working : .idle, last: now - UInt64(index) * 60_000, branch: "feat/\(number)",
          resume: "claude --resume \(index)", next: "Next step \(index)", task: "KAN-\(number)")
      }
    }
    let tasks: [TaskView] = (1...40).map { number in
      task(
        "KAN-\(number)", number.isMultiple(of: 3) ? .working : .idle, updated: now - UInt64(number) * 1_000,
        sessions: sessions(of: number),
        next: NextStep(text: "Next step for \(number)", source: .sessionTurn, agent: "claude", tsMs: now),
        intent: "What task \(number) sets out to do, in a sentence of ordinary length.")
    }
    let byID = Dictionary(uniqueKeysWithValues: tasks.map { ($0.id, $0) })
    let kinds: [TimelineEntryKind] = [.sessionWorking, .sessionIdle, .note, .sessionNeedsInput]
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let board = Snapshots(snapshot(now: now, tasks: tasks))
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.snapshot },
      readDetail: taskReads { _, taskID in
        let view = try #require(byID[taskID])
        let timeline = (0..<timelineCount).map { index in
          TimelineEntry(
            tsMs: now - UInt64(index) * 30_000, kind: kinds[index % kinds.count],
            text: "Entry \(index) of \(taskID), with a prompt or a reply that runs on for a while.",
            sessionKey: view.sessions.isEmpty ? nil : view.sessions[index % view.sessions.count].key, agent: "claude",
            by: nil)
        }
        return detail(
          view, now: now, timeline: timeline, intent: view.intent?.text, next: view.nextStep, branch: "feat/x",
          sessions: view.sessions, handoff: "Continue \(taskID)")
      })
    await model.refresh()
    let keymap = TemporaryKeymap()
    let window = SwitchingWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1_440, height: 900), styleMask: [.titled, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    await model.open("KAN-1")
    let host = NSHostingView(rootView: BoardWindowView(model: model).environment(keymap.keymap))
    host.sizingOptions = []
    window.contentView = host
    await window.update()
    await model.open("KAN-2")
    #expect(await eventually(in: window) { model.openDetail == .task("KAN-2") && model.pageTurn == nil })
    for _ in 0..<20 { await window.update() }
    let reader = try #require(Self.first(PageNavigationReader.ReaderView.self, in: host))

    let clock = ContinuousClock()
    func cpuTime() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }
    /// Also the main thread's CPU time, which other work on a busy machine inflates less than the wall time.
    func render(_ change: () -> Void) -> Cost {
      let cpu = cpuTime()
      let wall = clock.measure {
        change()
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()
        CATransaction.flush()
      }
      let milliseconds = Double(wall.components.seconds) * 1e3 + Double(wall.components.attoseconds) / 1e15
      return Cost(wall: milliseconds, cpu: cpuTime() - cpu)
    }
    func swipe(_ update: PageNavigationUpdate) -> Cost { render { reader.configuration?.update(update) } }
    func drag(_ direction: PageDirection) -> (first: Cost, moves: [Double]) {
      let sign: CGFloat = direction == .back ? 1 : -1
      let frames = (1...60).map { swipe(.progress(sign * CGFloat($0) / 100)) }
      return (frames[0], frames.dropFirst().map(\.wall).sorted())
    }
    /// The read of the detail lands after the page turns, and the page is rendered again to enable its actions. That
    /// render, and an animated turn, happen while the run loop turns, so this counts only the main thread's CPU time
    /// until the page settles, which leaves out the wait for the read.
    func land(on taskID: String) async throws -> Double {
      let start = cpuTime()
      try #require(
        await eventually(in: window) {
          model.openTaskID == taskID && model.canActOnDetail && model.pageTurn == nil && !model.isRefreshing
        })
      for _ in 0..<20 { await window.update() }
      return cpuTime() - start
    }

    for round in 0..<rounds {
      let (first, moves) = drag(.back)
      let release = swipe(.finished(committed: nil))
      for _ in 0..<5 { await window.update() }
      print(
        "Swipe round \(round): first frame \(first), then median \(Cost.format(moves[moves.count / 2], digits: 2)),"
          + " p90 \(Cost.format(moves[moves.count * 9 / 10], digits: 2)); release \(release)")
    }
    for round in 0..<rounds {
      for (direction, taskID) in [(PageDirection.back, "KAN-1"), (.forward, "KAN-2")] {
        let (first, _) = drag(direction)
        let commit = swipe(.finished(committed: direction))
        let landing = try await land(on: taskID)
        print(
          "Swipe commit round \(round) \(direction): first frame \(first), commit \(commit),"
            + " landing CPU \(Cost.format(landing))")
      }
    }
    for round in 0..<rounds {
      for (direction, taskID) in [(PageDirection.back, "KAN-1"), (.forward, "KAN-2")] {
        let press = render { reader.configuration?.update(.mouseButton(direction)) }
        let landing = try await land(on: taskID)
        print("Button round \(round) \(direction): press \(press), landing CPU \(Cost.format(landing))")
      }
    }
  }
}

private struct Cost: CustomStringConvertible {
  let wall: Double
  let cpu: Double

  var description: String { "\(Self.format(wall)) (CPU \(Self.format(cpu)))" }

  static func format(_ milliseconds: Double, digits: Int = 1) -> String {
    String(format: "%.\(digits)f ms", milliseconds)
  }
}
