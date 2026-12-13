import AppKit
import KanbanBindings
import SwiftUI

public struct SettingsView: View {
  @Bindable var settings: SettingsModel
  let setUpAgents: @MainActor () -> Void
  let setUpBusy: Bool
  let updateStatus: UpdateStatus?
  @State private var onScreen = false

  public init(
    settings: SettingsModel,
    setUpBusy: Bool,
    updateStatus: UpdateStatus? = nil,
    setUpAgents: @escaping @MainActor () -> Void
  ) {
    self.settings = settings
    self.setUpBusy = setUpBusy
    self.updateStatus = updateStatus
    self.setUpAgents = setUpAgents
  }

  public var body: some View {
    ScrollView(.vertical) {
      VStack(alignment: .leading, spacing: 28) {
        header
        appearanceSection
        ShortcutSettingsSection()
        healthSection
        notificationsSection
        dataSection
        agentsSection
      }
      .padding(.horizontal, 32)
      .padding(.vertical, 28)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .frame(width: Theme.Metric.settingsWidth)
    .frame(minHeight: 480)
    .background(Theme.window)
    .foregroundStyle(Theme.ink)
    .task { await settings.refresh() }
    .background(WindowVisibilityReader { onScreen = $0 })
    .task(id: onScreen) {
      guard onScreen else { return }
      while !Task.isCancelled {
        await settings.rereadNotifications()
        try? await Task.sleep(for: .seconds(2))
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
      Task { await settings.refresh() }
    }
  }

  private var header: some View {
    HStack(alignment: .firstTextBaseline) {
      Text("Settings").font(Theme.Font.detailTitle)
      Spacer()
      Button(settings.checking ? "Checking…" : "Check Again") {
        Task { await settings.refresh() }
      }
      .buttonStyle(KanbanButtonStyle(kind: .secondary))
      .disabled(settings.checking || settings.replacing)
    }
  }

  private var appearanceSection: some View {
    SettingsSection(title: "Appearance") {
      SettingsRow {
        Picker("Appearance", selection: $settings.appearance) {
          ForEach(AppAppearance.allCases, id: \.self) { appearance in
            Text(appearance.rawValue.capitalized).tag(appearance)
          }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
      }
    }
  }

  // MARK: Health

  private var healthSection: some View {
    SettingsSection(title: "Health") {
      switch settings.health {
      case .checking:
        SettingsRow { Text("Checking hooks, tools, and logs…").foregroundStyle(Theme.inkSecondary) }
      case .failed(let message):
        SettingsRow {
          VStack(alignment: .leading, spacing: 4) {
            Text("The health check could not run.")
            Text(message).font(Theme.Font.meta).foregroundStyle(Theme.inkSecondary).textSelection(.enabled)
          }
        }
      case .ready(let report):
        summary
        if settings.offersReplace { replace }
        if !settings.offersReplace, !settings.replaceErrors.isEmpty { replaceErrors }
        details(report)
      }
      if settings.tools != nil || updateStatus != nil {
        SettingsVersionRow(tools: settings.tools, updateStatus: updateStatus)
      }
    }
  }

  @ViewBuilder private var summary: some View {
    let warnings = settings.warnings
    SettingsRow {
      VStack(alignment: .leading, spacing: 10) {
        if warnings.isEmpty {
          Label {
            Text("Hooks, tools, and logs look right.")
          } icon: {
            Image(systemName: "checkmark").foregroundStyle(Theme.inkSecondary)
          }
          .font(Theme.Font.title)
        } else {
          Text(warnings.count == 1 ? "1 problem" : "\(warnings.count) problems").font(Theme.Font.title)
        }
        ForEach(Array((warnings + settings.notes).enumerated()), id: \.offset) { _, finding in
          FindingRow(finding: finding)
        }
      }
    }
  }

  private var replace: some View {
    SettingsRow {
      VStack(alignment: .leading, spacing: 4) {
        Text("Replace the installed tools with this app’s copies.")
        Text("Overwrites kan and kanban-hook in ~/.kanban/bin and records them, so later versions of Kanban can update them on their own. Nothing else changes.")
          .font(Theme.Font.meta).foregroundStyle(Theme.inkSecondary)
        errorLines
      }
    } trailing: {
      Button(settings.replacing ? "Replacing…" : "Replace Tools") {
        Task { await settings.replaceTools() }
      }
      .buttonStyle(KanbanButtonStyle(kind: .primary))
      .disabled(settings.replacing)
    }
  }

  private var replaceErrors: some View {
    SettingsRow {
      VStack(alignment: .leading, spacing: 4) {
        Text("Some tools were not replaced.")
        errorLines
      }
    }
  }

  private var errorLines: some View {
    ForEach(settings.replaceErrors, id: \.self) { error in
      Text(error).font(Theme.Font.meta).foregroundStyle(Theme.blockedText)
    }
  }

  @ViewBuilder private func details(_ report: HealthReport) -> some View {
    let now = UInt64(Date().timeIntervalSince1970 * 1_000)
    ForEach(report.agents, id: \.agent) { agent in
      SettingsRow(label: agent.agent == .claude ? "Claude Code" : "Codex") {
        VStack(alignment: .leading, spacing: 2) {
          Text(Self.agentLine(agent, now: now))
          Text(agent.configPath)
            .font(Theme.Font.mono).foregroundStyle(Theme.inkTertiary).textSelection(.enabled)
        }
      }
    }
    ForEach(report.tools, id: \.name) { tool in
      SettingsRow(label: tool.name) {
        Text(Self.toolLine(tool)).foregroundStyle(Self.toolIsHealthy(tool) ? Theme.inkBody : Theme.needsYou)
      }
    }
    SettingsRow(label: "PATH") {
      Text(Self.pathLine(report.path, installed: report.tools.first { $0.name == "kan" }?.path))
        .foregroundStyle(Theme.inkBody)
    }
    SettingsRow(label: "Logs") {
      VStack(alignment: .leading, spacing: 2) {
        Text(Self.logLine(report.logFiles))
        if report.badEventLines + report.badTaskLines > 0 {
          Text("\(report.badEventLines) bad event lines · \(report.badTaskLines) bad task lines")
            .font(Theme.Font.meta).foregroundStyle(Theme.needsYou)
        }
      }
    }
  }

  // MARK: Other sections

  private var notificationsSection: some View {
    SettingsSection(title: "Notifications") {
      SettingsRow(label: "Status") {
        Text(Self.notificationLine(settings.notifications)).foregroundStyle(Theme.inkBody)
      } trailing: {
        if settings.notifications == .notDetermined {
          Button("Turn On…") { Task { await settings.turnOnNotifications() } }
            .buttonStyle(KanbanButtonStyle(kind: .secondary))
            .disabled(settings.requestingNotifications)
        } else {
          Button("Open System Settings") { settings.openNotificationSettings() }
            .buttonStyle(KanbanButtonStyle(kind: .secondary))
        }
      }
    }
  }

  private var dataSection: some View {
    SettingsSection(title: "Data") {
      SettingsRow(label: "Folder") {
        Text(DetailProjection.abbreviatingHome(settings.dataDirectory))
          .font(Theme.Font.mono).foregroundStyle(Theme.inkBody).textSelection(.enabled)
          .lineLimit(1).truncationMode(.middle)
          .help(settings.dataDirectory)
      } trailing: {
        Button("Show in Finder") { settings.revealDataDirectory() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .disabled(settings.report?.dataDirExists != true)
      }
    }
  }

  private var agentsSection: some View {
    SettingsSection(title: "Agents") {
      SettingsRow {
        Text("Connect Claude Code or Codex, or repair their hooks.").foregroundStyle(Theme.inkBody)
      } trailing: {
        Button("Set Up Agents…") { setUpAgents() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .disabled(setUpBusy)
      }
    }
  }

  // MARK: Text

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

  static func notificationLine(_ authorization: NotificationAuthorization?) -> String {
    switch authorization {
    case .on: "On"
    case .off: "Off in System Settings"
    case .notDetermined: "Not asked yet"
    case nil: "Checking…"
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
        .font(Theme.Font.body)
        .foregroundStyle(finding.level == .warning ? Theme.inkBody : Theme.inkSecondary)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
    .accessibilityElement(children: .combine)
    .accessibilityLabel("\(finding.level == .warning ? "Problem" : "Note"): \(finding.message)")
  }
}

private struct SettingsVersionRow: View {
  let tools: ToolsSummary?
  let updateStatus: UpdateStatus?

  var body: some View {
    let availableVersion = updateStatus?.availableVersion
    SettingsRow(label: "Version") {
      VStack(alignment: .leading, spacing: 4) {
        if let availableVersion {
          Text("Kanban \(availableVersion) is available").foregroundStyle(Theme.ink)
        }
        if let tools {
          Text(tools.line).foregroundStyle(tools.needsReplace ? Theme.needsYou : Theme.inkBody)
        }
      }
    } trailing: {
      if let updateStatus {
        Button(availableVersion == nil ? "Check for Updates…" : "Install…", action: updateStatus.check)
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .disabled(!updateStatus.canCheck)
      }
    }
  }
}

struct SettingsSection<Content: View>: View {
  let title: String
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(title).font(Theme.Font.heading).foregroundStyle(Theme.inkSecondary)
        .accessibilityAddTraits(.isHeader)
      VStack(alignment: .leading, spacing: 0) {
        Group(subviews: content) { rows in
          ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
            if index > 0 { Hairline() }
            row
          }
        }
      }
      .background(Theme.card, in: RoundedRectangle(cornerRadius: Theme.Metric.cardRadius))
    }
  }
}

struct SettingsRow<Content: View, Trailing: View>: View {
  var label: String?
  @ViewBuilder let content: Content
  @ViewBuilder let trailing: Trailing

  init(label: String? = nil, @ViewBuilder content: () -> Content, @ViewBuilder trailing: () -> Trailing) {
    self.label = label
    self.content = content()
    self.trailing = trailing()
  }

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      if let label {
        Text(label).foregroundStyle(Theme.inkSecondary).frame(width: 104, alignment: .leading)
      }
      content.frame(maxWidth: .infinity, alignment: .leading)
      trailing
    }
    .font(Theme.Font.body)
    .padding(.horizontal, 14)
    .padding(.vertical, 11)
  }
}

extension SettingsRow where Trailing == EmptyView {
  init(label: String? = nil, @ViewBuilder content: () -> Content) {
    self.init(label: label, content: content) { EmptyView() }
  }
}
