import SwiftUI

public struct SetupRoot: View {
  let model: BoardModel
  let setup: SetupGate

  public init(model: BoardModel, setup: SetupGate) {
    self.model = model
    self.setup = setup
  }

  public var body: some View {
    if let guide = setup.guide {
      SetupGuideView(model: guide)
        .intro(setup.intro, over: guide)
        .id(ObjectIdentifier(guide))
    } else {
      BoardWindowView(model: model)
    }
  }
}
