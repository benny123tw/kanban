import Foundation
import Testing

@testable import KanbanUI

private func times(_ locale: String, zone: String) throws -> SnoozeTimes {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: zone))
  return SnoozeTimes(calendar: calendar, locale: Locale(identifier: locale))
}

private func date(_ text: String, zone: String = "America/New_York") throws -> Date {
  try Date(
    text,
    strategy: Date.ISO8601FormatStyle(timeZone: try #require(TimeZone(identifier: zone))).year().month().day()
      .time(includingFractionalSeconds: false))
}

/// Friday, December 18, 2026 at 16:12:31 in New York, unless `now` says otherwise.
private func picker(
  _ locale: String = "en_US", now: String = "2026-12-18T16:12:31", zone: String = "America/New_York"
) throws -> SnoozeChoice {
  SnoozeChoice(times: try times(locale, zone: zone), now: try date(now, zone: zone))
}

/// The space before AM and the word between a date and its time depend on the version of macOS.
private func plain(_ text: String) -> String {
  text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{A0}", with: " ")
    .replacingOccurrences(of: " at ", with: ", ")
}

extension SnoozeChoice {
  fileprivate var days: [[Int?]] {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "America/New_York")!
    return weeks.map { $0.map { $0.map { calendar.component(.day, from: $0) } } }
  }

  fileprivate func chosen(_ day: String, at hour: Int, _ minute: Int = 0) throws -> SnoozeChoice {
    var choice = self
    choice.choose(try date("\(day)T12:00:00"))
    choice.chooseTime(hour * 60 + minute)
    return choice
  }
}

@Test func thePickerStartsTomorrowAtNine() throws {
  let choice = try picker()
  #expect(choice.end == (try date("2026-12-19T09:00:00")))
  #expect(choice.minute == 9 * 60)
  #expect(choice.monthTitle == "December 2026")

  let newYearsEve = try picker(now: "2026-12-31T22:00:00")
  #expect(newYearsEve.end == (try date("2027-01-01T09:00:00")))
  #expect(newYearsEve.monthTitle == "January 2027")
}

