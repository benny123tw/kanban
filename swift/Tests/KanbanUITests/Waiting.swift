import AppKit
import Testing

extension Trait where Self == TimeLimitTrait {
  /// For every test that waits. The limit only ends a hang, so it is far above what the slowest runner needs.
  static var endsHangs: Self { .timeLimit(.minutes(3)) }
}

/// Waits until `condition` holds, however long that takes. The test's time limit cancels a wait that hangs, which then
/// returns false, so every caller needs `.endsHangs`. With a `window`, its views keep updating meanwhile.
@MainActor
func eventually(
  in window: NSWindow? = nil, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () async throws -> Bool
) async rethrows -> Bool {
  #expect(Test.current?.timeLimit != nil, "a test that waits needs .endsHangs", sourceLocation: sourceLocation)
  await window?.update()
  while try await !condition() {
    guard !Task.isCancelled else { return false }
    try? await Task.sleep(for: .milliseconds(5))
    await window?.update()
  }
  return true
}

extension NSWindow {
  /// Applies what has changed in the window's views so far, without waiting for anything that takes time: a read off
  /// the main actor or an animation needs `eventually`.
  ///
  /// A change can cause the next one, such as a view that asks for the keyboard once it appears, and a nested run loop
  /// leaves main queue work alone, so this takes turns with the main actor.
  @MainActor
  func update() async {
    for _ in 0..<4 {
      handlePendingWork()
      await Task.yield()
    }
  }

  @MainActor
  private func handlePendingWork() {
    RunLoop.main.run(until: Date())
    layoutIfNeeded()
  }
}

/// Holds reads or writes off the main actor until the test lets them go on.
final class Hold: @unchecked Sendable {
  private let condition = NSCondition()
  private var arrived = 0
  private var releases = 0
  private var isOpen = false

  /// How often something came to wait here.
  var arrivals: Int { condition.withLock { arrived } }

  func wait() {
    condition.withLock {
      arrived += 1
      while releases == 0, !isOpen { condition.wait() }
      if !isOpen { releases -= 1 }
    }
  }

  /// Lets one go on, the next one if none waits yet.
  func release() {
    condition.withLock {
      releases += 1
      condition.signal()
    }
  }

  /// Lets everything go on, now and later.
  func open() {
    condition.withLock {
      isOpen = true
      condition.broadcast()
    }
  }
}
