import AppKit
import Carbon.HIToolbox
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private let now: UInt64 = 1_000_000_000_000
private let hour: UInt64 = 3_600_000

private func board(_ tasks: [TaskView]) -> BoardProjection {
  BoardProjection(snapshot: snapshot(now: now, tasks: tasks))
}

private let newYork: SnoozeTimes = {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = TimeZone(identifier: "America/New_York")!
  return SnoozeTimes(calendar: calendar, locale: Locale(identifier: "en_US"))
}()

/// The pinned task of each state changed before the others.
@Test func pinnedTasksLeadEachGroupTheyAreDrawnIn() {
  let halfDone = [session("half", halfDone: true)]
  let projection = board([
    task("N-1", .needsYou, updated: now - 1), task("N-2", .needsYou, updated: now - 9, pinned: true),
    task("N-3", .needsYou, updated: now - 8, pinned: true),
    task("B-1", .blocked, updated: now - 1), task("B-2", .blocked, updated: now - 9, pinned: true),
    task("W-1", .working, updated: now - 1), task("W-2", .working, updated: now - 9, pinned: true),
    task("I-1", .idle, updated: now - 1, sessions: halfDone),
    task("I-2", .idle, updated: now - 9, sessions: halfDone, pinned: true),
    task("S-1", .stale, updated: now - 1), task("S-2", .stale, updated: now - 9, pinned: true),
  ])

  #expect(projection.cards(in: .needsYou).map(\.id) == ["N-3", "N-2", "N-1"], "the old order among pinned tasks")
  #expect(projection.cards(in: .blocked).map(\.id) == ["B-2", "B-1"])
  #expect(projection.cards(in: .working).map(\.id) == ["W-2", "W-1"])
  #expect(projection.attention.map(\.id) == ["N-3", "N-2", "N-1", "B-2", "B-1"], "a block never passes a question")
  #expect(projection.halfDone.map(\.id) == ["I-2", "I-1"])
  #expect(projection.waitingGroups.map { $0.cards.map(\.id) } == [["I-2", "I-1"], ["S-2", "S-1"]])
  #expect(projection.navigableCards(in: .working).map(\.id) == ["W-2", "W-1"], "J and K follow the drawn order")
  #expect(projection.cards(in: .working).map(\.pinned) == [true, false])
}

@Test func thePopoversLimitsDropNoPinnedTaskBeforeAnother() {
  let projection = board(
    (1...9).flatMap { number in
      [
        task("N-\(number)", .needsYou, updated: now - UInt64(number)),
        task("W-\(number)", .working, updated: now - UInt64(number)),
      ]
    } + [
      task("B-1", .blocked, updated: now - 99, pinned: true), task("W-0", .working, updated: now - 99, pinned: true),
    ])
  #expect(projection.popoverAttention.map(\.id).prefix(2) == ["B-1", "N-1"])
  #expect(projection.popoverAttention.count == BoardProjection.popoverAttentionLimit)
  #expect(projection.popoverWorking.map(\.id).prefix(2) == ["W-0", "W-1"])
  #expect(projection.popoverWorking.count == BoardProjection.popoverWorkingLimit)
}

@Test func aSnoozedTaskKeepsItsColumnAndAsksForNothing() {
  let asking = [session("ask", agent: "claude", state: .needsInput, blocked: "Allow git push?")]
  let projection = board([
    task("N-1", .needsYou, updated: 9), task("N-2", .needsYou, updated: 8, sessions: asking, snoozedUntil: now + 3 * hour),
    task("B-1", .blocked, updated: 9), task("B-2", .blocked, updated: 8, blocked: "Need a label", snoozedUntil: now + 4 * hour),
    task("W-1", .working, updated: 9), task("W-2", .working, updated: 8, snoozedUntil: now + hour),
    task("I-1", .idle, updated: 8, sessions: [session("half", halfDone: true)], pinned: true, snoozedUntil: now + 2 * hour),
  ])

  #expect(projection.attention.map(\.id) == ["N-1", "B-1"])
  #expect(projection.counts == BoardCounts(needsYou: 1, blocked: 1, working: 1))
  #expect(projection.halfDone.isEmpty)
  #expect(projection.popoverWorking.map(\.id) == ["W-1"])
  #expect(projection.cards(in: .needsYou).map(\.id) == ["N-1", "N-2"])
  #expect(projection.cards(in: .needsYou).map(\.snoozedUntilMs) == [nil, now + 3 * hour])
  #expect(projection.cards(in: .working).count == 2)

  #expect(projection.snoozed.map(\.id) == ["W-2", "I-1", "N-2", "B-2"], "the first to end first, pinned or not")
  #expect(projection.snoozed.map(\.status) == [.working, .waiting, .needsYou, .blocked])
  #expect(projection.snoozed.map(\.text) == ["", "", "Allow git push?", "Need a label"])
  #expect(
    projection.listOrder(.needsYou, showingArchived: false).map(\.taskID)
      == ["N-1", "B-1", "W-2", "I-1", "N-2", "B-2"])
}

