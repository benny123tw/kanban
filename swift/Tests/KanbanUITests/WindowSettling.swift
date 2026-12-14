import AppKit

extension NSWindow {
  /// Lets a hosted window catch up with SwiftUI. Each turn handles the run loop's pending work without
  /// waiting, then sleeps off the main actor. Every suite's main-actor tests share that actor, so a
  /// nested run loop that waits holds it, and tests with deadlines time out on a slow runner.
  @MainActor
  func settle(turns: Int = 10) async {
    for _ in 0..<turns {
      handlePendingWork()
      try? await Task.sleep(for: .milliseconds(20))
    }
  }

  @MainActor
  private func handlePendingWork() {
    RunLoop.main.run(until: Date())
    layoutIfNeeded()
  }
}
