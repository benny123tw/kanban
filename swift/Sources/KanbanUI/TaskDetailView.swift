import SwiftUI

struct TaskDetailView: View {
  let model: BoardModel
  let taskID: String
  let page: DetailPage
  let now: UInt64
  let scroll: PageScroll
  /// False for history layers. A swipe preview may never commit, and an outgoing detail has
  /// already lost its visit, so neither can show an editor or offer actions.
  let interactive: Bool
  let retry: () -> Void
  @State private var activityFrames = LazyRowFrames()

  var body: some View {
    Group {
      if let projection {
        content(projection)
      } else {
        switch page {
        case .failed(let message):
          FailureView(title: "Couldn’t open \(taskID)", message: message, retry: retry)
        default:
          Text("Opening \(taskID)…")
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
        }
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var projection: DetailProjection? {
    switch page {
    case .loaded(let detail): DetailProjection(detail: detail, now: now)
    case .partial(let task): DetailProjection(task: task, now: now)
    case .failed, .loading: nil
    }
  }

  private func content(_ detail: DetailProjection) -> some View {
    HStack(alignment: .top, spacing: 0) {
      ScrollView(.vertical) {
        MainColumn(detail: detail, model: model, interactive: interactive, activityFrames: activityFrames)
          .frame(maxWidth: Theme.Metric.detailMainMaxWidth, alignment: .leading)
          .padding(.horizontal, 48)
          .padding(.top, 32)
          .padding(.bottom, 24)
          .frame(maxWidth: .infinity, alignment: .leading)
          .coordinateSpace(.named(LazyRowFrames.space))
      }
      .remembersScroll(.detailMain, in: scroll, rows: activityFrames)
      Hairline(axis: .vertical)
      ScrollView(.vertical) {
        PropertiesColumn(detail: detail)
          .padding(.horizontal, 20)
          .padding(.vertical, 24)
      }
      .remembersScroll(.detailProperties, in: scroll)
      .frame(width: Theme.Metric.detailPropertiesWidth)
      .background(Theme.properties)
    }
  }
}

private struct MainColumn: View {
  let detail: DetailProjection
  let model: BoardModel
  let interactive: Bool
  let activityFrames: LazyRowFrames

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(alignment: .firstTextBaseline, spacing: 16) {
        Text(detail.title)
          .font(Theme.Font.detailTitle)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
        HStack(spacing: 8) {
          Button(detail.isDone ? "Reopen" : "Mark done") {
            let taskID = detail.id
            Task { detail.isDone ? await model.reopen(on: taskID) : await model.markDone(on: taskID) }
          }
          if let title = detail.archiveButtonTitle {
            Button(title) {
              let taskID = detail.id
              Task { detail.isArchived ? await model.unarchive(on: taskID) : await model.archive(on: taskID) }
            }
          }
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .disabled(!interactive || !model.canActOnDetail || model.draft != nil)
      }
      if interactive, let error = model.detailActionError {
        Text(error)
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.blockedText)
          .fixedSize(horizontal: false, vertical: true)
          .padding(.top, 8)
      }

      NextStepPanel(detail: detail, model: model, interactive: interactive)
        .padding(.top, 22)

      HStack(alignment: .firstTextBaseline) {
        heading(detail.intentSource.map { "Intent · \($0)" } ?? "Intent")
        Spacer(minLength: 12)
        if editing(.intent) == nil {
          FieldActions(
            field: .intent, taskID: detail.id, edited: detail.intentSource != nil, model: model,
            enabled: interactive)
        }
      }
      .padding(.top, 22)
      if editing(.intent) != nil {
        DraftEditor(
          model: model, placeholder: "What this task sets out to do", font: .system(size: 13.5),
          hint: "Leave it empty to show the first prompt again.")
      } else {
        Text(detail.intent ?? "No intent yet.")
          .font(.system(size: 13.5))
          .lineSpacing(4)
          .foregroundStyle(detail.intent == nil ? Theme.inkTertiary : Theme.inkBody)
          .frame(maxWidth: 560, alignment: .leading)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
      }

      if let recap = detail.recap {
        heading(recap.heading)
          .padding(.top, 22)
        Text(recap.text)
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
        SessionRowView(
          row: session, taskID: detail.id, canCopy: interactive && model.canActOnDetail)
      }

      Hairline().padding(.top, 28)
      heading("Activity").padding(.top, 20).padding(.bottom, 8)
      // A swipe moves the whole page every frame, and SwiftUI places every row of an eager stack
      // again on each move, so the list that grows with the task stays lazy.
      LazyVStack(alignment: .leading, spacing: 0) {
        if detail.isLoadingActivity {
          Text("Loading activity…")
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .padding(.vertical, 8)
        }
        ForEach(Array(detail.activity.enumerated()), id: \.element.id) { index, row in
          ActivityRowView(row: row, last: index == detail.activity.count - 1)
            // `scrollTargetLayout()` would track the top row too, but it also makes the scroll
            // view read a saved offset from the top of the Activity instead of the page.
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(LazyRowFrames.space)) } action: { frame in
              activityFrames.set(row.id, minY: frame.minY, maxY: frame.maxY)
            }
            .onDisappear { activityFrames.remove(row.id) }
        }
      }
    }
  }

  private func editing(_ field: DetailField) -> DetailDraft? {
    guard interactive else { return nil }
    return model.draft.flatMap { $0.taskID == detail.id && $0.field == field ? $0 : nil }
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
  let detail: DetailProjection
  let model: BoardModel
  let interactive: Bool

  private var editing: Bool {
    guard interactive else { return false }
    return model.draft.map { $0.taskID == detail.id && $0.field == .nextStep } ?? false
  }

  var body: some View {
    let next = detail.nextStep
    VStack(alignment: .leading, spacing: 6) {
      HStack(alignment: .firstTextBaseline) {
        Text(!editing ? next.map { "Next step · \($0.source)" } ?? "Next step" : "Next step")
          .font(.system(size: 12, weight: .medium))
          .foregroundStyle(Theme.inkTertiary)
        Spacer(minLength: 12)
        if !editing {
          FieldActions(
            field: .nextStep, taskID: detail.id, edited: detail.nextStepEdited, model: model,
            enabled: interactive)
        }
      }
      if editing {
        DraftEditor(
          model: model, placeholder: "What to do next", font: .system(size: 15, weight: .medium),
          hint: "A later NEXT: line from an agent replaces it. Leave it empty to show the agent’s again.")
      } else {
        Text(next?.text ?? "No next step recorded yet.")
          .font(.system(size: 15, weight: next == nil ? .regular : .medium))
          .lineSpacing(3)
          .foregroundStyle(next == nil ? Theme.inkTertiary : Theme.ink)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).fill(Theme.card))
    .overlay(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
  }
}

private struct FieldActions: View {
  let field: DetailField
  let taskID: String
  let edited: Bool
  let model: BoardModel
  let enabled: Bool

  var body: some View {
    let name = field == .intent ? "intent" : "next step"
    HStack(spacing: 2) {
      if edited {
        Button("Clear edit") { Task { await model.clearEdit(field, on: taskID) } }
          .help("Show the derived \(name) again")
          .accessibilityLabel("Clear your \(name) edit")
      }
      Button("Edit") { model.beginEditing(field) }
        .accessibilityLabel("Edit the \(name)")
    }
    .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 22))
    .disabled(!enabled || !model.canActOnDetail || model.draft != nil)
  }
}

