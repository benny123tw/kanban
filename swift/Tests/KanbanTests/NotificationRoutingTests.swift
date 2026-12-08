import Testing

@testable import Kanban

@MainActor
@Test func aColdNotificationTapWaitsForModelRegistration() async {
  var calls: [String] = []
  let routing = NotificationRouting { calls.append("present") }

  await routing.receive(taskID: "KAN-2")
  #expect(calls.isEmpty)

  await routing.register { calls.append("open \($0)") }
  #expect(calls == ["present", "open KAN-2"])

  await routing.register { calls.append("open \($0)") }
  #expect(calls == ["present", "open KAN-2"])
}

@MainActor
@Test func aWarmNotificationTapPresentsBeforeItOpensTheTask() async {
  var calls: [String] = []
  let routing = NotificationRouting { calls.append("present") }

  await routing.register { calls.append("open \($0)") }
  #expect(calls.isEmpty)

  await routing.receive(taskID: "KAN-1")
  #expect(calls == ["present", "open KAN-1"])
}
