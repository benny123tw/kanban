import Foundation

/// The day and time chosen in the Choose a Time popover, and the month it shows.
struct SnoozeChoice {
  /// Minutes after midnight.
  static let commonTimes = [8 * 60, 9 * 60, 12 * 60, 14 * 60, 18 * 60]

  private let times: SnoozeTimes
  /// The snooze calendar, with the first weekday of the snooze locale.
  private let calendar: Calendar
  var now: Date
  /// The start of the chosen day.
  private(set) var day: Date
  /// Minutes after midnight, at a time the chosen day has.
  private(set) var minute: Int
  /// The start of the month on screen.
  private(set) var month: Date

  init(times: SnoozeTimes, now: Date) {
    var calendar = times.calendar
    calendar.locale = times.locale
    self.times = times
    self.calendar = calendar
    self.now = now
    let start = times.end(of: .tomorrow, from: now)
    let clock = calendar.dateComponents([.hour, .minute], from: start)
    day = calendar.startOfDay(for: start)
    minute = (clock.hour ?? 9) * 60 + (clock.minute ?? 0)
    month = calendar.dateInterval(of: .month, for: start)?.start ?? day
  }

  var end: Date { end(at: minute) }

  var canSnooze: Bool { end > now }

  var remaining: String? {
    let seconds = end.timeIntervalSince(now)
    guard seconds > 0 else { return nil }
    let minutes = Int((seconds / 60).rounded(.up))
    if minutes < 60 { return "in \(minutes) min" }
    let hours = Int((Double(minutes) / 60).rounded())
    if hours < 48 { return hours == 1 ? "in 1 hour" : "in \(hours) hours" }
    return "in \(Int((Double(hours) / 24).rounded())) days"
  }

  var endTitle: String {
    let style = times.style.weekday(.abbreviated).month(.abbreviated).day().hour().minute()
    let days = calendar.dateComponents([.day], from: today, to: day).day ?? 0
    return end.formatted(days < 365 ? style : style.year())
  }

  // MARK: Calendar

  var monthTitle: String { month.formatted(times.style.month(.wide).year()) }

  var weekdays: [String] {
    (0..<7).map { calendar.date(byAdding: .day, value: $0, to: firstCell) ?? firstCell }
      .map { $0.formatted(times.style.weekday(.short)) }
  }

  var weeks: [[Date?]] {
    let count = calendar.range(of: .day, in: .month, for: month)?.count ?? 31
    return (0..<6).map { week in
      (0..<7).map { weekday in
        let index = week * 7 + weekday - leadingBlanks
        guard (0..<count).contains(index), let date = calendar.date(byAdding: .day, value: index, to: month) else {
          return nil
        }
        return calendar.startOfDay(for: date)
      }
    }
  }

  var canShowPreviousMonth: Bool { month > startOfMonth(now) }

  mutating func showPreviousMonth() {
    guard canShowPreviousMonth else { return }
    month = startOfMonth(calendar.date(byAdding: .month, value: -1, to: month) ?? month)
  }

  mutating func showNextMonth() {
    month = startOfMonth(calendar.date(byAdding: .month, value: 1, to: month) ?? month)
  }

  func isToday(_ day: Date) -> Bool { calendar.isDate(day, inSameDayAs: now) }

  func isChoosable(_ day: Date) -> Bool { calendar.startOfDay(for: day) >= today }

  func isChosen(_ day: Date) -> Bool { calendar.isDate(day, inSameDayAs: self.day) }

  mutating func choose(_ day: Date) {
    guard isChoosable(day) else { return }
    self.day = calendar.startOfDay(for: day)
    keepATimeTheDayHas()
  }

  mutating func move(byDays days: Int) {
    let moved = calendar.date(byAdding: .day, value: days, to: day) ?? day
    day = max(calendar.startOfDay(for: moved), today)
    month = startOfMonth(day)
    keepATimeTheDayHas()
  }

  var chosenDayLabel: String { accessibilityLabel(of: day) }

  func number(of day: Date) -> String {
    calendar.component(.day, from: day).formatted(.number.locale(times.locale).grouping(.never))
  }

  func accessibilityLabel(of day: Date) -> String {
    let date = day.formatted(
      Date.FormatStyle(date: .complete, time: .omitted, locale: times.locale, calendar: calendar,
        timeZone: calendar.timeZone))
    return isToday(day) ? "\(date), today" : date
  }

  // MARK: Time

  var timeText: String { text(ofTime: minute) }

