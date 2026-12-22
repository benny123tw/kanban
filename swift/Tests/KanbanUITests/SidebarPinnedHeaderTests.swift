import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// The headers and rows have no AppKit views, and SwiftUI gives a test no accessibility elements for them, so these
/// tests read the pixels.
extension PaletteWindowTests {
  /// The header's picture without its bottom line, where the hairline goes.
  private static let headerStrip = Theme.Metric.navRowHeight - 1
  private static let dismissedHeaderAtRest = Theme.Metric.navRowHeight + 8

  @MainActor private struct SessionList {
    let hosted: Hosted
    let scroll: NSScrollView

    init(_ hosted: Hosted) throws {
      self.hosted = hosted
      func all(_ view: NSView) -> [NSScrollView] {
        [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap(all)
      }
      scroll = try #require(
        all(hosted.host).min { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX })
    }

    var bottom: CGFloat { (scroll.documentView?.bounds.height ?? 0) - scroll.contentView.bounds.height }

    func scroll(to y: CGFloat) async {
      scroll.contentView.scroll(to: NSPoint(x: 0, y: min(max(y, 0), bottom)))
      scroll.reflectScrolledClipView(scroll.contentView)
      await settle()
    }

    func settle() async {
      for _ in 0..<5 { await hosted.window.update() }
    }

    /// Drawing the list lets the lazy stack measure the rows it built, which can move the content.
    func draw() async throws {
      for _ in 0..<20 {
        _ = try picture()
        await hosted.window.update()
      }
    }

    func waitForTheAnimation() async throws {
      try await waitUntilStill { scroll.documentView?.bounds.height ?? 0 }
      try await draw()
    }

    private func waitUntilStill(_ measure: () -> CGFloat) async throws {
      var values: [CGFloat] = []
      try #require(
        await eventually(in: hosted.window) {
          _ = try? picture()
          values.append(measure())
          try? await Task.sleep(for: .milliseconds(20))
          return values.count > 5 && Set(values.suffix(5)).count == 1
        })
    }

