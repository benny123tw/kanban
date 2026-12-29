import KanbanBindings
import SwiftUI

struct TaskDetailView: View {
  let model: BoardModel
  let taskID: String
  let page: DetailPage<TaskDetail, TaskView>
  let now: UInt64
  let scroll: PageScroll
  /// A swipe preview may never commit, and an outgoing detail has already lost its visit, so neither can show an editor
  /// or offer actions.
  let interactive: Bool
  let retry: () -> Void

  var body: some View {
    if let projection {
      DetailScaffold(scroll: scroll) { activityFrames in
        MainColumn(detail: projection, model: model, interactive: interactive, activityFrames: activityFrames)
      } properties: {
        PropertiesColumn(detail: projection, model: model, now: now, interactive: interactive)
      }
    } else {
      DetailPlaceholder(name: taskID, failure: page.failure, retry: retry)
    }
  }

  private var projection: DetailProjection? {
    switch page {
    case .loaded(let detail): DetailProjection(detail: detail, now: now)
    case .partial(let task): DetailProjection(task: task, now: now)
    case .failed, .loading: nil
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
      DetailTitle(title: detail.title, error: interactive ? model.detailActionError : nil) {
        let handoff = interactive ? model.handoff : nil
        CopyButton(
          text: handoff ?? "", label: "Copy handoff for \(detail.id)", title: "Copy handoff",
          height: Theme.Metric.buttonHeight
        )
        .disabled(handoff == nil)
        if !detail.isDone {
          PinButton(taskID: detail.id, pinned: detail.pinned, model: model)
            .disabled(actionsDisabled)
          SnoozeMenu(taskID: detail.id, snoozedUntilMs: detail.snoozedUntilMs, model: model)
            .disabled(actionsDisabled)
        }
        Button(detail.isDone ? "Reopen" : "Mark done") {
          let taskID = detail.id
          Task { detail.isDone ? await model.reopen(on: taskID) : await model.markDone(on: taskID) }
        }
        .disabled(actionsDisabled)
        if let title = detail.archiveButtonTitle {
          Button(title) {
            let taskID = detail.id
            Task { detail.isArchived ? await model.unarchive(on: taskID) : await model.archive(on: taskID) }
          }
          .disabled(actionsDisabled)
        }
      }

      if !detail.warnings.isEmpty {
        VStack(spacing: 8) {
          ForEach(detail.warnings) { box in
            WarningBoxView(box: box, openTask: interactive ? { task in Task { await model.open(task) } } : nil)
          }
        }
        .padding(.top, 20)
      }

      if let suggestion = detail.suggestion {
        SuggestionBand(suggestion: suggestion, taskID: detail.id, model: model)
          .disabled(actionsDisabled)
          .padding(.top, detail.warnings.isEmpty ? 22 : 16)
      }

      NextStepPanel(detail: detail, model: model, interactive: interactive)
        .padding(.top, detail.suggestion == nil ? 22 : 16)

      HStack(alignment: .firstTextBaseline) {
        DetailHeading(detail.intentSource.map { "Intent · \($0)" } ?? "Intent")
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
        DetailText(detail.intent, placeholder: "No intent yet.")
      }

      if let recap = detail.recap {
        DetailHeading(recap.heading)
          .padding(.top, 22)
        DetailText(recap.text)
      }

      DetailHeading(detail.sessions.isEmpty ? "Sessions" : "Sessions · \(detail.sessions.count)")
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

      ActivitySection(rows: detail.activity, loading: detail.isLoadingActivity, frames: activityFrames)
    }
  }

  private var actionsDisabled: Bool { !interactive || !model.canActOnDetail || model.draft != nil }

  private func editing(_ field: DetailField) -> DetailDraft? {
    guard interactive else { return nil }
    return model.draft.flatMap { $0.taskID == detail.id && $0.field == field ? $0 : nil }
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
        NextStepHeading(editing ? nil : next)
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
        NextStepText(next?.text)
      }
    }
    .detailCard()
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

/// Return and Esc stay inside the field, so the board's Esc and J/K do not fire.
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
      .reportsUndo(while: focused)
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
        Button(action: save) { ShortcutLabel(title: "Save", keys: "↩", onPrimary: true) }
          .buttonStyle(KanbanButtonStyle(kind: .primary, height: 22))
          .disabled(model.isSavingDetail)
      }
    }
    // The root gives up focus in the same update that shows this editor, so ask after that update.
    .task {
      await Task.yield()
      focused = true
    }
    // Closing a sheet hands the keyboard back to the window, not to this field.
    .onChange(of: model.sheetOpen) { if !model.sheetOpen { focused = true } }
  }

  private func save() {
    let clicked = model.draft
    Task { await model.saveDraft(clicked) }
  }
}

