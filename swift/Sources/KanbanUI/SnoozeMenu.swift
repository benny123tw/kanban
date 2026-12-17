import SwiftUI

struct SnoozeMenu: View {
  enum Label {
    case title
    case compact(height: CGFloat)
  }

  let taskID: String
  let snoozedUntilMs: UInt64?
  let model: BoardModel
  var label = Label.title
  var offersOtherTimes = true
  @State private var choosingTime = false

  var body: some View {
    Menu {
      if snoozedUntilMs != nil {
        EndSnoozeButton(taskID: taskID, model: model)
        Divider()
      }
      SnoozePresetButtons(taskID: taskID, model: model)
      if offersOtherTimes {
        Divider()
        Button("Choose a Time…") { choosingTime = true }
      }
    } label: {
      switch label {
      case .title:
        Text("Snooze")
      case .compact:
        if let snoozedUntilMs {
          SnoozedUntil(untilMs: snoozedUntilMs, now: model.nowMs)
        } else {
          Image(systemName: "clock").font(.system(size: 11, weight: .medium))
        }
      }
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(KanbanButtonStyle(kind: .secondary, height: height))
    .fixedSize()
    .help(snoozedUntilMs == nil ? "Don’t ask for attention until later" : "Change or end the snooze")
    .accessibilityLabel(snoozedUntilMs == nil ? "Snooze \(taskID)" : "Change the snooze of \(taskID)")
    .popover(isPresented: $choosingTime, arrowEdge: .bottom) {
      SnoozeTimePicker(taskID: taskID, model: model)
    }
  }

  private var height: CGFloat {
    switch label {
    case .title: Theme.Metric.buttonHeight
    case .compact(let height): height
    }
  }
}

/// The menu's choices as a row's accessibility actions, because its button shows only under the pointer.
struct SnoozeActions: View {
  let taskID: String
  let snoozed: Bool
  let model: BoardModel

  var body: some View {
    if snoozed { EndSnoozeButton(taskID: taskID, model: model) }
    SnoozePresetButtons(taskID: taskID, model: model)
  }
}

private struct EndSnoozeButton: View {
  let taskID: String
  let model: BoardModel

  var body: some View {
    Button("End Snooze") { Task { await model.endSnooze(of: taskID) } }
  }
}

private struct SnoozePresetButtons: View {
  let taskID: String
  let model: BoardModel

  var body: some View {
    ForEach(SnoozePreset.allCases, id: \.self) { preset in
      Button(model.snoozeTimes.title(preset, from: model.now)) { Task { await model.snooze(taskID, preset) } }
    }
  }
}

struct SnoozeTimePicker: View {
  let taskID: String
  let model: BoardModel
  @State private var chosen: Date
  @Environment(\.dismiss) private var dismiss

  init(taskID: String, model: BoardModel) {
    self.taskID = taskID
    self.model = model
    _chosen = State(initialValue: model.snoozeTimes.end(of: .tomorrow, from: model.now))
  }

  private var end: Date { model.snoozeTimes.wholeMinute(chosen) }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("Snooze \(taskID) until").font(Theme.Font.heading)
      DatePicker("Date", selection: $chosen, in: model.now..., displayedComponents: .date)
        .datePickerStyle(.graphical)
        .labelsHidden()
      HStack(spacing: 8) {
        DatePicker("Time", selection: $chosen, displayedComponents: .hourAndMinute)
          .fixedSize()
        Spacer(minLength: 12)
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .ghost))
        Button("Snooze") {
          dismiss()
          Task { await model.snooze(taskID, until: end) }
        }
        .buttonStyle(KanbanButtonStyle(kind: .primary))
        .keyboardShortcut(.defaultAction)
        .disabled(end <= model.now)
      }
    }
    .foregroundStyle(Theme.ink)
    .padding(16)
    .fixedSize()
    .environment(\.calendar, model.snoozeTimes.calendar)
    .environment(\.timeZone, model.snoozeTimes.calendar.timeZone)
    .environment(\.locale, model.snoozeTimes.locale)
  }
}
