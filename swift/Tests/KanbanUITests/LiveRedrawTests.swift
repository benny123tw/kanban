import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private let now: UInt64 = 1_000_000_000
private let times: SnoozeTimes = {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = TimeZone(identifier: "UTC")!
  return SnoozeTimes(calendar: calendar, locale: Locale(identifier: "en_US_POSIX"))
}()

@Test func timesInOneStepReadTheSame() {
  let sameStep: [(UInt64, UInt64)] = [
    (0, 9_999), (12_000, 12_999), (60_000, 119_999), (3_600_000, 7_199_999), (86_400_000, 172_799_999),
  ]
  for (first, second) in sameStep {
    let (a, b) = (now - first, now - second)
    #expect(RelativeTime.step(a, now: now) == RelativeTime.step(b, now: now))
    #expect(RelativeTime.short(a, now: now) == RelativeTime.short(b, now: now))
    #expect(RelativeTime.spoken(a, now: now) == RelativeTime.spoken(b, now: now))
    #expect(RelativeTime.ago(a, now: now) == RelativeTime.ago(b, now: now))
  }
  let nextStep: [(UInt64, UInt64)] = [
    (9_999, 10_000), (12_999, 13_000), (59_999, 60_000), (119_999, 120_000), (604_799_999, 604_800_000),
  ]
  for (first, second) in nextStep {
    #expect(RelativeTime.step(now - first, now: now) != RelativeTime.step(now - second, now: now))
    #expect(RelativeTime.short(now - first, now: now) != RelativeTime.short(now - second, now: now))
  }
  let dated = now - 8 * 86_400_000
  #expect(RelativeTime.step(dated, now: now) == RelativeTime.step(dated, now: now + 30 * 86_400_000))
  #expect(RelativeTime.spoken(dated, now: now) == RelativeTime.spoken(dated, now: now + 30 * 86_400_000))
}

@Test func aCardShowsTheSameUntilOneOfItsTextsChanges() {
  let issue = taskIssue("ACME-1", readMs: now - 1_200_000, problem: .noAnswer)
  func card(updated: UInt64, title: String = "Task KAN-1", snoozedUntil: UInt64? = nil) -> TaskCard {
    var view = task("KAN-1", .working, updated: updated, snoozedUntil: snoozedUntil, issue: issue)
    view.title = title
    return TaskCard(task: view)
  }

  let shown = card(updated: now - 3_000)
  #expect(shown.showsSame(as: card(updated: now - 1_000), now: now, otherNow: now + 2_000, times: times))
  #expect(!shown.showsSame(as: shown, now: now, otherNow: now + 9_000, times: times))
  #expect(!shown.showsSame(as: card(updated: now - 3_000, title: "Renamed"), now: now, otherNow: now, times: times))
  // The card's time still reads "now", but the issue was read 21 minutes ago instead of 20.
  #expect(!shown.showsSame(as: card(updated: now + 57_000), now: now, otherNow: now + 60_000, times: times))

  // 1970-01-12 13:46 UTC, snoozed until 09:46 the next day.
  let snoozed = card(updated: now - 3_000, snoozedUntil: now + 20 * 3_600_000)
  #expect(snoozed.showsSame(as: snoozed, now: now, otherNow: now + 2_000, times: times))
  #expect(!snoozed.showsSame(as: snoozed, now: now, otherNow: now + 12 * 3_600_000, times: times))
}

@Test func anAttentionRowShowsTheSameUntilItsTimeChangesStep() {
  func item(updated: UInt64) -> AttentionItem {
    AttentionItem(
      task: task("KAN-2", .needsYou, updated: updated), status: .needsYou, text: "Allow the build?", agent: "claude",
      tag: nil)
  }

  let shown = item(updated: now - 50_000)
  #expect(shown.showsSame(as: shown, now: now, otherNow: now + 900, times: times))
  #expect(!shown.showsSame(as: shown, now: now, otherNow: now + 10_000, times: times))
  #expect(shown.showsSame(as: item(updated: now - 1_000), now: now, otherNow: now + 49_500, times: times))
}

@Test func aFormatKeyChangesWithTheTimeZoneTheLocaleOrTheHourCycle() {
  func key(_ timeZone: String, _ locale: Locale) -> FormatKey {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: timeZone)!
    return FormatKey(SnoozeTimes(calendar: calendar, locale: locale))
  }
  var twentyFourHours = Locale.Components(identifier: "en_US")
  twentyFourHours.hourCycle = .zeroToTwentyThree

  let shown = key("UTC", Locale(identifier: "en_US"))
  #expect(shown == key("UTC", Locale(identifier: "en_US")))
  #expect(shown != key("America/New_York", Locale(identifier: "en_US")))
  #expect(shown != key("UTC", Locale(identifier: "fr_FR")))
  #expect(shown != key("UTC", Locale(components: twentyFourHours)))
}

@Test func aDetailReadThatOnlyAddsAnEarlierTimeShowsTheSame() {
  let view = task("KAN-1", .working, updated: now)
  let shown = LoadedDetail.task(detail(view, now: now))

  #expect(shown.showsSame(as: .task(detail(view, now: now + 150)), at: now + 150))
  #expect(!shown.showsSame(as: .task(detail(view, now: now + 150)), at: now + 100))
  #expect(!shown.showsSame(as: .task(detail(view, now: now + 150, intent: "Ship it")), at: now + 150))
}

extension PaletteWindowTests {
  @Test func aRevisionThatOnlyMovesTheClockRedrawsTheTimesOnTheBoard() async throws {
    _ = NSApplication.shared
    // Later than the wall clock, so the board counts from the snapshot's time.
    let start = wallMs() + 86_400_000
    let tasks = [task("KAN-1", .working, updated: start - 3_000), task("KAN-2", .needsYou, updated: start - 50_000)]
    let directory = try TemporaryDirectory().url
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false,
      readSnapshot: { _ in snapshot(now: start, tasks: tasks) }, notificationSink: FakeNotificationSink(),
      defaults: MemoryDefaults())
    await model.startLive()
    let observer = try #require(model.liveObserver)
    let keymap = TemporaryKeymap()
    let window = SwitchingWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1_200, height: 800), styleMask: [.titled, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: BoardWindowView(model: model).environment(keymap.keymap))
    func speaks(_ taskID: String, updated: String) -> Bool {
      window.spoken.contains { $0.text.hasPrefix("\(taskID),") && $0.text.hasSuffix("updated \(updated)") }
    }

    try await withVoiceOver {
      try observer.onChange(revision: 1_000_001, snapshot: snapshot(now: start, tasks: tasks))
      #expect(await eventually(in: window) { speaks("KAN-1", updated: "just now") })
      #expect(speaks("KAN-2", updated: "50 seconds ago"))

      try observer.onChange(revision: 1_000_002, snapshot: snapshot(now: start + 20_000, tasks: tasks))
      #expect(await eventually(in: window) { speaks("KAN-1", updated: "23 seconds ago") })
      #expect(speaks("KAN-2", updated: "1 minute ago"))
      #expect(!speaks("KAN-2", updated: "50 seconds ago"))
    }
    await model.stopLive()
    window.close()
  }
}
