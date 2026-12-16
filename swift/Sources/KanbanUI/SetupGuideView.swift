import KanbanBindings
import SwiftUI

/// The first-run guide fills the board window: one step at a time, with progress dots on top and
/// the step's actions in the footer.
public struct SetupGuideView: View {
  @Bindable var model: SetupModel

  public init(model: SetupModel) { self.model = model }

  public var body: some View {
    VStack(spacing: 0) {
      header
      GeometryReader { viewport in
        ScrollView {
          step
            .frame(maxWidth: Theme.Metric.setupColumnWidth, alignment: .leading)
            .padding(.horizontal, 24)
            .padding(
              .top,
              max(Theme.Metric.setupStepMinTopInset, (viewport.size.height - Theme.Metric.setupStepHeight) / 2)
            )
            .padding(.bottom, 40)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
      }
      VStack(spacing: 0) {
        Hairline()
        footer
      }
      .guideEntrance(\.chrome)
    }
    .background(Theme.window)
    .ignoresSafeArea(.container, edges: .top)
    .foregroundStyle(Theme.ink)
    .frame(minWidth: Theme.Metric.windowMinimum.width, minHeight: Theme.Metric.windowMinimum.height)
    .task { await model.load() }
  }

  private var header: some View {
    ZStack {
      SetupProgress(step: model.step)
        .guideEntrance(\.chrome)
      HStack {
        Spacer()
        if model.showsSetUpLater {
          Button("Set Up Later") { model.setUpLater() }
            .buttonStyle(KanbanButtonStyle(kind: .ghost))
            .disabled(model.isBusy)
            .guideEntrance(\.setUpLater)
        }
      }
    }
    .padding(.horizontal, 16)
    .frame(height: Theme.Metric.toolbarHeight)
  }

  @ViewBuilder private var step: some View {
    switch model.step {
    case .welcome: SetupWelcomeStep()
    case .tools: SetupToolsStep(model: model)
    case .agents: SetupAgentsStep(model: model)
    case .review: SetupReviewStep(model: model)
    case .workflow: SetupWorkflowStep(model: model)
    case .notify: SetupNotifyStep(model: model)
    case .done: SetupDoneStep(model: model)
    }
  }

  private var footer: some View {
    // Read here and not in the button's action: the model can change between the drawing and the press.
    let action = model.primaryAction
    return HStack(spacing: 8) {
      if model.showsBack {
        Button("Back") { model.back() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.setupButtonHeight))
          .disabled(model.isBusy)
      }
      Spacer()
      if let skip = model.skipTitle {
        Button(skip) { model.skip() }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: Theme.Metric.setupButtonHeight))
          .disabled(model.isBusy)
      }
      Button {
        Task { await model.primary(action) }
      } label: {
        ShortcutLabel(title: action.title, keys: "⏎", onPrimary: true)
      }
      .buttonStyle(KanbanButtonStyle(kind: .primary, height: Theme.Metric.setupButtonHeight))
      .keyboardShortcut(.defaultAction)
      .disabled(!model.primaryEnabled)
    }
    .padding(.horizontal, 24)
    .frame(height: Theme.Metric.setupFooterHeight)
  }
}

/// One dot per step: past steps dim, the current one widens into a bar.
private struct SetupProgress: View {
  let step: SetupStep

  var body: some View {
    HStack(spacing: 6) {
      ForEach(SetupStep.allCases, id: \.self) { item in
        Capsule()
          .fill(color(for: item))
          .frame(width: item == step ? 18 : 6, height: 6)
      }
    }
    .animation(Theme.Motion.disclosure, value: step)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("Setup progress")
    .accessibilityValue(step.title)
  }

  private func color(for item: SetupStep) -> Color {
    item == step ? Theme.ink : item.rawValue < step.rawValue ? Theme.inkTertiary : Theme.progressTodo
  }
}

extension SetupStep {
  var title: String {
    switch self {
    case .welcome: "Welcome"
    case .tools: "Step 1 of 4, command-line tools"
    case .agents: "Step 2 of 4, agents"
    case .review: "Step 2 of 4, review changes"
    case .workflow: "Step 3 of 4, agent workflow, optional"
    case .notify: "Step 4 of 4, notifications"
    case .done: "Done"
    }
  }
}

// MARK: - Shared pieces

struct SetupHeading: View {
  var stepLabel: String?
  let title: String
  let lead: Text

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if let stepLabel {
        Text(stepLabel).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
      }
      Text(title)
        .font(Theme.Font.setupTitle)
        .tracking(-0.48)
        .accessibilityAddTraits(.isHeader)
      lead
        .font(Theme.Font.setupLead)
        .foregroundStyle(Theme.inkSecondary)
        .lineSpacing(4)
        .fixedSize(horizontal: false, vertical: true)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// Inline monospaced text inside running copy.
func setupCode(_ text: String, size: CGFloat = 13, color: Color = Theme.inkBody) -> Text {
  Text(text).font(.system(size: size, design: .monospaced)).foregroundColor(color)
}

struct SetupCard<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: 0) { content }
      .background(Theme.card, in: RoundedRectangle(cornerRadius: Theme.Metric.cardRadius))
      .overlay(
        RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
  }
}

/// A tinted callout inside a card: orange for something to do, red for a failure.
struct SetupCallout<Content: View>: View {
  let failed: Bool
  /// The distance from the card around it. 0 outside a card.
  var inset: CGFloat = 10
  @ViewBuilder let content: Content

  var body: some View {
    HStack(alignment: .top, spacing: 12) {
      SetupDot(failed: failed).padding(.top, 5).accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 8) { content }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 12)
    .background(
      failed ? Theme.blocked.opacity(0.08) : Theme.needsYou.opacity(0.07),
      in: RoundedRectangle(cornerRadius: Theme.Metric.rowRadius))
    .padding([.horizontal, .bottom], inset)
  }
}
