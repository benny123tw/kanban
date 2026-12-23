import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Run with `KANBAN_BENCH=1`. `KANBAN_BENCH_SESSIONS` and `KANBAN_BENCH_TIMELINE` set the size of each task's detail.
extension PaletteWindowTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["KANBAN_BENCH"] != nil))
  func swipeBetweenTaskDetailsBenchmark() async throws {
    _ = NSApplication.shared
    let environment = ProcessInfo.processInfo.environment
    let sessionCount = Int(environment["KANBAN_BENCH_SESSIONS"] ?? "") ?? 12
    let timelineCount = Int(environment["KANBAN_BENCH_TIMELINE"] ?? "") ?? 300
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
    func render(_ update: PageNavigationUpdate) -> Double {
      let duration = clock.measure {
        reader.configuration?.update(update)
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()
        CATransaction.flush()
      }
      return Double(duration.components.seconds) * 1e3 + Double(duration.components.attoseconds) / 1e15
    }
    for round in 0..<3 {
      let frames = (1...60).map { render(.progress(CGFloat($0) / 100)) }
      let release = render(.finished(committed: nil))
      for _ in 0..<5 { await window.update() }
      let moves = frames.dropFirst().sorted()
      print(
        String(
          format: "Swipe round %d: first frame %.1f ms, then median %.2f ms, p90 %.2f ms; release %.1f ms", round,
          frames[0], moves[moves.count / 2], moves[moves.count * 9 / 10], release))
    }
    for step in 1...60 { _ = render(.progress(CGFloat(step) / 100)) }
    print(String(format: "Swipe commit: %.1f ms", render(.finished(committed: .back))))
  }
}
