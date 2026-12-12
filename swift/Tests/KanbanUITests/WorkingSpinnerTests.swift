import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
private func makeWindow() -> NSWindow {
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 40, height: 40), styleMask: .borderless, backing: .buffered,
    defer: true)
  window.isReleasedWhenClosed = false
  return window
}

@MainActor
@Test func spinnerTurnsOnlyWhileItsWindowIsVisible() {
  var visible = true
  let spinner = WorkingSpinner.SpinnerView()
  spinner.isWindowVisible = { _ in visible }
  spinner.update(color: .systemBlue, spins: true)
  #expect(!spinner.isSpinning)

  let window = makeWindow()
  window.contentView?.addSubview(spinner)
  #expect(spinner.isSpinning)

  visible = false
  NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
  #expect(!spinner.isSpinning)

  visible = true
  NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
  #expect(spinner.isSpinning)

  spinner.update(color: .systemBlue, spins: false)
  #expect(!spinner.isSpinning)

  spinner.update(color: .systemBlue, spins: true)
  spinner.removeFromSuperview()
  #expect(!spinner.isSpinning)
}

@MainActor
@Test func spinnerLetsClicksReachTheButtonAroundIt() {
  let spinner = WorkingSpinner.SpinnerView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
  #expect(spinner.hitTest(NSPoint(x: 5, y: 5)) == nil)
}

@MainActor
@Test func spinnerUpdatesItsLayerColorWhenTheWindowAppearanceChanges() throws {
  let window = makeWindow()
  window.appearance = NSAppearance(named: .aqua)
  let spinner = WorkingSpinner.SpinnerView()
  window.contentView?.addSubview(spinner)
  spinner.update(color: NSColor(Theme.working), spins: false)
  let arc = try #require(spinner.layer?.sublayers?.first as? CAShapeLayer)
  let light = try #require(arc.strokeColor)
  #expect(light == NSColor(srgbRed: 33 / 255, green: 105 / 255, blue: 189 / 255, alpha: 1).cgColor)

  window.appearance = NSAppearance(named: .darkAqua)
  #expect(arc.strokeColor == NSColor(srgbRed: 78 / 255, green: 167 / 255, blue: 252 / 255, alpha: 1).cgColor)
}

@MainActor
@Test func reduceMotionStopsTheWorkingGlyph() throws {
  func spinner(reduceMotion: Bool) throws -> WorkingSpinner.SpinnerView {
    let host = NSHostingView(rootView: WorkingGlyph(reduceMotion: reduceMotion))
    host.frame = NSRect(x: 0, y: 0, width: 20, height: 20)
    let window = makeWindow()
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    let found = try #require(host.firstSubview(of: WorkingSpinner.SpinnerView.self))
    found.isWindowVisible = { _ in true }
    NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
    return found
  }

  #expect(try spinner(reduceMotion: false).isSpinning)
  #expect(try !spinner(reduceMotion: true).isSpinning)
}

extension NSView {
  fileprivate func firstSubview<View: NSView>(of type: View.Type) -> View? {
    for subview in subviews {
      if let match = subview as? View ?? subview.firstSubview(of: type) { return match }
    }
    return nil
  }
}
