import SwiftUI
import Testing

@testable import KanbanUI

@Test func halfAPageMovesByHalfTheVisibleHeight() {
  #expect(HalfPage.offset(from: 100, by: 1, visible: 600, content: 2000) == 400)
  #expect(HalfPage.offset(from: 1000, by: -1, visible: 600, content: 2000) == 700)
}

@Test func pressesThatArriveTogetherEachMoveHalfAPage() {
  #expect(HalfPage.offset(from: 100, by: 3, visible: 600, content: 2000) == 1000)
  #expect(HalfPage.offset(from: 1000, by: -2, visible: 600, content: 2000) == 400)
}

@Test func halfAPageStopsAtTheBottomOfTheContent() {
  #expect(HalfPage.offset(from: 1200, by: 1, visible: 600, content: 2000) == 1400)
  #expect(HalfPage.offset(from: 1400, by: 1, visible: 600, content: 2000) == nil, "already at the bottom")
  #expect(HalfPage.offset(from: 1400, by: -1, visible: 600, content: 2000) == 1100)
}

@Test func halfAPageStopsAtTheTopOfTheContent() {
  #expect(HalfPage.offset(from: 200, by: -1, visible: 600, content: 2000) == 0)
  #expect(HalfPage.offset(from: 0, by: -1, visible: 600, content: 2000) == nil, "already at the top")
  #expect(HalfPage.offset(from: 0, by: 1, visible: 600, content: 2000) == 300)
}

@Test func contentThatFitsInTheViewDoesNotScroll() {
  for content: CGFloat in [400, 600] {
    #expect(HalfPage.offset(from: 0, by: 1, visible: 600, content: content) == nil)
    #expect(HalfPage.offset(from: 0, by: -1, visible: 600, content: content) == nil)
  }
}

@Test func onlyControlDAndControlUScrollHalfAPage() {
  #expect(HalfPage(key: "d", modifiers: .control) == .down)
  #expect(HalfPage(key: "u", modifiers: .control) == .up)
  #expect(HalfPage(key: "d", modifiers: [.control, .capsLock]) == .down, "Caps Lock is not a chord")
  #expect(HalfPage(key: "D", modifiers: [.control, .capsLock]) == .down)

  let otherChords: [EventModifiers] = [
    [], .shift, .command, .option, [.control, .shift], [.control, .option], [.control, .command],
  ]
  for modifiers in otherChords {
    #expect(HalfPage(key: "d", modifiers: modifiers) == nil, "d with \(modifiers.rawValue)")
    #expect(HalfPage(key: "u", modifiers: modifiers) == nil, "u with \(modifiers.rawValue)")
  }
  #expect(HalfPage(key: "j", modifiers: .control) == nil)
  #expect(HalfPage(key: "k", modifiers: .control) == nil)
}
