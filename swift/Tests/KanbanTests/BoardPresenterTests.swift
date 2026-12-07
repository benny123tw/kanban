import AppKit
import Testing

@testable import Kanban

@MainActor
private final class Recorder {
  var steps: [String] = []
  let center = NotificationCenter()

  func presenter() -> BoardPresenter {
    BoardPresenter(
      setActivationPolicy: { self.steps.append($0 == .regular ? "regular" : "accessory") },
      activate: { self.steps.append("activate") },
      notificationCenter: center
    )
  }

  func close(_ window: NSWindow) {
    center.post(name: NSWindow.willCloseNotification, object: window)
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
@Test func closingTheBoardWindowReturnsToAccessory() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let board = makeWindow()
  presenter.track(boardWindow: board)

  recorder.close(board)

  #expect(recorder.steps == ["accessory"])
}

@MainActor
@Test func closingOtherWindowsKeepsTheRegularPolicy() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let board = makeWindow()
  presenter.track(boardWindow: board)

  recorder.close(makeWindow())
  recorder.close(makeWindow())

  #expect(recorder.steps.isEmpty)
}

@MainActor
@Test func aReopenedBoardWindowIsTrackedAgain() {
  let recorder = Recorder()
  let presenter = recorder.presenter()
  let first = makeWindow()
  presenter.track(boardWindow: first)
  recorder.close(first)

  let second = makeWindow()
  presenter.track(boardWindow: second)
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
  presenter.track(boardWindow: board)

  recorder.close(board)
  presenter.present()
  recorder.close(board)

  #expect(recorder.steps == ["accessory", "regular", "open", "activate", "accessory"])
}
