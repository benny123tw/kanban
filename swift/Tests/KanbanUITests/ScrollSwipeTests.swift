import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

private let both: Set<PageDirection> = [.back, .forward]
/// One move past the 6 pt a gesture travels before it decides. A positive x moves the content toward its leading edge.
private let towardBack = CGVector(dx: 8, dy: 0)
private let towardForward = CGVector(dx: -8, dy: 0)

extension ScrollGesture {
  fileprivate mutating func begin(swipeDirections: Set<PageDirection>, trackerRunning: Bool = false) -> Response {
    receive(
      Event(phase: .began), swipeDirections: swipeDirections, swipesEnabled: true, trackerRunning: trackerRunning)
  }

  /// `swipeDirections` is where the content under the reader now lets a swipe start.
  fileprivate mutating func move(
    _ delta: CGVector, swipeDirections: Set<PageDirection> = both, swipesEnabled: Bool = true
  ) -> Response {
    receive(
      Event(phase: .changed, delta: delta), swipeDirections: swipeDirections, swipesEnabled: swipesEnabled,
      trackerRunning: false)
  }

  fileprivate mutating func send(_ event: Event) -> Response {
    receive(event, swipeDirections: both, swipesEnabled: true, trackerRunning: false)
  }
}

/// The responses to a gesture that begins where a swipe may start toward `swipeDirections`, then moves by `moves`.
private func responses(to moves: [CGVector], from swipeDirections: Set<PageDirection>) -> [ScrollGesture.Response] {
  var gesture = ScrollGesture()
  return [gesture.begin(swipeDirections: swipeDirections)] + moves.map { gesture.move($0) }
}

private let scrolls = Array(repeating: ScrollGesture.Response.pass, count: 4)

@Test func atTheLeftEdgeAScrollTowardBackSwipesAndOneTowardForwardScrolls() {
  #expect(responses(to: [towardBack, towardBack], from: [.back]) == [.pass, .swipe([.back]), .drop])
  #expect(responses(to: [towardForward, towardForward, towardForward], from: [.back]) == scrolls)
}

@Test func atTheRightEdgeAScrollTowardForwardSwipesAndOneTowardBackScrolls() {
  #expect(responses(to: [towardForward, towardForward], from: [.forward]) == [.pass, .swipe([.forward]), .drop])
  #expect(responses(to: [towardBack, towardBack, towardBack], from: [.forward]) == scrolls)
}

@Test func betweenTheEdgesEverySidewaysScrollScrolls() {
  #expect(responses(to: [towardBack, towardBack, towardBack], from: []) == scrolls)
  #expect(responses(to: [towardForward, towardForward, towardForward], from: []) == scrolls)
}

@Test func contentThatDoesNotScrollSidewaysLetsAScrollSwipeEitherWay() {
  #expect(responses(to: [towardBack], from: both) == [.pass, .swipe(both)])
  #expect(responses(to: [towardForward], from: both) == [.pass, .swipe(both)])
}

/// The sideways movement in all the moves up to the 6 pt decision picks the direction. AppKit's tracker starts from
/// the move that decides and can lock onto the way it moves, so a swipe waits for a move the chosen way.
@Test func aSwipeStartsOnlyFromAMoveTheWayTheGestureWent() {
  let back = CGVector(dx: 5, dy: 0)
  let smallBack = CGVector(dx: 2, dy: 0)
  let smallForward = CGVector(dx: -2, dy: 0)
  #expect(responses(to: [back, smallForward, smallBack], from: both) == [.pass, .pass, .pass, .swipe(both)])
  #expect(responses(to: [back, smallForward, smallBack], from: [.back]) == [.pass, .drop, .pass, .swipe([.back])])
  #expect(responses(to: [back, smallForward, smallBack], from: [.forward]) == scrolls)
  #expect(
    responses(to: [back, smallForward, CGVector(dx: -8, dy: 0)], from: both) == [.pass, .pass, .pass, .swipe(both)],
    "the net movement turned toward forward")
}

/// A swipe takes every event after it starts, so the content must not be stretched past its edge before then: it
/// would never see the gesture end and spring back.
@Test func atAnEdgeTheMovesBeforeTheDecisionNeverStretchTheContentPastIt() {
  let step = CGVector(dx: 2, dy: 0)
  #expect(responses(to: [step, step, step], from: [.back]) == [.pass, .drop, .drop, .swipe([.back])])
  let away = CGVector(dx: -2, dy: 0)
  #expect(responses(to: [away, away, away, away], from: [.back]) == [.pass, .pass, .pass, .pass, .pass])

  var gesture = ScrollGesture()
  _ = gesture.begin(swipeDirections: [.back])
  #expect(gesture.move(step, swipesEnabled: false) == .pass, "no swipe can start, so the scroll stretches as usual")
  #expect(gesture.move(CGVector(dx: 1, dy: 3)) == .pass, "a mostly vertical move goes on to the board")
}

