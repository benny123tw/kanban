import AppKit
import Foundation
import Testing

@testable import KanbanUI

private let drawn = ["a", "b", "c", "d", "e", "f"]

private func selection(_ row: String) throws -> RowSelection<String> {
  try #require(RowSelection(row, in: drawn))
}

@Test func aCommandClickAddsOrRemovesARowAndAShiftClickSelectsFromTheLastClick() throws {
  let b = try selection("b")
  let bd = try #require(b.toggling("d", in: drawn))
  #expect(bd.rows == ["b", "d"])
  #expect(bd.target == "d")

  let toF = try #require(RowSelection.extending(bd, to: "f", in: drawn))
  #expect(toF.rows == ["b", "d", "e", "f"], "the range starts at the ⌘-clicked row and keeps b")
  #expect(toF.target == "f")
  #expect(toF.ordered(in: drawn) == ["b", "d", "e", "f"])
  let toC = try #require(RowSelection.extending(toF, to: "c", in: drawn))
  #expect(toC.rows == ["b", "c", "d"], "a new range from the same row replaces the last one")
  #expect(toC.target == "c")

  let withoutC = try #require(toC.toggling("c", in: drawn))
  #expect(withoutC.rows == ["b", "d"])
  #expect(withoutC.target == "d", "the cursor moves to the next selected row")
  let withoutD = try #require(withoutC.toggling("d", in: drawn))
  #expect(withoutD.target == "b", "or else to the one above")
  #expect(withoutD.toggling("b", in: drawn) == nil)

  let fromNothing = try #require(RowSelection<String>.extending(nil, to: "e", in: drawn))
  #expect(fromNothing.rows == ["e"])
  #expect(RowSelection.extending(b, to: "x", in: drawn) == b, "a row the list doesn't draw changes nothing")
}

@Test func shiftJAndShiftKMoveTheCursorAndSelectFromTheAnchorWhileJAndKSelectOneRow() throws {
  var current = try selection("c")
  for (move, rows, target) in [
    (CursorMove.down, ["c", "d"], "d"), (.down, ["c", "d", "e"], "e"), (.up, ["c", "d"], "d"), (.up, ["c"], "c"),
    (.up, ["b", "c"], "b"), (.up, ["a", "b", "c"], "a"), (.up, ["a", "b", "c"], "a"),
  ] {
    current = try #require(RowSelection.extending(move, from: current, in: drawn))
    #expect(current.rows == Set(rows), "\(move) to \(target)")
    #expect(current.target == target)
  }
  let moved = try #require(RowSelection.target(.down, from: current, in: drawn))
  #expect(moved.rows == ["b"], "J leaves one row selected")
  #expect(RowSelection<String>.extending(.down, from: nil, in: drawn)?.rows == ["a"])
}

@Test func rowsThatLeaveTheListLeaveTheSelection() throws {
  let bcd = try #require(RowSelection.extending(try selection("b"), to: "d", in: drawn))
  let withoutD = ["a", "b", "c", "e", "f"]
  let resolved = try #require(bcd.resolved(in: withoutD))
  #expect(resolved.rows == ["b", "c"])
  #expect(resolved.target == "c", "the cursor moves to the nearest selected row")
  #expect(RowSelection.extending(resolved, to: "c", in: withoutD)?.rows == ["b", "c"], "b stays the anchor")

  let noneLeft = try #require(bcd.resolved(in: ["a", "e", "f"]))
  #expect(noneLeft.rows == ["f"], "with none left, the row drawn at the cursor's place")
  #expect(bcd.keeping(["a", "e", "f"]) == nil, "a list without a cursor keeps no row the user didn't pick")
  #expect(bcd.keeping(withoutD) == resolved)
  #expect(bcd.resolved(in: []) == nil)
}

@Test func aClickReadsCommandAsAddAndShiftAsRange() {
  #expect(RowClick([]) == .open)
  #expect(RowClick(.command) == .toggle)
  #expect(RowClick(.shift) == .extend)
  #expect(RowClick([.command, .shift]) == .toggle)
  #expect(RowClick([.option, .control]) == .open)
}

/// `LiveFixture`'s board, all of it seen, and `count` sessions without a task whose turns ended since. Catch Up lists
/// them under Finished, newest first, so `sessions` is in the order it draws them. With `note`, KAN-6 has a new note,
/// which Catch Up lists below them under Other changes.
@MainActor
struct ReturnedFixture {
  let directory: URL
  let sessions: [String]

