import AppKit
import SwiftUI

public enum SwipeDirection: Sendable {
  case back, forward
}

/// What a page swipe reports while it runs.
enum PageSwipeUpdate {
  /// The swipe follows the fingers: positive amounts reveal the previous page, negative ones the
  /// next, and 1 means a whole page. Amounts past a page that has no neighbor are dampened.
  case progress(CGFloat)
  /// The pages finished moving. `committed` is the direction the user swiped through, or nil
  /// when the swipe fell short and the page slid back.
  case finished(committed: SwipeDirection?)
  /// A discrete swipe, which reports no progress.
  case discrete(SwipeDirection)
}

/// Turns the system's “Swipe between pages” gestures into page navigation for the view it backs.
///
/// AppKit delivers the gesture in one of two forms, chosen in System Settings: scroll events that
/// `trackSwipeEvent` follows (scroll with one finger on a Magic Mouse, or with two on a trackpad),
/// or discrete swipe events (swipe with two fingers on a Magic Mouse, or with three on a
/// trackpad). The reader handles both and leaves every other scroll to the views under it.
struct PageSwipeReader: NSViewRepresentable {
  /// False while the page under the pointer scrolls horizontally, so its scrolls stay scrolls.
  let isEnabled: Bool
  let canGoBack: Bool
  let canGoForward: Bool
  let update: (PageSwipeUpdate) -> Void

  func makeNSView(context: Context) -> ReaderView {
    let view = ReaderView()
    view.configuration = self
    return view
  }

  func updateNSView(_ view: ReaderView, context: Context) {
    view.configuration = self
  }

  static func dismantleNSView(_ view: ReaderView, coordinator: ()) {
    view.stopMonitoring()
  }

  final class ReaderView: NSView {
    var configuration: PageSwipeReader?
    private var monitor: Any?
    private var gesture = Gesture.idle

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
      guard window != nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .swipe]) { [weak self] event in
        guard let self, event.window === self.window else { return event }
        return self.handle(event)
      }
    }

    func stopMonitoring() {
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
    }

    private func handle(_ event: NSEvent) -> NSEvent? {
      switch event.type {
      case .swipe: return handleSwipe(event)
      case .scrollWheel: return handleScroll(event)
      default: return event
      }
    }

    private func handleSwipe(_ event: NSEvent) -> NSEvent? {
      guard let configuration, configuration.isEnabled, contains(event) else { return event }
      // Swipe events report a swipe toward the left as a positive deltaX, which goes back.
      let direction: SwipeDirection
      if event.deltaX > 0.5, configuration.canGoBack {
        direction = .back
      } else if event.deltaX < -0.5, configuration.canGoForward {
        direction = .forward
      } else {
        return event
      }
      configuration.update(.discrete(direction))
      return nil
    }

    private func handleScroll(_ event: NSEvent) -> NSEvent? {
      if event.phase.contains(.began) || event.phase.contains(.mayBegin) {
        // A new gesture during the release animation would start a second tracker over the first.
        if gesture == .swiping { return nil }
        gesture = .undecided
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
      let dx = abs(event.scrollingDeltaX)
      let dy = abs(event.scrollingDeltaY)
      guard dx > 0 || dy > 0 else { return event }
      guard dx > dy, NSEvent.isSwipeTrackingFromScrollEventsEnabled, let configuration,
        configuration.isEnabled, contains(event)
      else {
        gesture = .scrolling
        return event
      }
      track(event, configuration)
      return nil
    }

    /// AppKit animates the release: past the threshold the amount runs to ±1 and the phase is
    /// `.ended`; short of it the amount returns to 0 and the phase is `.cancelled`.
    private func track(_ event: NSEvent, _ configuration: PageSwipeReader) {
      gesture = .swiping
      var committed: SwipeDirection?
      let canGoBack = configuration.canGoBack
      let canGoForward = configuration.canGoForward
      let update = configuration.update
      event.trackSwipeEvent(
        options: [.lockDirection], dampenAmountThresholdMin: canGoForward ? -1 : 0,
        max: canGoBack ? 1 : 0
      ) { [weak self] amount, phase, isComplete, _ in
        MainActor.assumeIsolated {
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
            if self?.gesture == .swiping { self?.gesture = .draining }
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
