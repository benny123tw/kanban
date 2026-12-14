import Foundation
import Observation
import Sparkle
import Testing

@testable import Kanban

@MainActor
@Test func onlyScheduledUpdatesLeaveAReminderUntilAttentionOrSessionEnd() async throws {
  let updater = try #require(AppUpdater(sandbox: nil))
  let status = updater.status
  let delegate: any SPUStandardUserDriverDelegate = updater
  #expect(delegate.supportsGentleScheduledUpdateReminders == true)
  #expect(!status.canCheck)

  updater.updateWillShow(version: "0.2.1", userInitiated: true)
  #expect(status.availableVersion == nil)

  await confirmation("A scheduled update invalidates observers of the available version") { changed in
    withObservationTracking {
      _ = status.availableVersion
    } onChange: {
      changed()
    }
    updater.updateWillShow(version: "0.2.1", userInitiated: false)
  }
  #expect(status.availableVersion == "0.2.1")
  delegate.standardUserDriverDidReceiveUserAttention?(forUpdate: SUAppcastItem.empty())
  #expect(status.availableVersion == nil)

  updater.updateWillShow(version: "0.2.2", userInitiated: false)
  #expect(status.availableVersion == "0.2.2")
  delegate.standardUserDriverWillFinishUpdateSession?()
  #expect(status.availableVersion == nil)
}

@MainActor
@Test func onlyAFeedWithNothingNewerConfirmsThatKanbanIsUpToDate() throws {
  let updater = try #require(AppUpdater(sandbox: nil))
  let delegate: any SPUUpdaterDelegate = updater
  let sparkle = SPUUpdater(
    hostBundle: .main, applicationBundle: .main, userDriver: SPUStandardUserDriver(hostBundle: .main, delegate: nil),
    delegate: nil)
  func noUpdate(_ reason: SPUNoUpdateFoundReason) -> NSError {
    NSError(
      domain: SUSparkleErrorDomain, code: Int(SUError.noUpdateError.rawValue),
      userInfo: [SPUNoUpdateFoundReasonKey: reason.rawValue])
  }
  #expect(updater.status.lastCheck == nil)

  delegate.updaterDidNotFindUpdate?(sparkle, error: noUpdate(.systemIsTooOld))
  let tooOld = try #require(updater.status.lastCheck)
  #expect(!tooOld.upToDate)

  for reason in [SPUNoUpdateFoundReason.onLatestVersion, .onNewerThanLatestVersion] {
    delegate.updaterDidNotFindUpdate?(sparkle, error: noUpdate(reason))
    #expect(updater.status.lastCheck?.upToDate == true)
  }
  let confirmed = try #require(updater.status.lastCheck)
  #expect(confirmed.date >= tooOld.date)

  delegate.updater?(sparkle, didAbortWithError: NSError(domain: NSURLErrorDomain, code: NSURLErrorNotConnectedToInternet))
  #expect(updater.status.lastCheck == confirmed)

  delegate.updater?(sparkle, didFindValidUpdate: SUAppcastItem.empty())
  #expect(updater.status.lastCheck?.upToDate == false)
}
