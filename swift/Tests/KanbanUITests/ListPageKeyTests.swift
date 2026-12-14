import AppKit
import KanbanBindings
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests open the palette too.
extension PaletteWindowTests {
  /// Two rows on each list page.
  static let listBoard = [
    task("N-1", .needsYou, updated: 9), task("N-2", .blocked, updated: 10),
    task("W-1", .working, updated: 8), task("W-2", .working, updated: 7),
    task("I-1", .idle, updated: 5), task("O-1", .open, updated: 6),
    task("D-1", .done, updated: 1, done: 4), task("D-2", .done, updated: 1, done: 3),
  ]

  struct ListCase: Sendable, CustomTestStringConvertible {
    let section: BoardSection
    let page: Page
    let list: ListPage
    /// Drawn top to bottom: groups first, then the order within each group.
    let rows: [String]

    var testDescription: String { section.title }

    static let all = [
      ListCase(section: .needsYou, page: .needsYou, list: .needsYou, rows: ["N-1", "N-2"]),
      ListCase(section: .working, page: .working, list: .working, rows: ["W-1", "W-2"]),
      ListCase(section: .waiting, page: .waiting, list: .waiting, rows: ["I-1", "O-1"]),
      ListCase(section: .done, page: .done, list: .done, rows: ["D-1", "D-2"]),
    ]
  }

  static let j = TypedKey(name: "j", characters: "j", keyCode: 38)
  static let k = TypedKey(name: "k", characters: "k", keyCode: 40)
  static let g = TypedKey(name: "g", characters: "g", keyCode: 5)
  static let shiftG = TypedKey(name: "G", characters: "G", keyCode: 5, modifiers: .shift)
  static let h = TypedKey(name: "h", characters: "h", keyCode: 4)
  static let l = TypedKey(name: "l", characters: "l", keyCode: 37)
  static let controlD = TypedKey(name: "⌃D", characters: "d", keyCode: 2, modifiers: .control)

  @Test(arguments: ListCase.all)
  func listKeysMoveTheSelectionReturnOpensItAndEscComesBack(on list: ListCase) async throws {
    let hosted = try await host(Self.listBoard, showing: .board())
    defer { hosted.close() }
    hosted.model.section = list.section
    await hosted.settle()
    func selection() -> String? { hosted.model.listSelection(on: list.list) }

    try await hosted.press(Self.j)
    #expect(selection() == list.rows[0], "the first press selects the first row")
    try await hosted.press(.down)
    #expect(selection() == list.rows[1])
    try await hosted.press(Self.j)
    #expect(selection() == list.rows[1], "the last row stops the selection")
    try await hosted.press(Self.k)
    #expect(selection() == list.rows[0])
    try await hosted.press(Self.shiftG)
    #expect(selection() == list.rows[1])
    try await hosted.press(Self.g)
    try await hosted.press(Self.g)
    #expect(selection() == list.rows[0])
    for key in [Self.h, Self.l, TypedKey.left, .right] {
      try await hosted.press(key)
      #expect(selection() == list.rows[0], "\(key.name) moved the selection")
    }
    try await hosted.press(.up)
    #expect(hosted.model.page == list.page)

    try await hosted.press(.returnKey)
    #expect(hosted.model.page == .task(list.rows[0]))
    #expect(hosted.model.section == list.section, "the sidebar keeps the list the detail opened from")
    try await hosted.pressEscape()
    #expect(hosted.model.page == list.page)
    #expect(selection() == list.rows[0])
    #expect(hosted.window.alertSounds == 0)
  }

  @Test(arguments: [ListCase.all[0], ListCase.all[3]])
  func slashAndQuestionMarkOpenTheOverlaysOnAListPage(on list: ListCase) async throws {
    let hosted = try await host(Self.listBoard, showing: .board())
    defer { hosted.close() }
    hosted.model.section = list.section
    await hosted.settle()

    try await hosted.open(.palette)
    #expect(hosted.model.paletteOpen)
    try await hosted.pressEscape()
    #expect(!hosted.model.paletteOpen)
    await hosted.settle()

    try await hosted.open(.shortcuts)
    #expect(hosted.model.shortcutsOpen)
    try await hosted.pressOpenKey(for: .shortcuts)
    #expect(!hosted.model.shortcutsOpen)
    #expect(hosted.model.page == list.page)
    #expect(hosted.window.alertSounds == 0)
  }

  /// A rebinding in Settings applies on the list pages without a relaunch.
  @Test func aReboundKeyMovesTheListSelection() async throws {
    let hosted = try await host(Self.listBoard, showing: .board())
    defer { hosted.close() }
    #expect(hosted.keymap.keymap.bind(KeyChord("n", []), to: .boardCursorDown) == nil)
    hosted.model.section = .working
    await hosted.settle()

    try await hosted.press(TypedKey(name: "n", characters: "n", keyCode: 45))
    try await hosted.press(TypedKey(name: "n", characters: "n", keyCode: 45))
    #expect(hosted.model.listSelection(on: .working) == "W-2")
    try await hosted.press(Self.j)
    #expect(hosted.model.listSelection(on: .working) == "W-2", "j is no longer bound")
    #expect(hosted.window.alertSounds == 0)
  }

  /// Forty done rows run past the smallest window.
  @Test func theSelectedRowScrollsIntoViewAndControlDScrollsWithoutMovingIt() async throws {
    let done = (1...40).map { task("D-\($0)", .done, updated: 1, done: UInt64(100 - $0)) }
    let hosted = try await host(done, showing: .board(reduceMotion: true))
    defer { hosted.close() }
    hosted.model.section = .done
    await hosted.settle()
    func offset() -> CGFloat { hosted.model.scroll[.done]?.offset.y ?? 0 }

    try await hosted.press(Self.shiftG)
    await hosted.settle()
    #expect(hosted.model.listSelection(on: .done) == "D-40")
    let bottom = offset()
    #expect(bottom > Theme.Metric.windowMinimum.height, "G scrolled only to \(bottom)")

    try await hosted.press(Self.g)
    try await hosted.press(Self.g)
    await hosted.settle()
    #expect(hosted.model.listSelection(on: .done) == "D-1")
    let top = offset()
    #expect(top < bottom)
    #expect(top <= 2 * Theme.Metric.listRowHeight, "gg scrolled back only to \(top)")

    try await hosted.press(Self.controlD)
    await hosted.settle(turns: 20)
    #expect(offset() > top + Theme.Metric.windowMinimum.height / 4, "⌃D scrolled to \(offset())")
    #expect(hosted.model.listSelection(on: .done) == "D-1")
    #expect(hosted.window.alertSounds == 0)
  }
}
