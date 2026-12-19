import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// The live fixture plus two unassigned sessions that have ended.
private func makeDirectory() throws -> URL {
  let directory = try LiveFixture.makeDirectory()
  try appendEndedSessions(to: directory)
  return directory
}

/// Adds the unassigned sessions `codex:done-1` and `codex:done-2`, which have ended, to the live fixture's logs.
func appendEndedSessions(to directory: URL) throws {
  let now = wallMs()
  let events = ["done-1", "done-2"].flatMap { id in
    ["SessionStart", "SessionEnd"].map { event in
      #"{"ts_ms":\#(now - 60_000),"agent":"codex","session_id":"\#(id)","event":"\#(event)"}"#
    }
  }
  try append(events, to: directory)
}

private func append(_ events: [String], to directory: URL) throws {
  let handle = try FileHandle(forWritingTo: directory.appendingPathComponent("events.jsonl"))
  defer { try? handle.close() }
  try handle.seekToEnd()
  try handle.write(contentsOf: Data(events.map { $0 + "\n" }.joined().utf8))
}

@MainActor
private func readyModel(_ directory: URL) async -> BoardModel {
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  return model
}

@MainActor
private func keys(_ items: [UnassignedItem]?) -> Set<String> {
  Set((items ?? []).map(\.id))
}

@MainActor
@Test func dismissingASessionHidesItAndUndoBringsItBack() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)

  await model.dismiss(sessions: ["codex:loose"]).value
  #expect(keys(model.projection?.unassigned) == ["codex:done-1", "codex:done-2"])
  #expect(keys(model.projection?.dismissed) == ["codex:loose"])
  #expect(model.unassignedNotice == .dismissed(["codex:loose"]))
  #expect(model.claimingSessions.isEmpty)
  let line = try #require(
    try String(contentsOf: directory.appendingPathComponent("tasks.jsonl"), encoding: .utf8)
      .split(separator: "\n").last)
  #expect(line.contains(#""op":"dismiss""#) && line.contains(#""by":"user""#))

  await model.undismiss(sessions: ["codex:loose"]).value
  #expect(keys(model.projection?.unassigned) == ["codex:loose", "codex:done-1", "codex:done-2"])
  #expect(model.projection?.dismissed.isEmpty == true)
  #expect(model.unassignedNotice == nil)
}

@MainActor
@Test func dismissingTheEndedSessionsLeavesOpenOnesAndUndoTakesOnlyWhatWasHidden() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)
  let onScreen = try #require(model.projection?.endedUnassigned)
  #expect(Set(onScreen) == ["codex:done-1", "codex:done-2"])
  // The board on screen is behind: an agent has claimed one of them.
  _ = try Board(dataDir: directory.path).assignSession(sessionKey: "codex:done-2", taskId: "KAN-4", choice: .undecided)

  await model.dismissEnded(sessions: onScreen).value

  #expect(keys(model.projection?.unassigned) == ["codex:loose"])
  #expect(keys(model.projection?.dismissed) == ["codex:done-1"])
  #expect(model.unassignedNotice == .dismissed(["codex:done-1"]))
  let task = try #require(try Board(dataDir: directory.path).snapshot().tasks.first { $0.id == "KAN-4" })
  #expect(task.sessions.contains { $0.key == "codex:done-2" })
}

@MainActor
@Test func dismissingTheEndedSessionsSkipsOneThatResumed() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)
  let onScreen = try #require(model.projection?.endedUnassigned)
  try append([#"{"ts_ms":\#(wallMs()),"agent":"codex","session_id":"done-2","event":"UserPromptSubmit"}"#], to: directory)

  await model.dismissEnded(sessions: onScreen).value

  #expect(keys(model.projection?.unassigned) == ["codex:loose", "codex:done-2"])
  #expect(model.unassignedNotice == .dismissed(["codex:done-1"]))
}

@MainActor
@Test(.endsHangs) func aSessionIsNeverDismissedAndAssignedAtOnce() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)

  #expect(model.startAssign(session: "codex:loose", to: "KAN-4"))
  let dismissal = model.dismiss(sessions: ["codex:loose", "codex:done-1"])
  #expect(!model.startAssign(session: "codex:done-1", to: "KAN-5"))
  await dismissal.value
  #expect(await eventually { model.claimingSessions.isEmpty })

  #expect(keys(model.projection?.unassigned) == ["codex:done-2"])
  #expect(keys(model.projection?.dismissed) == ["codex:done-1"])
  let task = try #require(try Board(dataDir: directory.path).snapshot().tasks.first { $0.id == "KAN-4" })
  #expect(task.sessions.contains { $0.key == "codex:loose" })
}

