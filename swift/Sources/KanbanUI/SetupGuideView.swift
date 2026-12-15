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
            .padding(.top, 24)
            .padding(.bottom, 40)
            .frame(maxWidth: .infinity, minHeight: viewport.size.height)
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
    case .notify: SetupNotifyStep(model: model)
    case .done: SetupDoneStep(model: model)
    }
  }

  private var footer: some View {
    HStack(spacing: 8) {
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
        // Captured now: a second press queued before the step changes must not act on the next step.
        let step = model.step
        Task { await model.primary(from: step) }
      } label: {
        ShortcutLabel(title: model.primaryTitle, keys: "⏎", onPrimary: true)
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
    case .tools: "Step 1 of 3, command-line tools"
    case .agents: "Step 2 of 3, agents"
    case .review: "Step 2 of 3, review changes"
    case .notify: "Step 3 of 3, notifications"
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

enum SetupDot {
  case idle, ok, attention, failed

  @ViewBuilder var view: some View {
    switch self {
    case .idle: Circle().fill(Theme.done).frame(width: 8, height: 8)
    case .ok: Circle().fill(Theme.ink).frame(width: 8, height: 8)
    case .attention: Circle().fill(Theme.needsYou).frame(width: 8, height: 8)
    case .failed: RoundedRectangle(cornerRadius: 2).fill(Theme.blocked).frame(width: 8, height: 8)
    }
  }
}

struct SetupCheckmark: View {
  var size: CGFloat = 13
  var color: Color = Theme.ink

  var body: some View {
    Image(systemName: "checkmark")
      .font(.system(size: size * 0.8, weight: .semibold))
      .foregroundStyle(color)
      .frame(width: size, height: size)
      .accessibilityHidden(true)
  }
}

/// A tinted callout inside a card: orange for something to do, red for a failure.
struct SetupCallout<Content: View>: View {
  let dot: SetupDot
  @ViewBuilder let content: Content

  var body: some View {
    HStack(alignment: .top, spacing: 12) {
      dot.view.padding(.top, 5)
      VStack(alignment: .leading, spacing: 8) { content }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 12)
    .background(
      dot == .failed ? Theme.blocked.opacity(0.08) : Theme.needsYou.opacity(0.07),
      in: RoundedRectangle(cornerRadius: Theme.Metric.rowRadius))
    .padding([.horizontal, .bottom], 10)
  }
}

/// The copy button swaps its label to “Copied” without changing width.
struct SetupCopyButton: View {
  let text: String
  let label: String
  @State private var copied = false
  @State private var reset: Task<Void, Never>?

  var body: some View {
    Button {
      NSPasteboard.general.replaceContents(with: text)
      copied = true
      reset?.cancel()
      reset = Task {
        try? await Task.sleep(for: Theme.Motion.copiedFeedback)
        if !Task.isCancelled { copied = false }
      }
    } label: {
      ZStack {
        Text("Copy").opacity(copied ? 0 : 1)
        Text("Copied").opacity(copied ? 1 : 0)
      }
    }
    .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.setupFieldHeight))
    .accessibilityLabel(copied ? "Copied" : label)
  }
}