@Test func aMostlyVerticalScrollNeverSwipes() {
  #expect(responses(to: [CGVector(dx: 4, dy: 8), towardBack, towardBack], from: both) == scrolls)
}

/// The moves before the decision reach the content, so they can bring it to its edge. Only a new gesture swipes from
/// there.
@Test func aGestureThatBringsTheContentToItsEdgeKeepsScrolling() {
  var gesture = ScrollGesture()
  let step = CGVector(dx: -2, dy: 0)
  #expect(gesture.begin(swipeDirections: []) == .pass)
  for _ in 0..<6 { #expect(gesture.move(step, swipeDirections: [.forward]) == .pass) }
  for _ in 0..<3 { #expect(gesture.move(towardForward, swipeDirections: [.forward]) == .pass) }
  #expect(gesture.send(.init(phase: .ended)) == .pass)
  #expect(gesture.send(.init(momentumPhase: .began)) == .pass)

  #expect(gesture.begin(swipeDirections: [.forward]) == .pass)
  #expect(gesture.move(towardForward) == .swipe([.forward]))
}

@Test func swipesOffLeaveEveryScrollToTheContent() {
  var gesture = ScrollGesture()
  _ = gesture.begin(swipeDirections: both)
  #expect(gesture.move(towardBack, swipesEnabled: false) == .pass)
  #expect(gesture.move(towardBack) == .pass, "the gesture already scrolls")
}

@Test func theRestOfASwipedGestureAndItsMomentumAreDropped() {
  var gesture = ScrollGesture()
  _ = gesture.begin(swipeDirections: both)
  #expect(gesture.move(towardBack) == .swipe(both))
  #expect(gesture.begin(swipeDirections: both, trackerRunning: true) == .drop, "the release still animates")
  gesture.swipeEnded()
  #expect(gesture.send(.init(phase: .ended)) == .drop)
  #expect(gesture.send(.init(momentumPhase: .began)) == .drop)
  #expect(gesture.send(.init(momentumPhase: .ended)) == .drop)
  #expect(gesture.send(.init(momentumPhase: .changed)) == .pass, "a later gesture's momentum scrolls")
}

@Test func aWheelWithoutPhasesEndsTheWaitAfterASwipe() {
  var gesture = ScrollGesture()
  _ = gesture.begin(swipeDirections: both)
  _ = gesture.move(towardForward)
  gesture.swipeEnded()
  #expect(gesture.send(.init(delta: CGVector(dx: 0, dy: 10))) == .pass)
}

@Test func aSwipeFromOneEdgeCanTurnThePageOnlyThatWay() {
  let swipe = TrackedSwipe(toward: [.back], canGoBack: true, canGoForward: true)
  #expect(swipe.dampenThresholds.min == 0, "past 0 toward forward stretches with resistance")
  #expect(swipe.dampenThresholds.max == 1)
  #expect(swipe.commit(amount: 0.9, phase: .ended) == .back)
  #expect(swipe.commit(amount: -0.9, phase: .ended) == nil, "the content was not at its forward edge")

  let forward = TrackedSwipe(toward: [.forward], canGoBack: true, canGoForward: true)
  #expect(forward.dampenThresholds.min == -1)
  #expect(forward.dampenThresholds.max == 0)
  #expect(forward.commit(amount: -0.9, phase: .ended) == .forward)
  #expect(forward.commit(amount: 0.9, phase: .ended) == nil)
}

@Test func aSwipeTowardNoPageStretchesAndNeverTurns() {
  let swipe = TrackedSwipe(toward: both, canGoBack: false, canGoForward: true)
  #expect(swipe.dampenThresholds.min == -1)
  #expect(swipe.dampenThresholds.max == 0)
  #expect(swipe.commit(amount: 0.9, phase: .ended) == nil)
  #expect(swipe.commit(amount: -0.9, phase: .ended) == .forward)
}

@Test func aSwipeReleasedShortOfTheThresholdDoesNotTurn() {
  let swipe = TrackedSwipe(toward: both, canGoBack: true, canGoForward: true)
  #expect(swipe.commit(amount: 0.3, phase: .cancelled) == nil)
  #expect(swipe.commit(amount: 0.6, phase: .changed) == nil)
}

/// The smallest window's board: five 200 pt columns with their gaps and padding in a 728 pt page.
private func columns(at offset: CGFloat, content: CGFloat = 1_080, visible: CGFloat = 728) -> ScrollGeometry {
  ScrollGeometry(
    contentOffset: CGPoint(x: offset, y: 0), contentSize: CGSize(width: content, height: 400),
    contentInsets: EdgeInsets(), containerSize: CGSize(width: visible, height: 400))
}

@Test func columnsLetAScrollSwipeStartOnlyTowardTheEdgeTheyReached() {
  #expect(PageDirection.scrollSwipes(over: columns(at: 0)) == [.back])
  #expect(PageDirection.scrollSwipes(over: columns(at: 352)) == [.forward])
  #expect(PageDirection.scrollSwipes(over: columns(at: 100)).isEmpty)
}

@Test func columnsWithinAPointOfAnEdgeOrStretchedPastItAreAtIt() {
  #expect(PageDirection.scrollSwipes(over: columns(at: 0.5)) == [.back])
  #expect(PageDirection.scrollSwipes(over: columns(at: -20)) == [.back])
  #expect(PageDirection.scrollSwipes(over: columns(at: 351.5)) == [.forward])
  #expect(PageDirection.scrollSwipes(over: columns(at: 370)) == [.forward])
  #expect(PageDirection.scrollSwipes(over: columns(at: 1.5)).isEmpty)
  #expect(PageDirection.scrollSwipes(over: columns(at: 350.5)).isEmpty)
}

@Test func columnsThatFitAreAtBothEdges() {
  #expect(PageDirection.scrollSwipes(over: columns(at: 0, content: 700)) == both)
  #expect(PageDirection.scrollSwipes(over: columns(at: 0, content: 728)) == both)
  #expect(
    PageDirection.scrollSwipes(over: columns(at: 176.5, content: 1_365, visible: 1_367)) == both,
    "an offset history restored before the window grew")
}

/// Part of the serialized `PaletteWindowTests`, because it hosts the board window.
extension PaletteWindowTests {
  /// At the smallest window the five columns are wider than the board, so they scroll sideways.
  @Test func theBoardLetsScrollSwipesStartOnlyAtTheColumnsEdgesAndDiscreteSwipesAnywhere() async throws {
    let hosted = try await host([task("T-1", .idle)], showing: .board())
    defer { hosted.close() }
    let reader = try #require(Self.views(PageNavigationReader.ReaderView.self, in: hosted.host).first)
    func scrollSwipes() -> Set<PageDirection>? { reader.configuration?.scrollSwipeDirections }
    #expect(await eventually(in: hosted.window) { scrollSwipes() == [.back] })
    #expect(reader.configuration?.swipesEnabled == true, "discrete swipes never scroll the columns")

    let columns = try #require(
      Self.views(NSScrollView.self, in: hosted.host).first {
        ($0.documentView?.frame.width ?? 0) > $0.contentView.bounds.width + 1
      })
    let end = try #require(columns.documentView).frame.width - columns.contentView.bounds.width
    func scrollColumns(to x: CGFloat) {
      columns.contentView.scroll(to: NSPoint(x: x, y: columns.contentView.bounds.minY))
      columns.reflectScrolledClipView(columns.contentView)
    }
    scrollColumns(to: end)
    #expect(await eventually(in: hosted.window) { scrollSwipes() == [.forward] })
    scrollColumns(to: end / 2)
    #expect(await eventually(in: hosted.window) { scrollSwipes() == [] })
    #expect(reader.configuration?.swipesEnabled == true)

    await hosted.model.open("T-1")
    #expect(await eventually(in: hosted.window) { scrollSwipes() == both }, "a task's page has no columns")
    hosted.window.setContentSize(NSSize(width: 1_600, height: Theme.Metric.windowMinimum.height))
    await hosted.model.goBack(animated: false)?.value
    #expect(
      await eventually(in: hosted.window) { scrollSwipes() == both }, "the board came back wide enough for the columns")
  }

  fileprivate static func views<View: NSView>(_ type: View.Type, in view: NSView) -> [View] {
    [view as? View].compactMap(\.self) + view.subviews.flatMap { views(type, in: $0) }
  }
}