  init(sessions count: Int, note: Bool = true, in directory: URL? = nil) throws {
    self.directory = try directory ?? LiveFixture.makeDirectory()
    let seen = wallMs()
    try Data(#"{"version":1,"baseline_ms":\#(seen),"tasks":{},"sessions":{}}"#.utf8)
      .write(to: self.directory.appendingPathComponent("seen.json"))
    sessions = (1...count).map { "claude:extra-\($0)" }
    for index in (1...count).reversed() {
      let start = seen + 10 * UInt64(count - index + 1)
      for line in [
        #"{"ts_ms":\#(start),"agent":"claude","session_id":"extra-\#(index)","event":"SessionStart","cwd":"/tmp"}"#,
        #"{"ts_ms":\#(start + 1),"agent":"claude","session_id":"extra-\#(index)","event":"UserPromptSubmit","detail":{"prompt":"Job \#(index)"}}"#,
        #"{"ts_ms":\#(start + 2),"agent":"claude","session_id":"extra-\#(index)","event":"Stop","detail":{"last_message":"Done."}}"#,
      ] {
        try append(line, to: self.directory.appendingPathComponent("events.jsonl"))
      }
    }
    if note {
      try append(
        #"{"ts_ms":\#(seen + 5),"op":"note","task":"KAN-6","text":"Looked"}"#,
        to: self.directory.appendingPathComponent("tasks.jsonl"))
    }
  }

  var rows: [DetailTarget] { sessions.map(DetailTarget.session) }
  var seenFile: URL { directory.appendingPathComponent("seen.json") }
}

@MainActor
@Suite(.endsHangs)
struct RowSelectionModelTests {
  private let fixture: ReturnedFixture
  private let model: BoardModel

  init() async throws {
    fixture = try ReturnedFixture(sessions: 7)
    model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    await model.refresh()
    model.setPagePresentationActive(true)
    model.section = .catchUp
    #expect(catchUp == fixture.rows + [.task("KAN-6")])
  }

  private var catchUp: [DetailTarget] { model.projection?.catchUpRows.map(\.id) ?? [] }
  private var unassigned: [String] { model.projection?.unassigned.map(\.id) ?? [] }
  private var selected: Set<DetailTarget> { model.selection(on: .catchUp)?.rows ?? [] }
  private func s(_ index: Int) -> DetailTarget { fixture.rows[index - 1] }

  private func close() async {
    await model.shutdown()
    try? FileManager.default.removeItem(at: fixture.directory)
  }

  @Test func commandAndShiftClicksSelectRowsWithoutOpeningOrMarkingThem() async throws {
    let seen = try Data(contentsOf: fixture.seenFile)
    await model.click(s(1), .toggle)
    await model.click(s(3), .toggle)
    await model.click(s(5), .extend)
    #expect(selected == [s(1), s(3), s(4), s(5)])
    #expect(model.listSelection(on: .catchUp) == s(5))
    #expect(model.page == .catchUp)

    await model.click(s(2), .open)
    #expect(model.page == s(2).page)
    model.closeDetail()
    #expect(await eventually { !catchUp.contains(s(2)) })
    #expect(selected == [s(3)], "the opened row was selected alone, and the row in its place took over")
    #expect(try Data(contentsOf: fixture.seenFile) != seen)
    await close()
  }

  @Test func shiftJAndShiftKExtendFromTheCursorAndJAndKStartOver() async throws {
    model.moveCursor(.down)
    model.extendSelection(.down)
    model.extendSelection(.down)
    #expect(selected == [s(1), s(2), s(3)])
    #expect(model.listSelection(on: .catchUp) == s(3))
    model.extendSelection(.up)
    #expect(selected == [s(1), s(2)])
    model.moveCursor(.down)
    #expect(selected == [s(3)])

    model.section = .waiting
    model.moveCursor(.down)
    let first = model.listSelection(on: .waiting)
    model.extendSelection(.down)
    #expect(model.selection(on: .waiting)?.rows.count == 1, "a list of one-row actions moves its cursor instead")
    #expect(model.listSelection(on: .waiting) != first)
    await close()
  }

  @Test func escClearsSeveralRowsFirstAndBackAndForwardKeepThem() async throws {
    await model.click(s(2), .toggle)
    await model.click(s(4), .extend)
    model.section = .board
    await model.goBack()?.value
    #expect(model.page == .catchUp)
    #expect(selected == [s(2), s(3), s(4)])

    #expect(model.clearPickedRows())
    #expect(selected == [s(4)], "the cursor's row stays selected")
    #expect(!model.clearPickedRows())
    await close()
  }

