import CoreGraphics
import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
private func makeModel() async throws -> (BoardModel, URL) {
  let directory = try LiveFixture.makeDirectory()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() })
  await model.refresh()
  return (model, directory)
}

@MainActor
private func waitingColumn(_ model: BoardModel) throws -> [String] {
  let waiting = try #require(model.projection?.cards(in: .waiting).map(\.id))
  try #require(waiting.count == 3)
  return waiting
}

@MainActor
@Test func jAndKStayInOneVisitSoOneBackReturnsToTheBoard() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try waitingColumn(model)
  model.setPagePresentationActive(true)

  await model.open(waiting[0])
  #expect(model.pageTurn == nil)
  model.goBack(animated: false)
  await model.goForward()?.value
  #expect(model.pageTurn?.arrival == .arriving(.forward))
  await model.openNeighbor(1)
  #expect(model.pageTurn == nil)
  await model.openNeighbor(1)
  await model.openNeighbor(-1)
  #expect(model.page == .task(waiting[1]))
  #expect(model.selectedTaskID == waiting[1])
  #expect(model.backHistory.map(\.page) == [.board])

  await model.goBack()?.value
  #expect(model.page == .board)
  #expect(model.selectedTaskID == waiting[0], "the board keeps the card it opened selected")

  let load = model.goForward()
  #expect(model.page == .task(waiting[1]), "forward returns to the task the visit ended on")
  #expect(model.detail?.task.id == waiting[1], "the detail left behind shows before it loads again")
  await load?.value
  #expect(model.detail?.task.id == waiting[1])
}

@MainActor
@Test func replacingATurnKeepsTheMovingLayersUntilTheCrossFadeCompletes() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.setPagePresentationActive(true)

  await model.open("KAN-5")
  model.goBack(animated: false)
  await model.goForward()?.value
  let forward = try #require(model.pageTurn)
  #expect(forward.arrival.acceptsInput(reduceMotion: false))
  #expect(!forward.arrival.acceptsInput(reduceMotion: true))

  model.stepHistory(.back, fromSwipe: true)
  #expect(model.page == .task("KAN-5"))
  #expect(model.pageTurn?.id == forward.id)
  #expect(model.backHistory.map(\.page) == [.board])
  #expect(model.forwardHistory.isEmpty)

  model.stepHistory(.back, fromSwipe: false)
  let back = try #require(model.pageTurn)
  #expect(model.page == .board)
  #expect(model.forwardHistory.map(\.page) == [.task("KAN-5")])
  #expect(back.arrival == .crossFade)
  #expect(!back.arrival.acceptsInput(reduceMotion: false))
  #expect(back.covered.map(\.id) == [forward.id - 1, forward.id])
  #expect(back.covered.map(\.page) == [.board, .task("KAN-5")])
  #expect(back.covered.map(\.placement) == [.departing(.forward), forward.arrival])
  model.finishPageTurn(forward.id)
  #expect(model.pageTurn?.id == back.id)
  model.finishPageTurn(back.id)
  #expect(model.pageTurn == nil)

  await model.goForward()?.value
  let nextForward = try #require(model.pageTurn)
  model.finishPageTurn(nextForward.id)
  model.goBack()
  let departing = try #require(model.pageTurn)
  #expect(departing.covered.last?.placement == .departing(.back))
  #expect(!departing.arrival.acceptsInput(reduceMotion: false))
  model.setPagePresentationActive(false)
  #expect(model.pageTurn == nil)
  await model.goForward()?.value
  #expect(model.page == .task("KAN-5"))
  #expect(model.pageTurn == nil)
  model.stepHistory(.back, fromSwipe: true)
  #expect(model.page == .board)
  #expect(model.pageTurn == nil)
}

@MainActor
@Test func jAndKKeepTheForwardPages() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try waitingColumn(model)

  await model.open(waiting[0])
  model.section = .needsYou
  await model.goBack()?.value
  #expect(model.page == .task(waiting[0]))

  await model.openNeighbor(1)
  #expect(model.forwardHistory.map(\.page) == [.needsYou])
}

@MainActor
@Test func escapeGoesStraightToTheBoardAndBackReturnsToTheLastTask() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try waitingColumn(model)
  model.setPagePresentationActive(true)

  await model.open(waiting[0])
  await model.openNeighbor(1)
  model.closeDetail()
  #expect(model.page == .board)
  #expect(model.pageTurn == nil)
  #expect(model.selectedTaskID == waiting[1])

  await model.goBack()?.value
  #expect(model.page == .task(waiting[1]))
  #expect(model.detail?.task.id == waiting[1])
  let back = try #require(model.pageTurn)
  #expect(back.arrival == .arriving(.back))
  model.finishPageTurn(back.id)

  model.goForward()
  #expect(model.page == .board)
  #expect(model.pageTurn?.arrival == .arriving(.forward))
}

@MainActor
@Test func aNewPageAfterGoingBackDropsTheForwardPages() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open("KAN-5")
  await model.goBack()?.value
  #expect(model.canGoForward)

  model.section = .needsYou
  #expect(!model.canGoForward)
  await model.goBack()?.value
  #expect(model.page == .board)
}

@MainActor
@Test func backFromATaskOpenedInNeedsYouReturnsToNeedsYou() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .needsYou
  await model.open("KAN-5")
  #expect(model.page == .task("KAN-5"))

  await model.goBack()?.value
  #expect(model.page == .needsYou)
  #expect(model.section == .needsYou)
}

@MainActor
@Test func openingANotificationTaskAddsOneBackHistoryPage() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  model.section = .needsYou

  await model.open("KAN-2")

  #expect(model.detail?.task.id == "KAN-2")
  #expect(model.backHistory.map(\.page) == [.board, .needsYou])
  await model.goBack()?.value
  #expect(model.page == .needsYou)
}

