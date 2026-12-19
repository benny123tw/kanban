import AppKit
import Foundation
import KanbanBindings
import Observation
import Synchronization
import Testing

@testable import KanbanUI

@MainActor
private func openPulled(_ taskID: String) async throws -> (BoardModel, URL) {
  let directory = try LiveFixture.makeDirectory()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() })
  await model.refresh()
  await model.open(taskID)
  try #require(model.detail?.task.id == taskID)
  return (model, directory)
}

private func taskLog(_ directory: URL) throws -> [String] {
  try String(contentsOf: directory.appendingPathComponent("tasks.jsonl"), encoding: .utf8)
    .split(separator: "\n").map(String.init)
}

@MainActor
@Test(.endsHangs)
func aLiveRefreshWhileEditingKeepsTheDraftAndSaveWritesYourEdit() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.startLive()
  try #require(await eventually { model.phase == .ready })
  await model.open("KAN-5")
  try #require(await eventually { model.detail?.task.id == "KAN-5" })

  model.beginEditing(.nextStep)
  let draft = try #require(model.draft)
  #expect(draft.taskID == "KAN-5" && draft.field == .nextStep && draft.text == "write docs")
  model.draft?.text = "Review the docs with Sam"
  try append(
    #"{"ts_ms":\#(wallMs()),"op":"note","task":"KAN-5","text":"Written while editing"}"#,
    to: directory.appendingPathComponent("tasks.jsonl"))
  #expect(await eventually { model.detail?.resume.latestNote?.text == "Written while editing" })
  #expect(model.draft?.text == "Review the docs with Sam")

  await model.saveDraft()
  #expect(model.draft == nil)
  #expect(model.detailActionError == nil)
  #expect(model.detail?.task.nextStep?.text == "Review the docs with Sam")
  #expect(model.detail?.task.nextStep?.source == .edited)
  let written = try #require(try taskLog(directory).last)
  #expect(written.contains(#""op":"next_step""#) && written.contains(#""by":"user""#))
  #expect(!written.contains("session"))
  await model.stopLive()
}

@MainActor
@Test func savingTheTextAlreadyShownWritesNothing() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }
  let before = try taskLog(directory)

  model.beginEditing(.nextStep)
  model.draft?.text = "  write docs "
  await model.saveDraft()

  #expect(model.draft == nil)
  #expect(try taskLog(directory) == before)
  #expect(model.detail?.task.nextStep?.source == .sessionTurn)
}

@MainActor
@Test func anEmptySaveOrClearEditShowsTheDerivedValueAgain() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  model.beginEditing(.intent)
  #expect(model.draft?.text == "Draft docs")
  model.draft?.text = "Ship the docs"
  await model.saveDraft()
  let edited = try #require(model.detail?.task)
  #expect(edited.intent?.source == .edited)
  #expect(DetailProjection(task: edited, now: try #require(edited.intent).tsMs).intentSource == "edited just now")

  await model.clearEdit(.intent)
  #expect(model.detail?.task.intent?.text == "Draft docs")
  #expect(model.detail?.task.intent?.source == .firstPrompt)

  model.beginEditing(.nextStep)
  model.draft?.text = "Other step"
  await model.saveDraft()
  model.beginEditing(.nextStep)
  model.draft?.text = "   "
  await model.saveDraft()
  #expect(model.detail?.task.nextStep?.text == "write docs")
  #expect(model.detail?.task.nextStep?.source == .sessionTurn)
}

@MainActor
@Test func markDoneAndReopenMoveTheCardAndKeepTheDetailOpen() async throws {
  let (model, directory) = try await openPulled("KAN-6")
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.markDone()
  #expect(model.detail?.task.status == .done)
  #expect(model.openTaskID == "KAN-6")
  #expect(model.projection?.cards(in: .done).contains { $0.id == "KAN-6" } == true)
  #expect(DetailProjection(detail: try #require(model.detail)).isDone)

  await model.reopen()
  #expect(model.detail?.task.status == .open)
  #expect(model.projection?.cards(in: .done).contains { $0.id == "KAN-6" } == false)
  let ops = try taskLog(directory).suffix(2)
  #expect(ops.allSatisfy { $0.contains(#""by":"user""#) })
}

@MainActor
@Test func theHandoffIsTheCoresTextForTheTaskAsItIsNow() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  let open = try #require(model.handoff)
  #expect(open.hasPrefix("Continue Kanban task KAN-5: Idle task\n"))
  #expect(open.contains("> write docs"))
  #expect(open.contains("`kan claim KAN-5`") && !open.contains("`kan reopen KAN-5`"))

  await model.markDone()
  #expect(model.handoff?.contains("`kan reopen KAN-5`") == true)
}

@MainActor
@Test func leavingTheTaskDropsTheDraft() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  model.beginEditing(.intent)
  await model.open("KAN-6")
  #expect(model.draft == nil)

  model.beginEditing(.nextStep)
  let draft = try #require(model.draft)
  #expect(draft.taskID == "KAN-6" && draft.field == .nextStep && draft.text.isEmpty)
  model.closeDetail()
  #expect(model.draft == nil)
}

@MainActor
@Test func aFailedSaveKeepsTheDraftAndSaysWhy() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  model.beginEditing(.nextStep)
  model.draft?.text = "Unsaved"
  try FileManager.default.removeItem(at: directory)

  await model.saveDraft()
  #expect(model.draft?.text == "Unsaved")
  #expect(model.detailActionError?.isEmpty == false)
  #expect(!FileManager.default.fileExists(atPath: directory.path))

  model.cancelEditing()
  #expect(model.draft == nil && model.detailActionError == nil)
}

