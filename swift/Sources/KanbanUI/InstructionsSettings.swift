import KanbanBindings
import SwiftUI

/// One agent's instructions in Agents & Tools.
struct InstructionsRow: View {
  let agent: AgentInstructions
  let workflow: AgentWorkflowModel
  @State private var showsSheet = false

  var body: some View {
    HStack(spacing: 10) {
      AgentMark(agent: agent.agent, size: 14)
      VStack(alignment: .leading, spacing: 2) {
        Text(agent.agent.displayName)
        Text(agent.filePath)
          .font(.system(.subheadline, design: .monospaced))
          .foregroundStyle(.secondary)
          .lineLimit(1)
          .truncationMode(.middle)
          .textSelection(.enabled)
          .help(agent.filePath)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .accessibilityElement(children: .combine)
      Text(agent.status.label)
        .foregroundStyle(agent.status.isProblem ? AnyShapeStyle(Theme.needsYou) : AnyShapeStyle(.secondary))
      if agent.state != .notFound {
        Button(buttonTitle) {
          workflow.forgetOutcome(of: agent.agent)
          showsSheet = true
        }
        .disabled(workflow.isBusy)
        .accessibilityLabel("\(buttonTitle) Agent workflow for \(agent.agent.displayName)")
      }
    }
    .sheet(isPresented: $showsSheet) { InstructionsSheet(agent: agent, workflow: workflow) }
  }

  private var buttonTitle: String {
    switch agent.change?.kind {
    case .add: "Add…"
    case .update: "Update…"
    case .adopt: "Adopt…"
    case nil: "Details…"
    }
  }
}

/// The preview of the setup guide, with every action that fits the agent's state.
struct InstructionsSheet: View {
  let agent: AgentInstructions
  let workflow: AgentWorkflowModel
  /// Fits over a Settings window at its minimum size.
  static let size = CGSize(width: 540, height: 380)
  @Environment(\.dismiss) private var dismiss
  /// What the removal dialog names. The sheet can show a newer reading by the time the user answers.
  @State private var removing: AgentInstructions?

  /// The sheet stays open after a removal, and its default button must not add the text back.
  var shown: AgentInstructions {
    var shown = agent
    let outcome = workflow.outcomes[agent.agent]
    if outcome?.isRemoval == true { shown.change = nil }
    if case .removed = outcome {
      shown.installed = nil
      shown.warnings = []
    }
    return shown
  }

  var body: some View {
    let shown = shown
    let outcome = workflow.outcomes[agent.agent]
    VStack(spacing: 0) {
      header.padding(16)
      Hairline()
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          if let result = outcome.flatMap(Self.result) {
            Text(result).font(Theme.Font.setupBody).fixedSize(horizontal: false, vertical: true)
          }
          if workflow.waitsForTools, shown.change != nil {
            SetupCallout(failed: false, inset: 0) {
              Text(
                "The instructions tell agents to run `kan`, and `~/.kanban/bin` does not have this app’s tools yet. Install or replace them first, then come back."
              )
              .font(Theme.Font.setupBody)
              .lineSpacing(3)
              .fixedSize(horizontal: false, vertical: true)
            }
          }
          InstructionsNotes(agent: shown, outcome: outcome, inset: 0)
          if let change = shown.change {
            InstructionsPreview(agent: shown, change: change, textHeight: nil)
          } else if let installed = shown.installed {
            details(installed)
          }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .scrollBounceBehavior(.basedOnSize)
      Hairline()
      footer(shown).padding(16)
    }
    .frame(width: Self.size.width, height: Self.size.height)
    .confirmationDialog(
      "Remove Kanban’s instructions for \(agent.agent.displayName)?",
      isPresented: confirmsRemoval, presenting: removing
    ) { confirmed in
      Button("Remove", role: .destructive) { Task { await workflow.remove(confirmed) } }
    } message: { confirmed in
      Text(Self.removal(of: confirmed))
    }
  }

  private var confirmsRemoval: Binding<Bool> {
    Binding(get: { removing != nil }, set: { if !$0 { removing = nil } })
  }

  private var header: some View {
    HStack(spacing: 10) {
      AgentMark(agent: agent.agent, size: 20)
      VStack(alignment: .leading, spacing: 2) {
        Text("Agent workflow for \(agent.agent.displayName)").font(.headline).accessibilityAddTraits(.isHeader)
        Text(agent.filePath)
          .font(.system(.subheadline, design: .monospaced))
          .foregroundStyle(.secondary)
          .textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Text(agent.status.label)
        .foregroundStyle(agent.status.isProblem ? AnyShapeStyle(Theme.needsYou) : AnyShapeStyle(.secondary))
    }
  }

  @ViewBuilder private func details(_ installed: InstalledInstructions) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(
        agent.status == .notLoaded
          ? "This text is in the file, but \(agent.agent.displayName) does not load it."
          : "\(agent.agent.displayName) reads this text at the start of every new session, in all your projects."
      )
      .font(Theme.Font.setupBody)
      .fixedSize(horizontal: false, vertical: true)
      InstructionsText(
        lines: InstructionsChange.lines(of: installed.text).map { .init(mark: .none, text: $0) }, maxHeight: nil)
    }
    if let status = workflow.status {
      PermissionRulesDisclosure(agents: [agent], kanPath: status.kanPath)
    }
  }

  private func footer(_ agent: AgentInstructions) -> some View {
    HStack {
      if agent.isInstalled {
        Button("Remove…", role: .destructive) { removing = agent }.disabled(workflow.isBusy)
      }
      Spacer()
      if let kind = agent.change?.kind {
        Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
        Button(workflow.isBusy ? "Saving…" : InstructionsChangeKind.actionTitle(for: [kind])) {
          Task { await workflow.apply([agent]) }
        }
        .keyboardShortcut(.defaultAction)
        .disabled(workflow.isBusy || workflow.waitsForTools)
      } else {
        Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
      }
    }
  }

  static func result(_ outcome: AgentWorkflowModel.Outcome) -> String? {
    switch outcome {
    case .installed(let kind, let backup):
      let what =
        switch kind {
        case .add: "Added."
        case .update: "Updated."
        case .adopt: "Adopted."
        }
      return [what, backup.map { "The backup is \($0)." }].compactMap { $0 }.joined(separator: " ")
    case .removed(let backup):
      return ["Removed.", backup.map { "The backup is \($0)." }].compactMap { $0 }.joined(separator: " ")
    case .failed: return nil
    }
  }

  static func removal(of agent: AgentInstructions) -> String {
    switch agent.agent {
    case .claude:
      "Kanban deletes \(agent.filePath). It makes no backup, because the file holds only Kanban’s text."
    case .codex:
      "Kanban removes its block from \(agent.filePath) and keeps the rest of the file. It saves a backup next to the file first. If Kanban created the file and it holds nothing else, Kanban deletes it without a backup."
    }
  }
}