@MainActor
@Test func eachPageGetsBackTheScrollOffsetsItWasLeftWith() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try waitingColumn(model)
  model.scroll[.board] = ScrollSpot(offset: CGPoint(x: 0, y: 120))

  await model.open(waiting[0])
  #expect(model.scroll[.detailMain] == nil)
  model.scroll[.detailMain] = ScrollSpot(offset: CGPoint(x: 0, y: 300))

  model.section = .needsYou
  await model.goBack()?.value
  #expect(model.scroll[.detailMain] == ScrollSpot(offset: CGPoint(x: 0, y: 300)))

  await model.openNeighbor(1)
  #expect(model.scroll[.detailMain] == nil, "J starts the next task at the top")
  #expect(model.scroll[.board] == ScrollSpot(offset: CGPoint(x: 0, y: 120)))

  model.closeDetail()
  #expect(model.scroll[.board] == ScrollSpot(offset: CGPoint(x: 0, y: 120)), "Escape keeps the board where it was")
}

@MainActor
@Test func reopeningTheShownPageAddsNoHistory() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .board
  await model.open("KAN-5")
  await model.open("KAN-5")
  #expect(model.backHistory.map(\.page) == [.board])
}

@MainActor
@Test func historyKeepsOnlyTheNewestPages() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  for _ in 0..<40 {
    model.section = .needsYou
    model.section = .board
  }
  #expect(model.backHistory.count == 50)
}

@MainActor
@Test func backAndForwardRestoreTheStatusLists() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .working
  model.scroll[.working] = ScrollSpot(offset: CGPoint(x: 0, y: 120))
  model.section = .waiting
  model.section = .done
  #expect(model.page == .done)
  #expect(model.backHistory.map(\.page) == [.board, .working, .waiting])

  await model.goBack()?.value
  await model.goBack()?.value
  #expect(model.page == .working)
  #expect(model.section == .working)
  #expect(model.scroll[.working] == ScrollSpot(offset: CGPoint(x: 0, y: 120)))

  await model.goForward()?.value
  #expect(model.page == .waiting)
  #expect(model.forwardHistory.map(\.page) == [.done])
}

@MainActor
@Test func backFromATaskOpenedInAStatusListReturnsToThatList() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .done
  await model.open("KAN-7")
  #expect(model.page == .task("KAN-7"))

  await model.goBack()?.value
  #expect(model.page == .done)
  await model.goForward()?.value
  #expect(model.page == .task("KAN-7"))
}

@MainActor
@Test func backKeepsTheLatestScrollOfPagesItDoesNotReturnTo() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  model.section = .done
  model.scroll[.done] = ScrollSpot(offset: CGPoint(x: 0, y: 300))
  await model.goBack()?.value
  #expect(model.page == .board)
  model.section = .done
  #expect(model.scroll[.done] == ScrollSpot(offset: CGPoint(x: 0, y: 300)))
}

@MainActor
@Test func leavingADetailForAListClosesItSoBoardShowsTheBoard() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open("KAN-5")
  model.section = .waiting
  #expect(model.openTaskID == nil)
  model.section = .board
  #expect(model.page == .board)

  await model.goBack()?.value
  await model.goBack()?.value
  #expect(model.page == .task("KAN-5"), "Back still brings the detail again")
}

@MainActor
@Test func lazyRowsReportTheRowAtTheTopEdgeOnceItIsDrawn() {
  let rows = LazyRowFrames()
  let first = DetailProjection.ActivityRowID(tsMs: 9, sessionKey: nil, ordinal: 0)
  let middle = DetailProjection.ActivityRowID(tsMs: 5, sessionKey: nil, ordinal: 0)
  let below = DetailProjection.ActivityRowID(tsMs: 4, sessionKey: nil, ordinal: 0)
  var reported: [ScrollSpot] = []
  rows.report = { reported.append($0) }
  rows.set(first, minY: 300, maxY: 350)

  rows.scrolled(to: CGPoint(x: 0, y: 100))
  #expect(reported.last == ScrollSpot(offset: CGPoint(x: 0, y: 100)), "Above the rows, only the offset is kept")

  rows.scrolled(to: CGPoint(x: 0, y: 5000))
  #expect(reported.last?.topRow == nil, "The row at the new offset is not drawn yet")
  rows.set(middle, minY: 4980, maxY: 5040)
  #expect(reported.last == ScrollSpot(offset: CGPoint(x: 0, y: 5000), topRow: TopRow(id: middle, depth: 20)))
  #expect(rows.span(of: middle) == 4980..<5040)

  let count = reported.count
  rows.set(below, minY: 5040, maxY: 5100)
  #expect(reported.count == count, "A row below the top edge changes nothing")

  rows.remove(middle)
  #expect(rows.span(of: middle) == nil)
  #expect(reported.last?.topRow == nil, "A removed top row is not kept")
}

@MainActor
@Test func aPageThatWasLeftNoLongerWritesItsOffsets() async throws {
  let (model, directory) = try await makeModel()
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try waitingColumn(model)

  await model.open(waiting[0])
  let left = PageScroll.current(model, page: model.page)
  await model.openNeighbor(1)
  left.record?(.detailMain, ScrollSpot(offset: CGPoint(x: 0, y: 900)))
  #expect(model.scroll[.detailMain] == nil, "J starts the next task at the top even if the last one reports late")

  PageScroll.current(model, page: model.page).record?(.detailMain, ScrollSpot(offset: CGPoint(x: 0, y: 40)))
  #expect(model.scroll[.detailMain] == ScrollSpot(offset: CGPoint(x: 0, y: 40)))
}
