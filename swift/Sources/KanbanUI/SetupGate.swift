import Foundation
import Observation

@MainActor @Observable
public final class SetupGate {
  public private(set) var guide: SetupModel?
  /// The first launch's intro. It stays after it finishes, because its music can still ring under the guide.
  private(set) var intro: IntroModel?
  public var isShowing: Bool { guide != nil }

  private let defaults: UserDefaults
  private let makeIntroPlayer: @MainActor () -> (any IntroPlayer)?
  private let makeModel: @MainActor (@escaping @MainActor (SetupOutcome) -> Void) -> SetupModel
  private var generation = 0

  public init(
    defaults: UserDefaults,
    makeIntroPlayer: @escaping @MainActor () -> (any IntroPlayer)? = { nil },
    makeModel:
      @escaping @MainActor (_ finish: @escaping @MainActor (SetupOutcome) -> Void) -> SetupModel
  ) {
    self.defaults = defaults
    self.makeIntroPlayer = makeIntroPlayer
    self.makeModel = makeModel
  }

  public func launch() {
    guard !isShowing else { return }
    switch defaults.string(forKey: "setupState") {
    case nil, "none":
      open()
      if !defaults.bool(forKey: "introPlayed") {
        intro = IntroModel(player: makeIntroPlayer()) { [defaults] in defaults.set(true, forKey: "introPlayed") }
      }
    default: break
    }
  }

  public func open() {
    endIntro()
    guard guide?.isBusy != true else { return }
    generation += 1
    let current = generation
    guide = makeModel { [weak self] outcome in
      guard let self, self.generation == current else { return }
      self.defaults.set(outcome == .completed ? "completed" : "deferred", forKey: "setupState")
      self.guide = nil
      self.endIntro()
    }
  }

  private func endIntro() {
    intro?.end()
    intro = nil
  }
}
