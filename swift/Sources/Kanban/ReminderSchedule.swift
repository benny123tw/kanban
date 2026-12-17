import Foundation
import KanbanBindings
import UserNotifications

/// The notification requests that macOS has for Kanban.
@MainActor
protocol NotificationRequests {
  func pending() async -> [UNNotificationRequest]
  func delivered() async -> [UNNotificationRequest]
  /// Replaces pending requests with the same identifiers. Returns once macOS has them all, and hands them over before
  /// it first suspends: another comparison can run meanwhile, and its newer request must come later.
  func add(_ requests: [UNNotificationRequest]) async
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
    // An earlier snooze of the task had the same ID, so only the time tells its reminder from the due one.
    requests.removeDelivered(
      delivered.filter { shown in !wanted.contains { $0.id == shown.id && $0.dueMs == shown.dueMs } }.map(\.id))
    await requests.add(missing.map(\.request))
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

  func add(_ requests: [UNNotificationRequest]) async {
    await Self.add(requests) { center.add($0, withCompletionHandler: $1) }
  }

  /// `add` may call back on any thread.
  static func add(
    _ requests: [UNNotificationRequest],
    with add: (UNNotificationRequest, @escaping @Sendable ((any Error)?) -> Void) -> Void
  ) async {
    await withCheckedContinuation { continuation in
      let added = DispatchGroup()
      for request in requests {
        added.enter()
        add(request) { _ in added.leave() }
      }
      // Without @Sendable the closure belongs to the main actor, and Swift stops the app when it runs elsewhere.
      added.notify(queue: .global()) { @Sendable in continuation.resume() }
    }
  }

  func removePending(_ ids: [String]) {
    center.removePendingNotificationRequests(withIdentifiers: ids)
  }

  func removeDelivered(_ ids: [String]) {
    center.removeDeliveredNotifications(withIdentifiers: ids)
  }
}
