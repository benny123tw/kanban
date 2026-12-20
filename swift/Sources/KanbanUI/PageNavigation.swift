import AppKit
import SwiftUI

public enum PageDirection: Sendable {
  case back, forward

  /// Where a scroll swipe may start over content that scrolls sideways, as in Safari: back once the content is
  /// scrolled to its leading edge, forward once to its trailing edge, within a point. Content that fits is at both.
  static func scrollSwipes(over geometry: ScrollGeometry) -> Set<PageDirection> {
    let offset = geometry.contentOffset.x
    let leading = -geometry.contentInsets.leading
    let trailing = geometry.contentSize.width + geometry.contentInsets.trailing - geometry.containerSize.width
    // SwiftUI keeps reporting an offset that history restored after the content grew to fit, while AppKit shows the
    // content from its start.
    let fits = trailing <= leading
    var directions: Set<PageDirection> = []
    if fits || offset <= leading + 1 { directions.insert(.back) }
    if fits || offset >= trailing - 1 { directions.insert(.forward) }
    return directions
  }
}

/// What the reader reports: a running swipe, or a single step back or forward.
enum PageNavigationUpdate {
  /// The swipe follows the fingers: positive amounts reveal the previous page, negative ones the
  /// next, and 1 means a whole page. Amounts past a page that has no neighbor are dampened.
  case progress(CGFloat)
  /// The pages finished moving. `committed` is the direction the user swiped through, or nil
  /// when the swipe fell short and the page slid back.
  case finished(committed: PageDirection?)
  case swipeStep(PageDirection)
  case mouseButton(PageDirection)
}

/// Turns the system's “Swipe between pages” gestures and the mouse's back and forward buttons
/// into page navigation for the window of the view it backs. SwiftUI has no API for either.
///
/// AppKit delivers the gesture in one of two forms, chosen in System Settings: scroll events that
/// `trackSwipeEvent` follows (scroll with one finger on a Magic Mouse, or with two on a trackpad),
/// or discrete swipe events (swipe with two fingers on a Magic Mouse, or with three on a
/// trackpad). The reader handles both and leaves every other scroll to the views under it.
/// Swipes start only over the backing view; the mouse buttons work anywhere in the window, as in
/// Finder.
struct PageNavigationReader: NSViewRepresentable {
  let navigationEnabled: Bool
  /// Page turns and the overlays that cover the pages take precedence over starting a swipe.
  let swipesEnabled: Bool
  /// Where a scroll swipe may start, from `PageDirection.scrollSwipes(over:)` when the content under the reader
  /// scrolls sideways. Discrete swipes never scroll, so they ignore it.
  let scrollSwipeDirections: Set<PageDirection>
  let canGoBack: Bool
  let canGoForward: Bool
  /// Changing it stops a running swipe, so it cannot commit after the page changed under it.
  let cancellation: Int
  let update: (PageNavigationUpdate) -> Void
  /// Returns true for a key the board took, which then goes no further.
  let keyDown: (NSEvent) -> Bool
  let flagsChanged: (NSEvent) -> Void
  let keyWindowChanged: () -> Void

  func makeNSView(context: Context) -> ReaderView {
    let view = ReaderView()
    view.configuration = self
    return view
  }

  func updateNSView(_ view: ReaderView, context: Context) {
    if !swipesEnabled || view.configuration?.cancellation != cancellation {
      view.cancelSwipe()
    }
    view.configuration = self
  }

  static func dismantleNSView(_ view: ReaderView, coordinator: ()) {
    view.stopMonitoring()
  }

  final class ReaderView: NSView {
    var configuration: PageNavigationReader?
    private var monitor: Any?
    private var gesture = ScrollGesture()
    private var trackerLastHeard = Date.distantPast
    private var cancelRequested = false

    /// The tracker reports at least once per frame while it runs, so a silent one has ended
    /// without completing.
    private static let trackerTimeout: TimeInterval = 0.5

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      stopMonitoring()
      guard let window else { return }
      let notifications = NotificationCenter.default
      notifications.addObserver(
        self, selector: #selector(keyWindowChanged), name: NSWindow.didResignKeyNotification, object: window)
      notifications.addObserver(
        self, selector: #selector(keyWindowChanged), name: NSWindow.didBecomeKeyNotification, object: window)
      configuration?.keyWindowChanged()
      let events: NSEvent.EventTypeMask = [.scrollWheel, .swipe, .otherMouseDown, .keyDown, .flagsChanged]
      monitor = NSEvent.addLocalMonitorForEvents(matching: events) { [weak self] event in
        guard let self, let window = self.window else { return event }
        switch event.type {
        case .keyDown, .flagsChanged:
          guard window.isKeyWindow, event.window == nil || event.window === window else { return event }
        default:
          guard event.window === window, self.configuration?.navigationEnabled == true else { return event }
        }
        return self.handle(event)
      }
    }

    func stopMonitoring() {
      NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
      NotificationCenter.default.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: nil)
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
    }

