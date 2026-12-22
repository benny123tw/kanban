import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
@Test func assigningASessionMovesItOntoTheCardAndSelectsIt() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()

  let assignable = try #require(model.projection?.assignableTasks.map(\.id))
  #expect(!assignable.contains("KAN-7"))
  #expect(assignable.first == "KAN-1")

  #expect(await model.startAssign(session: "codex:loose", to: "kan-4")?.value == .assigned(taskID: "KAN-4"))
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(model.selectedTaskID == "KAN-4")
  #expect(model.unassignedNotice == nil)
  let snapshot = try Board(dataDir: directory.path).snapshot()
  let task = try #require(snapshot.tasks.first { $0.id == "KAN-4" })
  #expect(task.sessions.contains { $0.key == "codex:loose" && $0.assignment == .claimed })
  let claim = try #require(
    try String(contentsOf: directory.appendingPathComponent("tasks.jsonl"), encoding: .utf8)
      .split(separator: "\n").last)
  #expect(claim.contains(#""op":"claim""#) && claim.contains(#""by":"user""#))
}

@MainActor
@Test func aRefusedAssignmentExplainsItselfInTheUnassignedNotice() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  let log = directory.appendingPathComponent("tasks.jsonl")
  let before = try Data(contentsOf: log)

  let done = await model.startAssign(session: "codex:loose", to: "KAN-7")?.value
  guard case .failed(let message) = done else {
    Issue.record("expected a refusal, got \(done)")
    return
  }
  #expect(message.contains("KAN-7 is done"))
  #expect(model.unassignedNotice == .failed(message))

  #expect(await model.startAssign(session: "codex:loose", to: "KAN-99")?.value == .failed("That session or task no longer exists"))
  #expect(try Data(contentsOf: log) == before)

  #expect(await model.startAssign(session: "codex:loose", to: "KAN-4")?.value == .assigned(taskID: "KAN-4"))
  #expect(await model.startAssign(session: "codex:loose", to: "KAN-5")?.value == .failed("Already assigned to KAN-4"))
  #expect(model.unassignedNotice == .failed("Already assigned to KAN-4"))
}

@MainActor
@Test func assigningFromAnOpenDetailLeavesThePageAlone() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  await model.open("KAN-5")

  #expect(await model.startAssign(session: "codex:loose", to: "KAN-4")?.value == .assigned(taskID: "KAN-4"))
  #expect(model.openTaskID == "KAN-5")
}

@MainActor
@Test(.endsHangs) func onlyTheSessionThisWindowDragsCanBeDropped() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()

  #expect(!model.dropSession("codex:loose", on: "KAN-4"))
  #expect(model.sessionDragPayload("codex:loose") == "codex:loose")
  #expect(model.dropSession("codex:loose", on: "KAN-4"))
  #expect(!model.dropSession("codex:loose", on: "KAN-5"))
  #expect(model.claimingSessions == ["codex:loose"])
  #expect(model.startAssign(session: "codex:loose", to: "KAN-5") == nil)
  #expect(await eventually { model.projection?.unassigned.isEmpty == true && model.claimingSessions.isEmpty })
  let snapshot = try Board(dataDir: directory.path).snapshot()
  #expect(snapshot.tasks.first { $0.id == "KAN-4" }?.sessions.contains { $0.key == "codex:loose" } == true)
}

@MainActor
@Test func aRefusalRefreshesABoardThatFellBehind() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  _ = try Board(dataDir: directory.path).markDone(taskId: "KAN-4")
  #expect(model.projection?.assignableTasks.contains { $0.id == "KAN-4" } == true)

  guard case .failed? = await model.startAssign(session: "codex:loose", to: "KAN-4")?.value else {
    Issue.record("expected a refusal")
    return
  }
  #expect(model.projection?.assignableTasks.contains { $0.id == "KAN-4" } == false)
}