struct PinButton: View {
  let taskID: String
  let pinned: Bool
  let model: BoardModel

  var body: some View {
    Button {
      Task { await model.setPinned(!pinned, on: taskID) }
    } label: {
      Image(systemName: pinned ? "pin.fill" : "pin").frame(width: Theme.Metric.historyIconWidth)
    }
    .help(pinned ? "Unpin" : "Pin to the top")
    .accessibilityLabel(pinned ? "Unpin \(taskID)" : "Pin \(taskID)")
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
      ForEach(row.tags, id: \.self) { tag in
        IssueStatusTag(tag).fixedSize()
      }
      Text(row.resumeCommand ?? "No resume command")
        .font(.system(size: 11.5, design: .monospaced))
        .foregroundStyle(row.resumeCommand == nil ? Theme.inkTertiary : Theme.inkSecondary)
        .lineLimit(1)
        .truncationMode(.middle)
        .frame(maxWidth: .infinity, alignment: .leading)
        .help(row.resumeCommand ?? "")
      if let command = row.resumeCommand {
        CopyResumeButton(command: command, subject: taskID, title: "Copy")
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

extension NotificationAuthorization {
  var snoozeNotice: String? {
    self == .on ? nil : "Notifications are off, so look for it in Catch Up."
  }
}

private struct PropertiesColumn: View {
  let detail: DetailProjection
  let model: BoardModel
  let now: UInt64
  let interactive: Bool
  @Environment(\.snoozeTimes) private var times

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      IssueSection(issue: detail.issue, taskID: detail.id, model: model, now: now, interactive: interactive)
      let repeats = PullRequest.repeatsReason(detail.pulls)
      ForEach(Array(detail.pulls.enumerated()), id: \.element.id) { index, pull in
        Hairline().padding(.vertical, 18)
        PullSection(
          pull: pull, taskID: detail.id, model: model, now: now, interactive: interactive,
          repeatsReason: repeats[index])
      }
      if detail.pulls.isEmpty, model.connectedToPullHost {
        Hairline().padding(.vertical, 18)
        NoPullSection(taskID: detail.id, model: model, interactive: interactive)
      }
      Hairline().padding(.vertical, 18)
      properties
    }
  }

  private var properties: some View {
    PropertyGrid {
      PropertyRow("Status") {
        VStack(alignment: .leading, spacing: 3) {
          HStack(spacing: 8) {
            StatusGlyph(detail.status)
            Text(detail.statusLabel)
          }
          if let kept = detail.keptByPull, model.archivesDoneTasks {
            Text(DetailProjection.keptLine(kept, now: now))
              .font(Theme.Font.small)
              .foregroundStyle(Theme.inkTertiary)
          }
        }
      }
      if let untilMs = detail.snoozedUntilMs {
        PropertyRow("Snoozed") {
          VStack(alignment: .leading, spacing: 3) {
            Text("Until \(times.until(untilMs, now: now))").monospacedDigit()
            if let notice = model.notificationAuthorization?.snoozeNotice {
              Text(notice)
                .font(Theme.Font.small)
                .foregroundStyle(Theme.inkTertiary)
            }
          }
        }
      }
      if let reason = detail.blockedReason, detail.status == .blocked {
        PropertyRow("Blocked") { Text(reason).foregroundStyle(Theme.blockedText) }
      }
      if let branch = detail.branch {
        PropertyRow("Branch") { Text(branch).font(Theme.Font.propertyMono) }
      }
      if !detail.worktrees.isEmpty {
        PropertyRow(detail.worktrees.count == 1 ? "Worktree" : "Worktrees") {
          VStack(alignment: .leading, spacing: 8) {
            ForEach(detail.worktrees, id: \.path) { line in
              VStack(alignment: .leading, spacing: 2) {
                Text(line.path).font(Theme.Font.propertyMono)
                ForEach(line.notes, id: \.self) { note in
                  Text(note).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
                }
              }
            }
          }
        }
      }
      if let agents = detail.agents {
        PropertyRow("Agents") { Text(agents) }
      }
      if let note = detail.latestNote {
        PropertyRow("Latest note") {
          let source = Text(detail.latestNoteSource.map { "  \($0)" } ?? "").foregroundStyle(Theme.inkTertiary)
          Text("\(note)\(source)")
            .lineSpacing(3)
        }
      }
      PropertyRow("Updated") { Text(detail.updated) }
      PropertyRow("Created") { Text(detail.created) }
    }
  }
}