    @objc private func keyWindowChanged(_ notification: Notification) {
      configuration?.keyWindowChanged()
    }

    private func handle(_ event: NSEvent) -> NSEvent? {
      switch event.type {
      case .swipe: return handleSwipe(event)
      case .scrollWheel: return handleScroll(event)
      case .otherMouseDown: return handleMouseButton(event)
      case .keyDown:
        // Menu shortcuts can consume a key before it reaches SwiftUI's focused view.
        return configuration?.keyDown(event) == true ? nil : event
      case .flagsChanged:
        configuration?.flagsChanged(event)
        return event
      default: return event
      }
    }

    private func handleSwipe(_ event: NSEvent) -> NSEvent? {
      guard let configuration, configuration.swipesEnabled, contains(event) else { return event }
      // Swipe events report a swipe toward the left as a positive deltaX, which goes back.
      let direction: PageDirection
      if event.deltaX > 0.5, configuration.canGoBack {
        direction = .back
      } else if event.deltaX < -0.5, configuration.canGoForward {
        direction = .forward
      } else {
        return event
      }
      configuration.update(.swipeStep(direction))
      return nil
    }

    func cancelSwipe() {
      if gesture.isSwiping { cancelRequested = true }
    }

    /// Mice number the side buttons 3 (back) and 4 (forward), counting the left button as 0.
    private func handleMouseButton(_ event: NSEvent) -> NSEvent? {
      guard let configuration else { return event }
      switch event.buttonNumber {
      case 3 where configuration.canGoBack:
        configuration.update(.mouseButton(.back))
      case 4 where configuration.canGoForward:
        configuration.update(.mouseButton(.forward))
      case 3, 4:
        break
      default:
        return event
      }
      return nil
    }

    private func handleScroll(_ event: NSEvent) -> NSEvent? {
      let configuration = self.configuration
      let response = gesture.receive(
        ScrollGesture.Event(
          phase: event.phase, momentumPhase: event.momentumPhase,
          delta: CGVector(dx: event.scrollingDeltaX, dy: event.scrollingDeltaY)),
        swipeDirections: configuration?.scrollSwipeDirections ?? [],
        swipesEnabled: NSEvent.isSwipeTrackingFromScrollEventsEnabled && configuration?.swipesEnabled == true
          && contains(event),
        trackerRunning: Date().timeIntervalSince(trackerLastHeard) < Self.trackerTimeout)
      switch response {
      case .pass:
        return event
      case .drop:
        return nil
      case .swipe(let directions):
        if let configuration { track(event, toward: directions, configuration) }
        return nil
      }
    }

    private func track(
      _ event: NSEvent, toward directions: Set<PageDirection>, _ configuration: PageNavigationReader
    ) {
      trackerLastHeard = Date()
      cancelRequested = false
      var committed: PageDirection?
      let swipe = TrackedSwipe(
        toward: directions, canGoBack: configuration.canGoBack, canGoForward: configuration.canGoForward)
      let update = configuration.update
      event.trackSwipeEvent(
        options: [.lockDirection], dampenAmountThresholdMin: swipe.dampenThresholds.min,
        max: swipe.dampenThresholds.max
      ) { [weak self] amount, phase, isComplete, stop in
        MainActor.assumeIsolated {
          guard let self else { return }
          self.trackerLastHeard = Date()
          if self.cancelRequested {
            self.cancelRequested = false
            stop.pointee = true
            self.gesture.swipeEnded()
            return
          }
          if let turn = swipe.commit(amount: amount, phase: phase) { committed = turn }
          if isComplete {
            update(.finished(committed: committed))
            self.gesture.swipeEnded()
          } else {
            update(.progress(amount))
          }
        }
      }
    }

    private func contains(_ event: NSEvent) -> Bool {
      bounds.contains(convert(event.locationInWindow, from: nil))
    }
  }
}

/// One trackpad or Magic Mouse gesture, followed through its scroll events. Its first movement decides whether it
/// scrolls the views under the reader or swipes between pages.
struct ScrollGesture {
  struct Event {
    var phase: NSEvent.Phase = []
    var momentumPhase: NSEvent.Phase = []
    /// `scrollingDeltaX` and `scrollingDeltaY`. A positive x scrolls toward the content's leading edge whichever way
    /// System Settings sets the scrolling direction, and AppKit's swipe tracker counts the same movement as back.
    var delta = CGVector.zero
  }

