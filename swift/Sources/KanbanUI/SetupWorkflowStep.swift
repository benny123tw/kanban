import KanbanBindings
import SwiftUI

struct SetupWorkflowStep: View {
  let model: SetupModel

  var body: some View {
    let workflow = model.workflow
    VStack(alignment: .leading, spacing: 24) {
      SetupHeading(
        stepLabel: "Step 3 of 4 · Agent workflow (optional)",
        title: "Tell agents how to use the board",
        lead: Text(
          "Kanban can add a short text that tells an agent when to claim a task, ask for help, and mark it done. The agent does this only for work that you or the project’s instructions track in Kanban."
        ))
      if workflow.waitsForTools { tools }
      VStack(spacing: 8) {
        ForEach(workflow.status?.agents ?? [], id: \.agent) { agent in
          SetupWorkflowCard(agent: agent, model: model)
        }
      }
      .accessibilityElement(children: .contain)
      .accessibilityLabel("Agents")
      if let status = workflow.status, !workflow.installed.isEmpty {
        let installed = status.agents.filter { workflow.installed.contains($0.agent) }
        VStack(alignment: .leading, spacing: 10) {
          if installed.contains(where: { $0.status != .notLoaded }) {
            Text("New agent sessions read these instructions. Sessions that are already open do not.")
              .font(Theme.Font.setupBody)
              .foregroundStyle(Theme.inkBody)
              .fixedSize(horizontal: false, vertical: true)
          }
          PermissionRulesDisclosure(agents: installed, kanPath: status.kanPath)
        }
      }
    }
  }

  private var tools: some View {
    SetupCallout(failed: false, inset: 0) {
      Text(
        "The instructions tell agents to run \(setupCode("kan", size: 12, color: Theme.ink)), and \(setupCode("~/.kanban/bin", size: 12, color: Theme.ink)) does not have this app’s tools yet. Go back to step 1 to install or replace them, or skip this step."
      )
      .font(Theme.Font.setupBody)
      .foregroundStyle(Theme.inkBody)
      .lineSpacing(3)
      .fixedSize(horizontal: false, vertical: true)
    }
  }
}

/// One agent: its state, the choice, and the preview of what that choice writes.
private struct SetupWorkflowCard: View {
  let agent: AgentInstructions
  let model: SetupModel
  @State private var hovering = false

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    VStack(alignment: .leading, spacing: 0) {
      header
      InstructionsNotes(agent: agent, outcome: model.workflow.outcomes[agent.agent])
      if picked, let change = agent.change {
        Hairline()
        InstructionsPreview(agent: agent, change: change)
          .padding(16)
      }
      if agent.change == nil, agent.message != nil {
        Button("Check Again") { Task { await model.checkWorkflowAgain() } }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .disabled(model.isBusy)
          .accessibilityLabel("Check \(agent.agent.displayName) again")
          .padding([.horizontal, .bottom], 10)
      }
    }
    .background(picked || (hovering && enabled) ? Theme.pickSelected : Theme.card, in: shape)
    .overlay(shape.strokeBorder(picked ? Theme.pickBorderSelected : Theme.cardBorder))
    .animation(Theme.Motion.hover, value: hovering)
  }

  private var header: some View {
    Button {
      model.toggleWorkflow(agent.agent)
    } label: {
      HStack(spacing: 14) {
        SetupCheckbox(checked: checked)
        AgentMark(agent: agent.agent, size: 20).padding(.horizontal, 2)
        VStack(alignment: .leading, spacing: 3) {
          Text(agent.agent.displayName).font(Theme.Font.setupName)
          Text(agent.filePath)
            .font(.system(size: 12, design: .monospaced))
            .foregroundStyle(Theme.inkTertiary)
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
        }
        Spacer(minLength: 8)
        HStack(spacing: 0) {
          Text(note)
            .font(Theme.Font.body)
            .foregroundStyle(agent.status == .unreadable ? Theme.blockedText : Theme.inkSecondary)
            .fixedSize()
          // Always there, because a check draws itself only in a mark that was there before it.
          SetupMarkView(mark: mark)
            .frame(width: mark == .idle ? 0 : 24, alignment: .trailing)
            .opacity(mark == .idle ? 0 : 1)
        }
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 14)
      .frame(maxWidth: .infinity, alignment: .leading)
      .contentShape(Rectangle())
    }
    .buttonStyle(LabelButtonStyle())
    .disabled(!enabled)
    .opacity(agent.state == .notFound || (model.workflow.waitsForTools && agent.change != nil) ? 0.55 : 1)
    .onHover { hovering = $0 }
    .accessibilityAddTraits(checked ? .isSelected : [])
    .accessibilityValue(note)
  }

  private var picked: Bool { model.workflowPicked.contains { $0.agent == agent.agent } }
  private var checked: Bool { model.workflowIsChecked(agent) }
  private var enabled: Bool { !model.isBusy && model.workflow.changeable.contains { $0.agent == agent.agent } }
  private var changing: Bool { model.workflow.changing.contains(agent.agent) }

  private var note: String {
    changing ? "Saving…" : agent.status.label
  }

  private var mark: SetupMark {
    if changing { return .working }
    if case .failed = model.workflow.outcomes[agent.agent] { return .failed }
    return switch agent.status {
    case .added: .ok
    case .notLoaded, .needsReview: .attention
    case .unreadable: .failed
    case .notFound, .notAdded, .updateAvailable, .edited, .matches: .idle
    }
  }
}

/// `.plain` dims a disabled label, which would fade the state of every agent that has nothing to pick.
private struct LabelButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View { configuration.label }
}
