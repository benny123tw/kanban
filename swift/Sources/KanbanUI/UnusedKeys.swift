import AppKit

/// AppKit plays the alert sound when a key runs off the end of the responder chain. This responder ends the chain
/// instead and takes the key, apart from keys with ⌘. Windows do not retain it, so its owner must outlive them.
@MainActor
public final class UnusedKeys: NSResponder {
  var currentEvent: () -> NSEvent? = { NSApp.currentEvent }

  /// AppKit sends keys only to the key window. Sheets, alerts, and the menu bar window each have a chain of their own.
  public func takeKeysInEveryWindow() {
    NotificationCenter.default.addObserver(
      self, selector: #selector(windowBecameKey), name: NSWindow.didBecomeKeyNotification, object: nil)
  }

  @objc private func windowBecameKey(_ notification: Notification) {
    if let window = notification.object as? NSWindow { takeKeys(in: window) }
  }

  func takeKeys(in window: NSWindow) {
    var last: NSResponder = window
    while let next = last.nextResponder {
      if next === self { return }
      last = next
    }
    last.nextResponder = self
  }

  override public func keyDown(with event: NSEvent) {
    if event.modifierFlags.contains(.command) { super.keyDown(with: event) }
  }

  /// A text view passes on a key that it has no use for as `noop:`, and a window passes on an Esc as `cancel:`.
  override public func doCommand(by selector: Selector) {
    if currentEvent()?.modifierFlags.contains(.command) == true { super.doCommand(by: selector) }
  }
}
