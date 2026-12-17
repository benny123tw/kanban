import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private let loose = "codex:loose"
private let neighbor = "codex:neighbor"

/// `LiveFixture` with loose and neighbor on one feature branch. Neither has a task.
private func putTwoSessionsOnOneBranch(in directory: URL) throws {
  let now = UInt64(Date().timeIntervalSince1970 * 1_000)
  let events = directory.appendingPathComponent("events.jsonl")
  for id in ["loose", "neighbor"] {
    for line in [
      #"{"ts_ms":\#(now),"agent":"codex","session_id":"\#(id)","event":"Stop"}"#,
      #"{"ts_ms":\#(now),"agent":"codex","session_id":"\#(id)","event":"KanbanGitInfo","for_event":"Stop","repo_id":"/repo/.git","worktree":"/repo","branch":"feature/login"}"#,
    ] { try append(line, to: events) }
  }
}

@MainActor
private func sharedBranchModel() async throws -> (BoardModel, URL) {
  let directory = try LiveFixture.makeDirectory()
  try putTwoSessionsOnOneBranch(in: directory)
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  return (model, directory)
}

enum WayToFile: CaseIterable, Sendable {
  case assign, newTask, drop

  var taskID: String { self == .newTask ? "KAN-8" : "KAN-4" }

  @MainActor
  func start(in model: BoardModel, on surface: FilingSurface) {
    switch self {
    case .assign: model.startAssign(session: loose, to: taskID, on: surface)
    case .newTask: Task { await model.createTask(fromSession: loose, title: "Fix the login loop", on: surface) }
    case .drop:
      _ = model.sessionDragPayload(loose)
      _ = model.dropSession(loose, on: taskID)
    }
  }
}

@MainActor
@Test(.endsHangs, arguments: WayToFile.allCases, [true, false])
func everyWayToFileASessionAsksAboutItsSharedBranchFirst(way: WayToFile, whole: Bool) async throws {
  let (model, directory) = try await sharedBranchModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let log = directory.appendingPathComponent("tasks.jsonl")
  let before = try Data(contentsOf: log)

  way.start(in: model, on: .board)
  #expect(await eventually { model.branchQuestion(on: .board) != nil })
  let question = try #require(model.branchQuestion(on: .board))
  #expect(model.branchQuestion(on: .popover) == nil)
  #expect(question.branch == "feature/login")
  #expect(question.includeLabel == "Include All 2")
  #expect(try Data(contentsOf: log) == before)
  #expect(model.claimingSessions == [loose])
  #expect(model.pagesCovered)

  model.answer(question, with: whole ? question.wholeBranch : .onlyThisSession)
  #expect(await eventually { model.claimingSessions.isEmpty && model.projection?.task(way.taskID) != nil })
  let snapshot = try Board(dataDir: directory.path).snapshot()
  let task = try #require(snapshot.tasks.first { $0.id == way.taskID })
  #expect(task.sessions.contains { $0.key == loose })
  #expect(task.sessions.contains { $0.key == neighbor } == whole)
  #expect(snapshot.unassigned.map(\.key) == (whole ? [] : [neighbor]))
  #expect(!model.pagesCovered)
}

enum WayToCancel: CaseIterable, Sendable {
  case button, closedPopover, closedTitleField
}

@MainActor
@Test(.endsHangs, arguments: WayToCancel.allCases)
func cancellingTheQuestionWritesNothingAndLetsTheSessionBeFiledAgain(way: WayToCancel) async throws {
  let (model, directory) = try await sharedBranchModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let log = directory.appendingPathComponent("tasks.jsonl")
  let before = try Data(contentsOf: log)

  let filing = Task { await model.createTask(fromSession: loose, title: "Fix the login loop", on: .popover) }
  #expect(await eventually { model.branchQuestion(on: .popover) != nil })
  let question = try #require(model.branchQuestion(on: .popover))
  #expect(!model.pagesCovered, "the board's keys stay on while the popover asks")
  switch way {
  case .button: model.answer(question, with: nil)
  case .closedPopover: model.popoverClosed()
  case .closedTitleField: model.cancelFiling(ofSession: loose)
  }

  #expect(await filing.value == .cancelled)
  #expect(model.branchQuestion(on: .popover) == nil)
  #expect(model.claimingSessions.isEmpty)
  #expect(model.unassignedNotice == nil)
  #expect(try Data(contentsOf: log) == before)
  model.answer(question, with: question.wholeBranch)
  #expect(try Data(contentsOf: log) == before)
}

@MainActor
@Test(.endsHangs, .opensHolds, arguments: [WayToCancel.closedPopover, .closedTitleField])
func leavingBeforeTheQuestionComesKeepsItFromOpening(way: WayToCancel) async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  try putTwoSessionsOnOneBranch(in: directory)
  let hold = Hold()
  let model = BoardModel(in: directory, holdingWritesAt: hold)
  await model.refresh()
  let log = directory.appendingPathComponent("tasks.jsonl")
  let before = try Data(contentsOf: log)

  let filing = Task { await model.createTask(fromSession: loose, title: "Fix the login loop", on: .popover) }
  try #require(await eventually { hold.arrivals == 1 })
  if way == .closedPopover { model.popoverClosed() } else { model.cancelFiling(ofSession: loose) }
  hold.open()

  #expect(await filing.value == .cancelled)
  #expect(model.branchQuestion(on: .popover) == nil)
  #expect(model.claimingSessions.isEmpty)
  #expect((model.unassignedNotice != nil) == (way == .closedPopover), "a question nobody saw leaves a notice")
  #expect(try Data(contentsOf: log) == before)

  let again = Task { await model.createTask(fromSession: loose, title: "Fix the login loop", on: .popover) }
  #expect(await eventually { model.branchQuestion(on: .popover) != nil })
  model.popoverClosed()
  #expect(await again.value == .cancelled)
  #expect(model.unassignedNotice == nil)
}