  func text(ofTime minute: Int) -> String { end(at: minute).formatted(times.style.hour().minute()) }

  func hasPassed(time minute: Int) -> Bool { isToday(day) && end(at: minute) <= now }

  mutating func chooseTime(_ minute: Int) {
    self.minute = minute
    keepATimeTheDayHas()
  }

  mutating func chooseTime(typed text: String) {
    if let minute = minute(typed: text) { chooseTime(minute) }
  }

  /// Reads “9”, “930”, “9:30”, “21:30”, “9:30 pm”, and the locale's own format, such as “晚上9:30”.
  func minute(typed text: String) -> Int? {
    let typed = Self.plain(text)
    guard let digits = Self.clockRange(in: typed),
      typed[..<digits.lowerBound].isEmpty || typed[digits.upperBound...].isEmpty,
      let (hour, minute) = Self.clock(typed[digits])
    else { return nil }
    let marker = String(typed[..<digits.lowerBound]) + String(typed[digits.upperBound...])
    let asTyped = hour < 24 ? hour * 60 + minute : nil
    if marker.isEmpty { return asTyped }
    let halfDay = (1...12).contains(hour) ? hour % 12 * 60 + minute : nil
    if ["a", "am", Self.plain(calendar.amSymbol)].contains(marker) { return halfDay }
    if ["p", "pm", Self.plain(calendar.pmSymbol)].contains(marker) { return halfDay.map { $0 + 12 * 60 } }
    let candidates = [asTyped, halfDay, halfDay.map { $0 + 12 * 60 }].compactMap(\.self)
    return candidates.first { Self.plain(self.text(ofTime: $0)) == typed }
  }

  // MARK: Private

  private var today: Date { calendar.startOfDay(for: now) }

  private var leadingBlanks: Int {
    (calendar.component(.weekday, from: month) - calendar.firstWeekday + 7) % 7
  }

  private var firstCell: Date { calendar.date(byAdding: .day, value: -leadingBlanks, to: month) ?? month }

  /// A time the clocks skip that day, such as 2:30 when they go from 2:00 to 3:00, becomes the time the snooze
  /// would end at, so the field and the footer agree.
  private mutating func keepATimeTheDayHas() {
    let clock = calendar.dateComponents([.hour, .minute], from: end)
    minute = (clock.hour ?? 0) * 60 + (clock.minute ?? 0)
  }

  private func startOfMonth(_ date: Date) -> Date {
    calendar.dateInterval(of: .month, for: date)?.start ?? calendar.startOfDay(for: date)
  }

  private func end(at minute: Int) -> Date {
    calendar.date(bySettingHour: minute / 60, minute: minute % 60, second: 0, of: day)
      ?? day.addingTimeInterval(TimeInterval(minute * 60))
  }

  /// Lowercase, without spaces, periods, or direction marks, so “9:30 P.M.” reads as “9:30pm”.
  private static func plain(_ text: String) -> String {
    String(
      text.lowercased().filter { character in
        !character.isWhitespace && character != "."
          && !character.unicodeScalars.allSatisfy { $0.properties.generalCategory == .format }
      })
  }

  /// The first run of digits and colons, in any script, such as “9:30” or “٩:٣٠”.
  private static func clockRange(in text: String) -> Range<String.Index>? {
    let isClock = { (character: Character) in character == ":" || isDigit(character) }
    guard let start = text.firstIndex(where: isClock) else { return nil }
    return start..<(text[start...].firstIndex { !isClock($0) } ?? text.endIndex)
  }

  private static func isDigit(_ character: Character) -> Bool { (0..<10).contains(character.wholeNumberValue ?? -1) }

  /// “9”, “09”, “930”, “0930”, “9:30”, or “09:30”, as an hour and a minute.
  private static func clock(_ text: Substring) -> (Int, Int)? {
    let parts = text.split(separator: ":", omittingEmptySubsequences: false).map { part in
      part.compactMap(\.wholeNumberValue)
    }
    func number(_ digits: some Collection<Int>) -> Int { digits.reduce(0) { $0 * 10 + $1 } }
    let hour: Int
    let minute: Int
    switch parts.map(\.count) {
    case [1], [2]:
      (hour, minute) = (number(parts[0]), 0)
    case [3], [4]:
      (hour, minute) = (number(parts[0].dropLast(2)), number(parts[0].suffix(2)))
    case [1, 2], [2, 2]:
      (hour, minute) = (number(parts[0]), number(parts[1]))
    default:
      return nil
    }
    return minute < 60 ? (hour, minute) : nil
  }
}
