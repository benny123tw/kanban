import Foundation
import Testing

@testable import KanbanUI

@MainActor
@Suite(.endsHangs)
struct SetupGateTests {
  private func withDefaults(_ test: @MainActor (UserDefaults) async throws -> Void) async throws {
    let temporary = try TemporaryDefaults()
    defer { temporary.remove() }
    try await test(temporary.defaults)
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

  private func gate(_ defaults: UserDefaults, player: FakeIntroPlayer? = nil) -> SetupGate {
    SetupGate(defaults: defaults, makeIntroPlayer: { player }) {
      SetupModel(service: FakeSetupService(), finish: $0)
    }
  }

  /// Runs the intro on the clock until Get Started is there to press.
  private func reachWelcome(_ intro: IntroModel) {
    intro.tick(at: Date(timeIntervalSinceReferenceDate: 0))
    intro.tick(at: Date(timeIntervalSinceReferenceDate: 9.2))
  }

  /// Launch arguments reach the defaults as strings, so "NO" must replay the intro.
  @Test(arguments: [
    (nil, nil, true), (nil, "NO", true), ("none", "NO", true), ("none", nil, true), (nil, "YES", false),
    ("none", "YES", false), ("deferred", nil, false), ("completed", nil, false), ("completed", "NO", false),
  ] as [(String?, String?, Bool)])
  func onlyAFirstLaunchPlaysTheIntro(setupState: String?, introPlayed: String?, plays: Bool) async throws {
    try await withDefaults { defaults in
      defaults.set(setupState, forKey: "setupState")
      defaults.set(introPlayed, forKey: "introPlayed")
      let gate = gate(defaults)
      gate.launch()
      #expect((gate.intro != nil) == plays)
    }
  }

  @Test func quittingBeforeTheWelcomeScreenPlaysTheIntroAgain() async throws {
    try await withDefaults { defaults in
      let first = gate(defaults)
      first.launch()
      let intro = try #require(first.intro)
      intro.tick(at: Date(timeIntervalSinceReferenceDate: 0))
      intro.tick(at: Date(timeIntervalSinceReferenceDate: 9))

      let second = gate(defaults)
      second.launch()
      reachWelcome(try #require(second.intro))

      let third = gate(defaults)
      third.launch()
      #expect(third.intro == nil)
      #expect(third.isShowing, "setup is still unfinished")
    }
  }

  @Test func skippingCountsAsHavingSeenTheIntro() async throws {
    try await withDefaults { defaults in
      let first = gate(defaults)
      first.launch()
      first.intro?.skip()
      let second = gate(defaults)
      second.launch()
      #expect(second.intro == nil)
      #expect(second.isShowing)
    }
  }

  @Test func openingSetupEndsTheIntroAndNeverStartsOne() async throws {
    try await withDefaults { defaults in
      let player = FakeIntroPlayer()
      let first = gate(defaults, player: player)
      first.launch()
      first.intro?.tick(at: Date(timeIntervalSinceReferenceDate: 0))
      first.open()
      #expect(first.intro == nil)
      #expect(first.guide?.step == .welcome)
      #expect(player.stops == [0.6])

      let second = gate(defaults)
      second.launch()
      #expect(second.intro == nil)
    }
    try await withDefaults { defaults in
      let gate = gate(defaults)
      gate.open()
      #expect(gate.isShowing)
      #expect(gate.intro == nil)
    }
  }

  @Test func settingUpLaterFromTheWelcomeScreenFadesTheMusicAndDefers() async throws {
    try await withDefaults { defaults in
      let player = FakeIntroPlayer()
      let gate = gate(defaults, player: player)
      gate.launch()
      let intro = try #require(gate.intro)
      intro.tick(at: Date(timeIntervalSinceReferenceDate: 0))
      player.position = 9.2
      intro.tick(at: Date(timeIntervalSinceReferenceDate: 9.2))
      #expect(intro.phase == .waiting)

      gate.guide?.setUpLater()
      #expect(!gate.isShowing)
      #expect(player.stops == [0.6])
      #expect(defaults.string(forKey: "setupState") == "deferred")
    }
  }
}
