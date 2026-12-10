import AppKit
import Testing

@testable import KanbanUI

@MainActor
@Test func spinnerTurnsOnlyInAWindowAndStopsForReduceMotion() {
  let spinner = WorkingSpinner.SpinnerView()
  spinner.update(color: .systemBlue, spins: true)
  #expect(!spinner.isSpinning)

  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 40, height: 40), styleMask: .borderless, backing: .buffered,
    defer: true)
  window.isReleasedWhenClosed = false
  window.contentView?.addSubview(spinner)
  #expect(spinner.isSpinning)

  spinner.update(color: .systemBlue, spins: false)
  #expect(!spinner.isSpinning)

  spinner.update(color: .systemBlue, spins: true)
  #expect(spinner.isSpinning)

  spinner.removeFromSuperview()
  #expect(!spinner.isSpinning)
}