@MainActor
@Test func aFailedDismissalOrUndoExplainsItselfAndFreesTheRow() async throws {
  let directory = try makeDirectory()
  let model = await readyModel(directory)
  try FileManager.default.removeItem(at: directory)

  for write in [model.dismiss(sessions:), model.dismissEnded(sessions:), model.undismiss(sessions:)] {
    model.unassignedNotice = nil
    await write(["codex:loose"]).value
    guard case .failed(let message) = model.unassignedNotice else {
      Issue.record("expected a failure, got \(String(describing: model.unassignedNotice))")
      return
    }
    #expect(message.hasPrefix("data directory does not exist"))
    #expect(model.claimingSessions.isEmpty)
  }
  #expect(!FileManager.default.fileExists(atPath: directory.path))
}

@Test func eachHeaderMenuItemCountsTheSessionsItActsOn() {
  #expect(SessionListAction(list: .unassigned, sessions: []).title == "No Ended Sessions")
  #expect(SessionListAction(list: .unassigned, sessions: ["a"]).title == "Dismiss 1 Ended Session")
  #expect(SessionListAction(list: .unassigned, sessions: ["a", "b", "c"]).title == "Dismiss 3 Ended Sessions")
  #expect(SessionListAction(list: .dismissed, sessions: ["a"]).title == "Restore 1 Session")
  #expect(SessionListAction(list: .dismissed, sessions: []).title == "Restore All Sessions")
  #expect(SessionListAction(list: .dismissed, sessions: ["a", "b"]).title == "Restore All 2 Sessions")
}

@MainActor
@Test func theUnassignedMenuDismissesTheEndedSessionsOnScreenAndUndoReturnsThem() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)
  let action = model.action(for: .unassigned)
  #expect(action.title == "Dismiss 2 Ended Sessions")

  await model.run(action).value

  #expect(keys(model.projection?.unassigned) == ["codex:loose"])
  #expect(keys(model.projection?.dismissed) == ["codex:done-1", "codex:done-2"])
  let notice = try #require(model.unassignedNotice)
  guard case .dismissed(let hidden) = notice else {
    Issue.record("expected a dismissal, got \(notice)")
    return
  }
  #expect(Set(hidden) == ["codex:done-1", "codex:done-2"])
  #expect(model.action(for: .unassigned).title == "No Ended Sessions")

  await model.undo(notice)?.value

  #expect(keys(model.projection?.unassigned) == ["codex:loose", "codex:done-1", "codex:done-2"])
  #expect(model.projection?.dismissed.isEmpty == true)
  #expect(model.unassignedNotice == nil)
}

@MainActor
@Test func restoreAllReturnsEveryDismissedSessionAndUndoHidesThemAgainButOneATaskTook() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  let all: Set = ["codex:loose", "codex:done-1", "codex:done-2"]
  _ = try board.dismissSessions(sessionKeys: Array(all))
  let model = await readyModel(directory)
  let action = model.action(for: .dismissed)
  #expect(action.title == "Restore All 3 Sessions")

  await model.run(action).value

  #expect(keys(model.projection?.unassigned) == all)
  #expect(model.projection?.dismissed.isEmpty == true)
  let notice = try #require(model.unassignedNotice)
  guard case .restored(let returned) = notice else {
    Issue.record("expected a restore, got \(notice)")
    return
  }
  #expect(Set(returned) == all)
  _ = try board.assignSession(sessionKey: "codex:done-2", taskId: "KAN-4", choice: .undecided)

  await model.undo(notice)?.value

  #expect(keys(model.projection?.dismissed) == ["codex:loose", "codex:done-1"])
  #expect(model.projection?.unassigned.isEmpty == true)
  #expect(model.unassignedNotice == nil)
  let task = try #require(try board.snapshot().tasks.first { $0.id == "KAN-4" })
  #expect(task.sessions.contains { $0.key == "codex:done-2" })
}

