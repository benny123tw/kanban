import AppKit

/// Shows a sheet's or a popover's content by itself, where SwiftUI's `dismiss()` asks the window to close. NSWindow would
/// then play the alert sound, or click its close button if it has one, and the click stops the main run loop, which ends
/// the test process before the tests that are left.
class DismissibleWindow: NSWindow {
  override func performClose(_ sender: Any?) {}
}
