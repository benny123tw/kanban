import Foundation
import Observation

@MainActor @Observable
public final class SetupGate {
  public private(set) var guide: SetupModel?
  public var isShowing: Bool { guide != nil }

  private let defaults: UserDefaults
  private let makeModel: @MainActor (@escaping @MainActor (SetupOutcome) -> Void) -> SetupModel
  private var generation = 0

  public init(
    defaults: UserDefaults,
    makeModel:
      @escaping @MainActor (_ finish: @escaping @MainActor (SetupOutcome) -> Void) -> SetupModel
  ) {
    self.defaults = defaults
    self.makeModel = makeModel
  }

  public func launch() {
    guard !isShowing else { return }
    switch defaults.string(forKey: "setupState") {
    case nil, "none": open()
    default: break
    }
  }

  public func open() {
    guard guide?.isBusy != true else { return }
    generation += 1
    let current = generation
    guide = makeModel { [weak self] outcome in
      guard let self, self.generation == current else { return }
      self.defaults.set(outcome == .completed ? "completed" : "deferred", forKey: "setupState")
      self.guide = nil
    }
  }
}
