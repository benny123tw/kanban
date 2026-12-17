import Foundation
import KanbanBindings
import KanbanUI
import Testing
import UserNotifications

@testable import Kanban

private let now = Date(timeIntervalSince1970: 1_000_000)
private let nowMs: UInt64 = 1_000_000_000

private func reminder(_ taskID: String, dueMs: UInt64, body: String = "Fix the login") -> BoardReminder {
  BoardReminder(id: "reminder:\(taskID)", taskId: taskID, dueMs: dueMs, title: "Reminder: \(taskID)", body: body)
}

/// What macOS keeps for Kanban. Like the system, it drops a request added without permission.
@MainActor
private final class FakeRequests: NotificationRequests {
  var status = UNAuthorizationStatus.authorized
  var waiting: [UNNotificationRequest] = []
  var shown: [UNNotificationRequest] = []
  private(set) var added: [String] = []
  private(set) var confirmed: [String] = []

  func pending() async -> [UNNotificationRequest] { waiting }
  func delivered() async -> [UNNotificationRequest] { shown }

  func add(_ requests: [UNNotificationRequest]) async {
    let ids = requests.map(\.identifier)
    added += ids
    if status == .authorized {
      removePending(ids)
      waiting += requests
    }
    for _ in 0..<20 { await Task.yield() }
    confirmed += ids
  }

  func removePending(_ ids: [String]) { waiting.removeAll { ids.contains($0.identifier) } }
  func removeDelivered(_ ids: [String]) { shown.removeAll { ids.contains($0.identifier) } }

  var scheduled: [BoardReminder] { waiting.compactMap(BoardReminder.init) }
}

private func question(_ taskID: String) -> UNNotificationRequest {
  let content = UNMutableNotificationContent()
  content.title = "\(taskID) is blocked"
  content.userInfo = [SystemNotifications.taskIDKey: taskID]
  return UNNotificationRequest(identifier: "task-blocked:\(taskID)", content: content, trigger: nil)
}

@MainActor
@Test func macOSShowsAReminderAtTheFirstFullSecondFromItsTime() throws {
  let request = reminder("KAN-3", dueMs: nowMs + 60_001).request
  let trigger = try #require(request.trigger as? UNCalendarNotificationTrigger)
  let due = try #require(Calendar(identifier: .gregorian).date(from: trigger.dateComponents))

  #expect(due == now.addingTimeInterval(61))
  #expect(trigger.dateComponents.timeZone == .gmt, "the Mac can change its time zone before then")
  #expect(!trigger.repeats)
  #expect(request.identifier == "reminder:KAN-3")
  #expect(request.content.title == "Reminder: KAN-3")
  #expect(request.content.body == "Fix the login")
  #expect(request.content.userInfo[SystemNotifications.taskIDKey] as? String == "KAN-3")
}

@MainActor
@Test func macOSGetsTheMissingRemindersAndLosesTheOnesThatAreGone() async {
  let requests = FakeRequests()
  let schedule = ReminderSchedule(requests: requests) { now }
  let (first, second) = (reminder("KAN-1", dueMs: nowMs + 1), reminder("KAN-2", dueMs: nowMs + 9_000))
  requests.waiting = [question("KAN-9")]

  schedule.want([first, second])
  await schedule.reconcile(allowed: true)
  #expect(requests.scheduled == [first, second])
  #expect(requests.added == [first.id, second.id])
  #expect(requests.confirmed == requests.added, "the app may quit right after this")

  await schedule.reconcile(allowed: true)
  #expect(requests.added == [first.id, second.id], "what macOS already has is left alone")

  let (later, renamed) = (reminder("KAN-1", dueMs: nowMs + 2), reminder("KAN-2", dueMs: nowMs + 9_000, body: "Other"))
  schedule.want([later, renamed])
  await schedule.reconcile(allowed: true)
  #expect(requests.scheduled == [later, renamed])

  schedule.want([renamed])
  await schedule.reconcile(allowed: true)
  #expect(requests.scheduled == [renamed])
  #expect(requests.waiting.map(\.identifier).contains("task-blocked:KAN-9"), "other notifications are not its own")
}

/// macOS may take a removal after a later request of the same ID, and would then drop the new one.
@MainActor
@Test func aChangedReminderIsReplacedWithoutRemovingTheOldOne() async {
  @MainActor final class LateRemovals: NotificationRequests {
    let requests = FakeRequests()
    var removed: [String] = []
    func pending() async -> [UNNotificationRequest] { await requests.pending() }
    func delivered() async -> [UNNotificationRequest] { [] }
    func add(_ added: [UNNotificationRequest]) async { await requests.add(added) }
    func removePending(_ ids: [String]) { removed += ids }
    func removeDelivered(_ ids: [String]) {}
  }
  let requests = LateRemovals()
  requests.requests.waiting = [reminder("KAN-1", dueMs: nowMs + 1).request]
  let schedule = ReminderSchedule(requests: requests) { now }
  schedule.want([reminder("KAN-1", dueMs: nowMs + 2)])
  await schedule.reconcile(allowed: true)
  #expect(requests.requests.scheduled.map(\.dueMs) == [nowMs + 2])
  #expect(requests.removed.isEmpty)
}

