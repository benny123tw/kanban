import KanbanBindings
import SwiftUI

// MARK: - Welcome

struct SetupWelcomeStep: View {
  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      BoardMarkTile(
        size: 48, radius: 12, fill: Theme.markTile, markSize: 22, style: .filled(Theme.inkBody))
        .guideEntrance(\.tile)
      SetupHeading(
        title: "Set up Kanban",
        lead: Text(
          "Kanban follows your Claude Code and Codex sessions through small hooks, and shows which tasks need you. Setup takes about a minute."
        ))
        .guideEntrance(\.heading)
      SetupCard {
        row(1, Text("Install the \(setupCode("kan", size: 12.5, color: Theme.ink)) command and the hook"))
        Hairline()
        row(2, Text("Connect the agents you choose"))
        Hairline()
        row(3, Text("Tell your agents how to use the board, if you like"))
        Hairline()
        row(4, Text("Turn on notifications"))
      }
      .guideEntrance(\.card)
      Text("Nothing outside Kanban changes until you confirm it on the step that changes it.")
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkTertiary)
        .guideEntrance(\.note)
    }
  }

  private func row(_ number: Int, _ label: Text) -> some View {
    HStack(spacing: 14) {
      Text(String(format: "%02d", number))
        .font(.system(size: 12, design: .monospaced))
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: 20, alignment: .leading)
      label.font(Theme.Font.setupRow)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

// MARK: - Command-line tools

struct SetupToolsStep: View {
  let model: SetupModel

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      SetupHeading(
        stepLabel: "Step 1 of 4",
        title: "Install command-line tools",
        lead: Text(
          "Agents run \(setupCode("kanban-hook")) to report their sessions. You and your agents use \(setupCode("kan")) to create, claim, and block tasks. Kanban copies both from the app."
        ))
      SetupCard {
        HStack(spacing: 10) {
          Image(systemName: "folder")
            .font(.system(size: 12))
            .foregroundStyle(Theme.inkTertiary)
            .accessibilityHidden(true)
          Text("~/.kanban/bin")
            .font(.system(size: 12.5, design: .monospaced))
            .foregroundStyle(Theme.inkBody)
        }
        .padding(.horizontal, 16)
        .frame(height: 40)
        ForEach(Array(model.tools.enumerated()), id: \.element.id) { index, tool in
          Hairline()
          toolRow(tool, delay: Double(index) * 0.08)
        }
      }
      if model.toolsNeedReplace {
        Text(
          "Kanban did not install these copies, or they changed since, so it leaves them alone. Replace Tools overwrites both with this app’s copies. Nothing else changes."
        )
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkSecondary)
        .lineSpacing(3)
        .fixedSize(horizontal: false, vertical: true)
      }
      pathSection
    }
  }

  private func toolRow(_ tool: ToolStatus, delay: TimeInterval) -> some View {
    HStack(spacing: 14) {
      Text(tool.name)
        .font(.system(size: 13, design: .monospaced))
        .frame(width: 104, alignment: .leading)
      Text(tool.name == "kan" ? "Tasks from the terminal" : "Records agent events")
        .font(Theme.Font.setupBody)
        .foregroundStyle(Theme.inkSecondary)
      Spacer(minLength: 8)
      HStack(spacing: 8) {
        if isBeingInstalled(tool) {
          Text(model.toolsNeedReplace ? "Replacing…" : "Installing…")
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkTertiary)
        } else {
          switch tool.state {
          case .installed:
            Text("Installed")
              .font(Theme.Font.body)
              .foregroundStyle(Theme.inkBody)
          case .notInstalled:
            Text("Not installed")
              .font(Theme.Font.body)
              .foregroundStyle(Theme.inkTertiary)
          case .differs:
            Text("Differs from the app")
              .font(Theme.Font.body)
              .foregroundStyle(Theme.needsYou)
          case .failed(let message), .blocked(let message):
            Text(message)
              .font(Theme.Font.body)
              .foregroundStyle(Theme.blockedText)
              .lineLimit(2)
              .multilineTextAlignment(.trailing)
              .textSelection(.enabled)
          }
        }
        SetupMarkView(mark: mark(for: tool), delay: delay)
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
  }

  private func isBeingInstalled(_ tool: ToolStatus) -> Bool {
    model.installingTools && tool.state != .installed
  }

  private func mark(for tool: ToolStatus) -> SetupMark {
    if isBeingInstalled(tool) { return .working }
    return switch tool.state {
    case .installed: .ok
    case .notInstalled: .idle
    case .differs: .attention
    case .failed, .blocked: .failed
    }
  }

  @ViewBuilder private var pathSection: some View {
    let shell = model.shell ?? .zsh
    VStack(alignment: .leading, spacing: 10) {
      Text("Put \(setupCode("kan", size: 12.5, color: Theme.ink)) on your PATH")
        .font(Theme.Font.heading)
      Text(
        "Hooks call \(setupCode("kanban-hook", size: 12, color: Theme.inkSecondary)) by its full path. Agents call \(setupCode("kan", size: 12, color: Theme.inkSecondary)) by name, so add this line to \(setupCode(shell.startupFile, size: 12, color: Theme.inkSecondary))."
      )
        .font(Theme.Font.setupBody)
        .foregroundStyle(Theme.inkSecondary)
        .lineSpacing(3)
        .fixedSize(horizontal: false, vertical: true)
      HStack(spacing: 8) {
        Text(shell.pathLine)
          .font(.system(size: 12.5, design: .monospaced))
          .foregroundStyle(Theme.inkBody)
          .textSelection(.enabled)
          .lineLimit(1)
          .padding(.horizontal, 12)
          .frame(maxWidth: .infinity, minHeight: Theme.Metric.setupFieldHeight, alignment: .leading)
          .background(Theme.sidebar, in: RoundedRectangle(cornerRadius: Theme.Metric.buttonRadius))
          .overlay(
            RoundedRectangle(cornerRadius: Theme.Metric.buttonRadius).strokeBorder(Theme.cardBorder))
        CopyButton(
          text: shell.pathLine, label: "Copy the PATH line", height: Theme.Metric.setupFieldHeight)
      }
      HStack(spacing: 8) {
        SetupMarkView(mark: pathMark)
        Text(pathStatus)
      }
      .font(Theme.Font.body)
      .foregroundStyle(Theme.inkTertiary)
      .accessibilityElement(children: .combine)
    }
  }

  private var pathMark: SetupMark {
    switch model.pathCheck {
    case .found: .ok
    case .missing: .attention
    case .checking: .working
    case .notChecked, .failed: .idle
    }
  }

  private var pathStatus: String {
    switch model.pathCheck {
    case .notChecked: "Kanban checks your login shell once the tools are installed."
    case .checking: "Checking your login shell…"
    case .found: "Found kan on the PATH of your login shell."
    case .missing: "kan isn’t on your login shell’s PATH yet. Add the line, then open a new terminal."
    case .failed: "Couldn’t check your login shell. Add the line if kan isn’t found."
    }
  }
}

