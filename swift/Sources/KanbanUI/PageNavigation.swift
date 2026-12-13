import AppKit
import SwiftUI

public enum PageDirection: Sendable {
  case back, forward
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
  /// Horizontal scrolling and page turns take precedence over starting a swipe.
  let swipesEnabled: Bool
  let canGoBack: Bool
  let canGoForward: Bool
  /// Changing it stops a running swipe, so it cannot commit after the page changed under it.
  let cancellation: Int
  let update: (PageNavigationUpdate) -> Void
  let keyDown: (NSEvent) -> Void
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
    private var gesture = Gesture.idle
    /// Movement of the undecided gesture so far; the direction is chosen once it passes the slop.
    private var travel = CGSize.zero
    private var trackerLastHeard = Date.distantPast
    private var cancelRequested = false

    /// Trackpad noise can make the first samples of a vertical flick look horizontal.
    private static let decisionSlop: CGFloat = 6
    /// The tracker reports at least once per frame while it runs, so a silent one has ended
    /// without completing.
    private static let trackerTimeout: TimeInterval = 0.5

    private enum Gesture {
      case idle
      /// Fingers are down and the first movement decides between a swipe and a scroll.
      case undecided
      case scrolling
      case swiping
      /// The swipe is over but the gesture's remaining scroll and momentum events still arrive;
      /// they would scroll the page that the swipe revealed.
      case draining
    }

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
        configuration?.keyDown(event)
        return event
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
      if gesture == .swiping { cancelRequested = true }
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
      if event.phase.contains(.began) || event.phase.contains(.mayBegin) {
        // A new gesture during the release animation would start a second tracker over the first.
        if gesture == .swiping, Date().timeIntervalSince(trackerLastHeard) < Self.trackerTimeout {
          return nil
        }
        gesture = .undecided
        travel = .zero
        return event
      }
      switch gesture {
      case .swiping:
        return nil
      case .draining:
        // A wheel without phases (not a trackpad or Magic Mouse) starts no gesture to wait for.
        if event.phase.isEmpty && event.momentumPhase.isEmpty {
          gesture = .idle
          return event
        }
        if event.momentumPhase.contains(.ended) || event.momentumPhase.contains(.cancelled) {
          gesture = .idle
        }
        return nil
      case .idle, .scrolling:
        if event.phase.contains(.ended) || event.phase.contains(.cancelled) { gesture = .idle }
        return event
      case .undecided:
        break
      }
      // AppKit tracks swipes only from a touch that is still moving.
      guard event.phase.contains(.changed) else {
        gesture = .idle
        return event
      }
      travel.width += abs(event.scrollingDeltaX)
      travel.height += abs(event.scrollingDeltaY)
      guard max(travel.width, travel.height) >= Self.decisionSlop else { return event }
      guard travel.width > travel.height, NSEvent.isSwipeTrackingFromScrollEventsEnabled,
        let configuration, configuration.swipesEnabled, contains(event)
      else {
        gesture = .scrolling
        return event
      }
      track(event, configuration)
      return nil
    }

    /// AppKit animates the release: past the threshold the amount runs to ±1 and the phase is
    /// `.ended`; short of it the amount returns to 0 and the phase is `.cancelled`.
    private func track(_ event: NSEvent, _ configuration: PageNavigationReader) {
      gesture = .swiping
      trackerLastHeard = Date()
      cancelRequested = false
      var committed: PageDirection?
      let canGoBack = configuration.canGoBack
      let canGoForward = configuration.canGoForward
      let update = configuration.update
      event.trackSwipeEvent(
        options: [.lockDirection], dampenAmountThresholdMin: canGoForward ? -1 : 0,
        max: canGoBack ? 1 : 0
      ) { [weak self] amount, phase, isComplete, stop in
        MainActor.assumeIsolated {
          guard let self else { return }
          self.trackerLastHeard = Date()
          if self.cancelRequested {
            self.cancelRequested = false
            stop.pointee = true
            self.gesture = .draining
            return
          }
          // The amount follows the device's scrolling direction, so positive always means back.
          if phase == .ended {
            if amount > 0, canGoBack {
              committed = .back
            } else if amount < 0, canGoForward {
              committed = .forward
            }
          }
          if isComplete {
            update(.finished(committed: committed))
            if self.gesture == .swiping { self.gesture = .draining }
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
