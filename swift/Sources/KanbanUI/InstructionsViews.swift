import KanbanBindings
import SwiftUI

extension InstructionsChange {
  struct Line: Equatable {
    enum Mark { case none, added, removed, position }
    let mark: Mark
    let text: String

    /// VoiceOver skips the sign at the start of a line.
    var spoken: String {
      switch mark {
      case .added: "Added: \(text.dropFirst())"
      case .removed: "Removed: \(text.dropFirst())"
      case .none, .position: text
      }
    }
  }

  var isNewFile: Bool { kind == .add && backupPath == nil }

  /// The text itself where there is nothing to compare it with, otherwise the diff without its two file names.
  var lines: [Line] {
    if isNewFile || diff.isEmpty { return Self.lines(of: text).map { Line(mark: .none, text: $0) } }
    return Self.lines(of: diff).dropFirst(2).map { line in
      let mark: Line.Mark =
        switch line.first {
        case "+": .added
        case "-": .removed
        case "@", "\\": .position
        default: .none
        }
      return Line(mark: mark, text: line)
    }
  }

  static func lines(of text: String) -> [String] {
    var lines = text.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }.map(String.init)
    if lines.last?.isEmpty == true { lines.removeLast() }
    return lines
  }
}

/// What Kanban would change for one agent: the facts first, then the exact text.
struct InstructionsPreview: View {
  let agent: AgentInstructions
  let change: InstructionsChange
  var textHeight: CGFloat? = 220

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      if change.kind == .adopt {
        Text("These instructions already match Kanban’s. Let Kanban manage future updates and removal.")
          .font(Theme.Font.setupBody)
          .foregroundStyle(Theme.inkBody)
          .lineSpacing(3)
          .fixedSize(horizontal: false, vertical: true)
      }
      Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 8) {
        if let resolved = agent.resolvedPath, resolved != agent.filePath {
          fact("Link to", resolved, path: true)
        }
        fact("Applies to", "All your projects")
        fact("Change", what)
        fact("Backup", change.backupPath ?? noBackup, path: change.backupPath != nil)
      }
      .font(Theme.Font.setupBody)
      .lineSpacing(3)
      .fixedSize(horizontal: false, vertical: true)
      InstructionsText(lines: change.lines, maxHeight: textHeight)
        .accessibilityLabel("The exact \(change.isNewFile || change.kind == .adopt ? "text" : "change")")
    }
  }

  private func fact(_ label: String, _ value: String, path: Bool = false) -> some View {
    GridRow {
      Text(label).foregroundStyle(Theme.inkTertiary).frame(width: 64, alignment: .leading)
      Text(value)
        .font(path ? .system(size: 12, design: .monospaced) : Theme.Font.setupBody)
        .foregroundStyle(Theme.inkSecondary)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
  }

  private var what: String {
    switch change.kind {
    case .add where change.isNewFile: "Creates the file with this text"
    case .add: "Adds one block at the end of the file and keeps everything else"
    case .update: "Replaces only the text that Kanban added"
    case .adopt: "None, the file stays as it is"
    }
  }

  private var noBackup: String { change.kind == .adopt ? "None, nothing in the file changes" : "None, the file is new" }
}

/// Text or a diff in a box, which scrolls once it is taller than `maxHeight`.
struct InstructionsText: View {
  let lines: [InstructionsChange.Line]
  let maxHeight: CGFloat?

  var body: some View {
    Group {
      if let maxHeight {
        ScrollView { text }
          .frame(maxHeight: maxHeight)
          .fixedSize(horizontal: false, vertical: true)
      } else {
        text
      }
    }
    .background(Theme.sidebar)
    .clipShape(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius))
    .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorder))
    .accessibilityElement(children: .contain)
  }

  private var text: some View {
    VStack(alignment: .leading, spacing: 0) {
      ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
        Text(line.text.isEmpty ? " " : line.text)
          .foregroundStyle(line.mark == .position ? Theme.inkTertiary : Theme.inkBody)
          .textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.horizontal, 14)
          .padding(.vertical, 2)
          .background(Self.tint(line.mark))
          .accessibilityLabel(line.spoken)
      }
    }
    .font(.system(size: 11.5, design: .monospaced))
    .padding(.vertical, 10)
  }

  static func tint(_ mark: InstructionsChange.Line.Mark) -> Color {
    switch mark {
    case .added: Theme.success.opacity(0.12)
    case .removed: Theme.blocked.opacity(0.12)
    case .none, .position: .clear
    }
  }
}

