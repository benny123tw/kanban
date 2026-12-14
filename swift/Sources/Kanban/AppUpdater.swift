import Foundation
import KanbanUI
import Sparkle

@MainActor
final class AppUpdater: NSObject {
  private(set) lazy var status = UpdateStatus { [weak self] in
    self?.controller.checkForUpdates(nil)
  }
  private lazy var controller = SPUStandardUpdaterController(
    startingUpdater: false, updaterDelegate: self, userDriverDelegate: self)
  private var observation: NSKeyValueObservation?

  init?(sandbox: DevSandbox?) {
    guard sandbox == nil else { return nil }
    super.init()
  }

  func start() {
    observation = controller.updater.observe(\.canCheckForUpdates, options: [.initial, .new]) { [weak self] _, change in
      guard let canCheck = change.newValue else { return }
      // Sparkle uses the main thread for updater KVO notifications.
      MainActor.assumeIsolated { self?.status.canCheck = canCheck }
    }
    controller.startUpdater()
    status.lastChecked = controller.updater.lastUpdateCheckDate
  }

  func updateWillShow(version: String, userInitiated: Bool) {
    guard !userInitiated else { return }
    status.availableVersion = version
  }
}

extension AppUpdater: SPUUpdaterDelegate {
  func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
    status.lastChecked = updater.lastUpdateCheckDate
  }
}

extension AppUpdater: @preconcurrency SPUStandardUserDriverDelegate {
  var supportsGentleScheduledUpdateReminders: Bool { true }

  func standardUserDriverWillHandleShowingUpdate(
    _ handleShowingUpdate: Bool, forUpdate update: SUAppcastItem, state: SPUUserUpdateState
  ) {
    updateWillShow(version: update.displayVersionString, userInitiated: state.userInitiated)
  }

  func standardUserDriverDidReceiveUserAttention(forUpdate update: SUAppcastItem) {
    status.availableVersion = nil
  }

  func standardUserDriverWillFinishUpdateSession() {
    status.availableVersion = nil
  }
}
