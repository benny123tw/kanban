import Foundation
import Testing

@testable import KanbanUI

private func times(_ zone: String = "America/New_York", locale: String = "en_US") throws -> SnoozeTimes {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: zone))
  return SnoozeTimes(calendar: calendar, locale: Locale(identifier: locale))
}

extension SnoozeTimes {
  fileprivate func date(_ text: String) throws -> Date {
    try Date(text, strategy: Date.ISO8601FormatStyle(timeZone: calendar.timeZone).year().month().day().time(includingFractionalSeconds: false))
  }

  fileprivate func text(of preset: SnoozePreset, from now: String) throws -> String {
    end(of: preset, from: try date(now)).formatted(
      Date.ISO8601FormatStyle(timeZone: calendar.timeZone).year().month().day().time(includingFractionalSeconds: false))
  }

  fileprivate func until(_ end: String, now: String) throws -> String {
    func ms(_ text: String) throws -> UInt64 { UInt64(try date(text).timeIntervalSince1970 * 1_000) }
    return plain(until(try ms(end), now: try ms(now)))
  }
}

/// The space before AM and the word between a date and its time depend on the version of macOS.
private func plain(_ text: String) -> String {
  text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{A0}", with: " ")
    .replacingOccurrences(of: " at ", with: ", ")
}

/// The clocks in New York go forward on Sunday, March 8, 2026.
@Test func presetsKeepTheirHourWhenTheClocksChange() throws {
  let times = try times()
  #expect(try times.text(of: .oneHour, from: "2026-03-08T01:30:00") == "2026-03-08T03:30:00")
  #expect(try times.text(of: .threeHours, from: "2026-03-07T22:30:00") == "2026-03-08T01:30:00")
  #expect(try times.text(of: .tomorrow, from: "2026-03-07T14:20:31") == "2026-03-08T09:00:00")
  #expect(try times.text(of: .nextWeek, from: "2026-03-07T14:20:31") == "2026-03-09T09:00:00")
}

@Test(
  arguments: [
    ("2026-06-10T14:20:00", "2026-06-11T09:00:00", "2026-06-15T09:00:00"),
    ("2026-06-10T00:00:00", "2026-06-11T09:00:00", "2026-06-15T09:00:00"),
    ("2026-06-14T23:59:59", "2026-06-15T09:00:00", "2026-06-15T09:00:00"),
    ("2026-06-15T07:00:00", "2026-06-16T09:00:00", "2026-06-22T09:00:00"),
    ("2026-06-15T18:00:00", "2026-06-16T09:00:00", "2026-06-22T09:00:00"),
  ])
func tomorrowAndNextWeekStartTheNextDayAndTheNextMonday(now: String, tomorrow: String, monday: String) throws {
  let times = try times()
  #expect(try times.text(of: .tomorrow, from: now) == tomorrow)
  #expect(try times.text(of: .nextWeek, from: now) == monday)
}

/// Chile has no midnight on September 6, 2026: the clocks go from 23:59:59 to 1:00.
@Test func aDayWithoutMidnightStillHasNineOClock() throws {
  let times = try times("America/Santiago")
  #expect(try times.text(of: .tomorrow, from: "2026-09-05T20:00:00") == "2026-09-06T09:00:00")
}

@Test func menuTitlesSayWhenTheMorningIs() throws {
  let times = try times()
  let now = try times.date("2026-06-10T14:20:00")
  #expect(
    SnoozePreset.allCases.map { plain(times.title($0, from: now)) } == [
      "In 1 hour", "In 3 hours", "Tomorrow 9:00 AM", "Next week, Mon 9:00 AM",
    ])
}

@Test(
  arguments: [
    ("2026-06-10T15:20:00", "3:20 PM", "15:20"),
    ("2026-06-11T09:00:00", "tomorrow 9:00 AM", "tomorrow 09:00"),
    ("2026-06-12T09:00:00", "Fri 9:00 AM", nil),
    ("2026-06-16T09:00:00", "Tue 9:00 AM", nil),
    ("2026-06-17T09:00:00", "Jun 17, 9:00 AM", nil),
    ("2027-06-09T09:00:00", "Jun 9, 9:00 AM", nil),
    ("2027-06-10T09:00:00", "Jun 10, 2027, 9:00 AM", nil),
  ])
func aSnoozeNamesTheDayAsFarAsItMust(end: String, english: String, german: String?) throws {
  let now = "2026-06-10T14:20:00"
  #expect(try times().until(end, now: now) == english)
  if let german { #expect(try times(locale: "de_DE").until(end, now: now) == german) }
}

/// 23 hours pass between these mornings, because the clocks go forward in the night.
@Test func tomorrowFollowsTheCalendarAndNotTheHours() throws {
  #expect(try times().until("2026-03-08T09:00:00", now: "2026-03-07T10:00:00") == "tomorrow 9:00 AM")
  #expect(try times().until("2026-03-08T00:30:00", now: "2026-03-07T23:30:00") == "tomorrow 12:30 AM")
}

@Test func aTimePastEveryCalendarStillHasAText() throws {
  #expect(try !times().until(.max, now: 0).isEmpty)
}

@Test func aChosenTimeEndsWhenItsMinuteBegins() throws {
  let times = try times()
  #expect(try times.wholeMinute(times.date("2026-06-10T14:34:16")) == times.date("2026-06-10T14:34:00"))
  #expect(try times.wholeMinute(times.date("2026-06-10T14:34:00")) == times.date("2026-06-10T14:34:00"))
}

/// The clocks go back from 2:00 to 1:00, so 1:34 comes twice that night. The second one is at 6:34 UTC.
@Test func aChosenTimeStaysInItsHourWhenTheClocksGoBack() throws {
  let chosen = try Date("2026-11-01T06:34:16Z", strategy: .iso8601)
  #expect(try times().wholeMinute(chosen) == (try Date("2026-11-01T06:34:00Z", strategy: .iso8601)))
}