/// Why Kanban leaves an agent's file alone, what can keep the agent from following the text, and how the last change
/// went.
struct InstructionsNotes: View {
  let agent: AgentInstructions
  let outcome: AgentWorkflowModel.Outcome?
  var inset: CGFloat = 10

  var body: some View {
    if case .failed(let error, let backup, _) = outcome {
      SetupCallout(failed: true, inset: inset) {
        text("Kanban could not finish this change." + (agent.change == nil ? "" : " The preview is up to date again."))
        detail(error)
        if let backup { detail("Backup: \(backup)") }
      }
    }
    if agent.change == nil, let message = agent.message {
      SetupCallout(failed: agent.state == .invalid, inset: inset) { text(message) }
    }
    ForEach(agent.warnings, id: \.message) { warning in
      SetupCallout(failed: false, inset: inset) { text(warning.message) }
    }
  }

  private func text(_ string: String) -> some View {
    Text(string)
      .font(Theme.Font.setupBody)
      .foregroundStyle(Theme.inkBody)
      .lineSpacing(3)
      .textSelection(.enabled)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func detail(_ string: String) -> some View {
    Text(string)
      .font(.system(size: 11.5, design: .monospaced))
      .foregroundStyle(Theme.inkSecondary)
      .textSelection(.enabled)
      .fixedSize(horizontal: false, vertical: true)
  }
}

/// Rules that the user can copy into an agent's settings. Kanban never writes them.
struct PermissionRulesDisclosure: View {
  let agents: [AgentInstructions]
  let kanPath: String
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State var expanded = false

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Button {
        withAnimation(reduceMotion ? nil : Theme.Motion.disclosure) { expanded.toggle() }
      } label: {
        HStack(spacing: 6) {
          Image(systemName: "chevron.right")
            .font(.system(size: 8, weight: .bold))
            .rotationEffect(.degrees(expanded ? 90 : 0))
          Text("Let agents write to the board without asking (optional)")
        }
      }
      .buttonStyle(KanbanButtonStyle(kind: .ghost))
      .accessibilityValue(expanded ? "Expanded" : "Collapsed")
      if expanded {
        text(
          "An agent may ask you before it runs \(code("kan")). These rules allow the commands that write to the board. Kanban never changes an agent’s permissions, so add them yourself if you want them."
        )
        ForEach(agents, id: \.agent) { agent in
          let rules = PermissionRules.text(for: agent.agent, kanPath: kanPath)
          HStack(alignment: .firstTextBaseline, spacing: 12) {
            text(instruction(agent))
            Spacer(minLength: 0)
            CopyButton(text: rules, label: "Copy the rules for \(agent.agent.displayName)")
          }
          InstructionsText(
            lines: InstructionsChange.lines(of: rules).map { .init(mark: .none, text: $0) }, maxHeight: nil
          )
          .accessibilityLabel("Rules for \(agent.agent.displayName)")
        }
      }
    }
  }

  private func instruction(_ agent: AgentInstructions) -> LocalizedStringKey {
    let file = code(PermissionRules.file(for: agent.agent, instructions: agent.filePath))
    return switch agent.agent {
    case .claude: "**Claude Code:** merge this into \(file)."
    case .codex:
      "**Codex:** add this to \(file) and restart Codex. Without the \(code("host_executable")) line, the rules also allow other programs named \(code("kan"))."
    }
  }

  private func text(_ key: LocalizedStringKey) -> some View {
    Text(key)
      .font(Theme.Font.setupBody)
      .foregroundStyle(Theme.inkSecondary)
      .lineSpacing(3)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func code(_ text: String) -> Text { setupCode(text, size: 12, color: Theme.inkBody) }
}
