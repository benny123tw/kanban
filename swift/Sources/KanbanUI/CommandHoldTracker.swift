import AppKit

struct CommandHoldTracker: Equatable {
  private enum State: Equatable {
    case idle
    case waiting(until: ContinuousClock.Instant)
    case held
    case suppressed
  }

  private var state = State.idle
  private var capsLockOn = false

  var deadline: ContinuousClock.Instant? {
    if case .waiting(let deadline) = state { return deadline }
    return nil
  }

  var held: Bool { state == .held }

  mutating func flagsChanged(_ flags: NSEvent.ModifierFlags, at time: ContinuousClock.Instant) {
    let modifiers: NSEvent.ModifierFlags = [.command, .control, .option, .shift, .function]
    let capsLockChanged = flags.contains(.capsLock) != capsLockOn
    capsLockOn = flags.contains(.capsLock)
    if !flags.contains(.command) {
      state = .idle
    } else if capsLockChanged || flags.intersection(modifiers) != .command {
      state = .suppressed
    } else if state == .idle {
      state = .waiting(until: time + .milliseconds(400))
    }
  }

  mutating func keyDown(_ flags: NSEvent.ModifierFlags) {
    deactivate(flags)
  }

  mutating func deactivate(_ flags: NSEvent.ModifierFlags) {
    state = flags.contains(.command) ? .suppressed : .idle
    capsLockOn = flags.contains(.capsLock)
  }

  mutating func tick(at time: ContinuousClock.Instant) {
    if let deadline, time >= deadline { state = .held }
  }
}
