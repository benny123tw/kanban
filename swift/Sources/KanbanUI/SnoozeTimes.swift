import Foundation
import SwiftUI

public enum SnoozePreset: CaseIterable, Hashable, Sendable {
  case oneHour, threeHours, tomorrow, nextWeek
}

public struct SnoozeTimes: Sendable {
  public var calendar: Calendar
  public var locale: Locale

  public init(calendar: Calendar = .autoupdatingCurrent, locale: Locale = .autoupdatingCurrent) {
    self.calendar = calendar
    self.locale = locale
  }

  func end(of preset: SnoozePreset, from now: Date) -> Date {
    switch preset {
    case .oneHour: now.addingTimeInterval(3_600)
    case .threeHours: now.addingTimeInterval(3 * 3_600)
    case .tomorrow: nextMorning(from: now)
    case .nextWeek: nextMorning(from: now, weekday: 2)
    }
  }

  /// The first 9:00 after today, on Monday when `weekday` is 2.
  private func nextMorning(from now: Date, weekday: Int? = nil) -> Date {
    let nextDay = calendar.date(byAdding: .day, value: 1, to: now) ?? now.addingTimeInterval(86_400)
    let morning = DateComponents(hour: 9, minute: 0, second: 0, weekday: weekday)
    let midnight = calendar.startOfDay(for: nextDay)
    return calendar.nextDate(after: midnight, matching: morning, matchingPolicy: .nextTime) ?? nextDay
  }

  /// A time chosen to the minute, without the seconds that a date picker keeps from the time it showed before.
  func wholeMinute(_ chosen: Date) -> Date {
    calendar.dateInterval(of: .minute, for: chosen)?.start ?? chosen
  }

  func title(_ preset: SnoozePreset, from now: Date) -> String {
    switch preset {
    case .oneHour: return "In 1 hour"
    case .threeHours: return "In 3 hours"
    case .tomorrow: return "Tomorrow \(end(of: preset, from: now).formatted(style.hour().minute()))"
    case .nextWeek:
      return "Next week, \(end(of: preset, from: now).formatted(style.weekday(.abbreviated).hour().minute()))"
    }
  }

  /// "9:00 AM", "tomorrow 9:00 AM", "Mon 9:00 AM", or the date, for use after “until”.
  public func until(_ untilMs: UInt64, now nowMs: UInt64) -> String {
    let end = Self.date(untilMs)
    let days =
      calendar.dateComponents(
        [.day], from: calendar.startOfDay(for: Self.date(nowMs)), to: calendar.startOfDay(for: end)
      ).day ?? 0
    switch days {
    case ...0: return end.formatted(style.hour().minute())
    case 1: return "tomorrow \(end.formatted(style.hour().minute()))"
    case 2...6: return end.formatted(style.weekday(.abbreviated).hour().minute())
    default:
      let date = style.month(.abbreviated).day().hour().minute()
      return end.formatted(days < 365 ? date : date.year())
    }
  }

  private var style: Date.FormatStyle {
    Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
  }

  private static func date(_ ms: UInt64) -> Date {
    Date(timeIntervalSince1970: TimeInterval(ms) / 1_000)
  }
}

extension EnvironmentValues {
  @Entry var snoozeTimes = SnoozeTimes()
}
