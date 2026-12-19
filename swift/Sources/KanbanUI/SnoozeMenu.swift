import Carbon.HIToolbox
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
  private enum Focus: Hashable { case calendar, time }

  let taskID: String
  let model: BoardModel
  @State private var choice: SnoozeChoice
  @State private var timeText: String
  /// The keyboard reached the calendar, so its chosen day shows the focus ring.
  @State private var showsDayRing = false
  @FocusState private var focus: Focus?
  @Environment(\.dismiss) private var dismiss

  init(taskID: String, model: BoardModel) {
    self.taskID = taskID
    self.model = model
    let choice = SnoozeChoice(times: model.snoozeTimes, now: model.now)
    _choice = State(initialValue: choice)
    _timeText = State(initialValue: choice.timeText)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text("Snooze \(taskID) until")
        .font(Theme.Font.title)
        .foregroundStyle(Theme.ink)
        .frame(height: 20)
      HStack(alignment: .top, spacing: 16) {
        calendar.frame(width: Theme.Metric.snoozeCalendarWidth)
        Hairline(axis: .vertical)
        timeColumn
      }
      .fixedSize(horizontal: false, vertical: true)
      .padding(.top, 14)
      Hairline()
        .padding(.horizontal, -16)
        .padding(.top, 16)
      footer.padding(.top, 12)
    }
    .padding(16)
    .frame(width: Theme.Metric.snoozePickerWidth)
    .defaultFocus($focus, .calendar)
    .onChange(of: model.nowMs) { choice.now = model.now }
    .onChange(of: choice.minute) { if focus != .time { timeText = choice.timeText } }
    .onChange(of: focus) { old, new in
      if old == .time { timeText = choice.timeText }
      if new == .calendar { showsDayRing = Self.isTab(NSApp.currentEvent) }
    }
  }

  // MARK: Calendar

  private var calendar: some View {
    VStack(spacing: 0) {
      HStack(spacing: 0) {
        Text(choice.monthTitle)
          .font(Theme.Font.title)
          .monospacedDigit()
          .foregroundStyle(Theme.ink)
          .padding(.leading, 6)
        Spacer(minLength: 8)
        HStack(spacing: 2) {
          monthButton("Previous month", systemImage: "chevron.left") { choice.showPreviousMonth() }
            .disabled(!choice.canShowPreviousMonth)
          monthButton("Next month", systemImage: "chevron.right") { choice.showNextMonth() }
        }
      }
      .frame(height: 24)
      HStack(spacing: 0) {
        ForEach(Array(choice.weekdays.enumerated()), id: \.offset) { _, weekday in
          Text(weekday).frame(maxWidth: .infinity)
        }
      }
      .font(Theme.Font.small)
      .foregroundStyle(Theme.inkTertiary)
      .frame(height: 16)
      .padding(.top, 8)
      .accessibilityHidden(true)
      VStack(spacing: 2) {
        ForEach(Array(choice.weeks.enumerated()), id: \.offset) { _, week in
          HStack(spacing: 0) {
            ForEach(Array(week.enumerated()), id: \.offset) { _, day in
              if let day {
                dayCell(day)
              } else {
                Color.clear.frame(height: Theme.Metric.snoozeCellHeight).accessibilityHidden(true)
              }
            }
          }
        }
      }
      .padding(.top, 2)
    }
    .focusable()
    .focusEffectDisabled()
    .focused($focus, equals: .calendar)
    .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { press in
      let days = [KeyEquivalent.leftArrow: -1, .rightArrow: 1, .upArrow: -7, .downArrow: 7][press.key] ?? 0
      choice.move(byDays: days)
      showsDayRing = true
      AccessibilityNotification.Announcement(choice.chosenDayLabel).post()
      return .handled
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(choice.monthTitle)
    .accessibilityValue(choice.chosenDayLabel)
  }

  private func monthButton(_ label: String, systemImage: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Image(systemName: systemImage)
        .font(.system(size: 11, weight: .semibold))
        .foregroundStyle(Theme.inkSecondary)
        .frame(width: 24, height: 24)
    }
    .buttonStyle(SnoozeCellStyle())
    .focusable(false)
    .accessibilityLabel(label)
  }

  private func dayCell(_ day: Date) -> some View {
    let chosen = choice.isChosen(day)
    let today = choice.isToday(day)
    let choosable = choice.isChoosable(day)
    let ink = chosen ? Theme.primaryInk : today ? Theme.ink : choosable ? Theme.inkBody : Theme.inkTertiary
    return Button {
      choice.choose(day)
      focus = .calendar
      showsDayRing = false
    } label: {
      Text(choice.number(of: day))
        .font(Theme.Font.body.weight(chosen || today ? .semibold : .regular).monospacedDigit())
        .foregroundStyle(ink)
        .frame(maxWidth: .infinity)
        .frame(height: Theme.Metric.snoozeCellHeight)
        .overlay(alignment: .bottom) {
          if today { Circle().fill(ink).frame(width: 3, height: 3).padding(.bottom, 3) }
        }
    }
    .buttonStyle(SnoozeCellStyle(filled: chosen))
    .overlay {
      if chosen && showsDayRing && focus == .calendar { FocusRing(cornerRadius: Theme.Metric.rowRadius, gap: 1) }
    }
    .zIndex(chosen ? 1 : 0)
    .focusable(false)
    .disabled(!choosable)
    .accessibilityLabel(choice.accessibilityLabel(of: day))
    .accessibilityAddTraits(chosen ? .isSelected : [])
  }

  // MARK: Time

  private var timeColumn: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text("Time")
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
        .frame(height: 16)
        .accessibilityHidden(true)
      TextField("Time", text: $timeText)
        .textFieldStyle(.plain)
        .font(.system(size: 13).monospacedDigit())
        .foregroundStyle(Theme.ink)
        .padding(.horizontal, 8)
        .frame(height: Theme.Metric.snoozeCellHeight)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
        .overlay {
          if focus == .time { FocusRing(cornerRadius: Theme.Metric.rowRadius, gap: 0) }
        }
        .focused($focus, equals: .time)
        .reportsUndo(while: focus == .time)
        .onChange(of: timeText) { choice.chooseTime(typed: timeText) }
        .padding(.top, 6)
      VStack(spacing: 0) {
        ForEach(SnoozeChoice.commonTimes, id: \.self, content: timeRow)
      }
      .padding(.top, 8)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func timeRow(_ minute: Int) -> some View {
    let chosen = choice.minute == minute
    let passed = choice.hasPassed(time: minute)
    let text = choice.text(ofTime: minute)
    return Button {
      choice.chooseTime(minute)
      timeText = choice.timeText
    } label: {
      HStack(spacing: 8) {
        Text(text)
        Spacer(minLength: 0)
        if chosen { Image(systemName: "checkmark").font(.system(size: 10, weight: .semibold)) }
      }
      .font(.system(size: 13, weight: chosen ? .medium : .regular).monospacedDigit())
      .foregroundStyle(passed ? Theme.inkTertiary : chosen ? Theme.ink : Theme.inkBody)
      .padding(.horizontal, 8)
      .frame(height: Theme.Metric.snoozeCellHeight)
    }
    .buttonStyle(SnoozeCellStyle())
    .disabled(passed)
    .accessibilityLabel(text)
    .accessibilityAddTraits(chosen ? .isSelected : [])
  }

  // MARK: Footer

  private var footer: some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 0) {
        Text(choice.endTitle)
          .font(Theme.Font.body.weight(.medium))
          .foregroundStyle(Theme.ink)
          .frame(height: 16)
        Group {
          if let remaining = choice.remaining {
            Text(remaining).foregroundStyle(Theme.inkTertiary)
          } else {
            Text("That time has passed").foregroundStyle(Theme.needsYou)
          }
        }
        .font(Theme.Font.small)
        .frame(height: 14)
      }
      .monospacedDigit()
      .lineLimit(1)
      .accessibilityElement(children: .combine)
      Spacer(minLength: 0)
      HStack(spacing: 8) {
        Button { dismiss() } label: { ShortcutLabel(title: "Cancel", keys: "esc") }
          .buttonStyle(KanbanButtonStyle(kind: .ghost))
          .keyboardShortcut(.cancelAction)
        Button(action: snooze) { ShortcutLabel(title: "Snooze", keys: "↩", onPrimary: true) }
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(!choice.canSnooze)
      }
    }
  }

  /// Tab or Shift-Tab, and not the Return that picks Choose a Time… in the menu and opens the popover.
  static func isTab(_ event: NSEvent?) -> Bool {
    event?.type == .keyDown && event?.keyCode == UInt16(kVK_Tab)
  }

  private func snooze() {
    choice.now = max(choice.now, model.clock())
    guard choice.canSnooze else { return }
    let end = choice.end
    dismiss()
    Task { await model.snooze(taskID, until: end) }
  }
}

private struct FocusRing: View {
  let cornerRadius: CGFloat
  let gap: CGFloat

  var body: some View {
    RoundedRectangle(cornerRadius: cornerRadius + gap + 2)
      .strokeBorder(Theme.cardSelectionRing, lineWidth: 2)
      .padding(-(gap + 2))
      .allowsHitTesting(false)
  }
}

private struct SnoozeCellStyle: ButtonStyle {
  var filled = false

  func makeBody(configuration: Configuration) -> some View { SnoozeCell(configuration: configuration, filled: filled) }
}

private struct SnoozeCell: View {
  let configuration: ButtonStyleConfiguration
  let filled: Bool
  @Environment(\.isEnabled) private var isEnabled
  @State private var hovering = false

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
    configuration.label
      .background(shape.fill(filled ? Theme.primaryTop : hovering && isEnabled ? Theme.popoverRowHover : .clear))
      .contentShape(shape)
      .opacity(isEnabled ? 1 : 0.45)
      .onHover { hovering = $0 }
      .animation(Theme.Motion.hover, value: hovering)
  }
}