// MARK: - Agents

struct SetupAgentsStep: View {
  let model: SetupModel

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      SetupHeading(
        stepLabel: "Step 2 of 4",
        title: "Which agents should Kanban follow?",
        lead: Text(
          "Kanban adds its hooks only to the agents you pick. You can connect another later from \(Text("Kanban › Set Up Agents…").foregroundColor(Theme.inkBody))"
        ))
      VStack(spacing: 8) {
        ForEach(model.agents) { agent in
          SetupAgentPick(
            agent: agent,
            selected: model.selected.contains(agent.agent),
            enabled: model.isSelectable(agent.agent)
          ) { model.toggle(agent.agent) }
        }
      }
      .accessibilityElement(children: .contain)
      .accessibilityLabel("Agents")
    }
  }
}

private struct SetupAgentPick: View {
  let agent: AgentSetup
  let selected: Bool
  let enabled: Bool
  let toggle: () -> Void
  @State private var hovering = false

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    Button(action: toggle) {
      HStack(spacing: 14) {
        SetupCheckbox(checked: selected || agent.availability == .connected)
        AgentMark(agent: agent.agent, size: 20).padding(.horizontal, 2)
        VStack(alignment: .leading, spacing: 3) {
          Text(agent.agent.displayName).font(Theme.Font.setupName)
          Text(agent.displayPath)
            .font(.system(size: 12, design: .monospaced))
            .foregroundStyle(Theme.inkTertiary)
        }
        Spacer(minLength: 8)
        Text(note)
          .font(Theme.Font.body)
          .foregroundStyle(agent.availability == .invalid ? Theme.blockedText : Theme.inkSecondary)
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 14)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(selected || (hovering && enabled) ? Theme.pickSelected : Theme.card, in: shape)
      .overlay(shape.strokeBorder(selected ? Theme.pickBorderSelected : Theme.cardBorder))
      .contentShape(shape)
    }
    .buttonStyle(.plain)
    .disabled(!enabled)
    .opacity(enabled || agent.availability == .connected ? 1 : 0.55)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
    .accessibilityAddTraits(selected || agent.availability == .connected ? .isSelected : [])
    .accessibilityValue(note)
  }

  private var note: String {
    switch agent.availability {
    case .notFound: "Not installed"
    case .notConnected: "Found"
    case .partial: "Partly connected"
    case .connected: "Connected"
    case .invalid: "Can’t read the file"
    }
  }
}

