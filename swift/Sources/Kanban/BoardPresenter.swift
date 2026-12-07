import AppKit
import SwiftUI

/// Shows the board in the Dock and Cmd-Tab while its window is open; the process otherwise stays an accessory app.
@MainActor
final class BoardPresenter {
  private let setActivationPolicy: (NSApplication.ActivationPolicy) -> Void
  private let activate: () -> Void
  private let notificationCenter: NotificationCenter
  private var openBoardWindow: (() -> Void)?
  private var presentWhenConnected = false
  private weak var boardWindow: NSWindow?
  private var closeObserver: NSObjectProtocol?

  init(
    setActivationPolicy: @escaping (NSApplication.ActivationPolicy) -> Void = { NSApp.setActivationPolicy($0) },
    // Cooperative NSApp.activate() leaves the board behind the previous app right after the switch from .accessory.
    activate: @escaping () -> Void = { NSApp.activate(ignoringOtherApps: true) },
    notificationCenter: NotificationCenter = .default
  ) {
    self.setActivationPolicy = setActivationPolicy
    self.activate = activate
    self.notificationCenter = notificationCenter
  }

  /// SwiftUI hands out the window opener only inside a view, which may appear after launch asks to present.
  func connect(openBoardWindow: @escaping () -> Void) {
    self.openBoardWindow = openBoardWindow
    if presentWhenConnected {
      presentWhenConnected = false
      present()
    }
  }

  func present() {
    guard let openBoardWindow else {
      presentWhenConnected = true
      return
    }
    setActivationPolicy(.regular)
    openBoardWindow()
    activate()
  }

  func track(boardWindow window: NSWindow) {
    guard window !== boardWindow else { return }
    stopObservingClose()
    boardWindow = window
    closeObserver = notificationCenter.addObserver(
      forName: NSWindow.willCloseNotification, object: window, queue: nil
    ) { [weak self] _ in
      MainActor.assumeIsolated { self?.boardWindowWillClose() }
    }
  }

  /// SwiftUI reuses the board's NSWindow when it reopens, without moving the reader view again, so the observer stays.
  private func boardWindowWillClose() {
    setActivationPolicy(.accessory)
  }

  private func stopObservingClose() {
    if let closeObserver { notificationCenter.removeObserver(closeObserver) }
    closeObserver = nil
  }
}

/// Reports the NSWindow hosting it, so the presenter can tell the board apart from the popover, sheets, and alerts.
struct WindowReader: NSViewRepresentable {
  let onWindow: (NSWindow) -> Void

  func makeNSView(context: Context) -> ReportingView {
    let view = ReportingView()
    view.onWindow = onWindow
    return view
  }

  func updateNSView(_ view: ReportingView, context: Context) {
    view.onWindow = onWindow
  }

  final class ReportingView: NSView {
    var onWindow: ((NSWindow) -> Void)?

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let window { onWindow?(window) }
    }
  }
}

/// The menu bar label is the one view SwiftUI renders at launch, so it connects the window opener.
struct ConnectingMenuBarLabel<Label: View>: View {
  let presenter: BoardPresenter
  @ViewBuilder let label: Label
  @Environment(\.openWindow) private var openWindow

  var body: some View {
    label.onAppear {
      presenter.connect { openWindow(id: BoardPresenter.windowID) }
    }
  }
}

extension BoardPresenter {
  static let windowID = "board"
}
