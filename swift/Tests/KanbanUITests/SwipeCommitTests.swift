import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// A committed swipe keeps the views of the page it revealed, so these compare that page with one built afresh.
extension PaletteWindowTests {
  @Test(arguments: [ListPage.done, .needsYou, .catchUp])
  func aSwipeBackToAListWhoseSelectedRowLeftLeavesTheListWhereItWas(_ list: ListPage) async throws {
    let afresh = try await landing(on: list, swiping: false)
    let swiped = try await landing(on: list, swiping: true)
    #expect(swiped.moved, "the selection moves to a row the list still has")
    #expect(
      abs(swiped.offset - afresh.offset) < 1,
      "a swipe landed at \(swiped.offset), a page built afresh at \(afresh.offset)")
  }

  private func landing(on list: ListPage, swiping: Bool) async throws -> (offset: CGFloat, moved: Bool) {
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
    try await hosted.press(.returnKey)
    #expect(await eventually(in: hosted.window) { hosted.model.openDetail == selected })
    hosted.board.snapshot = board(leaving: selected)
    await hosted.model.refresh()

    if swiping {
      let reader = try #require(Self.first(PageNavigationReader.ReaderView.self, in: hosted.host))
      for step in 1...20 {
        reader.configuration?.update(.progress(CGFloat(step) / 20))
        await hosted.window.update()
      }
      reader.configuration?.update(.finished(committed: .back))
    } else {
      hosted.model.goBack(animated: false)
    }
    #expect(await eventually(in: hosted.window) { hosted.model.page == page })
    for _ in 0..<20 { await hosted.window.update() }
    let resolved = hosted.model.listSelection(on: list)
    return (offset(), resolved != nil && resolved != selected)
  }

  @Test func aPageThatASwipeLandsOnRecordsWhatAPageBuiltAfreshRecords() async throws {
    struct Records: Equatable {
      let boardSwipes: Set<PageDirection>
      let detailAtLanding: ScrollSpot?
      let detail: ScrollSpot?
      let boardSwipesAfterResizing: Set<PageDirection>
    }
    func records(swiping: Bool) async throws -> Records {
      let now: UInt64 = 1_796_378_400_000
      let tasks = (1...6).map { task("KAN-\($0)", .idle, updated: now - UInt64($0) * 1_000) }
      let byID = Dictionary(uniqueKeysWithValues: tasks.map { ($0.id, $0) })
      let kinds: [TimelineEntryKind] = [.sessionWorking, .sessionIdle, .note, .sessionNeedsInput]
      let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      defer { try? FileManager.default.removeItem(at: directory) }
      let board = Snapshots(snapshot(now: now, tasks: tasks))
      let model = BoardModel(
        dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.snapshot },
        readDetail: taskReads { _, taskID in
          let view = try #require(byID[taskID])
          let timeline = (0..<120).map { index in
            TimelineEntry(
              tsMs: now - UInt64(index) * 30_000, kind: kinds[index % kinds.count],
              text: "Entry \(index) of \(taskID), with a prompt or a reply that runs on long enough to wrap onto a"
                + " second line once the window gets narrower than it starts.",
              sessionKey: nil, agent: "claude", by: nil)
          }
          return detail(view, now: now, timeline: timeline)
        })
      await model.refresh()
      let keymap = TemporaryKeymap()
      let window = SwitchingWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1_440, height: 900), styleMask: [.titled, .fullSizeContentView],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let host = NSHostingView(rootView: BoardWindowView(model: model).environment(keymap.keymap))
      host.sizingOptions = []
      window.contentView = host
      for _ in 0..<20 { await window.update() }
      let boardSwipes = model.boardSwipeDirections
      let reader = try #require(Self.first(PageNavigationReader.ReaderView.self, in: host))

      func open(_ taskID: String) async {
        await model.open(taskID)
        #expect(await eventually(in: window) { model.openDetail == .task(taskID) && model.canActOnDetail })
        for _ in 0..<20 { await window.update() }
      }
      func goBack() async {
        if swiping {
          for step in 1...20 {
            reader.configuration?.update(.progress(CGFloat(step) / 20))
            await window.update()
          }
          reader.configuration?.update(.finished(committed: .back))
        } else {
          model.goBack(animated: false)
        }
        for _ in 0..<20 { await window.update() }
      }
      func resize(width: CGFloat) async {
        window.setContentSize(NSSize(width: width, height: 900))
        for _ in 0..<20 { await window.update() }
      }

      await open("KAN-1")
      let main = try #require(scrollViews(in: host).max { $0.frame.width < $1.frame.width })
      main.contentView.scroll(to: NSPoint(x: 0, y: 1_300))
      main.reflectScrolledClipView(main.contentView)
      #expect(await eventually(in: window) { model.scroll[.detailMain]?.topRow != nil })
      await open("KAN-2")
      await goBack()
      #expect(await eventually(in: window) { model.openDetail == .task("KAN-1") && model.canActOnDetail })
      let spotAtLanding = model.scroll[.detailMain]
      await resize(width: 1_000)
      let spot = model.scroll[.detailMain]
      await resize(width: Theme.Metric.windowMinimum.width)
      await goBack()
      #expect(await eventually(in: window) { model.page == .board })
      return Records(
        boardSwipes: boardSwipes, detailAtLanding: spotAtLanding, detail: spot,
        boardSwipesAfterResizing: model.boardSwipeDirections)
    }

    let afresh = try await records(swiping: false)
    #expect(afresh.boardSwipes == [.back, .forward], "the board's columns fit the wide window")
    #expect(afresh.boardSwipesAfterResizing == [.back], "the board's columns are wider than the narrow window")
    #expect(afresh.detail?.topRow != nil)
    let swiped = try await records(swiping: true)
    #expect(swiped == afresh)
  }
}

@MainActor private func scrollViews(in view: NSView) -> [NSScrollView] {
  [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap { scrollViews(in: $0) }
}