/// Return saves, Esc cancels; both stay inside the field so the board's Esc and J/K do not fire.
private struct DraftEditor: View {
  let model: BoardModel
  let placeholder: String
  let font: Font
  let hint: String
  @FocusState private var focused: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      TextField(
        placeholder, text: Binding(get: { model.draft?.text ?? "" }, set: { model.draft?.text = $0 }),
        axis: .vertical
      )
      .textFieldStyle(.plain)
      .font(font)
      .foregroundStyle(Theme.ink)
      .lineLimit(1...6)
      .padding(.horizontal, 10)
      .padding(.vertical, 8)
      .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
      .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
      .focused($focused)
      .disabled(model.isSavingDetail)
      .onSubmit(save)
      .onExitCommand { model.cancelEditing() }
      HStack(spacing: 6) {
        Text(hint)
          .font(Theme.Font.small)
          .foregroundStyle(Theme.inkTertiary)
          .fixedSize(horizontal: false, vertical: true)
        Spacer(minLength: 12)
        Button("Cancel") { model.cancelEditing() }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 22))
          .disabled(model.isSavingDetail)
        Button(action: save) { ShortcutLabel(title: "Save", keys: "↩", onLight: true) }
          .buttonStyle(KanbanButtonStyle(kind: .primary, height: 22))
          .disabled(model.isSavingDetail)
      }
    }
    // The root gives up focus in the same update that shows this editor, so ask after that update.
    .task {
      await Task.yield()
      focused = true
    }
    // Closing the New Task sheet hands the keyboard back to the window, not to this field.
    .onChange(of: model.newTaskRequested) { if !model.newTaskRequested { focused = true } }
  }

  private func save() {
    let clicked = model.draft
    Task { await model.saveDraft(clicked) }
  }
}

private struct SessionRowView: View {
  let row: DetailProjection.SessionRow
  let taskID: String
  let canCopy: Bool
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
          .disabled(!canCopy)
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
      case .working:
        Circle().fill(Theme.working)
      case .needsYou:
        Circle().fill(Theme.needsYou)
      case .idle:
        Circle().strokeBorder(Theme.waiting, lineWidth: 1.5)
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
