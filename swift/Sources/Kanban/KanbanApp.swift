import AppKit
import Carbon.HIToolbox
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
  @State private var issues: IssueServersModel?
  private var keymap: Keymap { appDelegate.keymap }

  init() {
    let sandbox = DevSandbox.forThisBuild()
    let notifications = sandbox == nil ? SystemNotifications() : .disabled()
    let model = Self.makeModel(notificationSink: notifications, sandbox: sandbox)
    let service = LiveSetupService(notifications: notifications, sandbox: sandbox)
    let gate = SetupGate(defaults: .standard, makeIntroPlayer: { IntroMusic() }) { finish in
      SetupModel(service: service, finish: finish)
    }
    _model = State(initialValue: model)
    _gate = State(initialValue: gate)
    _issues = State(initialValue: IssueServersModel(board: model))
    let autoArchive = AutoArchiveSchedule(model: model)
    _settings = State(
      initialValue: SettingsModel(
        service: service, dataDirectory: model.dataDirectory,
        applyAppearance: { appearance in
          NSApplication.shared.appearance = appearance.appearanceName.flatMap(NSAppearance.init(named:))
        },
        applyAutoArchive: { autoArchive.apply($0) },
        board: model))
    appDelegate.configure(model: model, notifications: notifications, gate: gate, updater: AppUpdater(sandbox: sandbox))
  }

  var body: some Scene {
    let presenter = appDelegate.presenter
    let updateStatus = appDelegate.updater?.status
    MenuBarExtra {
      ConnectingPopover(presenter: presenter) {
        PopoverView(
          model: model, presentBoard: { presenter.present() },
          presentSettings: { presenter.present(.settings) },
          updateStatus: updateStatus)
      }
      .environment(keymap)
    } label: {
      ConnectingMenuBarLabel(presenter: presenter) {
        MenuBarLabel(count: model.projection?.counts.attention ?? 0)
      }
    }
    .menuBarExtraStyle(.window)

    Window("Settings", id: BoardPresenter.settingsWindowID) {
      SettingsView(
        settings: settings,
        board: model,
        issues: issues,
        setUpBusy: gate.guide?.isBusy == true,
        updateStatus: updateStatus
      ) {
        gate.open()
        presenter.present()
      }
      .background(WindowReader { presenter.track($0, as: .settings) })
      .environment(keymap)
      .environment(appDelegate.hotKeys)
    }
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(Theme.Metric.settingsDefault)
    .windowResizability(.contentMinSize)

    Window("Kanban", id: BoardPresenter.windowID) {
      SetupRoot(model: model, setup: gate)
        .background(WindowReader { presenter.track($0) })
        .environment(keymap)
        .editsProjects {
          settings.showProjects()
          presenter.present(.settings)
        }
        .opensIssueSettings {
          settings.showIssues()
          presenter.present(.settings)
        }
    }
    // Never opens itself: AppDelegate presents it on launch and reopen.
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(Theme.Metric.windowDefault)
    .windowStyle(.hiddenTitleBar)
    .commands {
      CommandGroup(replacing: .appSettings) {
        Button("Settings…") { presenter.present(.settings) }
          .keyboardShortcut(keymap.keyboardShortcut(for: .settings))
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
        .keyboardShortcut(keymap.keyboardShortcut(for: .commandPalette))
        .disabled(!paletteAvailable(model: model, gate: gate))
        Divider()
        Button("Back") { model.goBack() }
          .keyboardShortcut(keymap.keyboardShortcut(for: .back))
          .disabled(gate.isShowing || !model.canGoBack || model.sheetOpen)
        Button("Forward") { model.goForward() }
          .keyboardShortcut(keymap.keyboardShortcut(for: .forward))
          .disabled(gate.isShowing || !model.canGoForward || model.sheetOpen)
        Divider()
        ProjectCommands(model: model, keymap: keymap, available: !gate.isShowing && !model.sheetOpen) {
          presenter.present()
        }
      }
    }
  }

  /// SwiftUI writes a command's key equivalent only when its menu updates, and key equivalent
  /// dispatch doesn't update it, so a rebound command would keep its old chord until the menu
  /// next opened. The update waits a turn of the main queue, after SwiftUI re-reads the keymap.
  @MainActor fileprivate static func refreshMenuKeyEquivalents() {
    DispatchQueue.main.async {
      for case let menu? in NSApp.mainMenu?.items.map(\.submenu) ?? [] {
        menu.delegate?.menuNeedsUpdate?(menu)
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

/// The keys also work from Settings or the popover, so each brings the board forward first.
private struct ProjectCommands: View {
  let model: BoardModel
  let keymap: Keymap
  let available: Bool
  let presentBoard: @MainActor () -> Void

  var body: some View {
    Button("All Projects") {
      presentBoard()
      model.chooseByKey(nil)
    }
    .keyboardShortcut(keymap.keyboardShortcut(for: .showAllProjects))
    .disabled(!available || model.projection == nil)
    let favorites = model.projection?.index.favorites ?? []
    ForEach(Array(KeyAction.favoriteSlots.enumerated()), id: \.offset) { slot, action in
      Button(favorites.indices.contains(slot) ? favorites[slot].name : "Favorite Project \(slot + 1)") {
        presentBoard()
        model.chooseFavorite(at: slot)
      }
      .keyboardShortcut(keymap.keyboardShortcut(for: action))
      .disabled(!available || !favorites.indices.contains(slot))
    }
  }
}

@MainActor private func paletteAvailable(model: BoardModel, gate: SetupGate) -> Bool {
  !gate.isShowing && !model.sheetOpen && model.draft == nil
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
  private(set) lazy var hotKeys: GlobalHotKeys = GlobalHotKeys { [weak self] in self?.hotKeyPressed($0) }
  private(set) lazy var keymap: Keymap = Keymap { [weak self] in
    KanbanApp.refreshMenuKeyEquivalents()
    guard let self else { return }
    hotKeys.update(from: keymap)
  }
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
    hotKeys.update(from: keymap)
    _ = DistributedNotificationCenter.default().addObserver(
      forName: Notification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String), object: nil, queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self else { return }
        self.hotKeys.reregister(from: self.keymap)
      }
    }
  }

  /// Another app may have released a chord that macOS refused, so activation tries again.
  func applicationDidBecomeActive(_ notification: Notification) {
    hotKeys.update(from: keymap)
    model?.appBecameActive()
  }

  private func hotKeyPressed(_ action: KeyAction) {
    presenter.present()
    if action == .globalCommandPalette, let model, let gate, paletteAvailable(model: model, gate: gate) {
      model.paletteOpen = true
    }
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
