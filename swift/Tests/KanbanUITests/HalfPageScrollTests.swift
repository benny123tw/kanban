import SwiftUI
import Testing

@testable import KanbanUI

@Test func halfAPageMovesByHalfTheVisibleHeight() {
  #expect(HalfPage.offset(from: 100, after: [.down], visible: 600, content: 2000) == 400)
  #expect(HalfPage.offset(from: 1000, after: [.up], visible: 600, content: 2000) == 700)
}

@Test func pressesThatArriveTogetherEachMoveHalfAPage() {
  #expect(HalfPage.offset(from: 100, after: [.down, .down, .down], visible: 600, content: 2000) == 1000)
  #expect(HalfPage.offset(from: 1000, after: [.up, .up], visible: 600, content: 2000) == 400)
  #expect(HalfPage.offset(from: 100, after: [.down, .up], visible: 600, content: 2000) == nil, "back where it was")
}

@Test func eachPressThatArrivesTogetherStopsAtAnEndOnItsOwn() {
  #expect(HalfPage.offset(from: 0, after: [.up, .down], visible: 600, content: 2000) == 300)
  #expect(HalfPage.offset(from: 1400, after: [.down, .up], visible: 600, content: 2000) == 1100)
}

@Test func halfAPageStopsAtTheBottomOfTheContent() {
  #expect(HalfPage.offset(from: 1200, after: [.down], visible: 600, content: 2000) == 1400)
  #expect(HalfPage.offset(from: 1400, after: [.down], visible: 600, content: 2000) == nil, "already at the bottom")
  #expect(HalfPage.offset(from: 1400, after: [.up], visible: 600, content: 2000) == 1100)
}

@Test func halfAPageStopsAtTheTopOfTheContent() {
  #expect(HalfPage.offset(from: 200, after: [.up], visible: 600, content: 2000) == 0)
  #expect(HalfPage.offset(from: 0, after: [.up], visible: 600, content: 2000) == nil, "already at the top")
  #expect(HalfPage.offset(from: 0, after: [.down], visible: 600, content: 2000) == 300)
}

@Test func contentThatFitsInTheViewDoesNotScroll() {
  for content: CGFloat in [400, 600] {
    #expect(HalfPage.offset(from: 0, after: [.down], visible: 600, content: content) == nil)
    #expect(HalfPage.offset(from: 0, after: [.up], visible: 600, content: content) == nil)
  }
}

@Test func aScrollViewGetsThePressesAddedSinceItsLastUpdateInOrder() {
  var presses = HalfPagePresses()
  presses.append(.down)
  let seen = presses
  presses.append(.up)
  presses.append(.down)
  #expect(Array(presses.added(since: seen)) == [.up, .down])
  #expect(presses.added(since: presses).isEmpty)
}

@MainActor
@Test func onlyControlDAndControlUScrollHalfAPageByDefault() throws {
  let temporary = try TemporaryKeymap()
  defer { temporary.remove() }

  let otherChords: [EventModifiers] = [
    [], .shift, .command, .option, .function, [.control, .shift], [.control, .option], [.control, .command],
    [.control, .function], [.control, .function, .capsLock],
  ]
  for scope in [KeyScope.board, .list, .detail] {
    for (lower, upper, action) in [
      (KeyEquivalent("d"), KeyEquivalent("D"), KeyAction.boardHalfPageDown),
      ("u", "U", .boardHalfPageUp),
    ] {
      for phase in [KeyPress.Phases.down, .repeat] {
        let plain = ShortcutPress(key: lower, characters: String(lower.character), modifiers: .control, phase: phase)
        let caps = ShortcutPress(
          key: upper, characters: String(upper.character), modifiers: [.control, .capsLock], phase: phase)
        #expect(temporary.keymap.action(for: plain, in: scope) == action)
        #expect(temporary.keymap.action(for: caps, in: scope) == action)
      }
      for modifiers in otherChords {
        let press = ShortcutPress(key: lower, characters: String(lower.character), modifiers: modifiers)
        #expect(temporary.keymap.action(for: press, in: scope) == nil, "\(lower) with \(modifiers.rawValue)")
      }
    }
    for key in [KeyEquivalent("j"), "k"] {
      let press = ShortcutPress(key: key, characters: String(key.character), modifiers: .control)
      #expect(temporary.keymap.action(for: press, in: scope) == nil)
    }
  }
}
