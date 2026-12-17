import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
final class FakeNotificationSink: NotificationSink {
  private let delivered: Set<String>
  private(set) var posts: [BoardNotification] = []
  private(set) var withdrawals: [Set<String>] = []
  private(set) var schedules: [[BoardReminder]] = []
  var authorization = NotificationAuthorization.on

  init(delivered: Set<String> = []) {
    self.delivered = delivered
  }

  func deliveredIDs() async -> Set<String> { delivered }
  func post(_ notification: BoardNotification) { posts.append(notification) }
  func withdraw(_ ids: Set<String>) { withdrawals.append(ids) }
  func schedule(_ reminders: [BoardReminder]) async -> NotificationAuthorization {
    schedules.append(reminders)
    return authorization
  }
}

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct NotificationTests {
  @Test func startupShowsAttentionAndWithdrawsOnlyStaleDeliveredIDs() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let retained = "task-blocked:KAN-2"
    let stale = "task-blocked:KAN-404"
    let sink = FakeNotificationSink(delivered: [retained, stale])
    let model = BoardModel(dataDirectory: directory.path, loadNow: false, notificationSink: sink)
    await model.startLive()

    try #require(await eventually { sink.withdrawals == [[stale]] })
    #expect(model.projection?.counts.attention == 2)
    #expect(model.projection?.needsInput.map(\.id) == ["KAN-1"])
    #expect(model.projection?.blockedAttention.map(\.id) == ["KAN-2"])
    #expect(sink.posts.isEmpty)

    let tasks = directory.appendingPathComponent("tasks.jsonl")
    try append(blockLine("KAN-6"), to: tasks)
    try #require(await eventually { sink.posts.contains { $0.id == "task-blocked:KAN-6" } })
    #expect(sink.posts.map(\.id) == ["task-blocked:KAN-6"])
    #expect(sink.withdrawals == [[stale]])

    await model.stopLive()
    try append(#"{"ts_ms":\#(wallMs()),"op":"unblock","task":"KAN-2"}"#, to: tasks)
    await model.refresh()
    #expect(sink.withdrawals == [[stale], [retained]])
    #expect(sink.posts.map(\.id) == ["task-blocked:KAN-6"])
  }

  @Test func liveAttentionPostsOncePerConditionAndCanReturnAfterClearing() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tasks = directory.appendingPathComponent("tasks.jsonl")
    let events = directory.appendingPathComponent("events.jsonl")
    let sink = FakeNotificationSink()
    let model = BoardModel(dataDirectory: directory.path, loadNow: false, notificationSink: sink)
    await model.startLive()
    try #require(await eventually { model.phase == .ready })

    let blockedID = "task-blocked:KAN-6"
    let waitingID = "needs-input:codex:busy"
    try append(blockLine("KAN-6"), to: tasks)
    try #require(await eventually { sink.posts.contains { $0.id == blockedID } })
    #expect(sink.posts.map(\.id) == [blockedID])
    #expect(sink.posts.first?.taskId == "KAN-6")
    #expect(sink.posts.first?.title == "KAN-6 is blocked")
    #expect(sink.posts.first?.body == "Need a label")

    try append(blockLine("KAN-6", reason: "Still waiting for a label"), to: tasks)
    try #require(await eventually {
      model.projection?.blockedAttention.first { $0.id == "KAN-6" }?.text == "Still waiting for a label"
    })
    try append(permissionRequest("loose"), to: events)
    try #require(await eventually { model.projection?.unassigned.first { $0.id == "codex:loose" }?.state == "needs input" })
    try append(permissionRequest("busy"), to: events)
    try #require(await eventually { sink.posts.contains { $0.id == waitingID } })
    #expect(sink.posts.map(\.id) == [blockedID, waitingID])
    #expect(sink.posts.last?.taskId == "KAN-3")
    #expect(sink.posts.last?.sessionKey == "codex:busy")

    try append(permissionRequest("busy"), to: events)
    await model.refresh()
    try append(#"{"ts_ms":\#(wallMs()),"op":"unblock","task":"KAN-6"}"#, to: tasks)
    try #require(await eventually { sink.withdrawals.contains([blockedID]) })
    try append(#"{"ts_ms":\#(wallMs()),"op":"done","task":"KAN-3"}"#, to: tasks)
    try #require(await eventually { sink.withdrawals.contains([waitingID]) })
    #expect(sink.withdrawals == [[blockedID], [waitingID]])

    try append(blockLine("KAN-6"), to: tasks)
    try #require(await eventually { sink.posts.filter { $0.id == blockedID }.count == 2 })
    #expect(sink.posts.map(\.id) == [blockedID, waitingID, blockedID])
    await model.stopLive()
  }

  private func permissionRequest(_ sessionID: String) -> String {
    #"{"ts_ms":\#(wallMs()),"agent":"codex","session_id":"\#(sessionID)","event":"PermissionRequest","detail":{"tool_description":"Run tests"}}"#
  }
}