struct SetupCheckbox: View {
  let checked: Bool

  var body: some View {
    ZStack {
      RoundedRectangle(cornerRadius: 4).strokeBorder(Theme.done, lineWidth: 1.5).opacity(checked ? 0 : 1)
      DrawnCheck(
        drawn: checked, size: 16, timing: .icon, cornerRadius: 4, fill: Theme.ink, check: Theme.primaryInk)
    }
    .frame(width: 16, height: 16)
    .accessibilityHidden(true)
  }
}

// MARK: - Review

struct SetupReviewStep: View {
  @Bindable var model: SetupModel

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      SetupHeading(stepLabel: "Step 2 of 4", title: title, lead: Text(lead))
      ForEach(rows) { row in
        SetupChangeCard(row: row, installed: model.installResults != nil, model: model)
      }
      if model.installResults == nil, !fragment.isEmpty {
        VStack(alignment: .leading, spacing: 8) {
          Button {
            withAnimation(Theme.Motion.disclosure) { model.showsFragment.toggle() }
          } label: {
            HStack(spacing: 6) {
              Image(systemName: "chevron.right")
                .font(.system(size: 8, weight: .bold))
                .rotationEffect(.degrees(model.showsFragment ? 90 : 0))
              Text("Show what Kanban adds")
            }
          }
          .buttonStyle(KanbanButtonStyle(kind: .ghost))
          .accessibilityValue(model.showsFragment ? "Expanded" : "Collapsed")
          if model.showsFragment {
            ScrollView {
              Text(fragment)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(Theme.inkSecondary)
                .lineSpacing(4)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
            .frame(maxHeight: 240)
            .background(Theme.sidebar, in: RoundedRectangle(cornerRadius: Theme.Metric.rowRadius))
            .overlay(
              RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorder))
          }
        }
      }
    }
  }

  private var rows: [AgentSetup] {
    model.installResults ?? model.agents.filter { model.selected.contains($0.agent) }
  }

  private var failed: [AgentSetup] { (model.installResults ?? []).filter { $0.error != nil } }

  private var title: String {
    guard let results = model.installResults else { return "Review the changes" }
    if failed.isEmpty { return "Hooks installed" }
    return failed.count == results.count ? "Kanban couldn’t update these files" : "One file couldn’t be updated"
  }

  private var lead: String {
    guard let results = model.installResults else {
      return "Kanban merges its hooks into each file and keeps everything already there. It saves a backup first."
    }
    if failed.isEmpty {
      return results.contains { $0.backupPath != nil }
        ? "Kanban saved a backup of each existing file before changing it."
        : "Kanban created the files, so there was nothing to back up."
    }
    let connected = results.filter { $0.error == nil }.map(\.agent.displayName)
    let unchanged = ListFormatter.localizedString(byJoining: failed.map(\.agent.displayName))
    if connected.isEmpty { return "\(unchanged) \(failed.count == 1 ? "was" : "were") left as \(failed.count == 1 ? "it was" : "they were")." }
    let list = ListFormatter.localizedString(byJoining: connected)
    return "\(list) \(connected.count == 1 ? "is" : "are") connected. \(unchanged) \(failed.count == 1 ? "was left as it was" : "were left as they were")."
  }

  private var fragment: String {
    rows.compactMap { row in
      row.jsonFragment.map { "// \(row.agent.displayName) · \(row.displayPath)\n\($0)" }
    }
    .joined(separator: "\n\n")
  }
}

