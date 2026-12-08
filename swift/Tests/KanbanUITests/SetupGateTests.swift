import Foundation
import Testing

@testable import KanbanUI

@MainActor
struct SetupGateTests {
  private func withDefaults(_ test: @MainActor (UserDefaults) async throws -> Void) async throws {
    let suite = "KanbanUITests.SetupGate.\(UUID())"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    try await test(defaults)
  }

  @Test func openingOrDeferringSetupWaitsForToolInstallationToFinish() async throws {
    try await withDefaults { defaults in
      let service = FakeSetupService()
      service.pausePathCheck = true
      let gate = SetupGate(defaults: defaults) { SetupModel(service: service, finish: $0) }
      gate.launch()
      let guide = try #require(gate.guide)
      await guide.primary()

      let install = Task { await guide.primary() }
      await service.waitForPathCheck()
      #expect(guide.isBusy)
      gate.open()
      guide.setUpLater()
      #expect(gate.guide === guide)
      #expect(defaults.string(forKey: "setupState") == nil)

      service.resolvePathCheck(.found)
      await install.value
      #expect(!guide.isBusy)
      guide.setUpLater()
      #expect(!gate.isShowing)
      #expect(defaults.string(forKey: "setupState") == "deferred")
    }
  }

  @Test(arguments: [nil, "none", "deferred", "completed", "unknown"] as [String?])
  func launchUsesThePersistedSetupState(_ state: String?) async throws {
    try await withDefaults { defaults in
      defaults.set(state, forKey: "setupState")
      let gate = SetupGate(defaults: defaults) {
        SetupModel(service: FakeSetupService(), finish: $0)
      }
      gate.launch()
      #expect(gate.isShowing == (state == nil || state == "none"))
      if gate.isShowing { #expect(gate.guide?.step == .welcome) }
      #expect(defaults.string(forKey: "setupState") == state)
    }
  }

  @Test func openReplacesTheGuideAtWelcomeAndDeferralPersists() async throws {
    try await withDefaults { defaults in
      defaults.set("completed", forKey: "setupState")
      let gate = SetupGate(defaults: defaults) {
        SetupModel(service: FakeSetupService(), finish: $0)
      }
      gate.launch()
      #expect(!gate.isShowing)

      gate.open()
      let original = try #require(gate.guide)
      await original.primary()
      #expect(original.step == .tools)
      gate.open()
      let reopened = try #require(gate.guide)
      #expect(reopened !== original)
      #expect(reopened.step == .welcome)

      original.setUpLater()
      #expect(gate.guide === reopened)
      #expect(defaults.string(forKey: "setupState") == "completed")
      reopened.setUpLater()
      #expect(defaults.string(forKey: "setupState") == "deferred")
      #expect(!gate.isShowing)
      gate.launch()
      #expect(!gate.isShowing)
      gate.open()
      #expect(gate.guide?.step == .welcome)
    }
  }

  @Test func openingTheBoardPersistsCompletion() async throws {
    try await withDefaults { defaults in
      let gate = SetupGate(defaults: defaults) {
        SetupModel(service: FakeSetupService(), finish: $0)
      }
      gate.launch()
      let guide = try #require(gate.guide)
      await guide.primary()
      guide.skip()
      await skipAgents(guide)
      guide.skip()
      #expect(guide.step == .done)
      await guide.primary()

      #expect(defaults.string(forKey: "setupState") == "completed")
      #expect(!gate.isShowing)
      gate.launch()
      #expect(!gate.isShowing)
    }
  }
}
