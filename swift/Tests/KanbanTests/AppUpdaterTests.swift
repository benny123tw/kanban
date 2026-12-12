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