private struct SetupChangeCard: View {
  let row: AgentSetup
  let installed: Bool
  let model: SetupModel

  var body: some View {
    SetupCard {
      HStack(spacing: 10) {
        AgentMark(agent: row.agent, size: 14)
        Text(row.agent.displayName).font(Theme.Font.setupName)
        Text(row.displayPath)
          .font(.system(size: 12, design: .monospaced))
          .foregroundStyle(Theme.inkTertiary)
          .lineLimit(1)
          .truncationMode(.middle)
        Spacer(minLength: 8)
        HStack(spacing: 8) {
          Text(state.label)
          SetupMarkView(mark: state.mark)
        }
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkBody)
        .accessibilityElement(children: .combine)
      }
      .padding(.horizontal, 16)
      .frame(minHeight: 44)
      if row.error == nil {
        Hairline()
        details
      }
      if installed, row.error == nil, row.agent == .codex {
        SetupCallout(failed: false) {
          Text(
            "Codex runs hooks only after you trust them. In Codex, run \(setupCode("/hooks", size: 12, color: Theme.ink)), review the Kanban entries, and trust them."
          )
            .font(Theme.Font.setupBody)
            .foregroundStyle(Theme.inkBody)
            .lineSpacing(3)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
      if let error = row.error {
        SetupCallout(failed: true) {
          Text("Kanban left this file unchanged. Fix it, then try again.")
            .font(Theme.Font.setupBody)
            .foregroundStyle(Theme.inkBody)
          Text(error)
            .font(.system(size: 11.5, design: .monospaced))
            .foregroundStyle(Theme.inkSecondary)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
          HStack(spacing: 8) {
            Button("Show in Finder") { model.reveal(row.agent) }
              .accessibilityLabel("Show \(row.agent.displayName)’s file in Finder")
            Button("Try Again") { Task { await model.retry(row.agent) } }
              .disabled(model.isBusy)
              .accessibilityLabel("Try again for \(row.agent.displayName)")
          }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
        }
        .opacity(installing ? 0.5 : 1)
        .animation(installing ? Theme.Motion.stale : nil, value: installing)
      }
    }
  }

  private var installing: Bool { model.installingAgents.contains(row.agent) }

  private var details: some View {
    Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 8) {
      GridRow {
        label(installed ? "Added" : "Adds")
        Text(adds).foregroundStyle(Theme.ink)
      }
      GridRow {
        label(installed ? "Kept" : "Keeps")
        Text(keeps).foregroundStyle(Theme.inkSecondary)
      }
      GridRow {
        label("Backup")
        Text(backup)
          .font(.system(size: 12, design: .monospaced))
          .foregroundStyle(Theme.inkSecondary)
          .textSelection(.enabled)
      }
    }
    .font(Theme.Font.setupBody)
    .lineSpacing(3)
    .fixedSize(horizontal: false, vertical: true)
    .padding(.horizontal, 16)
    .padding(.top, 10)
    .padding(.bottom, 12)
  }

  private func label(_ text: String) -> some View {
    Text(text).foregroundStyle(Theme.inkTertiary).frame(width: 56, alignment: .leading)
  }

  private var state: (label: String, mark: SetupMark) {
    if installing { return ("Installing…", .working) }
    if row.error != nil { return ("Not changed", .failed) }
    guard installed else { return ("Ready", .idle) }
    return row.agent == .codex && row.changed ? ("Needs trust", .attention) : ("Connected", .ok)
  }

  private var adds: String {
    let events = row.eventsToAdd
    guard let first = events.first, let last = events.last else { return "Nothing, already connected" }
    // DESIGN §4.4 and §4.5 define 10 Claude Code events and 7 Codex events.
    let everyEvent = events.count == (row.agent == .claude ? 10 : 7)
    var text =
      events.count == 1
      ? "1 hook event, \(first)"
      : everyEvent
        ? "\(events.count) hook events, from \(first) to \(last)"
        : "\(events.count) hook events: \(ListFormatter.localizedString(byJoining: events))"
    if !row.eventsToFix.isEmpty {
      text += ". Fixes the timing of \(ListFormatter.localizedString(byJoining: row.eventsToFix))"
    }
    return text
  }

