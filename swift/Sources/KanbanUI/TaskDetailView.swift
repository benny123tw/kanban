import SwiftUI

/// The task detail that replaces the board when a task is opened (docs/m2-app-ui.md §9).
struct TaskDetailView: View {
  @Bindable var model: BoardModel
  @FocusState private var focused: Bool

  var body: some View {
    Group {
      if let detail = model.detail {
        content(DetailProjection(detail: detail))
      } else if let error = model.detailError {
        FailureView(message: error) { Task { await model.refresh() } }
      } else {
        Color.clear
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .focusable()
    .focusEffectDisabled()
    .focused($focused)
    .onAppear { focused = true }
    .onKeyPress(.escape) {
      model.closeDetail()
      return .handled
    }
    .onKeyPress(characters: ["j", "k"]) { press in
      let offset = press.characters == "j" ? 1 : -1
      Task { await model.openNeighbor(offset) }
      return .handled
    }
  }

  private func content(_ detail: DetailProjection) -> some View {
    HStack(alignment: .top, spacing: 0) {
      ScrollView(.vertical) {
        MainColumn(detail: detail)
          .frame(maxWidth: Theme.Metric.detailMainMaxWidth, alignment: .leading)
          .padding(.horizontal, 48)
          .padding(.top, 32)
          .padding(.bottom, 24)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      Hairline(axis: .vertical)
      ScrollView(.vertical) {
        PropertiesColumn(detail: detail)
          .padding(.horizontal, 20)
          .padding(.vertical, 24)
      }
      .frame(width: Theme.Metric.detailPropertiesWidth)
      .background(Theme.properties)
    }
  }
}

private struct MainColumn: View {
  let detail: DetailProjection

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text(detail.title)
        .font(Theme.Font.detailTitle)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)

      NextStepPanel(next: detail.nextStep)
        .padding(.top, 22)

      if let intent = detail.intent {
        heading("Intent").padding(.top, 22)
        Text(intent)
          .font(.system(size: 13.5))
          .lineSpacing(4)
          .foregroundStyle(Theme.inkBody)
          .frame(maxWidth: 560, alignment: .leading)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
      }

      heading(detail.sessions.isEmpty ? "Sessions" : "Sessions · \(detail.sessions.count)")
        .padding(.top, 28)
      if detail.sessions.isEmpty {
        Text("No sessions yet.")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.vertical, 8)
      }
      ForEach(detail.sessions) { session in
        SessionRowView(row: session, taskID: detail.id)
      }

      Hairline().padding(.top, 28)
      heading("Activity").padding(.top, 20).padding(.bottom, 8)
      ForEach(Array(detail.activity.enumerated()), id: \.element.id) { index, row in
        ActivityRowView(row: row, last: index == detail.activity.count - 1)
      }
    }
  }

  private func heading(_ text: String) -> some View {
    Text(text)
      .font(.system(size: 12, weight: .medium))
      .foregroundStyle(Theme.inkTertiary)
      .padding(.bottom, 6)
      .accessibilityAddTraits(.isHeader)
  }
}

private struct NextStepPanel: View {
  let next: DetailProjection.NextStepLine?

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(next.map { "Next step · \($0.source)" } ?? "Next step")
        .font(.system(size: 12, weight: .medium))
        .foregroundStyle(Theme.inkTertiary)
      Text(next?.text ?? "No next step recorded yet.")
        .font(.system(size: 15, weight: next == nil ? .regular : .medium))
        .lineSpacing(3)
        .foregroundStyle(next == nil ? Theme.inkTertiary : Theme.ink)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).fill(Theme.card))
    .overlay(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
    .accessibilityElement(children: .combine)
  }
}

private struct SessionRowView: View {
  let row: DetailProjection.SessionRow
  let taskID: String
  @State private var hovering = false