@MainActor
@Test func nothingChangesBeforeTheBoardWasRead() async {
  let requests = FakeRequests()
  requests.waiting = [reminder("KAN-1", dueMs: nowMs + 1).request]
  requests.shown = [reminder("KAN-2", dueMs: nowMs - 1).request]
  let schedule = ReminderSchedule(requests: requests) { now }

  await schedule.reconcile(allowed: true)
  #expect(requests.waiting.count == 1)
  #expect(requests.shown.count == 1)

  schedule.want([])
  await schedule.reconcile(allowed: true)
  #expect(requests.waiting.isEmpty)
  #expect(requests.shown.isEmpty)
}

/// The board says that a snooze ended in the moment macOS shows its reminder.
@MainActor
@Test func aReminderThatIsDueStaysUntilItsTaskIsDoneOrSnoozedAgain() async {
  let requests = FakeRequests()
  let (due, shown) = (reminder("KAN-1", dueMs: nowMs), reminder("KAN-2", dueMs: nowMs - 5_000))
  requests.waiting = [due.request]
  requests.shown = [shown.request, question("KAN-9")]
  let schedule = ReminderSchedule(requests: requests) { now }

  schedule.want([due, shown])
  await schedule.reconcile(allowed: true)
  #expect(requests.scheduled == [due])
  #expect(requests.shown.count == 2)
  #expect(requests.added.isEmpty, "a time that passed is not scheduled again")

  schedule.want([due, reminder("KAN-2", dueMs: nowMs + 1)])
  await schedule.reconcile(allowed: true)
  #expect(requests.shown.map(\.identifier) == ["task-blocked:KAN-9"], "snoozed again")

  requests.shown = [due.request]
  schedule.want([])
  await schedule.reconcile(allowed: true)
  #expect(requests.shown.isEmpty, "done")
}

/// Snoozed again with `kan` while Kanban was not running, and both times have passed.
@MainActor
@Test func aReminderOfAnEarlierSnoozeGoes() async {
  let requests = FakeRequests()
  requests.shown = [reminder("KAN-1", dueMs: nowMs - 9_000).request, question("KAN-9")]
  let schedule = ReminderSchedule(requests: requests) { now }
  schedule.want([reminder("KAN-1", dueMs: nowMs - 5_000)])
  await schedule.reconcile(allowed: true)
  #expect(requests.shown.map(\.identifier) == ["task-blocked:KAN-9"])
}

@MainActor
@Test func remindersWaitForThePermissionAndComeOnceItIsGiven() async {
  let requests = FakeRequests()
  requests.status = .notDetermined
  let notifications = SystemNotifications(
    readStatus: { requests.status }, requestPermission: {}, delivery: AuthorizedDelivery { _ in }, requests: requests)
  let future = reminder("KAN-1", dueMs: UInt64(Date.distantFuture.timeIntervalSince1970 * 1_000))

  #expect(await notifications.schedule([future]) == .notDetermined)
  requests.status = .denied
  #expect(await notifications.schedule([future]) == .off)
  #expect(requests.added.isEmpty)

  requests.status = .authorized
  #expect(await notifications.authorization() == .on)
  #expect(requests.scheduled == [future], "reading the permission in Settings is enough")
}

@MainActor
@Test func theNotifierForQuestionsNeverSeesReminders() async {
  let requests = FakeRequests()
  requests.shown = [question("KAN-1"), reminder("KAN-2", dueMs: nowMs).request]
  let notifications = SystemNotifications(
    readStatus: { .authorized }, requestPermission: {}, delivery: AuthorizedDelivery { _ in }, requests: requests)
  #expect(await notifications.deliveredIDs() == ["task-blocked:KAN-1"])

  notifications.withdraw(["task-blocked:KAN-1"])
  #expect(requests.shown.map(\.identifier) == ["reminder:KAN-2"])
}

@MainActor
@Test func aDevelopmentBuildSchedulesNothing() async {
  #expect(await SystemNotifications.disabled().schedule([reminder("KAN-1", dueMs: .max)]) == .off)
}

/// macOS calls back on a thread of its own, and at launch there is usually nothing to add.
@MainActor
@Test(arguments: [0, 2])
func macOSConfirmsTheRequestsOffTheMainThread(count: Int) async {
  let requests = (0..<count).map { reminder("KAN-\($0)", dueMs: .max).request }
  var handed: [String] = []
  await SystemRequests.add(requests) { request, confirm in
    handed.append(request.identifier)
    DispatchQueue.global().async { confirm(nil) }
  }
  #expect(handed == requests.map(\.identifier))
}