  private var keeps: String {
    switch row.keptCount {
    case 0: "Every other setting"
    case 1: "1 existing hook and every other setting"
    default: "\(row.keptCount) existing hooks and every other setting"
    }
  }

  private var backup: String {
    guard let path = row.backupPath else {
      guard installed else { return "None, the file is new" }
      return row.changed ? "None, the file was new" : "None, nothing changed"
    }
    return installed ? path : "\(row.displayPath).kanban-backup-YYYYMMDD-HHMMSS"
  }
}

// MARK: - Notifications

struct SetupNotifyStep: View {
  let model: SetupModel

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      SetupHeading(
        stepLabel: "Step 4 of 4",
        title: "Get notified when an agent needs you",
        lead: Text(
          "Kanban posts a notification when a task is blocked or a session is waiting for your input. Anything already waiting when Kanban starts shows in the menu bar instead."
        ))
      SetupNotificationPreview().frame(maxWidth: .infinity)
      if model.notifications == .off {
        SetupCard {
          HStack(spacing: 12) {
            Text("Notifications are off. The menu bar still shows everything that needs you.")
              .font(Theme.Font.setupBody)
              .foregroundStyle(Theme.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Open System Settings") { model.openNotificationSettings() }
              .buttonStyle(KanbanButtonStyle(kind: .secondary))
          }
          .padding(.horizontal, 14)
          .padding(.vertical, 12)
        }
      } else {
        // Hidden rather than absent before the answer, so the check is there to be drawn when the answer is yes.
        let on = model.notifications == .on
        HStack(spacing: 8) {
          SetupMarkView(mark: on ? .ok : .idle, animates: model.notificationsAsked)
          Text("Notifications are on.")
        }
        .font(Theme.Font.setupBody)
        .foregroundStyle(Theme.inkBody)
        .opacity(on ? 1 : 0)
        .accessibilityHidden(!on)
      }
    }
  }
}

/// A static picture of a Kanban banner, so the request explains itself.
private struct SetupNotificationPreview: View {
  var body: some View {
    let shape = RoundedRectangle(cornerRadius: 16)
    HStack(alignment: .top, spacing: 12) {
      BoardMarkTile(size: 32, radius: 8, fill: Theme.markTile, markSize: 15, style: .filled(Theme.inkBody))
      VStack(alignment: .leading, spacing: 2) {
        HStack {
          Text("claude needs you (KAN-12)").fontWeight(.semibold)
          Spacer()
          Text("now").foregroundStyle(Theme.inkTertiary)
        }
        Text("Allow Bash: npm run migrate?").foregroundStyle(Theme.avatarInk)
      }
      .font(Theme.Font.body)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 12)
    .frame(width: 360)
    .background(Theme.notificationPreview, in: shape)
    .overlay(shape.strokeBorder(Theme.tileBorder.opacity(1.25)))
    .shadow(color: Theme.notificationShadow, radius: 16, y: 12)
    .accessibilityHidden(true)
  }
}

// MARK: - Done

struct SetupDoneStep: View {
  let model: SetupModel
  @State private var arrived = false

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      DrawnCheck(drawn: arrived, size: 48, timing: .large, halo: true)
        .onAppear { arrived = true }
      SetupHeading(
        title: "You’re set",
        lead: Text(
          "Start a session in Claude Code or Codex. It shows up under Unassigned until it claims a task with \(setupCode("kan claim"))."
        ))
      SetupCard {
        ForEach(Array(model.summary.enumerated()), id: \.element.id) { index, row in
          if index > 0 { Hairline() }
          HStack(spacing: 12) {
            SetupMarkView(mark: mark(row.mark))
            Text(row.label).font(Theme.Font.setupRow)
            Spacer(minLength: 8)
            Text(row.note).font(Theme.Font.body).foregroundStyle(Theme.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 44)
          .accessibilityElement(children: .combine)
        }
      }
      Text("When this window is closed, Kanban stays in the menu bar. Run this guide again from Kanban › Set Up Agents…")
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkTertiary)
        .fixedSize(horizontal: false, vertical: true)
    }
  }

  private func mark(_ mark: SummaryRow.Mark) -> SetupMark {
    switch mark {
    case .ok: .ok
    case .todo: .attention
    case .skipped: .skipped
    }
  }
}