@MainActor
@Test func anUntouchedSaveWritesNothingEvenAfterTheShownValueChanged() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  model.beginEditing(.nextStep)
  try append(
    #"{"ts_ms":\#(wallMs()),"op":"next_step","task":"KAN-5","text":"Set elsewhere","by":"user"}"#,
    to: directory.appendingPathComponent("tasks.jsonl"))
  await model.refresh()
  #expect(model.detail?.task.nextStep?.text == "Set elsewhere")
  let before = try taskLog(directory)

  await model.saveDraft()
  #expect(model.draft == nil)
  #expect(try taskLog(directory) == before)
  #expect(model.detail?.task.nextStep?.text == "Set elsewhere")
}

@MainActor
@Test func oneEditIsOpenAtATimeAndActionsKeepToTheClickedTask() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  model.beginEditing(.nextStep)
  model.draft?.text = "Unsaved"
  model.beginEditing(.intent)
  #expect(model.draft?.field == .nextStep)
  #expect(model.draft?.text == "Unsaved")
  model.cancelEditing()

  let before = try taskLog(directory)
  await model.markDone(on: "KAN-6")
  await model.clearEdit(.intent, on: "KAN-6")
  #expect(try taskLog(directory) == before)
  #expect(model.detail?.task.status != .done)
}

@MainActor
@Test func aSaveQueuedBehindNavigationDoesNotSaveAnotherDraft() async throws {
  let (model, directory) = try await openPulled("KAN-5")
  defer { try? FileManager.default.removeItem(at: directory) }

  model.beginEditing(.nextStep)
  model.draft?.text = "Typed on KAN-5"
  let clicked = model.draft
  await model.open("KAN-6")
  model.beginEditing(.nextStep)
  model.draft?.text = "Typed on KAN-6"
  let before = try taskLog(directory)

  await model.saveDraft(clicked)
  #expect(try taskLog(directory) == before)
  #expect(model.draft?.text == "Typed on KAN-6")
}

/// Part of the serialized `PaletteWindowTests`, because these tests host the board window.
extension PaletteWindowTests {
  /// The board window and the rest of the task page read `draft` only to see whether an edit is open.
  @Test(arguments: [DetailField.nextStep, .intent])
  func typingInAnEditChangesOnlyItsTextAndReturnSavesIt(field: DetailField) async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    try #require(hosted.model.detail?.task.id == "KAN-5")
    hosted.model.beginEditing(field)
    try await hosted.waitForTheEditField()

    // The field selects its text when it takes the keyboard, so the first key replaces it.
    let a = TypedKey(name: "a", characters: "a", keyCode: 0)
    let b = TypedKey(name: "b", characters: "b", keyCode: 11)
    let reader = DraftReader(hosted.model)
    for key in [a, b, .delete] { try await hosted.press(key) }
    #expect(!reader.invalidated, "typing does not invalidate whether an edit is open")
    #expect(hosted.model.draft?.text == "a")

    try await hosted.press(.returnKey)
    try #require(await eventually(in: hosted.window) { hosted.model.draft == nil }, "Return did not save")
    #expect(reader.invalidated, "saving closes the edit, which invalidates whether one is open")
    let task = try #require(hosted.model.detail?.task)
    #expect((field == .intent ? task.intent?.text : task.nextStep?.text) == "a")
  }

  /// Edit › Undo and Redo, and ⌘Z and ⇧⌘Z, send `undo:` and `redo:` up the responder chain from the key window's
  /// first responder. A test's window is never key, so the commands start at the edit's field here.
  @Test(arguments: [DetailField.nextStep, .intent], [["undo:"], ["undo:", "undo:", "redo:"]])
  func returnAfterAnUndoOrRedoSavesWhatTheFieldShows(field: DetailField, commands: [String]) async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    hosted.model.beginEditing(field)
    try await hosted.waitForTheEditField()
    let editor = try #require(hosted.window.firstResponder as? NSTextView)

    // The first key replaces the opening text, and the break makes " c" an undo step of its own.
    let a = TypedKey(name: "a", characters: "a", keyCode: 0)
    let b = TypedKey(name: "b", characters: "b", keyCode: 11)
    let c = TypedKey(name: "c", characters: "c", keyCode: 8)
    for key in [a, b] { try await hosted.press(key) }
    editor.breakUndoCoalescing()
    for key in [.space, c] { try await hosted.press(key) }
    try #require(editor.string == "ab c")

    let reader = DraftReader(hosted.model)
    for (index, command) in commands.enumerated() {
      try #require(editor.tryToPerform(Selector(command), with: nil), "nothing took \(command)")
      await hosted.window.update()
      #expect(hosted.model.draft?.text == editor.string, "after \(commands[...index])")
    }
    #expect(editor.string == "ab")
    #expect(!reader.invalidated, "undo and redo do not invalidate whether an edit is open")

    try await hosted.press(.returnKey)
    try #require(await eventually(in: hosted.window) { hosted.model.draft == nil }, "Return did not save")
    let task = try #require(hosted.model.detail?.task)
    #expect((field == .intent ? task.intent?.text : task.nextStep?.text) == "ab")
  }
}

/// Stands in for a view that reads `draft` only to see whether an edit is open.
private final class DraftReader: Sendable {
  private let changed = Mutex(false)
  var invalidated: Bool { changed.withLock { $0 } }

  @MainActor init(_ model: BoardModel) {
    withObservationTracking { _ = model.draft } onChange: { [self] in changed.withLock { $0 = true } }
  }
}