    /// SwiftUI reports a wheel's turn as the user's own scrolling. AppKit can animate the scroll it makes.
    func turnTheWheel() async throws {
      let event = try #require(
        CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -30, wheel2: 0, wheel3: 0))
      scroll.scrollWheel(with: try #require(NSEvent(cgEvent: event)))
      try await waitUntilStill { scroll.documentVisibleRect.minY }
    }

    func picture() throws -> ListPicture {
      let frame = scroll.convert(scroll.bounds, to: hosted.host)
      let rep = try #require(hosted.host.bitmapImageRepForCachingDisplay(in: frame))
      hosted.host.cacheDisplay(in: frame, to: rep)
      return ListPicture(rep: rep, size: frame.size)
    }
  }

  private struct ListPicture {
    let rep: NSBitmapImageRep
    let size: CGSize

    private var scale: CGFloat { CGFloat(rep.pixelsWide) / size.width }

    func pixel(x: CGFloat, y: CGFloat) -> [Int] {
      var sample = [Int](repeating: 0, count: rep.samplesPerPixel)
      rep.getPixel(&sample, atX: Int(x * scale), y: Int(y * scale))
      return sample
    }

    func difference(
      at top: CGFloat, from other: ListPicture, at otherTop: CGFloat, height: CGFloat,
      across columns: Range<CGFloat>? = nil
    ) -> Int {
      let columns = columns ?? 0..<size.width - 20
      return (0..<Int(height * scale)).reduce(0) { count, row in
        count
          + (Int(columns.lowerBound * scale)..<Int(columns.upperBound * scale)).count { column in
            let x = CGFloat(column) / scale
            let y = CGFloat(row) / scale
            return zip(pixel(x: x, y: top + y), other.pixel(x: x, y: otherTop + y)).contains { abs($0 - $1) > 16 }
          }
      }
    }

    func openRow() -> ClosedRange<CGFloat>? {
      let x: CGFloat = 20
      let background = pixel(x: x, y: 1)
      var runs: [ClosedRange<Int>] = []
      var start: Int?
      let rows = Int(size.height * scale)
      for row in 0...rows {
        let filled =
          row < rows && zip(pixel(x: x, y: CGFloat(row) / scale), background).contains { abs($0 - $1) > 3 }
        if filled, start == nil { start = row }
        if !filled, let first = start {
          runs.append(first...(row - 1))
          start = nil
        }
      }
      let longest = runs.max { $0.count < $1.count }
      return longest.map { CGFloat($0.lowerBound) / scale...CGFloat($0.upperBound + 1) / scale }
    }
  }

  private func hostLists(
    unassigned: Int, dismissed: Int, ended: Bool = false, scrollers: NSScroller.Style? = nil
  ) async throws -> (Hosted, SessionList) {
    let hosted = try await host(showing: .board())
    hosted.window.appearance = NSAppearance(named: .darkAqua)
    hosted.board.snapshot = snapshot(
      tasks: Self.listBoard,
      unassigned: (1...unassigned).map { session("u-\($0)", last: UInt64($0), ended: ended) },
      dismissed: (1...dismissed).map { session("d-\($0)", last: UInt64($0)) })
    await hosted.model.refresh()
    let list = try SessionList(hosted)
    if let scrollers { list.scroll.scrollerStyle = scrollers }
    await list.settle()
    return (hosted, list)
  }

  private static let similar = 3

  @Test func theUnassignedHeaderStaysAtTheTopWhileItsRowsScroll() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 40)
    defer { hosted.close() }
    hosted.model.unassignedExpanded = true
    hosted.model.dismissedExpanded = true
    await list.settle()
    let atRest = try list.picture()

    for y: CGFloat in [300, 2_000, 5_000] {
      await list.scroll(to: y)
      let difference = try list.picture().difference(at: 0, from: atRest, at: 0, height: Self.headerStrip)
      #expect(difference < Self.similar, "scrolled \(y) pt, the top of the list differs by \(difference)")
    }
  }

  @Test(arguments: [true, false])
  func scrollingIntoDismissedPinsItsHeaderInstead(unassignedExpanded: Bool) async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120)
    defer { hosted.close() }
    hosted.model.dismissedExpanded = true
    await list.settle()
    let atRest = try list.picture()
    hosted.model.unassignedExpanded = unassignedExpanded
    await list.settle()
    let top = list.bottom - 3_000

    for y in [top, top + 1_500, list.bottom] {
      await list.scroll(to: y)
      let picture = try list.picture()
      let difference = picture.difference(
        at: 0, from: atRest, at: Self.dismissedHeaderAtRest, height: Self.headerStrip)
      #expect(difference < Self.similar, "scrolled \(y) pt, the top of the list differs by \(difference)")
    }
  }

  @Test func collapsingUnassignedUnderItsPinnedHeaderLeavesTheHeaderAtTheTop() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120)
    defer { hosted.close() }
    hosted.model.dismissedExpanded = true
    await list.settle()
    let collapsed = try list.picture()
    hosted.model.unassignedExpanded = true
    await list.scroll(to: 2_000)

    withAnimation(Theme.Motion.disclosure) { hosted.model.unassignedExpanded = false }

    #expect(
      await eventually(in: hosted.window) {
        list.scroll.documentVisibleRect.minY == 0
          && (try? list.picture().difference(at: 0, from: collapsed, at: 0, height: Self.headerStrip)) == 0
      }, "the list is at \(list.scroll.documentVisibleRect.minY) instead of its top")
  }

  @Test func collapsingFromThePinnedHeadersMenuLeavesTheHeaderAtTheTop() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120)
    defer { hosted.close() }
    hosted.model.dismissedExpanded = true
    await list.settle()
    let collapsed = try list.picture()
    hosted.model.unassignedExpanded = true
    await list.scroll(to: 2_000)
    let frame = list.scroll.convert(list.scroll.bounds, to: nil)

    let menu = try #require(
      try hosted.host.contextMenu(at: NSPoint(x: frame.minX + 50, y: frame.maxY - Theme.Metric.navRowHeight / 2)))
    try menu.run("Collapse Unassigned")

    #expect(
      await eventually(in: hosted.window) {
        list.scroll.documentVisibleRect.minY == 0
          && (try? list.picture().difference(at: 0, from: collapsed, at: 0, height: Self.headerStrip)) == 0
      }, "the list is at \(list.scroll.documentVisibleRect.minY) instead of its top")
  }

  @Test func theFirstSessionsRowSitsRightBelowItsHeader() async throws {
    let (hosted, list) = try await hostLists(unassigned: 5, dismissed: 1, ended: true)
    defer { hosted.close() }
    hosted.model.unassignedExpanded = true
    await hosted.model.open(.session("codex:u-5"))

    var row: ClosedRange<CGFloat>?
    #expect(
      await eventually(in: hosted.window) {
        row = try? list.picture().openRow()
        return row.map { abs($0.lowerBound - Theme.Metric.navRowHeight - 2) < 1 } ?? false
      }, "the first row starts at \(String(describing: row?.lowerBound))")
  }

  @Test func collapsingUnassignedWhileDismissedIsPinnedLeavesDismissedPinned() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120)
    defer { hosted.close() }
    hosted.model.dismissedExpanded = true
    await list.settle()
    let atRest = try list.picture()
    hosted.model.unassignedExpanded = true
    await list.settle()
    await list.scroll(to: list.bottom - 3_000)

    withAnimation(Theme.Motion.disclosure) { hosted.model.unassignedExpanded = false }

    try await list.waitForTheAnimation()
    let difference = try list.picture().difference(
      at: 0, from: atRest, at: Self.dismissedHeaderAtRest, height: Self.headerStrip)
    #expect(difference < Self.similar, "the top of the list differs from the Dismissed header by \(difference)")
  }

  /// Only the title is compared: a legacy scroller shows only beside a list taller than the view and moves the count
  /// and the menu button, and the chevron can sit half a point off the pixel grid.
  @Test(arguments: [NSScroller.Style.overlay, .legacy])
  func collapsingDismissedUnderItsPinnedHeaderKeepsTheHeaderInView(scrollers: NSScroller.Style) async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120, scrollers: scrollers)
    defer { hosted.close() }
    let collapsed = try list.picture()
    hosted.model.unassignedExpanded = true
    hosted.model.dismissedExpanded = true
    await list.settle()
    // The lazy stack corrects its estimate of the end as it measures rows, so the scroll repeats until Dismissed's
    // header is pinned.
    try #require(
      await eventually(in: hosted.window) {
        await list.scroll(to: list.bottom - 3_000)
        guard let picture = try? list.picture() else { return false }
        return picture.difference(
          at: 0, from: collapsed, at: Self.dismissedHeaderAtRest, height: Self.headerStrip, across: 20..<100)
          < Self.similar
      }, "Dismissed's header is not pinned")

    withAnimation(Theme.Motion.disclosure) { hosted.model.dismissedExpanded = false }

    try await list.waitForTheAnimation()
    var title: CGFloat?
    #expect(
      await eventually(in: hosted.window) {
        guard let picture = try? list.picture() else { return false }
        title = stride(from: 0, through: picture.size.height - Self.headerStrip, by: 1).first {
          picture.difference(
            at: $0, from: collapsed, at: Self.dismissedHeaderAtRest, height: Self.headerStrip, across: 20..<100)
            < Self.similar
        }
        return title.map { abs($0 + Theme.Metric.navRowHeight - picture.size.height) <= 1.5 } ?? false
      }, "the Dismissed header is at \(String(describing: title)) in a list \(list.scroll.bounds.height) pt tall")
  }

  @Test(arguments: [true, false])
  func openingASessionLeavesItsRowBelowThePinnedHeader(inUnassigned: Bool) async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 200)
    defer { hosted.close() }
    let prefix = inUnassigned ? "u" : "d"
    if inUnassigned {
      hosted.model.unassignedExpanded = true
    } else {
      hosted.model.dismissedExpanded = true
    }
    await list.settle()
    await hosted.model.open(.session("codex:\(prefix)-200"))
    var first: ClosedRange<CGFloat>?
    try #require(await eventually(in: hosted.window) {
      first = try? list.picture().openRow()
      return first != nil
    })
    let firstRow = try #require(first)
    let rowHeight = firstRow.upperBound - firstRow.lowerBound
    await list.scroll(to: 4_000)

    for number in [120, 121, 122, 123, 124, 180, 30, 31, 32] {
      await hosted.model.open(.session("codex:\(prefix)-\(number)"))
      #expect(
        await eventually(in: hosted.window) {
          guard let row = try? list.picture().openRow() else { return false }
          return row.lowerBound >= Theme.Metric.navRowHeight && abs(row.upperBound - row.lowerBound - rowHeight) < 1
        }, "\(prefix)-\(number) is at \(String(describing: try? list.picture().openRow())), \(rowHeight) pt tall")
    }

    await list.scroll(to: 6_000)
    try await list.draw()
    #expect(list.scroll.documentVisibleRect.minY == 6_000, "the list went back to the open row")
  }

  /// Every jump starts in a new list, because the lazy stack goes by measured heights once it has built the rows.
  @Test func openingASessionFarAboveTheViewScrollsToItsRow() async throws {
    for number in [170, 150, 120, 100, 80] {
      let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 200)
      defer { hosted.close() }
      hosted.model.dismissedExpanded = true
      await list.settle()
      await list.scroll(to: 6_000)

      await hosted.model.open(.session("codex:d-\(number)"))
      #expect(
        await eventually(in: hosted.window) {
          guard let row = try? list.picture().openRow() else { return false }
          let height = row.upperBound - row.lowerBound
          return row.lowerBound >= Theme.Metric.navRowHeight && height > Theme.Metric.navRowHeight
        }, "d-\(number) is at \(String(describing: try? list.picture().openRow()))")
    }
  }

  /// A list shorter than a row and a header never finishes going to the open row.
  private func hostAShortList() async throws -> (Hosted, SessionList) {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 40)
    hosted.model.unassignedExpanded = true
    hosted.model.unassignedNotice = .failed(String(repeating: "The session could not be assigned. ", count: 7))
    await list.settle()
    let height = list.scroll.bounds.height
    try #require(height < 2 * Theme.Metric.navRowHeight, "the list is \(height) pt tall")
    await list.scroll(to: 2_000)
    await hosted.model.open(.session("codex:u-170"))
    try await list.draw()
    return (hosted, list)
  }

  @Test func scrollingByHandStopsTheListGoingToTheOpenRow() async throws {
    let (hosted, list) = try await hostAShortList()
    defer { hosted.close() }
    let atTheRow = list.scroll.documentVisibleRect.minY

    try await list.turnTheWheel()

    let scrolled = list.scroll.documentVisibleRect.minY
    try await list.draw()
    #expect(scrolled > atTheRow + list.scroll.bounds.height, "the wheel did not take the open row out of view")
    #expect(list.scroll.documentVisibleRect.minY == scrolled, "the list went back to the open row")
  }

  @Test func closingAListStopsTheListGoingToTheOpenRow() async throws {
    let (hosted, list) = try await hostAShortList()
    defer { hosted.close() }
    hosted.model.unassignedExpanded = false
    await list.settle()
    hosted.model.unassignedExpanded = true
    await list.settle()

    await list.scroll(to: 4_000)

    try await list.draw()
    #expect(list.scroll.documentVisibleRect.minY == 4_000, "the list went to the open row")
  }

  @Test func aSessionOpenedWhileItsListIsCollapsedDoesNotPullTheListLater() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 40)
    defer { hosted.close() }
    hosted.model.unassignedExpanded = true
    await list.settle()
    await list.scroll(to: 2_000)
    await hosted.model.open(.session("codex:d-5"))
    hosted.model.dismissedExpanded = true
    await list.settle()

    await list.scroll(to: 2_500)

    try await list.draw()
    #expect(list.scroll.documentVisibleRect.minY == 2_500, "the list went to the open session's row")
  }

  @Test func aHeaderHasAHairlineOnlyWhileRowsAreUnderIt() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 40)
    defer { hosted.close() }
    hosted.model.unassignedExpanded = true
    await list.settle()
    func hairline() throws -> Bool {
      let picture = try list.picture()
      let background = picture.pixel(x: 100, y: 1)
      return zip(picture.pixel(x: 100, y: Theme.Metric.navRowHeight - 0.5), background).contains { abs($0 - $1) > 3 }
    }

    #expect(try !hairline(), "the header at rest has a hairline")
    await list.scroll(to: 1_000)
    #expect(try hairline(), "the pinned header has no hairline")
  }
}
