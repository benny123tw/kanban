import KanbanBindings
import Testing
import UserNotifications

@testable import Kanban

private func blocked(_ taskID: String) -> BoardNotification {
  BoardNotification(
    id: "task-blocked:\(taskID)", kind: .taskBlocked, taskId: taskID, sessionKey: nil,
    title: "\(taskID) is blocked", body: "Need a label")
}

@MainActor
@Test func postsDuringTheAuthorizationPromptAreDeliveredOnceAllowed() {
  var delivered: [String] = []
  let delivery = AuthorizedDelivery { delivered.append($0.id) }

  delivery.post(blocked("KAN-1"))
  delivery.post(blocked("KAN-2"))
  #expect(delivered.isEmpty)

  delivery.resolve(granted: true)
  #expect(delivered == ["task-blocked:KAN-1", "task-blocked:KAN-2"])

  delivery.post(blocked("KAN-3"))
  #expect(delivered == ["task-blocked:KAN-1", "task-blocked:KAN-2", "task-blocked:KAN-3"])
}

@MainActor
@Test func conditionsThatClearDuringThePromptAreNotDelivered() {
  var delivered: [String] = []
  let delivery = AuthorizedDelivery { delivered.append($0.id) }

  delivery.post(blocked("KAN-1"))
  delivery.post(blocked("KAN-2"))
  delivery.withdraw(["task-blocked:KAN-1"])
  delivery.resolve(granted: true)

  #expect(delivered == ["task-blocked:KAN-2"])
}

@MainActor
@Test func postsHeldForADeniedPromptAreDropped() {
  var delivered: [String] = []
  let delivery = AuthorizedDelivery { delivered.append($0.id) }

  delivery.post(blocked("KAN-1"))
  delivery.resolve(granted: false)
  #expect(delivered.isEmpty)

  delivery.resolve(granted: true)
  #expect(delivered.isEmpty)
}

@MainActor
@Test(arguments: [UNAuthorizationStatus.authorized, .provisional, .denied])
func launchResolvesPreviouslyDecidedAuthorization(_ status: UNAuthorizationStatus) async {
  var delivered: [String] = []
  var requests = 0
  let notifications = SystemNotifications(
    readStatus: { status }, requestPermission: { requests += 1 },
    delivery: AuthorizedDelivery { delivered.append($0.id) })
  notifications.post(blocked("KAN-1"))
  await notifications.start(routing: NotificationRouting {}).value

  #expect(requests == 0)
  #expect(delivered == (status == .denied ? [] : ["task-blocked:KAN-1"]))
  notifications.post(blocked("KAN-2"))
  #expect(delivered.last == "task-blocked:KAN-2")
}

@MainActor
@Test(arguments: [UNAuthorizationStatus.authorized, .denied])
func launchHoldsUndecidedNotificationsUntilTheGuideRequestsPermission(
  _ decision: UNAuthorizationStatus
) async {
  var status: UNAuthorizationStatus = .notDetermined
  var delivered: [String] = []
  var requests = 0
  let notifications = SystemNotifications(
    readStatus: { status },
    requestPermission: {
      requests += 1
      status = decision
    },
    delivery: AuthorizedDelivery { delivered.append($0.id) })
  notifications.post(blocked("KAN-1"))
  await notifications.start(routing: NotificationRouting {}).value
  notifications.post(blocked("KAN-2"))
  notifications.withdraw(["task-blocked:KAN-1"])

  #expect(requests == 0)
  #expect(delivered.isEmpty)
  #expect(await notifications.authorization() == .notDetermined)
  #expect(await notifications.requestAuthorization() == (decision == .authorized ? .on : .off))
  #expect(requests == 1)
  #expect(delivered == (decision == .authorized ? ["task-blocked:KAN-2"] : []))
}

@MainActor
@Test(arguments: [true, false])
func undecidedRequestKeepsPendingNotificationsUntilALaterGrant(_ throwsError: Bool) async {
  enum RequestError: Error { case failed }
  var status: UNAuthorizationStatus = .notDetermined
  var delivered: [String] = []
  var requests = 0
  let notifications = SystemNotifications(
    readStatus: { status },
    requestPermission: {
      requests += 1
      if requests == 2 { status = .authorized }
      if requests == 1 && throwsError { throw RequestError.failed }
    },
    delivery: AuthorizedDelivery { delivered.append($0.id) })
  await notifications.start(routing: NotificationRouting {}).value
  notifications.post(blocked("KAN-1"))

  #expect(await notifications.requestAuthorization() == .notDetermined)
  notifications.post(blocked("KAN-2"))
  #expect(delivered.isEmpty)

  #expect(await notifications.requestAuthorization() == .on)
  #expect(delivered == ["task-blocked:KAN-1", "task-blocked:KAN-2"])
}

@MainActor
@Test func launchKeepsHoldingForAnUnknownAuthorizationStatus() async throws {
  let unknown = try #require(UNAuthorizationStatus(rawValue: Int.max))
  var delivered: [String] = []
  let notifications = SystemNotifications(
    readStatus: { unknown }, requestPermission: {},
    delivery: AuthorizedDelivery { delivered.append($0.id) })
  notifications.post(blocked("KAN-1"))
  await notifications.start(routing: NotificationRouting {}).value
  notifications.post(blocked("KAN-2"))

  #expect(await notifications.authorization() == .notDetermined)
  #expect(delivered.isEmpty)
}
