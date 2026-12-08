import AppKit
import Foundation
import KanbanUI
import SwiftUI

@main
enum KanbanMain {
  @MainActor
  static func main() {
    let arguments = CommandLine.arguments.dropFirst()
    guard arguments.first == "--snapshot" else {
      // The menu bar popover’s system glass follows the app appearance.
      NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
      KanbanApp.main()
      return
    }

    do {
      let dataDirectory = try LaunchMode.snapshot.dataDirectory(from: arguments.dropFirst())
      let summary = try SnapshotSummary.read(dataDirectory: dataDirectory)
      let json = try JSONEncoder().encode(summary)
      print(String(decoding: json, as: UTF8.self))
    } catch {
      FileHandle.standardError.write(Data("\(error.localizedDescription)\n".utf8))
      exit(EXIT_FAILURE)
    }
  }
}

private struct KanbanApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
  @State private var model: BoardModel

  init() {
    let notifications = SystemNotifications()
    let model = Self.makeModel(notificationSink: notifications)
    _model = State(initialValue: model)
    appDelegate.configure(model: model, notifications: notifications)
  }

  var body: some Scene {
    let presenter = appDelegate.presenter
    MenuBarExtra {
      PopoverView(model: model, presentBoard: presenter.present)
    } label: {
      ConnectingMenuBarLabel(presenter: presenter) {
        MenuBarLabel(count: model.projection?.counts.attention ?? 0)
      }
    }
    .menuBarExtraStyle(.window)

    // Suppressed so a future login-item launch can stay in the menu bar; user launches present it from the delegate.
    Window("Kanban", id: BoardPresenter.windowID) {
      BoardWindowView(model: model)
        .background(WindowReader { presenter.track(boardWindow: $0) })
    }
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(Theme.Metric.windowDefault)
    .windowStyle(.hiddenTitleBar)
    .commands {
      CommandMenu("Go") {
        Button("Back") { model.goBack() }
          .keyboardShortcut("[", modifiers: .command)
          .disabled(!model.canGoBack || model.newTaskRequested)
        Button("Forward") { model.goForward() }
          .keyboardShortcut("]", modifiers: .command)
          .disabled(!model.canGoForward || model.newTaskRequested)
      }
    }
  }

  private static func makeModel(notificationSink: any NotificationSink) -> BoardModel {
    do {
      let dataDirectory = try LaunchMode.window.dataDirectory(from: CommandLine.arguments.dropFirst())
      return BoardModel(dataDirectory: dataDirectory, live: true, notificationSink: notificationSink)
    } catch {
      return BoardModel(dataDirectory: nil, launchError: error.localizedDescription)
    }
  }
}

@MainActor
private final class AppDelegate: NSObject, NSApplicationDelegate {
  let presenter = BoardPresenter()
  private lazy var routing = NotificationRouting(present: presenter.present)
  private weak var model: BoardModel?
  private var notifications: SystemNotifications?
  private var terminating = false

  func configure(model: BoardModel, notifications: SystemNotifications) {
    self.model = model
    self.notifications = notifications
    Task {
      await routing.register { [weak model] in await model?.open($0) }
    }
  }

  func applicationWillFinishLaunching(_ notification: Notification) {
    notifications?.start(routing: routing)
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    presenter.present()
  }

  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
    presenter.present()
    return false
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    guard let model else { return .terminateNow }
    if !terminating {
      terminating = true
      Task { [weak model] in
        await model?.shutdown()
        NSApp.reply(toApplicationShouldTerminate: true)
      }
    }
    return .terminateLater
  }
}
