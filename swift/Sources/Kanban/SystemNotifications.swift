import Foundation
import KanbanBindings
import KanbanUI
import UserNotifications

@MainActor
final class SystemNotifications: NSObject, NotificationSink, UNUserNotificationCenterDelegate {
  private nonisolated static let taskIDKey = "task_id"
  private let center = UNUserNotificationCenter.current()
  private var routing: NotificationRouting?

  func start(routing: NotificationRouting) {
    self.routing = routing
    center.delegate = self
    Task { _ = try? await center.requestAuthorization(options: [.alert, .sound]) }
  }

  func deliveredIDs() async -> Set<String> {
    Set(await center.deliveredNotifications().map(\.request.identifier))
  }

  func post(_ notification: BoardNotification) {
    let content = UNMutableNotificationContent()
    content.title = notification.title
    content.body = notification.body
    content.sound = .default
    content.userInfo = [Self.taskIDKey: notification.taskId]
    let request = UNNotificationRequest(identifier: notification.id, content: content, trigger: nil)
    center.add(request, withCompletionHandler: nil)
  }

  func withdraw(_ ids: Set<String>) {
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
