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
      KanbanApp.main()
      return
    }

    do {
      var dataDirectory = try LaunchMode.snapshot.dataDirectory(from: arguments.dropFirst())
      if let sandbox = DevSandbox.forThisBuild() {
        dataDirectory = try sandbox.dataDirectory(launchArgument: dataDirectory)
      }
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
  @State private var gate: SetupGate
  @State private var settings: SettingsModel

  init() {
    let sandbox = DevSandbox.forThisBuild()
    let notifications = sandbox == nil ? SystemNotifications() : .disabled()
    let model = Self.makeModel(notificationSink: notifications, sandbox: sandbox)
    let service = LiveSetupService(notifications: notifications, sandbox: sandbox)
    let gate = SetupGate(defaults: .standard) { finish in
      SetupModel(service: service, finish: finish)
    }
    _model = State(initialValue: model)
    _gate = State(initialValue: gate)
    _settings = State(initialValue: SettingsModel(service: service, dataDirectory: model.dataDirectory) { appearance in
      NSApplication.shared.appearance = appearance.appearanceName.flatMap(NSAppearance.init(named:))
    })
    appDelegate.configure(model: model, notifications: notifications, gate: gate, updater: AppUpdater(sandbox: sandbox))
  }

  var body: some Scene {
    let presenter = appDelegate.presenter
    let updateStatus = appDelegate.updater?.status
    MenuBarExtra {
      PopoverView(
        model: model, presentBoard: { presenter.present() },
        presentSettings: { presenter.present(.settings) },
        updateStatus: updateStatus)
    } label: {
      ConnectingMenuBarLabel(presenter: presenter) {
        MenuBarLabel(count: model.projection?.counts.attention ?? 0)
      }
    }
    .menuBarExtraStyle(.window)

    Window("Settings", id: BoardPresenter.settingsWindowID) {
      SettingsView(
        settings: settings,
        setUpBusy: gate.guide?.isBusy == true,
        updateStatus: updateStatus
      ) {
        gate.open()
        presenter.present()
      }
      .background(WindowReader { presenter.track($0, as: .settings) })
    }
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(width: Theme.Metric.settingsWidth, height: 760)
    .windowResizability(.contentMinSize)

    // Suppressed so a future login-item launch can stay in the menu bar; user launches present it from the delegate.
    Window("Kanban", id: BoardPresenter.windowID) {
      SetupRoot(model: model, setup: gate)
        .background(WindowReader { presenter.track($0) })
    }
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(Theme.Metric.windowDefault)
    .windowStyle(.hiddenTitleBar)
    .commands {
      CommandGroup(replacing: .appSettings) {
        Button("Settings…") { presenter.present(.settings) }
          .keyboardShortcut(AppShortcut.settings.keyboardShortcut)
      }
      AppInfoCommands(updateStatus: updateStatus, gate: gate) {
        gate.open()
        presenter.present()
      }
      CommandMenu("Go") {
        Button("Command Palette…") {
          // From Settings or the popover, ⌘K brings the board forward so the palette's field gets the keys.
          if !model.paletteOpen { presenter.present() }
          model.paletteOpen.toggle()
        }
        .keyboardShortcut(AppShortcut.commandPalette.keyboardShortcut)
        .disabled(gate.isShowing || model.newTaskRequested || model.draft != nil)
        Divider()
        Button("Back") { model.goBack() }
          .keyboardShortcut(AppShortcut.back.keyboardShortcut)
          .disabled(gate.isShowing || !model.canGoBack || model.newTaskRequested)
        Button("Forward") { model.goForward() }
          .keyboardShortcut(AppShortcut.forward.keyboardShortcut)
          .disabled(gate.isShowing || !model.canGoForward || model.newTaskRequested)
      }
    }
  }

  private static func makeModel(notificationSink: any NotificationSink, sandbox: DevSandbox?) -> BoardModel {
    do {
      var dataDirectory = try LaunchMode.window.dataDirectory(from: CommandLine.arguments.dropFirst())
      if let sandbox { dataDirectory = try sandbox.dataDirectory(launchArgument: dataDirectory) }
      return BoardModel(
        dataDirectory: dataDirectory, live: true, environment: ProcessInfo.processInfo.environment,
        notificationSink: notificationSink)
    } catch {
      return BoardModel(dataDirectory: nil, launchError: error.localizedDescription)
    }
  }
}

private struct AppInfoCommands: Commands {
  let updateStatus: UpdateStatus?
  let gate: SetupGate
  let setUpAgents: @MainActor () -> Void

  var body: some Commands {
    CommandGroup(after: .appInfo) {
      if let updateStatus {
        Button("Check for Updates…", action: updateStatus.check)
          .disabled(!updateStatus.canCheck)
      }
      Button("Set Up Agents…", action: setUpAgents)
        .disabled(gate.guide?.isBusy == true)
    }
  }
}

@MainActor
private final class AppDelegate: NSObject, NSApplicationDelegate {
  let presenter = BoardPresenter()
  private lazy var routing = NotificationRouting(present: { [presenter] in presenter.present() })
  private weak var model: BoardModel?
  private var notifications: SystemNotifications?
  private var gate: SetupGate?
  private(set) var updater: AppUpdater?
  private var terminating = false

  func configure(model: BoardModel, notifications: SystemNotifications, gate: SetupGate, updater: AppUpdater?) {
    self.model = model
    self.notifications = notifications
    self.gate = gate
    self.updater = updater
    Task {
      await routing.register { [weak model] in await model?.open($0) }
    }
  }

  func applicationWillFinishLaunching(_ notification: Notification) {
    notifications?.start(routing: routing)
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    gate?.launch()
    presenter.present()
    updater?.start()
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
