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

  #expect(await model.assign(session: "codex:loose", to: "kan-4") == .assigned(taskID: "KAN-4"))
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

  let done = await model.assign(session: "codex:loose", to: "KAN-7")
  guard case .failed(let message) = done else {
    Issue.record("expected a refusal, got \(done)")
    return
  }
  #expect(message.contains("KAN-7 is done"))
  #expect(model.unassignedNotice == message)

  #expect(await model.assign(session: "codex:loose", to: "KAN-99") == .failed("That session or task no longer exists"))
  #expect(try Data(contentsOf: log) == before)

  #expect(await model.assign(session: "codex:loose", to: "KAN-4") == .assigned(taskID: "KAN-4"))
  #expect(await model.assign(session: "codex:loose", to: "KAN-5") == .failed("Already assigned to KAN-4"))
  #expect(model.unassignedNotice == "Already assigned to KAN-4")
}

@MainActor
@Test func assigningFromAnOpenDetailLeavesThePageAlone() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  await model.open("KAN-5")

  #expect(await model.assign(session: "codex:loose", to: "KAN-4") == .assigned(taskID: "KAN-4"))
  #expect(model.openTaskID == "KAN-5")
}
