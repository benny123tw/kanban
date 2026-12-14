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
  }

  func updateWillShow(version: String, userInitiated: Bool) {
    guard !userInitiated else { return }
    status.availableVersion = version
  }

  /// Sparkle also reports no update when the newest version needs another macOS or Mac, so only
  /// these reasons mean this app is the newest.
  static func isUpToDate(noUpdateFound error: any Error) -> Bool {
    let reason = (error as NSError).userInfo[SPUNoUpdateFoundReasonKey] as? OSStatus
    return reason == SPUNoUpdateFoundReason.onLatestVersion.rawValue
      || reason == SPUNoUpdateFoundReason.onNewerThanLatestVersion.rawValue
  }
}

/// Sparkle records `lastUpdateCheckDate` even for a check that couldn't reach the feed, so the
/// status follows these results instead.
extension AppUpdater: SPUUpdaterDelegate {
  func updaterDidNotFindUpdate(_ updater: SPUUpdater, error: any Error) {
    status.lastCheck = UpdateCheck(date: Date(), upToDate: Self.isUpToDate(noUpdateFound: error))
  }

  func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
    status.lastCheck = UpdateCheck(date: Date(), upToDate: false)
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