  @Test func returnWithSeveralRowsSelectedOpensNone() async throws {
    await model.click(s(1), .toggle)
    await model.click(s(2), .toggle)
    await model.openCursor()
    #expect(model.page == .catchUp)
    await model.click(s(1), .toggle)
    await model.openCursor()
    #expect(model.page == s(2).page)
    await close()
  }

  @Test func rowsThatLeaveCatchUpLeaveTheSelection() async throws {
    await model.click(s(1), .toggle)
    await model.click(s(3), .extend)
    let marks = try #require(model.projection?.catchUpRows.first { $0.id == s(2) }).marks
    await model.markSeen(marks)
    #expect(selected == [s(1), s(3)])
    #expect(model.listSelection(on: .catchUp) == s(3))
    await close()
  }

  @Test func deleteDismissesTheSelectedSessionsWithOneUndoAndNothingWithATaskSelected() async throws {
    await model.click(s(1), .toggle)
    await model.click(s(7), .extend)
    model.dismissSelectedSessions()
    #expect(
      await eventually {
        guard case .dismissed(let keys) = model.unassignedNotice else { return false }
        return keys.count == 7
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(model.noticeOnCatchUp)
    #expect(catchUp == [.task("KAN-6")])
    #expect(Set(unassigned).isDisjoint(with: fixture.sessions))
    #expect(selected == [.task("KAN-6")], "the row in the cursor's place")

    let notice = try #require(model.unassignedNotice)
    await model.undo(notice)?.value
    #expect(catchUp == fixture.rows + [.task("KAN-6")])
    #expect(Set(fixture.sessions).isSubset(of: unassigned))

    await model.click(s(7), .toggle)
    #expect(selected == [.task("KAN-6"), s(7)])
    model.dismissSelectedSessions()
    try? await Task.sleep(for: .milliseconds(200))
    await model.refresh()
    #expect(model.unassignedNotice == nil)
    #expect(catchUp == fixture.rows + [.task("KAN-6")])
    await close()
  }

  @Test func aSidebarClickOpensTheSessionAndModifiersSelectRowsOfOneList() async throws {
    model.unassignedExpanded = true
    model.dismissedExpanded = true
    await model.dismiss(sessions: [fixture.sessions[5], fixture.sessions[6]]).value
    let rows = model.sessionRows(.unassigned)
    #expect(rows.count >= 5)

    await model.click(session: rows[0], in: .unassigned, .open)
    #expect(model.page == .session(rows[0]))
    #expect(model.pickedSessions(in: .unassigned).isEmpty, "the open session's own fill shows it")
    await model.click(session: rows[2], in: .unassigned, .toggle)
    await model.click(session: rows[4], in: .unassigned, .extend)
    #expect(model.pickedSessions(in: .unassigned) == [rows[0], rows[2], rows[3], rows[4]])
    #expect(model.page == .session(rows[0]))
    #expect(model.sessionMenuRows(for: rows[3], in: .unassigned) == [rows[0], rows[2], rows[3], rows[4]])
    #expect(model.sessionMenuRows(for: rows[1], in: .unassigned) == [rows[1]], "a row outside it acts alone")

    let dismissed = model.sessionRows(.dismissed)
    await model.click(session: dismissed[0], in: .dismissed, .extend)
    #expect(model.pickedSessions(in: .unassigned).isEmpty, "a range stays within one list")
    #expect(model.pickedSessions(in: .dismissed) == [dismissed[0]])

    #expect(model.clearPickedRows())
    #expect(model.page == .session(rows[0]), "Esc clears the selection before it closes the page")
    await model.click(session: rows[2], in: .unassigned, .toggle)
    model.section = .board
    #expect(model.pickedSessions(in: .unassigned).isEmpty, "a page change ends it")
    await close()
  }

  @Test func returnOpensTheOneSessionACommandClickSelected() async throws {
    model.unassignedExpanded = true
    let rows = model.sessionRows(.unassigned)
    await model.click(session: rows[1], in: .unassigned, .toggle)
    await model.click(session: rows[2], in: .unassigned, .toggle)
    await model.openCursor()
    #expect(model.page == .catchUp, "several rows open none")
    await model.click(session: rows[2], in: .unassigned, .toggle)
    await model.openCursor()
    #expect(model.page == .session(rows[1]))
    await close()
  }
}

extension DetailTarget {
  fileprivate var page: Page {
    switch self {
    case .task(let id): .task(id)
    case .session(let key): .session(key)
    }
  }
}
