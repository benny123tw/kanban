import Foundation
import KanbanBindings
import KanbanUI
import UserNotifications

@MainActor
final class SystemNotifications: NSObject, NotificationSink, UNUserNotificationCenterDelegate {
  nonisolated static let taskIDKey = "task_id"
  private let center: UNUserNotificationCenter?
  private let requests: (any NotificationRequests)?
  private let readStatus: @MainActor () async -> UNAuthorizationStatus
  private let requestPermission: @MainActor () async throws -> Void
  private let delivery: AuthorizedDelivery
  private let reminders: ReminderSchedule?
  private var routing: NotificationRouting?

  override convenience init() {
    let center = UNUserNotificationCenter.current()
    self.init(
      readStatus: { await center.notificationSettings().authorizationStatus },
      requestPermission: { _ = try await center.requestAuthorization(options: [.alert, .sound]) },
      delivery: AuthorizedDelivery { Self.add($0, to: center) },
      requests: SystemRequests(center: center), center: center)
  }

  init(
    readStatus: @escaping @MainActor () async -> UNAuthorizationStatus,
    requestPermission: @escaping @MainActor () async throws -> Void,
    delivery: AuthorizedDelivery,
    requests: (any NotificationRequests)? = nil,
    center: UNUserNotificationCenter? = nil
  ) {
    self.readStatus = readStatus
    self.requestPermission = requestPermission
    self.delivery = delivery
    self.requests = requests
    self.center = center
    reminders = requests.map { ReminderSchedule(requests: $0) }
  }

  /// Posts nothing and never asks macOS for permission, so a development build stays out of Notification Center.
  static func disabled() -> SystemNotifications {
    SystemNotifications(
      readStatus: { .denied }, requestPermission: {}, delivery: AuthorizedDelivery { _ in })
  }

  @discardableResult
  func start(routing: NotificationRouting) -> Task<Void, Never> {
    self.routing = routing
    center?.delegate = self
    return Task {
      resolveDelivery(for: await authorization())
    }
  }

  /// Every read also schedules what macOS lacks, because notifications may have been turned on since the last one.
  func authorization() async -> NotificationAuthorization {
    let status: NotificationAuthorization =
      switch await readStatus() {
      case .authorized, .provisional, .ephemeral: .on
      case .denied: .off
      case .notDetermined: .notDetermined
      @unknown default: .notDetermined
      }
    await reminders?.reconcile(allowed: status == .on)
    return status
  }

  func schedule(_ reminders: [BoardReminder]) async -> NotificationAuthorization {
    self.reminders?.want(reminders)
    return await authorization()
  }

  func requestAuthorization() async -> NotificationAuthorization {
    try? await requestPermission()
    let status = await authorization()
    resolveDelivery(for: status)
    return status
  }

  private func resolveDelivery(for status: NotificationAuthorization) {
    switch status {
    case .on: delivery.resolve(granted: true)
    case .off: delivery.resolve(granted: false)
    case .notDetermined: break
    }
  }

  /// Without the reminders, which `schedule` withdraws.
  func deliveredIDs() async -> Set<String> {
    let delivered = await requests?.delivered() ?? []
    return Set(delivered.filter { BoardReminder($0) == nil }.map(\.identifier))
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
    requests?.removePending(Array(ids))
    requests?.removeDelivered(Array(ids))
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
