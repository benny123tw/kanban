import AppKit
import KanbanBindings
import SwiftUI

struct AgentsToolsSettingsView: View {
  let settings: SettingsModel
  let setUpBusy: Bool
  let setUpAgents: @MainActor () -> Void

  var body: some View {
    let status = settings.status
    let report = settings.report
    Form {
      Section {
        statusRow(status).id(SettingsRowID.healthCheck)
        if case .failed(let message) = status {
          Text(message).foregroundStyle(.secondary).textSelection(.enabled)
        }
        if settings.offersReplace {
          replaceRow.id(SettingsRowID.replaceTools)
        } else if !settings.replaceErrors.isEmpty {
          VStack(alignment: .leading, spacing: 4) {
            Text("Some tools were not replaced.")
            errorLines
          }
        }
        ForEach(Array(listedFindings(status).enumerated()), id: \.offset) { _, finding in
          FindingRow(finding: finding)
        }
      }
      Section {
        let now = UInt64(Date().timeIntervalSince1970 * 1_000)
        ForEach(report?.agents ?? [], id: \.agent) { agent in
          AgentRow(agent: agent, now: now).id(SettingsRowID.agent(agent.agent))
        }
        LabeledContent {
          Button("Set Up Agents…", action: setUpAgents).disabled(setUpBusy)
        } label: {
          Text("Set up agents")
          Text(
            "Install hooks for Claude Code and Codex, or repair them. The Codex desktop app doesn’t run hooks yet.")
        }
        .id(SettingsRowID.setUpAgents)
      } header: {
        SettingsHeading("Agents")
      }
      if let workflow = settings.workflow.status {
        Section {
          ForEach(workflow.agents, id: \.agent) { agent in
            InstructionsRow(agent: agent, workflow: settings.workflow).id(SettingsRowID.instructions(agent.agent))
          }
        } header: {
          SettingsHeading("Agent workflow")
        } footer: {
          Text("Instructions that tell an agent when to claim a task, ask for help, and mark it done. Optional.")
            .font(.subheadline)
            .foregroundStyle(.secondary)
        }
      }
      if report != nil || settings.tools != nil {
        Section {
          if let report { reportRows(report) }
          if let tools = settings.tools {
            LabeledContent("Version") {
              Text(tools.line)
                .foregroundStyle(tools.needsReplace ? AnyShapeStyle(Theme.needsYou) : AnyShapeStyle(.secondary))
            }
            .id(SettingsRowID.toolsVersion)
          }
        } header: {
          SettingsHeading("Command-line tools")
        }
      }
    }
    .formStyle(.grouped)
  }

