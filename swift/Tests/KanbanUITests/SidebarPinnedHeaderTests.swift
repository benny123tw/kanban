import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// The Unassigned and Dismissed lists as drawn. Their headers and rows have no AppKit views, and SwiftUI gives a test
/// no accessibility elements for them, so these tests read the pixels: a header is where its picture is, and the open
/// session's row is where its `rowSelected` fill is.
extension PaletteWindowTests {
  /// The header's picture without its bottom line, where the hairline goes.
  private static let headerStrip = Theme.Metric.navRowHeight - 1
  /// With Unassigned collapsed, its header, then the 8 pt between the lists.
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

    /// The list's height follows a collapse over several frames.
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

    /// A mouse wheel's turn down the list, far enough to take a row out of view, which SwiftUI reports as the user's
    /// own scrolling. AppKit can animate the scroll it makes.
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

    /// How many pixels of a strip of this picture differ from those of a strip of `other`, across the list from
    /// `leading` but for the scroller's side. With `offGrid`, a pixel also matches a blend of the other's pixel with the
    /// one above or below it, as drawn when this strip sits a fraction of a pixel off the other's.
    func difference(
      at top: CGFloat, from other: ListPicture, at otherTop: CGFloat, height: CGFloat, leading: CGFloat = 0,
      offGrid: Bool = false
    ) -> Int {
      let width = Int((size.width - 20) * scale)
      let neighbors: [CGFloat] = offGrid ? [-1 / scale, 0, 1 / scale] : [0]
      return (0..<Int(height * scale)).reduce(0) { count, row in
        count
          + (Int(leading * scale)..<width).count { column in
            let x = CGFloat(column) / scale
            let y = CGFloat(row) / scale
            let mine = pixel(x: x, y: top + y)
            let theirs = neighbors.map { other.pixel(x: x, y: otherTop + y + $0) }
            return mine.indices.contains { channel in
              let values = theirs.map { $0[channel] }
              return !(values.min()! - 16...values.max()! + 16).contains(mine[channel])
            }
          }
      }
    }

    /// The top and bottom of the longest run down the rows' blank leading edge that isn't the list's background. Only
    /// the open session's row has a fill there.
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

  private func hostLists(unassigned: Int, dismissed: Int) async throws -> (Hosted, SessionList) {
    let hosted = try await host(showing: .board())
    hosted.window.appearance = NSAppearance(named: .darkAqua)
    hosted.board.snapshot = snapshot(
      tasks: Self.listBoard, unassigned: (1...unassigned).map { session("u-\($0)", last: UInt64($0)) },
      dismissed: (1...dismissed).map { session("d-\($0)", last: UInt64($0)) })
    await hosted.model.refresh()
    let list = try SessionList(hosted)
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

  /// The Dismissed header at rest, below the collapsed Unassigned one, is the picture to look for at the top.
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

  /// A header collapses its list in `Theme.Motion.disclosure`, which the scroll must not fight.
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

  /// The popover's Unassigned header collapses the same list, while the sidebar can be deep in Dismissed.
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

  /// Unassigned stays open above, so the collapsed Dismissed header ends up at the bottom of the list. There the lazy
  /// stack's estimates of the rows above can leave the header a fraction of a pixel off the grid, and its chevron half a
  /// point across, so only the title and count are compared, allowing for the fraction.
  @Test func collapsingDismissedUnderItsPinnedHeaderKeepsTheHeaderInView() async throws {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 120)
    defer { hosted.close() }
    let collapsed = try list.picture()
    hosted.model.unassignedExpanded = true
    hosted.model.dismissedExpanded = true
    await list.settle()
    // Far enough up Dismissed that the collapse alone would leave the view among Unassigned's rows.
    await list.scroll(to: list.bottom - 3_000)

    withAnimation(Theme.Motion.disclosure) { hosted.model.dismissedExpanded = false }

    try await list.waitForTheAnimation()
    var nearest = (top: CGFloat(0), difference: Int.max)
    #expect(
      await eventually(in: hosted.window) {
        guard let picture = try? list.picture() else { return false }
        nearest = stride(from: 0, through: picture.size.height - Self.headerStrip, by: 1).map {
          let difference = picture.difference(
            at: $0, from: collapsed, at: Self.dismissedHeaderAtRest, height: Self.headerStrip, leading: 20,
            offGrid: true)
          return (top: $0, difference: difference)
        }.min { $0.difference < $1.difference } ?? nearest
        return nearest.difference < Self.similar
      },
      """
      no strip of the list matches the Dismissed header, the nearest at \(nearest.top) pt differs by \
      \(nearest.difference), with \(list.scroll.documentVisibleRect.minY) to \(list.scroll.documentVisibleRect.maxY) \
      of \(list.scroll.documentView?.bounds.height ?? 0) pt in view
      """)
  }

  /// A click, the palette, and J, K, and Dismiss on a session's page open a session whose row can be just above the
  /// view or far from it.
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

  /// A long notice below the list leaves it shorter than a row and a header, so the list never finishes going to the
  /// open row.
  private func hostAShortList() async throws -> (Hosted, SessionList) {
    let (hosted, list) = try await hostLists(unassigned: 200, dismissed: 40)
    hosted.model.unassignedExpanded = true
    hosted.model.unassignedNotice = .failed(String(repeating: "The session could not be assigned. ", count: 13))
    await list.settle()
    let height = list.scroll.bounds.height
    try #require(height < 2 * Theme.Metric.navRowHeight, "the list is \(height) pt tall")
    await list.scroll(to: 2_000)
    await hosted.model.open(.session("codex:u-170"))
    try await list.draw()
    return (hosted, list)
  }

  /// Nothing may pull the list back to the open row once the user scrolls, even while it waits for the row.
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