extension DetailTarget {
  fileprivate var taskID: String? { if case .task(let id) = self { id } else { nil } }
}

@Test func voiceOverSaysPinnedAndUntilWhen() throws {
  let projection = board([
    task("KAN-1", .working, updated: now - 12_000, pinned: true, snoozedUntil: now + 48 * hour),
    task("KAN-2", .needsYou, updated: now - 12_000, pinned: true),
  ])
  func plain(_ text: String) -> String { text.replacingOccurrences(of: "\u{202F}", with: " ") }
  let card = try #require(projection.cards(in: .working).first)
  let item = try #require(projection.snoozed.first)
  let asking = try #require(projection.attention.first)

  // 2001-09-09 01:46:40 UTC is Saturday evening in New York.
  #expect(
    plain(card.accessibilityLabel(now: now, times: newYork))
      == "KAN-1, Task KAN-1, Working, pinned, snoozed until Mon 9:46 PM, No sessions, updated 12 seconds ago")
  #expect(
    plain(item.accessibilityLabel(now: now, times: newYork))
      == "KAN-1, Task KAN-1, Working, pinned, snoozed until Mon 9:46 PM, updated 12 seconds ago")
  #expect(
    asking.accessibilityLabel(now: now, times: newYork)
      == "KAN-2, Task KAN-2, Needs you, pinned, Waiting for your input, updated 12 seconds ago")
}

@MainActor
@Suite(.endsHangs)
struct PinSnoozeModelTests {
  /// Wednesday, June 10, 2099 at 14:20 in New York. Core refuses a time that is not in the future of the real clock.
  private static let wednesday = newYork.calendar.date(
    from: DateComponents(year: 2099, month: 6, day: 10, hour: 14, minute: 20))!

