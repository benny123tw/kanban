import AppKit
import Testing

@testable import KanbanUI

@Suite struct CommandHoldTrackerTests {
  private let start = ContinuousClock.now

  @Test func commandAloneShowsBadgesAfter400Milliseconds() {
    var hold = CommandHoldTracker()
    hold.flagsChanged(.command, at: start)
    #expect(hold.deadline == start + .milliseconds(400))
    hold.tick(at: start + .milliseconds(399))
    #expect(!hold.held)
    hold.tick(at: start + .milliseconds(400))
    #expect(hold.held)
  }

  @Test func aQuickShortcutCancelsThePendingShow() {
    var hold = CommandHoldTracker()
    hold.flagsChanged(.command, at: start)
    hold.keyDown(.command)
    #expect(hold.deadline == nil)
    hold.tick(at: start + .milliseconds(500))
    #expect(!hold.held)
  }

  @Test func aKeyDuringTheHoldHidesBadgesUntilCommandIsPressedAgain() {
    var hold = visibleHold()
    hold.keyDown(.command)
    #expect(!hold.held)
    hold.flagsChanged(.command, at: start + .seconds(1))
    hold.tick(at: start + .seconds(2))
    #expect(!hold.held)

    hold.flagsChanged([], at: start + .seconds(2))
    let nextPress = start + .seconds(3)
    hold.flagsChanged(.command, at: nextPress)
    hold.tick(at: nextPress + .milliseconds(400))
    #expect(hold.held)
  }

  @Test(arguments: [NSEvent.ModifierFlags.shift, .option, .control, .function, .capsLock])
  func anotherModifierHidesBadgesEvenAfterThatModifierIsReleased(modifier: NSEvent.ModifierFlags) {
    var hold = visibleHold()
    hold.flagsChanged([.command, modifier], at: start + .seconds(1))
    #expect(!hold.held)
    hold.flagsChanged(.command, at: start + .seconds(2))
    hold.tick(at: start + .seconds(3))
    #expect(!hold.held)
  }

  @Test func deactivationHidesBadgesAndSuppressesACommandKeyStillHeldOnReturn() {
    var hold = visibleHold()
    hold.deactivate(.command)
    #expect(!hold.held)
    hold.flagsChanged(.command, at: start + .seconds(1))
    hold.tick(at: start + .seconds(2))
    #expect(!hold.held)

    hold.deactivate([])
    let nextPress = start + .seconds(3)
    hold.flagsChanged(.command, at: nextPress)
    hold.tick(at: nextPress + .milliseconds(400))
    #expect(hold.held)
  }

  @Test func latchedCapsLockAllowsAHoldAndTogglingItHidesBadges() {
    var hold = CommandHoldTracker()
    hold.deactivate(.capsLock)
    hold.flagsChanged([.command, .capsLock], at: start)
    hold.tick(at: start + .milliseconds(400))
    #expect(hold.held)
    hold.flagsChanged(.command, at: start + .seconds(1))
    #expect(!hold.held)
  }

  @Test func releaseHidesBadges() {
    var hold = visibleHold()
    hold.flagsChanged([], at: start + .seconds(1))
    #expect(!hold.held)
    #expect(hold.deadline == nil)
  }

  private func visibleHold() -> CommandHoldTracker {
    var hold = CommandHoldTracker()
    hold.flagsChanged(.command, at: start)
    hold.tick(at: start + .milliseconds(400))
    return hold
  }
}
