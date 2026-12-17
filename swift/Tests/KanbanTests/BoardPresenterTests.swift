import AppKit
import Testing

@testable import Kanban

@MainActor
private final class Recorder {
  var steps: [String] = []
  var visible: Set<ObjectIdentifier> = []
  let center = NotificationCenter()

  func presenter() -> BoardPresenter {
    BoardPresenter(
      setActivationPolicy: { self.steps.append($0 == .regular ? "regular" : "accessory") },
      activate: { self.steps.append("activate") },
      notificationCenter: center,
      isVisible: { self.visible.contains(ObjectIdentifier($0)) }
    )
  }

  func show(_ window: NSWindow) {
    visible.insert(ObjectIdentifier(window))
  }

  func close(_ window: NSWindow) {
    center.post(name: NSWindow.willCloseNotification, object: window)
    visible.remove(ObjectIdentifier(window))
  }
}

@MainActor
private func makeWindow() -> NSWindow {
  NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: true)
}

@MainActor
@Test func presentSwitchesToRegularThenOpensThenActivates() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  presenter.connect { recorder.steps.append("open") }

  presenter.present()

  #expect(recorder.steps == ["regular", "open", "activate"])
}

@MainActor
@Test func presentBeforeConnectingWaitsForTheWindowOpener() {
  let recorder = Recorder()
  let presenter = recorder.presenter()

  presenter.present()
  #expect(recorder.steps.isEmpty)

  presenter.connect { recorder.steps.append("open") }
  #expect(recorder.steps == ["regular", "open", "activate"])

  presenter.connect { recorder.steps.append("open again") }
  #expect(recorder.steps == ["regular", "open", "activate"])
}

@MainActor
@Test(arguments: [PresentedWindow.board, .settings])
func presentingAWindowClosesThePopoverLast(window: PresentedWindow) {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  presenter.connectPopover { recorder.steps.append("close popover") }

  presenter.present(window)
  #expect(recorder.steps.isEmpty, "the popover stays until a window can take its place")

  presenter.connect(window) { recorder.steps.append("open") }
  #expect(recorder.steps == ["regular", "open", "activate", "close popover"])
}

@MainActor
@Test func closingTheBoardWindowReturnsToAccessory() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let board = makeWindow()
  presenter.track(board)

  recorder.close(board)

  #expect(recorder.steps == ["accessory"])
}

@MainActor
@Test func closingOtherWindowsKeepsTheRegularPolicy() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let board = makeWindow()
  presenter.track(board)

  recorder.close(makeWindow())
  recorder.close(makeWindow())

  #expect(recorder.steps.isEmpty)
}

@MainActor
@Test func aReopenedBoardWindowIsTrackedAgain() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let first = makeWindow()
  presenter.track(first)
  recorder.close(first)

  let second = makeWindow()
  presenter.track(second)
  recorder.close(first)
  recorder.close(second)

  #expect(recorder.steps == ["accessory", "accessory"])
}

@MainActor
@Test func aReusedBoardWindowReturnsToAccessoryOnEveryClose() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  presenter.connect { recorder.steps.append("open") }
  let board = makeWindow()
  presenter.track(board)

  recorder.close(board)
  presenter.present()
  recorder.close(board)

  #expect(recorder.steps == ["accessory", "regular", "open", "activate", "accessory"])
}

@MainActor
@Test func settingsOpensLikeTheBoard() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  presenter.connect(.settings) { recorder.steps.append("open settings") }

  presenter.present(.settings)

  #expect(recorder.steps == ["regular", "open settings", "activate"])
}

@MainActor
@Test func theAppStaysInTheDockWhileTheOtherWindowIsVisible() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let board = makeWindow()
  let settings = makeWindow()
  presenter.track(board)
  presenter.track(settings, as: .settings)
  recorder.show(board)
  recorder.show(settings)

  recorder.close(settings)
  #expect(recorder.steps.isEmpty)

  // The Window menu reopens the reused Settings window without the presenter or the reader.
  recorder.show(settings)
  recorder.close(board)
  #expect(recorder.steps.isEmpty)

  recorder.close(settings)
  #expect(recorder.steps == ["accessory"])
}