  private func statusRow(_ status: HealthStatus) -> some View {
    HStack(spacing: 12) {
      AppIcon(size: 40, alert: status.isAlert)
      VStack(alignment: .leading, spacing: 2) {
        Text(status.title)
          .font(.headline)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
        if let checkedAt = settings.checkedAt {
          TimelineView(.everyMinute) { context in
            let (checked, now) = (Self.ms(checkedAt), Self.ms(context.date))
            Text("Checked \(RelativeTime.ago(checked, now: now))")
              .font(.subheadline)
              .foregroundStyle(.secondary)
              .accessibilityLabel("Checked \(RelativeTime.spoken(checked, now: now))")
          }
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Button(settings.checking ? "Checking…" : "Check Again") {
        Task { await settings.refresh() }
      }
      .disabled(settings.checking || settings.replacing)
    }
    .padding(.vertical, 4)
  }

  /// The first problem is the status row's title, so it isn't listed again.
  private func listedFindings(_ status: HealthStatus) -> [HealthFinding] {
    let warnings = if case .problems = status { Array(settings.warnings.dropFirst()) } else { settings.warnings }
    return warnings + settings.notes
  }

  private var replaceRow: some View {
    VStack(alignment: .leading, spacing: 4) {
      LabeledContent {
        Button(settings.replacing ? "Replacing…" : "Replace Tools") {
          Task { await settings.replaceTools() }
        }
        .buttonStyle(.borderedProminent)
        .disabled(settings.replacing)
      } label: {
        Text("Replace kan and kanban-hook")
        Text(
          "Overwrites kan and kanban-hook in ~/.kanban/bin with this app’s copies and records them, so later versions of Kanban can update them on their own. Nothing else changes."
        )
      }
      errorLines
    }
  }

  private var errorLines: some View {
    ForEach(settings.replaceErrors, id: \.self) { error in
      Text(error).font(.subheadline).foregroundStyle(Theme.blockedText)
    }
  }

  @ViewBuilder private func reportRows(_ report: HealthReport) -> some View {
    ForEach(report.tools, id: \.name) { tool in
      LabeledContent(tool.name) {
        Text(Self.toolLine(tool))
          .foregroundStyle(Self.toolIsHealthy(tool) ? AnyShapeStyle(.secondary) : AnyShapeStyle(Theme.needsYou))
      }
      .id(SettingsRowID.tool(tool.name))
    }
    LabeledContent("PATH") {
      Text(Self.pathLine(report.path, installed: report.tools.first { $0.name == "kan" }?.path))
    }
    .id(SettingsRowID.path)
    LabeledContent("Logs") {
      VStack(alignment: .trailing, spacing: 2) {
        Text(Self.logLine(report.logFiles))
        if report.badEventLines + report.badTaskLines > 0 {
          Text("\(report.badEventLines) bad event lines · \(report.badTaskLines) bad task lines")
            .foregroundStyle(Theme.needsYou)
        }
      }
    }
    .id(SettingsRowID.logs)
  }

  private static func ms(_ date: Date) -> UInt64 {
    UInt64(max(date.timeIntervalSince1970, 0) * 1_000)
  }

  // MARK: Text

  static func name(_ agent: HookAgent) -> String {
    agent == .claude ? "Claude Code" : "Codex"
  }

  static func agentLine(_ agent: AgentHealth, now: UInt64) -> String {
    let state =
      switch agent.hookState {
      case .connected: "Connected"
      case .partial: "Needs repair"
      case .notConnected: "Not connected"
      case .notFound: "Not set up on this Mac"
      case .invalid: "Configuration can’t be read"
      }
    guard agent.hookState != .notFound else { return state }
    let last = agent.lastEventMs.map { DetailProjection.ago("last event", $0, now: now) } ?? "no events yet"
    return "\(state) · \(last)"
  }

  static func toolIsHealthy(_ tool: ToolHealth) -> Bool {
    tool.present && tool.executable && tool.matchesApp != false
  }

  static func toolLine(_ tool: ToolHealth) -> String {
    if !tool.present { return "Missing" }
    if !tool.executable { return "Not executable" }
    switch tool.matchesApp {
    case .some(true): return "Matches this app"
    case .some(false): return "Differs from this app"
    case nil: return "Installed"
    }
  }

  static func pathLine(_ path: PathHealth?, installed: String?) -> String {
    guard let path else { return "Couldn’t read your login shell’s PATH" }
    guard let kan = path.kan else { return "kan isn’t on PATH in \(path.source)" }
    if kan == installed { return "kan is on PATH in \(path.source)" }
    return "\(kan) runs as kan in \(path.source)"
  }

  static func logLine(_ files: [LogFileSize]) -> String {
    files.map { file in
      file.bytes.map { "\(file.name) \(ByteCountFormatter.string(fromByteCount: Int64(clamping: $0), countStyle: .file))" }
        ?? "\(file.name) none"
    }
    .joined(separator: " · ")
  }
}

private struct AgentRow: View {
  let agent: AgentHealth
  let now: UInt64

  var body: some View {
    HStack(spacing: 10) {
      glyph
      VStack(alignment: .leading, spacing: 2) {
        Text(AgentsToolsSettingsView.name(agent.agent))
        Text(DetailProjection.abbreviatingHome(agent.configPath))
          .font(.system(.subheadline, design: .monospaced))
          .foregroundStyle(.secondary)
          .lineLimit(1)
          .truncationMode(.middle)
          .textSelection(.enabled)
          .help(agent.configPath)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Text(AgentsToolsSettingsView.agentLine(agent, now: now))
        .foregroundStyle(needsRepair ? AnyShapeStyle(Theme.needsYou) : AnyShapeStyle(.secondary))
        .multilineTextAlignment(.trailing)
    }
    .accessibilityElement(children: .combine)
  }

  private var needsRepair: Bool {
    switch agent.hookState {
    case .partial, .notConnected, .invalid: true
    case .connected, .notFound: false
    }
  }

  @ViewBuilder private var glyph: some View {
    switch agent.hookState {
    case .connected:
      Circle().fill(Theme.working).frame(width: 8, height: 8).frame(width: 10, height: 10).accessibilityHidden(true)
    case .notFound: StatusGlyph(.waiting)
    case .partial, .notConnected, .invalid: StatusGlyph(.needsYou)
    }
  }
}

private struct FindingRow: View {
  let finding: HealthFinding

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 10) {
      StatusGlyph(finding.level == .warning ? .needsYou : .waiting)
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
      Text(finding.message)
        .foregroundStyle(finding.level == .warning ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
    .accessibilityElement(children: .combine)
    .accessibilityLabel("\(finding.level == .warning ? "Problem" : "Note"): \(finding.message)")
  }
}