@MainActor
@Test(.endsHangs) func leavingTheTitleFieldDuringAnotherWriteDoesNotCancelTheNextFiling() async throws {
  let (model, directory) = try await sharedBranchModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let dismissing = model.dismiss(sessions: [loose])
  model.cancelFiling(ofSession: loose)
  await dismissing.value

  #expect(model.startAssign(session: loose, to: "KAN-4"))
  #expect(await eventually { model.branchQuestion(on: .board) != nil || model.claimingSessions.isEmpty })
  let question = try #require(model.branchQuestion(on: .board))
  model.answer(question, with: nil)
  #expect(await eventually { model.claimingSessions.isEmpty })
}

@MainActor
@Test(.endsHangs) func returnInThePopoverFilesOnlyThisSession() async throws {
  let (model, directory) = try await sharedBranchModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let filing = Task { await model.assign(session: loose, to: "KAN-4", on: .popover) }
  #expect(await eventually { model.branchQuestion(on: .popover) != nil })
  let question = try #require(model.branchQuestion(on: .popover))
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 376, height: 120), styleMask: [.titled], backing: .buffered, defer: false)
  window.isReleasedWhenClosed = false
  defer { window.close() }
  window.contentView = NSHostingView(rootView: BranchQuestionRow(question: question, model: model))
  await window.update()

  let press = try #require(
    NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
      windowNumber: window.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r",
      isARepeat: false, keyCode: 36))
  #expect(window.performKeyEquivalent(with: press))
  #expect(await filing.value == .assigned(taskID: "KAN-4"))
  #expect(model.projection?.session(neighbor)?.place == .unassigned)
}

@MainActor
@Test(.endsHangs) func aSecondQuestionReplacesThePopoversButNotTheBoards() async throws {
  let (model, directory) = try await sharedBranchModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  let first = Task { await model.assign(session: loose, to: "KAN-4", on: .popover) }
  #expect(await eventually { model.branchQuestion(on: .popover) != nil })
  let second = Task { await model.assign(session: neighbor, to: "KAN-5", on: .board) }
  #expect(await first.value == .cancelled)
  let question = try #require(model.branchQuestion(on: .board))
  #expect(question.sessionKey == neighbor)

  #expect(await model.assign(session: loose, to: "KAN-4", on: .board) == .cancelled)
  #expect(model.branchQuestion(on: .board) == question)
  model.answer(question, with: .onlyThisSession)
  #expect(await second.value == .assigned(taskID: "KAN-5"))
}

/// Part of the serialized `PaletteWindowTests`, which hosts the board window.
extension PaletteWindowTests {
  @Test(arguments: [BranchQuestion.onlyThisLabel, "Include All 2", "Cancel"])
  func theBoardsDialogActsOnTheButtonPressed(label: String) async throws {
    let hosted = try await host(showing: .board(reduceMotion: true), fromLogs: true)
    defer { hosted.close() }
    try putTwoSessionsOnOneBranch(in: hosted.directory)
    await hosted.model.refresh()

    let filing = Task { await hosted.model.assign(session: loose, to: "KAN-4") }
    #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet != nil })
    let sheet = try #require(hosted.window.attachedSheet)
    let content = try #require(sheet.contentView)
    #expect(
      await eventually(in: hosted.window) {
        Self.buttons(in: content).first { $0.keyEquivalent == "\r" }?.title == BranchQuestion.onlyThisLabel
      })
    let buttons = Self.buttons(in: content)
    #expect(Set(buttons.map(\.title)).isSuperset(of: [BranchQuestion.onlyThisLabel, "Include All 2", "Cancel"]))
    try #require(buttons.first { $0.title == label }).performClick(nil)

    let outcome = await filing.value
    #expect(outcome == (label == "Cancel" ? .cancelled : .assigned(taskID: "KAN-4")))
    let joined = hosted.model.projection?.session(neighbor)?.place == .task("KAN-4")
    #expect(joined == (label == "Include All 2"))
    #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet == nil })
  }

  @Test func cancellingTheQuestionKeepsTheTypedTitleAndTheKeyboard() async throws {
    let (model, directory) = try await sharedBranchModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let window = SwitchingWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    var closed = false
    window.contentView = NSHostingView(
      rootView: NewTaskTitleField(
        sessionKey: loose, sessionTitle: "Typed title", model: model, placement: .popover
      ) { closed = true })
    #expect(await eventually(in: window) { (window.firstResponder as? NSTextView)?.string == "Typed title" })

    (window.firstResponder as? NSTextView)?.insertNewline(nil)
    #expect(await eventually(in: window) { model.branchQuestion(on: .popover) != nil })
    model.answer(try #require(model.branchQuestion(on: .popover)), with: nil)
    #expect(
      await eventually(in: window) {
        model.claimingSessions.isEmpty && (window.firstResponder as? NSTextView)?.string == "Typed title"
      })
    #expect(!closed)
  }

  private static func buttons(in view: NSView) -> [NSButton] {
    [view as? NSButton].compactMap(\.self) + view.subviews.flatMap { buttons(in: $0) }
  }
}