@MainActor
@Test func restoreAllSkipsASessionAssignedSinceTheListWasRead() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  _ = try board.dismissSessions(sessionKeys: ["codex:loose", "codex:done-1"])
  let model = await readyModel(directory)
  let onScreen = model.action(for: .dismissed)
  #expect(Set(onScreen.sessions) == ["codex:loose", "codex:done-1"])
  _ = try board.assignSession(sessionKey: "codex:done-1", taskId: "KAN-4", choice: .undecided)

  await model.run(onScreen).value

  #expect(model.unassignedNotice == .restored(["codex:loose"]))
  #expect(model.projection?.dismissed.isEmpty == true)
  let task = try #require(try board.snapshot().tasks.first { $0.id == "KAN-4" })
  #expect(task.sessions.contains { $0.key == "codex:done-1" })
}

/// Restoring adds to Unassigned, so the open page has nothing to move on from.
@MainActor
@Test func restoreAllAndItsUndoLeaveTheOpenSessionsPage() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  _ = try Board(dataDir: directory.path).dismissSessions(sessionKeys: ["codex:loose", "codex:done-1"])
  let model = await readyModel(directory)
  await model.open(.session("codex:done-1"))

  await model.run(model.action(for: .dismissed)).value
  #expect(model.openDetail == .session("codex:done-1"))
  await model.undo(try #require(model.unassignedNotice))?.value

  #expect(keys(model.projection?.dismissed) == ["codex:loose", "codex:done-1"])
  #expect(model.openDetail == .session("codex:done-1"))
}

/// An `undismiss` of sessions that aren't dismissed writes nothing, but holds them while it runs.
@MainActor
@Test func aHeaderMenuItemCountsOnlyTheSessionsNoOtherWriteHolds() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)

  let holding = model.undismiss(sessions: ["codex:done-1"])
  let action = model.action(for: .unassigned)
  #expect(action.title == "Dismiss 1 Ended Session")
  await holding.value
  #expect(model.action(for: .unassigned).title == "Dismiss 2 Ended Sessions")
  await model.run(action).value

  #expect(model.unassignedNotice == .dismissed(["codex:done-2"]))
  #expect(keys(model.projection?.unassigned) == ["codex:loose", "codex:done-1"])
}

@MainActor
@Test func thePaletteDismissesTheEndedSessionsNoOtherWriteHolds() async throws {
  let directory = try makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = await readyModel(directory)
  func entry() -> PaletteEntry? { model.paletteEntries.first { $0.title == "Dismiss Ended Sessions" } }
  #expect(entry() != nil)

  let holdingBoth = model.undismiss(sessions: ["codex:done-1", "codex:done-2"])
  #expect(entry() == nil, "the palette offers sessions that another write holds")
  await holdingBoth.value
  let holdingOne = model.undismiss(sessions: ["codex:done-1"])
  let offered = try #require(entry())
  await holdingOne.value

  model.paletteOpen = true
  await model.perform(offered.action)

  #expect(!model.paletteOpen)
  #expect(model.unassignedNotice == .dismissed(["codex:done-2"]))
  #expect(keys(model.projection?.unassigned) == ["codex:loose", "codex:done-1"])
  await model.perform(try #require(entry()).action)
  #expect(keys(model.projection?.dismissed) == ["codex:done-1", "codex:done-2"])
  #expect(entry() == nil, "the palette offers to dismiss with no ended session left")
}
