import Foundation
import KanbanBindings
import KanbanUI
import UserNotifications

@MainActor
final class SystemNotifications: NSObject, NotificationSink, UNUserNotificationCenterDelegate {
  private nonisolated static let taskIDKey = "task_id"
  private let center = UNUserNotificationCenter.current()
  private var routing: NotificationRouting?
  private lazy var delivery = AuthorizedDelivery { [center] in Self.add($0, to: center) }

  func start(routing: NotificationRouting) {
    self.routing = routing
    center.delegate = self
    Task {
      let granted = (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
      delivery.resolve(granted: granted)
    }
  }

  func deliveredIDs() async -> Set<String> {
    Set(await center.deliveredNotifications().map(\.request.identifier))
  }

  func post(_ notification: BoardNotification) {
    delivery.post(notification)
  }

  private static func add(_ notification: BoardNotification, to center: UNUserNotificationCenter) {
    let content = UNMutableNotificationContent()
    content.title = notification.title
    content.body = notification.body
    content.sound = .default
    content.userInfo = [taskIDKey: notification.taskId]
    let request = UNNotificationRequest(identifier: notification.id, content: content, trigger: nil)
    center.add(request, withCompletionHandler: nil)
  }

  func withdraw(_ ids: Set<String>) {
    delivery.withdraw(ids)
    let identifiers = Array(ids)
    center.removePendingNotificationRequests(withIdentifiers: identifiers)
    center.removeDeliveredNotifications(withIdentifiers: identifiers)
  }

  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions {
    [.banner, .sound]
  }

  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
      let taskID = response.notification.request.content.userInfo[Self.taskIDKey] as? String
    else { return }
    await routing?.receive(taskID: taskID)
  }
}

/// macOS silently drops requests added before the user answers the first authorization prompt,
/// and Rust reports each condition only once, so posts wait until authorization resolves.
@MainActor
final class AuthorizedDelivery {
  private let deliver: @MainActor (BoardNotification) -> Void
  private var held: [BoardNotification]? = []

  init(deliver: @escaping @MainActor (BoardNotification) -> Void) {
    self.deliver = deliver
  }

  func post(_ notification: BoardNotification) {
    if held != nil {
      held?.append(notification)
    } else {
      deliver(notification)
    }
  }

  func withdraw(_ ids: Set<String>) {
    held?.removeAll { ids.contains($0.id) }
  }

  func resolve(granted: Bool) {
    guard let pending = held else { return }
    held = nil
    if granted { pending.forEach(deliver) }
  }
}

@MainActor
final class NotificationRouting {
  private let present: @MainActor () -> Void
  private var openTask: (@MainActor (String) async -> Void)?
  private var pendingTaskID: String?

  init(present: @escaping @MainActor () -> Void) {
    self.present = present
  }

  func register(openTask: @escaping @MainActor (String) async -> Void) async {
    self.openTask = openTask
    await drain()
  }

  func receive(taskID: String) async {
    pendingTaskID = taskID
    await drain()
  }

  private func drain() async {
    guard let taskID = pendingTaskID, let openTask else { return }
    pendingTaskID = nil
    present()
    await openTask(taskID)
  }
}
