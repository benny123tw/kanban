import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// A committed swipe keeps the views of the page it revealed, so these compare that page with one built afresh.
extension PaletteWindowTests {
  @Test(arguments: [ListPage.done, .needsYou, .catchUp])
  func aSwipeBackToAListWhoseSelectedRowLeftLeavesTheListWhereItWas(_ list: ListPage) async throws {
    func board(leaving left: DetailTarget? = nil) -> BoardSnapshot {
      let rows = (1...40).map { (id: "R-\($0)", order: UInt64(100 - $0)) }.filter { left != .task($0.id) }
      let tasks = rows.map { row in
        switch list {
        case .done: task(row.id, .done, updated: 1, done: row.order)
        case .needsYou: task(row.id, .needsYou, updated: row.order)
        default: task(row.id, .idle, updated: row.order)
        }
      }
      let catchUp = list == .catchUp ? rows.map { catchUpEntry(.task(id: $0.id), .working, changed: $0.order) } : []
      return snapshot(tasks: tasks, catchUp: catchUp)
    }
    let (section, page): (BoardSection, Page) =
      switch list {
      case .done: (.done, .done)
      case .needsYou: (.needsYou, .needsYou)
      case .catchUp: (.catchUp, .catchUp)
      case .working: (.working, .working)
      case .waiting: (.waiting, .waiting)
      }
    let hosted = try await host(showing: .board(reduceMotion: true))
    defer { hosted.close() }
    hosted.board.snapshot = board()
    await hosted.model.refresh()
    hosted.model.section = section
    try await hosted.waitForTheBoardToTakeKeys()
    func offset() -> CGFloat { hosted.model.scroll[list.scrollKey]?.offset.y ?? 0 }

    try await hosted.pressGTwice()
    let selected = try #require(hosted.model.listSelection(on: list))
    for _ in 0..<4 { try await hosted.press(Self.controlD) }
    #expect(
      await eventually(in: hosted.window) { offset() > Theme.Metric.windowMinimum.height },
      "⌃D scrolled only to \(offset())")
    for _ in 0..<10 { await hosted.window.update() }
    let saved = offset()
    try await hosted.press(.returnKey)
    #expect(await eventually(in: hosted.window) { hosted.model.openDetail == selected })
    hosted.board.snapshot = board(leaving: selected)
    await hosted.model.refresh()

    let reader = try #require(Self.first(PageNavigationReader.ReaderView.self, in: hosted.host))
    for step in 1...20 {
      reader.configuration?.update(.progress(CGFloat(step) / 20))
      await hosted.window.update()
    }
    reader.configuration?.update(.finished(committed: .back))
    #expect(await eventually(in: hosted.window) { hosted.model.page == page })
    for _ in 0..<20 { await hosted.window.update() }
    let resolved = hosted.model.listSelection(on: list)
    #expect(resolved != nil && resolved != selected, "the selection moves to a row the list still has")
    #expect(abs(offset() - saved) < 1, "the list scrolled from \(saved) to \(offset())")
  }
}