  enum Response: Equatable {
    /// The event goes on to the views under the reader.
    case pass
    case drop
    /// The event starts a swipe, which turns the page only toward `directions`.
    case swipe(Set<PageDirection>)
  }

  private enum State {
    case idle
    /// Fingers are down and the first movement decides between a swipe and a scroll.
    case undecided(swipeDirections: Set<PageDirection>, travel: CGSize, sideways: CGFloat)
    case scrolling
    case swiping
    /// The swipe is over but the gesture's remaining scroll and momentum events still arrive;
    /// they would scroll the page that the swipe revealed.
    case draining
  }

  private var state = State.idle

  /// Trackpad noise can make the first samples of a vertical flick look horizontal.
  private static let decisionSlop: CGFloat = 6

  var isSwiping: Bool {
    if case .swiping = state { true } else { false }
  }

  mutating func swipeEnded() {
    if isSwiping { state = .draining }
  }

  /// `swipeDirections` counts only as a gesture begins. The moves before the decision can still scroll the content, so
  /// a gesture that brings it to its edge keeps scrolling. `swipesEnabled` counts only when a move could start a swipe.
  mutating func receive(
    _ event: Event, swipeDirections: Set<PageDirection>, swipesEnabled: @autoclosure () -> Bool,
    trackerRunning: @autoclosure () -> Bool
  ) -> Response {
    if event.phase.contains(.began) || event.phase.contains(.mayBegin) {
      // A new gesture during the release animation would start a second tracker over the first.
      if isSwiping, trackerRunning() { return .drop }
      state = .undecided(swipeDirections: swipeDirections, travel: .zero, sideways: 0)
      return .pass
    }
    switch state {
    case .swiping:
      return .drop
    case .draining:
      // A wheel without phases (not a trackpad or Magic Mouse) starts no gesture to wait for.
      if event.phase.isEmpty && event.momentumPhase.isEmpty {
        state = .idle
        return .pass
      }
      if event.momentumPhase.contains(.ended) || event.momentumPhase.contains(.cancelled) {
        state = .idle
      }
      return .drop
    case .idle, .scrolling:
      if event.phase.contains(.ended) || event.phase.contains(.cancelled) { state = .idle }
      return .pass
    case .undecided(let swipeDirections, var travel, var sideways):
      // AppKit tracks swipes only from a touch that is still moving.
      guard event.phase.contains(.changed) else {
        state = .idle
        return .pass
      }
      travel.width += abs(event.delta.dx)
      travel.height += abs(event.delta.dy)
      sideways += event.delta.dx
      state = .undecided(swipeDirections: swipeDirections, travel: travel, sideways: sideways)
      let moving: PageDirection? = event.delta.dx > 0 ? .back : event.delta.dx < 0 ? .forward : nil
      if max(travel.width, travel.height) >= Self.decisionSlop {
        let direction: PageDirection = sideways > 0 ? .back : .forward
        guard travel.width > travel.height, swipeDirections.contains(direction), swipesEnabled() else {
          state = .scrolling
          return .pass
        }
        // The tracker starts from this event and can lock onto the direction it moves.
        if moving == direction {
          state = .swiping
          return .swipe(swipeDirections)
        }
      }
      // Content at only one of its edges scrolls sideways, and a move toward that edge would stretch it past the
      // edge. A swipe then takes the rest of the gesture, so the content would never see the gesture end.
      if let moving, swipeDirections == [moving], abs(event.delta.dx) > abs(event.delta.dy), swipesEnabled() {
        return .drop
      }
      return .pass
    }
  }
}

/// A swipe AppKit's tracker runs. It turns the page only toward a direction it started with that has a page.
struct TrackedSwipe {
  let directions: Set<PageDirection>

  init(toward directions: Set<PageDirection>, canGoBack: Bool, canGoForward: Bool) {
    self.directions = directions.filter { $0 == .back ? canGoBack : canGoForward }
  }

  /// AppKit stretches the swipe with resistance past these amounts, so a swipe toward no page springs back.
  var dampenThresholds: (min: CGFloat, max: CGFloat) {
    (directions.contains(.forward) ? -1 : 0, directions.contains(.back) ? 1 : 0)
  }

  /// AppKit animates the release: past the threshold the amount runs to ±1 and the phase is `.ended`; short of it
  /// the amount returns to 0 and the phase is `.cancelled`. The amount follows the device's scrolling direction, so
  /// positive always means back.
  func commit(amount: CGFloat, phase: NSEvent.Phase) -> PageDirection? {
    guard phase == .ended else { return nil }
    if amount > 0, directions.contains(.back) { return .back }
    if amount < 0, directions.contains(.forward) { return .forward }
    return nil
  }
}