  private func model(
    _ sink: FakeNotificationSink? = nil, clock: @escaping @MainActor () -> Date = { Self.wednesday }
  ) async throws -> (BoardModel, URL) {
    let directory = try LiveFixture.makeDirectory()
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      notificationSink: sink, snoozeTimes: newYork, clock: clock)
    await model.refresh()
    return (model, directory)
  }

  private func until(_ day: Int, _ hour: Int, _ minute: Int = 0) -> UInt64 {
    let date = newYork.calendar.date(from: DateComponents(year: 2099, month: 6, day: day, hour: hour, minute: minute))!
    return UInt64(date.timeIntervalSince1970 * 1_000)
  }

  @Test func aRowPinsAndSnoozesATaskWhoseDetailIsClosed() async throws {
    let (model, directory) = try await model()
    defer { try? FileManager.default.removeItem(at: directory) }
    #expect(model.projection?.counts.attention == 2)

    await model.setPinned(true, on: "KAN-6")
    #expect(model.projection?.task("KAN-6")?.pinned == true)
    await model.setPinned(false, on: "KAN-6")
    #expect(model.projection?.task("KAN-6")?.pinned == false)

    for (preset, end) in [
      (SnoozePreset.oneHour, until(10, 15, 20)), (.threeHours, until(10, 17, 20)), (.tomorrow, until(11, 9)),
      (.nextWeek, until(15, 9)),
    ] {
      await model.snooze("KAN-2", preset)
      #expect(model.projection?.task("KAN-2")?.snoozedUntilMs == end)
    }
    #expect(model.projection?.counts.attention == 1)
    #expect(model.projection?.snoozed.map(\.id) == ["KAN-2"])

    await model.endSnooze(of: "KAN-2")
    #expect(model.projection?.counts.attention == 2)
    #expect(model.unassignedNotice == nil)
  }

  @Test func aRefusalShowsWhereTheUserIs() async throws {
    let (model, directory) = try await model()
    defer { try? FileManager.default.removeItem(at: directory) }

    await model.setPinned(true, on: "KAN-7")
    guard case .failed(let message) = model.unassignedNotice else {
      Issue.record("no notice")
      return
    }
    #expect(message.hasPrefix("KAN-7 was not updated: "))
    #expect(message.contains("is done"))
    #expect(model.detailActionError == nil)

    model.unassignedNotice = nil
    await model.open("KAN-2")
    await model.snooze("KAN-2", until: .distantPast)
    #expect(model.detailActionError?.contains("already passed") == true)
    #expect(model.unassignedNotice == nil)

    await model.snooze("KAN-2", .tomorrow)
    #expect(model.detailActionError == nil)
    #expect(model.detail?.task.snoozedUntilMs == until(11, 9), "the open detail shows it")
  }

  @Test func thePaletteActsOnTheTaskItOpenedOver() async throws {
    let (model, directory) = try await model()
    defer { try? FileManager.default.removeItem(at: directory) }
    func commands() -> [String] {
      model.paletteEntries.filter { $0.section == .actions }.map(\.title).filter {
        $0.localizedCaseInsensitiveContains("pin") || $0.localizedCaseInsensitiveContains("snooze")
      }
    }
    func run(_ title: String) async throws {
      await model.perform(try #require(model.paletteEntries.first { $0.title == title }).action)
    }
    let snoozes = ["Snooze for 1 hour", "Snooze until tomorrow", "Snooze until next week"]

    #expect(commands().isEmpty, "no card is selected")
    model.selectedTaskID = "KAN-7"
    #expect(commands().isEmpty, "a done task takes neither")
    model.selectedTaskID = "KAN-6"
    #expect(commands() == ["Pin"] + snoozes)

    try await run("Pin")
    #expect(model.projection?.task("KAN-6")?.pinned == true)
    for (title, end) in zip(snoozes, [until(10, 15, 20), until(11, 9), until(15, 9)]) {
      try await run(title)
      #expect(model.projection?.task("KAN-6")?.snoozedUntilMs == end)
    }
    #expect(commands() == ["Unpin", "End snooze"] + snoozes)
    try await run("End snooze")
    try await run("Unpin")
    #expect(commands() == ["Pin"] + snoozes)

    await model.open("KAN-6")
    #expect(commands() == ["Pin"] + snoozes)
    model.beginEditing(.intent)
    #expect(commands().isEmpty, "an open edit holds the task")
  }

  @Test func pinnedTasksLeadThePalettesTasksAcrossStates() async throws {
    let (model, directory) = try await model()
    defer { try? FileManager.default.removeItem(at: directory) }
    await model.setPinned(true, on: "KAN-6")
    #expect(model.paletteEntries.compactMap(\.taskID).prefix(2) == ["KAN-6", "KAN-1"])
  }

  @Test func snoozingWithdrawsTheQuestionAndSchedulesItsReminder() async throws {
    let question = "task-blocked:KAN-2"
    let sink = FakeNotificationSink(delivered: [question])
    let (model, directory) = try await model(sink)
    defer { try? FileManager.default.removeItem(at: directory) }
    try #require(await eventually { sink.schedules == [[]] }, "the reminders of the last run are compared at launch")
    #expect(sink.withdrawals.isEmpty)

    await model.snooze("KAN-2", .tomorrow)
    try #require(await eventually { sink.schedules.count == 2 })
    let reminder = try #require(sink.schedules.last?.first)
    #expect(sink.schedules.last?.count == 1)
    #expect((reminder.taskId, reminder.dueMs, reminder.title) == ("KAN-2", until(11, 9), "Reminder: KAN-2"))
    #expect(reminder.body == "Blocked task")
    try #require(await eventually { sink.withdrawals == [[question]] })

    await model.setPinned(true, on: "KAN-6")
    await model.endSnooze(of: "KAN-2")
    try #require(await eventually { sink.schedules.last == [] })
    #expect(sink.schedules.count == 3, "a change of something else schedules nothing")
    #expect(sink.posts.isEmpty, "the question was already there")
  }

  /// The fixture's board is read at the real time, so the clock must not run ahead of it.
  private func picker(clock: @escaping @MainActor () -> Date = { .distantPast }) async throws -> Picker {
    let (model, directory) = try await model(clock: clock)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 464, height: 360), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: SnoozeTimePicker(taskID: "KAN-2", model: model))
    await window.update()
    return Picker(model: model, window: window, directory: directory)
  }

  struct Picker {
    let model: BoardModel
    let window: NSWindow
    let directory: URL

    func pressReturn() throws -> Bool {
      let press = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r",
          isARepeat: false, keyCode: 36))
      return window.performKeyEquivalent(with: press)
    }

    func close() {
      window.close()
      try? FileManager.default.removeItem(at: directory)
    }
  }

  @Test func returnInTheTimePickerSnoozesUntilTheTimeItShows() async throws {
    let picker = try await picker()
    defer { picker.close() }
    let shown = UInt64(newYork.end(of: .tomorrow, from: picker.model.now).timeIntervalSince1970 * 1_000)
    #expect(try picker.pressReturn())
    #expect(await eventually { picker.model.projection?.task("KAN-2")?.snoozedUntilMs == shown })
  }

  /// The picker's time can be a clock tick old, so a minute that passed since then would end the snooze at once.
  @Test func snoozeRefusesATimeThatPassedSinceTheLastTick() async throws {
    var now = Date.distantPast
    let picker = try await picker(clock: { now })
    defer { picker.close() }
    now = newYork.end(of: .tomorrow, from: picker.model.now).addingTimeInterval(30)

    #expect(try picker.pressReturn())
    await picker.window.update()
    #expect(try !picker.pressReturn(), "Snooze is off once the press found the time passed")
  }

  @Test func onlyTabBringsTheDayRingWhenTheCalendarTakesTheKeyboard() throws {
    func key(_ code: Int, _ characters: String) throws -> NSEvent {
      try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
          characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: UInt16(code)))
    }
    let click = try #require(
      NSEvent.mouseEvent(
        with: .leftMouseUp, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
        eventNumber: 0, clickCount: 1, pressure: 1))
    #expect(SnoozeTimePicker.isTab(try key(kVK_Tab, "\t")))
    #expect(!SnoozeTimePicker.isTab(try key(kVK_Return, "\r")), "Return in the menu opens the popover")
    #expect(!SnoozeTimePicker.isTab(try key(kVK_Space, " ")))
    #expect(!SnoozeTimePicker.isTab(click))
    #expect(!SnoozeTimePicker.isTab(nil))
  }

  @Test func theNoticeNamesThePageThatKeepsAnEndedSnooze() {
    #expect(NotificationAuthorization.on.snoozeNotice == nil)
    for without in [NotificationAuthorization.off, .notDetermined] {
      #expect(without.snoozeNotice == "Notifications are off, so look for it in Catch Up.")
    }
  }

  @Test func permissionIsReadAgainWhileASnoozeRuns() async throws {
    let sink = FakeNotificationSink()
    sink.authorization = .off
    let (model, directory) = try await model(sink)
    defer { try? FileManager.default.removeItem(at: directory) }
    try #require(await eventually { model.notificationAuthorization == .off })
    sink.authorization = .on
    await model.rescheduleReminders()
    #expect(model.notificationAuthorization == .off, "no snooze needs it")

    await model.snooze("KAN-2", .tomorrow)
    try #require(await eventually { model.notificationAuthorization == .on })
    sink.authorization = .off
    await model.rescheduleReminders()
    #expect(model.notificationAuthorization == .off)
    #expect(sink.schedules.last?.map(\.taskId) == ["KAN-2"])
  }
}
