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
  @State private var model = Self.makeModel()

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

  private static func makeModel() -> BoardModel {
    do {
      let dataDirectory = try LaunchMode.window.dataDirectory(from: CommandLine.arguments.dropFirst())
      let model = BoardModel(dataDirectory: dataDirectory, live: true)
      AppDelegate.model = model
      return model
    } catch {
      return BoardModel(dataDirectory: nil, launchError: error.localizedDescription)
    }
  }
}

@MainActor
private final class AppDelegate: NSObject, NSApplicationDelegate {
  static weak var model: BoardModel?
  let presenter = BoardPresenter()
  private var terminating = false

  func applicationDidFinishLaunching(_ notification: Notification) {
    presenter.present()
  }

  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
    presenter.present()
    return false
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    guard let model = Self.model else { return .terminateNow }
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
