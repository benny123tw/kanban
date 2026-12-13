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

@Test func onlyControlDAndControlUScrollHalfAPage() {
  #expect(HalfPage(key: "d", modifiers: .control) == .down)
  #expect(HalfPage(key: "u", modifiers: .control) == .up)
  #expect(HalfPage(key: "d", modifiers: [.control, .capsLock]) == .down, "Caps Lock is not a chord")
  #expect(HalfPage(key: "D", modifiers: [.control, .capsLock]) == .down)

  let otherChords: [EventModifiers] = [
    [], .shift, .command, .option, .function, [.control, .shift], [.control, .option], [.control, .command],
    [.control, .function], [.control, .function, .capsLock],
  ]
  for modifiers in otherChords {
    #expect(HalfPage(key: "d", modifiers: modifiers) == nil, "d with \(modifiers.rawValue)")
    #expect(HalfPage(key: "u", modifiers: modifiers) == nil, "u with \(modifiers.rawValue)")
  }
  #expect(HalfPage(key: "j", modifiers: .control) == nil)
  #expect(HalfPage(key: "k", modifiers: .control) == nil)
}
