import AppKit
import Testing

extension Trait where Self == TimeLimitTrait {
  /// For every test that waits. The limit only ends a hang, so it is far above what the slowest runner needs.
  static var endsHangs: Self { .timeLimit(.minutes(3)) }
}

extension Trait where Self == OpensHolds {
  /// For every test that uses a `Hold`, beside `.endsHangs`.
  static var opensHolds: Self { Self() }
}

/// Opens a test's holds once the test ends, fails or reaches its time limit. The limit only cancels the test's task,
/// which wakes neither a thread that waits at a hold nor a test that awaits what that thread does.
struct OpensHolds: TestTrait, SuiteTrait, TestScoping {
  @TaskLocal fileprivate static var holds: Holds?

  let isRecursive = true

  func provideScope(
    for test: Test, testCase: Test.Case?, performing function: @Sendable () async throws -> Void
  ) async throws {
    let holds = Holds()
    defer { holds.open() }
    try await withTaskCancellationHandler {
      try await Self.$holds.withValue(holds) { try await function() }
    } onCancel: {
      holds.open()
    }
  }

  fileprivate final class Holds: @unchecked Sendable {
    private let lock = NSLock()
    private var holds: [Hold] = []
    private var isOpen = false

    func add(_ hold: Hold) {
      let opens = lock.withLock {
        holds.append(hold)
        return isOpen
      }
      if opens { hold.open() }
    }

    func open() {
      let all = lock.withLock {
        isOpen = true
        return holds
      }
      all.forEach { $0.open() }
    }
  }
}

/// Waits until `condition` holds, however long that takes. The test's time limit cancels a wait that hangs, which then
/// returns false, so every caller needs `.endsHangs`. With a `window`, its views keep updating meanwhile.
@MainActor
func eventually(
  in window: NSWindow? = nil, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () async throws -> Bool
) async rethrows -> Bool {
  guard Test.current?.timeLimit != nil else {
    Issue.record("a test that waits needs .endsHangs", sourceLocation: sourceLocation)
    return false
  }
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

/// Holds reads or writes off the main actor until the test lets them go on. It holds nothing in a test without
/// `.endsHangs` and `.opensHolds`, where nothing would end a hang.
final class Hold: @unchecked Sendable {
  private let condition = NSCondition()
  private let test = Test.current?.name ?? "a test"
  private let hasScope: Bool
  private var arrived = 0
  private var releases = 0
  private var isOpen: Bool

  init() {
    let holds = Test.current?.timeLimit == nil ? nil : OpensHolds.holds
    hasScope = holds != nil
    isOpen = !hasScope
    holds?.add(self)
  }

  /// How often something came to wait here.
  var arrivals: Int { condition.withLock { arrived } }

  func wait() {
    expectScope()
    condition.withLock {
      arrived += 1
      while releases == 0, !isOpen { condition.wait() }
      if !isOpen { releases -= 1 }
    }
  }

  /// Lets one go on, the next one if none waits yet.
  func release() {
    expectScope()
    condition.withLock {
      releases += 1
      condition.signal()
    }
  }

  /// Lets everything go on, now and later.
  func open() {
    expectScope()
    condition.withLock {
      isOpen = true
      condition.broadcast()
    }
  }

  private func expectScope() {
    if !hasScope { Issue.record("\(test) holds something, so it needs .endsHangs and .opensHolds") }
  }
}
