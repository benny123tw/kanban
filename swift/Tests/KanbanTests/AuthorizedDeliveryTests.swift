import KanbanBindings
import Testing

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