  var body: some View {
    HStack(spacing: 14) {
      StatusGlyph(row.status)
      Text(row.agent).font(Theme.Font.title).frame(width: 52, alignment: .leading)
      Text(row.state).font(Theme.Font.meta).foregroundStyle(Theme.inkSecondary)
        .frame(width: 78, alignment: .leading)
      Text(row.lastActive).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
        .frame(width: 104, alignment: .leading)
      Text(row.resumeCommand ?? "No resume command")
        .font(.system(size: 11.5, design: .monospaced))
        .foregroundStyle(row.resumeCommand == nil ? Theme.inkTertiary : Theme.inkSecondary)
        .lineLimit(1)
        .truncationMode(.middle)
        .frame(maxWidth: .infinity, alignment: .leading)
        .help(row.resumeCommand ?? "")
      if let command = row.resumeCommand {
        CopyResumeButton(command: command, taskID: taskID, title: "Copy")
      }
    }
    .padding(.horizontal, 10)
    .frame(minHeight: 40)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(hovering ? Theme.rowHover : .clear))
    .padding(.horizontal, -10)
    .onHover { hovering = $0 }
  }
}

private struct ActivityRowView: View {
  let row: DetailProjection.ActivityRow
  let last: Bool

  var body: some View {
    HStack(alignment: .top, spacing: 12) {
      VStack(spacing: 4) {
        TimelineMarker(marker: row.marker).padding(.top, 5)
        if !last {
          Rectangle().fill(Color.white.opacity(0.08)).frame(width: 1).frame(maxHeight: .infinity)
        }
      }
      .frame(width: 14)

      VStack(alignment: .leading, spacing: 4) {
        let who = Text(row.who).foregroundStyle(Theme.inkBody).fontWeight(.medium)
        let action = Text(row.action).foregroundStyle(Theme.inkSecondary)
        Text("\(who) \(action)")
          .font(Theme.Font.body)
        if let text = row.text {
          Text(text)
            .font(.system(size: 13))
            .lineSpacing(3)
            .foregroundStyle(Theme.inkBody)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
        }
      }
      .padding(.bottom, 14)
      .frame(maxWidth: .infinity, alignment: .leading)

      Text(row.time)
        .font(Theme.Font.meta)
        .monospacedDigit()
        .foregroundStyle(Theme.inkTertiary)
        .padding(.top, 1)
    }
    .fixedSize(horizontal: false, vertical: true)
    .accessibilityElement(children: .combine)
  }
}

private struct TimelineMarker: View {
  let marker: DetailProjection.Marker

  var body: some View {
    Group {
      switch marker {
      case .session:
        Circle().strokeBorder(Theme.done, lineWidth: 1.5)
      case .note:
        Circle().fill(Theme.inkBody)
      case .op:
        RoundedRectangle(cornerRadius: 1).fill(Theme.done)
      case .blocked:
        RoundedRectangle(cornerRadius: 2).fill(Theme.blocked)
      case .done:
        Circle().fill(Theme.done).frame(width: 8, height: 8)
      }
    }
    .frame(width: 7, height: 7)
    .accessibilityHidden(true)
  }
}

private struct PropertiesColumn: View {
  let detail: DetailProjection

  var body: some View {
    Grid(alignment: .topLeading, horizontalSpacing: 12, verticalSpacing: 14) {
      row("Status") {
        HStack(spacing: 8) {
          StatusGlyph(detail.status)
          Text(detail.statusLabel)
        }
      }
      if let reason = detail.blockedReason, detail.status == .blocked {
        row("Blocked") { Text(reason).foregroundStyle(Theme.blockedText) }
      }
      if let branch = detail.branch {
        row("Branch") { Text(branch).font(.system(size: 11.5, design: .monospaced)) }
      }
      if let worktree = detail.worktree {
        row("Worktree") { Text(worktree).font(.system(size: 11.5, design: .monospaced)) }
      }
      if let agents = detail.agents {
        row("Agents") { Text(agents) }
      }
      if let note = detail.latestNote {
        row("Latest note") {
          let source = Text(detail.latestNoteSource.map { "  \($0)" } ?? "").foregroundStyle(Theme.inkTertiary)
          Text("\(note)\(source)")
            .lineSpacing(3)
        }
      }
      row("Updated") { Text(detail.updated) }
      row("Created") { Text(detail.created) }
    }
  }

  private func row<Value: View>(_ label: String, @ViewBuilder value: () -> Value) -> some View {
    GridRow {
      Text(label)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: 84, alignment: .leading)
        .padding(.top, 2)
      value()
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkBody)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .accessibilityElement(children: .combine)
  }
}
