import AppKit
import SwiftUI

enum PresentedWindow: Hashable {
  case board, settings
}

/// Shows the app in the Dock and Cmd-Tab while the board or Settings is open; the process otherwise stays an accessory app.
@MainActor
final class BoardPresenter {
  private let setActivationPolicy: (NSApplication.ActivationPolicy) -> Void
  private let activate: () -> Void
  private let notificationCenter: NotificationCenter
  private let isVisible: (NSWindow) -> Bool
  private var openers: [PresentedWindow: () -> Void] = [:]
  private var closePopover: (() -> Void)?
  private var presentWhenConnected: Set<PresentedWindow> = []
  private var tracked: [PresentedWindow: TrackedWindow] = [:]

  init(
    setActivationPolicy: @escaping (NSApplication.ActivationPolicy) -> Void = { NSApp.setActivationPolicy($0) },
    // Cooperative NSApp.activate() leaves the board behind the previous app right after the switch from .accessory.
    activate: @escaping () -> Void = { NSApp.activate(ignoringOtherApps: true) },
    notificationCenter: NotificationCenter = .default,
    isVisible: @escaping (NSWindow) -> Bool = { $0.isVisible }
  ) {
    self.setActivationPolicy = setActivationPolicy
    self.activate = activate
    self.notificationCenter = notificationCenter
    self.isVisible = isVisible
  }

  /// SwiftUI hands out the window opener only inside a view, which may appear after launch asks to present.
  func connect(_ window: PresentedWindow = .board, opener: @escaping () -> Void) {
    openers[window] = opener
    if presentWhenConnected.remove(window) != nil {
      present(window)
    }
  }

  /// SwiftUI hands out the popover's dismiss action only inside its content, which appears when the popover first opens.
  func connectPopover(close: @escaping () -> Void) {
    closePopover = close
  }

  func present(_ window: PresentedWindow = .board) {
    guard let opener = openers[window] else {
      presentWhenConnected.insert(window)
      return
    }
    setActivationPolicy(.regular)
    opener()
    activate()
    // macOS leaves the popover open over the app's own windows.
    closePopover?()
  }

  func track(_ nsWindow: NSWindow, as window: PresentedWindow = .board) {
    guard nsWindow !== tracked[window]?.window else { return }
    if let observer = tracked[window]?.observer { notificationCenter.removeObserver(observer) }
    let observer = notificationCenter.addObserver(
      forName: NSWindow.willCloseNotification, object: nsWindow, queue: nil
    ) { [weak self] _ in
      MainActor.assumeIsolated { self?.willClose(window) }
    }
    tracked[window] = TrackedWindow(window: nsWindow, observer: observer)
  }

  /// SwiftUI reuses a window's NSWindow when it reopens, without moving the reader view again, so the observer stays.
  /// The Window menu can reopen one without `present`, so what stays visible decides the policy.
  private func willClose(_ window: PresentedWindow) {
    let otherVisible = tracked.contains { kind, entry in
      kind != window && entry.window.map(isVisible) == true
    }
    if !otherVisible { setActivationPolicy(.accessory) }
  }

  private struct TrackedWindow {
    weak var window: NSWindow?
    let observer: NSObjectProtocol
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
      presenter.connect(.board) { openWindow(id: BoardPresenter.windowID) }
      presenter.connect(.settings) { openWindow(id: BoardPresenter.settingsWindowID) }
    }
  }
}

/// Gives the presenter the popover's dismiss action. Closing the popover's NSWindow directly would leave the menu bar
/// item thinking that it is open, so the next click on the icon would do nothing.
struct ConnectingPopover<Content: View>: View {
  let presenter: BoardPresenter
  @ViewBuilder let content: Content
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    content.onAppear { presenter.connectPopover { dismiss() } }
  }
}

extension BoardPresenter {
  static let windowID = "board"
  static let settingsWindowID = "settings"
}