@Test(
  arguments: [
    ("en_US", ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"], [nil, nil, 1, 2, 3, 4, 5]),
    ("en_GB", ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"], [nil, 1, 2, 3, 4, 5, 6]),
    ("de_DE", ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."], [nil, 1, 2, 3, 4, 5, 6]),
  ])
func weeksStartOnTheLocalesFirstWeekday(locale: String, weekdays: [String], firstWeek: [Int?]) throws {
  let choice = try picker(locale)
  #expect(choice.weekdays == weekdays)
  #expect(choice.days.first == firstWeek)
}

@Test func everyMonthHasSixWeeksWithEmptyDaysAroundIt() throws {
  var choice = try picker()
  #expect(
    choice.days == [
      [nil, nil, 1, 2, 3, 4, 5], [6, 7, 8, 9, 10, 11, 12], [13, 14, 15, 16, 17, 18, 19],
      [20, 21, 22, 23, 24, 25, 26], [27, 28, 29, 30, 31, nil, nil], Array(repeating: nil, count: 7),
    ])
  choice.showNextMonth()
  #expect(choice.days.last == [31, nil, nil, nil, nil, nil, nil])

  var monday = try picker("en_GB")
  monday.showNextMonth()
  monday.showNextMonth()
  #expect(monday.monthTitle == "February 2027")
  #expect(monday.days.first == [1, 2, 3, 4, 5, 6, 7])
  #expect(monday.days.suffix(2) == [Array(repeating: nil, count: 7), Array(repeating: nil, count: 7)])

  for _ in 0..<24 {
    choice.showNextMonth()
    #expect(choice.weeks.count == 6)
    #expect(choice.weeks.allSatisfy { $0.count == 7 })
  }
}

/// Chile has no midnight on September 6, 2026: the clocks go from 23:59:59 to 1:00.
@Test func aDayWithoutMidnightKeepsItsPlaceInTheMonth() throws {
  var choice = try picker(now: "2026-08-20T10:00:00", zone: "America/Santiago")
  choice.showNextMonth()
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = TimeZone(identifier: "America/Santiago")!
  let days = choice.weeks.joined().compactMap { $0.map { calendar.component(.day, from: $0) } }
  #expect(days == Array(1...30))
}

@Test func daysBeforeTodayCannotBeChosen() throws {
  var choice = try picker()
  #expect(!choice.isChoosable(try date("2026-12-17T23:59:00")))
  #expect(choice.isChoosable(try date("2026-12-18T00:00:00")))
  #expect(choice.isToday(try date("2026-12-18T00:00:00")))
  #expect(!choice.isToday(try date("2026-12-19T00:00:00")))

  choice.choose(try date("2026-12-17T12:00:00"))
  #expect(choice.isChosen(try date("2026-12-19T00:00:00")))
  choice.choose(try date("2026-12-18T12:00:00"))
  #expect(choice.isChosen(try date("2026-12-18T00:00:00")))
}

@Test func arrowsCrossMonthsAndNeverGoBeforeToday() throws {
  var choice = try picker()
  var path: [String] = []
  for days in [7, 7, -1, -1, -7, -7, -1, 1] {
    choice.move(byDays: days)
    path.append("\(choice.number(of: choice.end)) \(choice.monthTitle)")
  }
  #expect(
    path == [
      "26 December 2026", "2 January 2027", "1 January 2027", "31 December 2026", "24 December 2026",
      "18 December 2026", "18 December 2026", "19 December 2026",
    ])

  choice.showNextMonth()
  choice.showNextMonth()
  choice.move(byDays: 1)
  #expect(choice.monthTitle == "December 2026")
}

@Test func thePreviousMonthIsOffInTheCurrentMonth() throws {
  var choice = try picker()
  #expect(!choice.canShowPreviousMonth)
  choice.showPreviousMonth()
  #expect(choice.monthTitle == "December 2026")

  choice.showNextMonth()
  #expect(choice.canShowPreviousMonth)
  choice.showPreviousMonth()
  #expect(choice.monthTitle == "December 2026")
  #expect(!choice.canShowPreviousMonth)

  for _ in 0..<13 { choice.showNextMonth() }
  #expect(choice.monthTitle == "January 2028")
}

@Test(
  arguments: [
    ("9", 9 * 60), ("09", 9 * 60), ("9:30", 570), ("930", 570), ("0930", 570), ("21:30", 1290), ("2130", 1290),
    ("9:30 pm", 1290), ("9:30 PM", 1290), ("9:30pm", 1290), ("9:30 p.m.", 1290), ("9p", 1260), ("9.30 pm", 1290),
    ("12 am", 0), ("12:15 pm", 735), ("0:05", 5), (" 9:30\u{202F}AM ", 570),
  ])
func aTypedTimeReadsInTwelveAndTwentyFourHourLocales(text: String, minute: Int) throws {
  for locale in ["en_US", "en_GB", "de_DE"] {
    #expect(try picker(locale).minute(typed: text) == minute, "\(locale)")
  }
}

@Test(arguments: ["", "pm", "abc", "24:00", "9:60", "9:3", "13 pm", "0 am", "12345", "9:30:15", "9:30 xm"])
func aTypedTimeThatIsNoTimeIsRefused(text: String) throws {
  #expect(try picker().minute(typed: text) == nil)
}

@Test(arguments: ["en_US", "en_GB", "de_DE", "fr_FR", "da_DK", "fi_FI", "ja_JP", "zh_TW", "ko_KR", "hi_IN", "ar_EG"])
func aTimeReadsBackAsTheLocaleWritesIt(locale: String) throws {
  let choice = try picker(locale)
  let misread = stride(from: 0, to: 24 * 60, by: 5).filter { choice.minute(typed: choice.text(ofTime: $0)) != $0 }
  #expect(misread.isEmpty, "\(misread.map { choice.text(ofTime: $0) })")
}

@Test func anInvalidTimeKeepsTheLastOne() throws {
  var choice = try picker()
  choice.chooseTime(typed: "6 pm")
  #expect(choice.minute == 18 * 60)
  choice.chooseTime(typed: "25:00")
  #expect(choice.minute == 18 * 60)
  #expect(plain(choice.timeText) == "6:00 PM")
  choice.chooseTime(typed: "7")
  #expect(choice.minute == 7 * 60)
}

@Test(
  arguments: [
    ("en_US", ["8:00 AM", "9:00 AM", "12:00 PM", "2:00 PM", "6:00 PM"]),
    ("de_DE", ["08:00", "09:00", "12:00", "14:00", "18:00"]),
  ])
func theCommonTimesAreWrittenAsTheLocaleWritesThem(locale: String, texts: [String]) throws {
  let choice = try picker(locale)
  #expect(SnoozeChoice.commonTimes.map { plain(choice.text(ofTime: $0)) } == texts)
}

@Test func commonTimesThatHavePassedTodayAreOff() throws {
  let tomorrow = try picker()
  #expect(SnoozeChoice.commonTimes.filter(tomorrow.hasPassed) == [])
  let today = try tomorrow.chosen("2026-12-18", at: 18)
  #expect(SnoozeChoice.commonTimes.filter(today.hasPassed) == [8 * 60, 9 * 60, 12 * 60, 14 * 60])
}

@Test(
  arguments: [
    ("2026-12-18T16:15:00", "2026-12-18", 17, "in 45 min"),
    ("2026-12-18T16:59:30", "2026-12-18", 17, "in 1 min"),
    ("2026-12-18T16:00:00", "2026-12-18", 17, "in 1 hour"),
    ("2026-12-18T16:12:31", "2026-12-19", 9, "in 17 hours"),
    ("2026-12-18T16:12:31", "2026-12-20", 9, "in 41 hours"),
    ("2026-12-18T16:12:31", "2026-12-21", 9, "in 3 days"),
  ])
func theFooterSaysHowFarAwayTheEndIs(now: String, day: String, hour: Int, remaining: String) throws {
  let choice = try picker(now: now).chosen(day, at: hour)
  #expect(choice.remaining == remaining)
  #expect(choice.canSnooze)
}

@Test func aTimeThatHasPassedCannotBeSnoozed() throws {
  let morning = try picker().chosen("2026-12-18", at: 9)
  #expect(morning.remaining == nil)
  #expect(!morning.canSnooze)

  let thisMinute = try picker(now: "2026-12-18T16:12:00").chosen("2026-12-18", at: 16, 12)
  #expect(!thisMinute.canSnooze)
  let nextMinute = try thisMinute.chosen("2026-12-18", at: 16, 13)
  #expect(nextMinute.canSnooze)
  #expect(nextMinute.remaining == "in 1 min")
}

@Test func theFooterNamesTheEndWithTheYearFrom365DaysOn() throws {
  #expect(plain(try picker().endTitle) == "Sat, Dec 19, 9:00 AM")
  var later = try picker()
  for _ in 0..<12 { later.showNextMonth() }
  #expect(plain(try later.chosen("2027-12-17", at: 9).endTitle) == "Fri, Dec 17, 9:00 AM")
  #expect(plain(try later.chosen("2027-12-18", at: 9).endTitle) == "Sat, Dec 18, 2027, 9:00 AM")
}

@Test func voiceOverReadsEachDaysFullDate() throws {
  let choice = try picker()
  #expect(choice.accessibilityLabel(of: try date("2026-12-19T00:00:00")) == "Saturday, December 19, 2026")
  #expect(choice.accessibilityLabel(of: try date("2026-12-18T00:00:00")) == "Friday, December 18, 2026, today")
}

/// The calendar's value, which VoiceOver also announces when an arrow moves the day.
@Test func voiceOverHearsTheChosenDayMove() throws {
  var choice = try picker()
  #expect(choice.chosenDayLabel == "Saturday, December 19, 2026")
  choice.move(byDays: 1)
  #expect(choice.chosenDayLabel == "Sunday, December 20, 2026")
  choice.move(byDays: -7)
  #expect(choice.chosenDayLabel == "Friday, December 18, 2026, today")
}

@Test(arguments: [("en_US", "19"), ("ja_JP", "19"), ("zh_TW", "19"), ("ko_KR", "19"), ("ar_EG", "١٩")])
func aDayIsItsNumberAloneInTheLocalesDigits(locale: String, number: String) throws {
  let choice = try picker(locale)
  #expect(choice.number(of: try date("2026-12-19T00:00:00")) == number)
}

/// The clocks in New York go from 2:00 to 3:00 on Sunday, March 8, 2026, and back from 2:00 to 1:00 on November 1.
@Test func aTimeTheDaySkipsBecomesTheTimeTheSnoozeEnds() throws {
  var spring = try picker(now: "2026-03-07T10:00:00")
  spring.chooseTime(typed: "2:30")
  #expect(spring.minute == 3 * 60)
  #expect(plain(spring.timeText) == "3:00 AM")
  #expect(spring.end == (try date("2026-03-08T03:00:00")))

  var later = try picker(now: "2026-03-07T10:00:00").chosen("2026-03-09", at: 2, 30)
  #expect(later.minute == 2 * 60 + 30)
  later.move(byDays: -1)
  #expect(later.minute == 3 * 60)
  #expect(plain(later.timeText) == "3:00 AM")

  var autumn = try picker(now: "2026-10-31T10:00:00")
  autumn.chooseTime(typed: "1:34")
  #expect(autumn.minute == 60 + 34)
}
