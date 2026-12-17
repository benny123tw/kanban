import Foundation
import KanbanBindings
import UserNotifications

/// The notification requests that macOS has for Kanban.
@MainActor
protocol NotificationRequests {
  func pending() async -> [UNNotificationRequest]
  func delivered() async -> [UNNotificationRequest]
  /// Replaces a pending request with the same identifier.
  func add(_ request: UNNotificationRequest)
  func removePending(_ ids: [String])
  func removeDelivered(_ ids: [String])
}

/// Keeps one request with macOS for every snooze that has not ended, so that the reminder comes also while Kanban is
/// not running. It compares with what macOS has instead of remembering what it asked for: the requests outlive the
/// app, and macOS drops those added without permission.
@MainActor
final class ReminderSchedule {
  private let requests: any NotificationRequests
  private let now: @MainActor () -> Date
  /// Nil until the board was read. The requests of the last run stay until then.
  private var wanted: [BoardReminder]?

  init(requests: any NotificationRequests, now: @escaping @MainActor () -> Date = { Date() }) {
    self.requests = requests
    self.now = now
  }

  func want(_ reminders: [BoardReminder]) {
    wanted = reminders
  }

  func reconcile(allowed: Bool) async {
    let pending = await requests.pending().compactMap(BoardReminder.init)
    let delivered = await requests.delivered().compactMap(BoardReminder.init)
    guard let wanted else { return }
    let nowMs = now().timeIntervalSince1970 * 1_000
    let upcoming = wanted.filter { TimeInterval($0.dueMs) > nowMs }
    let missing = allowed ? upcoming.filter { !pending.contains($0) } : []

    // macOS removes on a thread of its own, so it could take a request that replaces one of the same ID.
    let replaced = Set(missing.map(\.id))
    requests.removePending(pending.filter { !wanted.contains($0) && !replaced.contains($0.id) }.map(\.id))
    missing.forEach { requests.add($0.request) }

    let due = Set(wanted.map(\.id)).subtracting(upcoming.map(\.id))
    requests.removeDelivered(delivered.map(\.id).filter { !due.contains($0) })
  }
}

extension BoardReminder {
  private static let dueKey = "due_ms"

  /// Nil for a request that is not a reminder's.
  init?(_ request: UNNotificationRequest) {
    let content = request.content
    guard let dueMs = (content.userInfo[Self.dueKey] as? String).flatMap(UInt64.init),
      let taskID = content.userInfo[SystemNotifications.taskIDKey] as? String
    else { return nil }
    self.init(id: request.identifier, taskId: taskID, dueMs: dueMs, title: content.title, body: content.body)
  }

  /// Due at the first full second that is not before the snooze ends, so the board asks for the task by then.
  var request: UNNotificationRequest {
    let content = UNMutableNotificationContent()
    content.title = title
    content.body = body
    content.sound = .default
    content.userInfo = [SystemNotifications.taskIDKey: taskId, Self.dueKey: String(dueMs)]
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = .gmt
    let due = Date(timeIntervalSince1970: (TimeInterval(dueMs) / 1_000).rounded(.up))
    let components = calendar.dateComponents(
      [.calendar, .timeZone, .year, .month, .day, .hour, .minute, .second], from: due)
    return UNNotificationRequest(
      identifier: id, content: content, trigger: UNCalendarNotificationTrigger(dateMatching: components, repeats: false))
  }
}

struct SystemRequests: NotificationRequests {
  let center: UNUserNotificationCenter

  func pending() async -> [UNNotificationRequest] {
    await center.pendingNotificationRequests()
  }

  func delivered() async -> [UNNotificationRequest] {
    await center.deliveredNotifications().map(\.request)
  }

  func add(_ request: UNNotificationRequest) {
    center.add(request, withCompletionHandler: nil)
  }

  func removePending(_ ids: [String]) {
    center.removePendingNotificationRequests(withIdentifiers: ids)
  }

  func removeDelivered(_ ids: [String]) {
    center.removeDeliveredNotifications(withIdentifiers: ids)
  }
}
