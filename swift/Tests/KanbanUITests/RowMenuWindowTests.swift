import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests host the board window.
extension PaletteWindowTests {
  /// Under Finished, the sessions s-1 to s-3, each with one line. Under Other changes, the tasks KAN-1 and KAN-2.
  private static let catchUpSnapshot = snapshot(
    tasks: [task("KAN-1", .open), task("KAN-2", .open)],
    unassigned: [session("s-1"), session("s-2"), session("s-3")],
    catchUp: [
      catchUpEntry(.session(key: "codex:s-1"), .finished, changed: 30, [catchUpChange(.turnEnded)]),
      catchUpEntry(.session(key: "codex:s-2"), .finished, changed: 20, [catchUpChange(.turnEnded)]),
      catchUpEntry(.session(key: "codex:s-3"), .finished, changed: 10, [catchUpChange(.turnEnded)]),
      catchUpEntry(.task(id: "KAN-1"), .other, changed: 30, [catchUpChange(.noted, "One")]),
      catchUpEntry(.task(id: "KAN-2"), .other, changed: 20, [catchUpChange(.noted, "Two")]),
    ])

  private static let sidebarSnapshot = snapshot(
    tasks: [task("KAN-1", .open)],
    unassigned: [session("u-1", last: 3), session("u-2", last: 2), session("u-3", last: 1)],
    dismissed: [session("d-1", ended: true), session("d-2", ended: true)])

  /// The runs of a column, top to bottom, where a right-click opens a menu whose items pass `matches`. Context
  /// menus are the one thing these rows draw that a test can find without reading pixels.
  private static func menuBands(
    in hosted: Hosted, x: CGFloat, from top: CGFloat? = nil, to bottom: CGFloat = 0,
    where matches: ([ShownMenuItem]) -> Bool
  ) throws -> [ClosedRange<CGFloat>] {
    var bands: [ClosedRange<CGFloat>] = []
    var run: (top: CGFloat, bottom: CGFloat)?
    var y = top ?? hosted.host.bounds.height - 1
    while y > bottom {
      if let shown = try hosted.host.contextMenu(at: NSPoint(x: x, y: y))?.shown, matches(shown) {
        run = (run?.top ?? y, y)
      } else if let ended = run {
        bands.append(ended.bottom...ended.top)
        run = nil
      }
      y -= 1
    }
    if let run { bands.append(run.bottom...run.top) }
    return bands
  }

  /// The middles of `count` rows of one height that fill `band`, top to bottom.
  private static func rows(_ count: Int, in band: ClosedRange<CGFloat>, x: CGFloat) -> [NSPoint] {
    let height = (band.upperBound - band.lowerBound + 1) / CGFloat(count)
    return (0..<count).map { NSPoint(x: x, y: band.upperBound + 0.5 - height * (CGFloat($0) + 0.5)) }
  }

  /// Every row of `counts.count` lists of rows of one height, whether or not the lists put space between rows. A row is
  /// where a menu starts with `title`.
  private static func rows(
    _ counts: [Int], in hosted: Hosted, x: CGFloat, from top: CGFloat? = nil, to bottom: CGFloat = 0,
    starting title: String = "Open"
  ) throws -> [[NSPoint]] {
    let bands = try menuBands(in: hosted, x: x, from: top, to: bottom) { $0.first?.title == title }
    if bands.count == counts.count {
      return zip(counts, bands).map { rows($0, in: $1, x: x) }
    }
    try #require(bands.count == counts.reduce(0, +), "\(bands) for rows \(counts)")
    var rest = bands[...]
    return counts.map { count in
      defer { rest = rest.dropFirst(count) }
      return rest.prefix(count).map { NSPoint(x: x, y: ($0.lowerBound + $0.upperBound) / 2) }
    }
  }

  private static var catchUpColumn: CGFloat { Theme.Metric.sidebarWidth + 200 }

  private func menu(at point: NSPoint, in hosted: Hosted) throws -> NSMenu {
    try #require(try hosted.host.contextMenu(at: point), "no menu at \(point)")
  }

  private static let oneSession: [ShownMenuItem] = [
    .init(title: "Open"), .init(title: "Mark as Seen"), .separator, .init(title: "Assign to Task"), .separator,
    .init(title: "Dismiss Session"),
  ]

  @Test func catchUpsRowMenusOfferWhatEveryRowTheyActOnAllows() async throws {
    let hosted = try await host(showing: .board())
    defer { hosted.close() }
    let model = hosted.model
    hosted.board.snapshot = Self.catchUpSnapshot
    await model.refresh()
    model.section = .catchUp
    await hosted.window.update()
    let found = try Self.rows([3, 2], in: hosted, x: Self.catchUpColumn)
    let (s1, s2, kan1) = (found[0][0], found[0][1], found[1][0])

    let session = try menu(at: s1, in: hosted)
    #expect(session.shown == Self.oneSession)
    #expect(
      session.items.first { $0.title == "Assign to Task" }?.submenu?.items.map(\.title)
        == model.projection?.assignableTasks.map { "\($0.id)  \($0.title)" })
    #expect(try menu(at: kan1, in: hosted).shown == [.init(title: "Open"), .init(title: "Mark as Seen")])

    await model.click(.session("codex:s-1"), .toggle)
    await model.click(.session("codex:s-3"), .extend)
    await hosted.window.update()
    #expect(
      try menu(at: s2, in: hosted).shown == [
        .init(title: "Mark 3 as Seen"), .separator, .init(title: "Dismiss 3 Sessions"),
      ])

    await model.click(.session("codex:s-1"), .toggle)
    await model.click(.session("codex:s-2"), .toggle)
    await model.click(.task("KAN-1"), .extend)
    await hosted.window.update()
    let selected = try #require(model.selection(on: .catchUp)).rows
    #expect(selected == [.session("codex:s-3"), .task("KAN-1")])
    #expect(try menu(at: kan1, in: hosted).shown == [.init(title: "Mark 2 as Seen")], "a task can't be dismissed")

    #expect(try menu(at: s1, in: hosted).shown == Self.oneSession, "a row outside the selection acts alone")
    #expect(model.selection(on: .catchUp)?.rows == selected, "the menu left the selection alone")
  }

  /// Waits for the sidebar's lists to stop moving. A collapse from the model animates, and rows probed meanwhile are
  /// found where they were partway through it.
  private func waitForTheSessionListsToSettle(in hosted: Hosted) async throws {
    let scroll = try Self.sessionListsScroll(in: hosted)
    var heights: [CGFloat] = []
    try #require(
      await eventually(in: hosted.window) {
        heights.append(scroll.documentView?.bounds.height ?? 0)
        try? await Task.sleep(for: .milliseconds(20))
        return heights.count > 5 && Set(heights.suffix(5)).count == 1
      }, "the lists still move: \(heights.suffix(5))")
  }

  /// CI shows legacy scroll bars, which take width from the rows, so the test runs with both styles.
  @Test(arguments: [NSScroller.Style.overlay, .legacy])
  func theSidebarsSessionRowMenusActOnTheSelectionOfTheirList(scrollers: NSScroller.Style) async throws {
    let hosted = try await host(showing: .board())
    defer { hosted.close() }
    let model = hosted.model
    hosted.board.snapshot = Self.sidebarSnapshot
    await model.refresh()
    try Self.sessionListsScroll(in: hosted).scrollerStyle = scrollers
    model.unassignedExpanded = true
    await hosted.window.update()
    let lists = try Self.sessionLists(in: hosted)
    let x = lists.minX + 50
    let unassigned = try Self.rows([3], in: hosted, x: x, from: lists.maxY - 1, to: lists.minY)[0]

    #expect(
      try menu(at: unassigned[0], in: hosted).shown == [
        .init(title: "Open"), .init(title: "Assign to Task"), .separator, .init(title: "Dismiss Session"),
      ])
    await model.click(session: "codex:u-1", in: .unassigned, .toggle)
    await model.click(session: "codex:u-3", in: .unassigned, .toggle)
    await hosted.window.update()
    #expect(try menu(at: unassigned[2], in: hosted).shown == [.init(title: "Dismiss 2 Sessions")])
    #expect(
      try menu(at: unassigned[1], in: hosted).shown.first == .init(title: "Open"), "a row outside it acts alone")

    model.toggle(.unassigned)
    #expect(model.pickedSessions(in: .unassigned).isEmpty, "a list that collapses ends its selection")
    model.dismissedExpanded = true
    try await waitForTheSessionListsToSettle(in: hosted)
    let dismissed = try Self.rows([2], in: hosted, x: x, from: lists.maxY - 1, to: lists.minY)[0]
    #expect(try menu(at: dismissed[0], in: hosted).shown == [.init(title: "Open"), .init(title: "Restore Session")])
    await model.click(session: "codex:d-1", in: .dismissed, .toggle)
    await model.click(session: "codex:d-2", in: .dismissed, .extend)
    await hosted.window.update()
    #expect(
      try Self.rows([2], in: hosted, x: x, from: lists.maxY - 1, to: lists.minY, starting: "Restore 2 Sessions")[0]
        == dismissed, "selecting rows leaves the list where it was")
    #expect(try menu(at: dismissed[0], in: hosted).shown == [.init(title: "Restore 2 Sessions")])
  }

  private func hostReturned(sessions: Int = 7) async throws -> (Hosted, ReturnedFixture) {
    let hosted = try await host(showing: .board(), fromLogs: true)
    let fixture = try ReturnedFixture(sessions: sessions, in: hosted.directory)
    await hosted.model.refresh()
    hosted.model.section = .catchUp
    await hosted.window.update()
    #expect(hosted.model.projection?.catchUpRows.map(\.id) == fixture.rows + [.task("KAN-6")])
    return (hosted, fixture)
  }

  /// The first row of Catch Up whose menu starts with `title`.
  private func catchUpRow(starting title: String, in hosted: Hosted) throws -> NSPoint {
    let band = try #require(
      try Self.menuBands(in: hosted, x: Self.catchUpColumn) { $0.first?.title == title }.first,
      "no row's menu starts with “\(title)”")
    return NSPoint(x: Self.catchUpColumn, y: band.upperBound - 4)
  }

  @Test func sevenSessionsSelectedAndDismissedInOneActionAndOneUndoRestoresThemAll() async throws {
    let (hosted, fixture) = try await hostReturned()
    defer { hosted.close() }
    let model = hosted.model
    func catchUp() -> [DetailTarget] { model.projection?.catchUpRows.map(\.id) ?? [] }
    func unassigned() -> Set<String> { Set(model.projection?.unassigned.map(\.id) ?? []) }

    let found = try Self.rows([7, 1], in: hosted, x: Self.catchUpColumn)[0]
    await model.click(fixture.rows[0], .toggle)
    await model.click(fixture.rows[6], .extend)
    await hosted.window.update()
    let seven = try menu(at: try catchUpRow(starting: "Mark 7 as Seen", in: hosted), in: hosted)
    #expect(seven.shown == [.init(title: "Mark 7 as Seen"), .separator, .init(title: "Dismiss 7 Sessions")])
    try seven.run("Dismiss 7 Sessions")
    #expect(
      await eventually(in: hosted.window) {
        guard case .dismissed(let keys) = model.unassignedNotice else { return false }
        return Set(keys) == Set(fixture.sessions)
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(model.noticeOnCatchUp, "Catch Up shows the notice of what it did")
    #expect(catchUp() == [.task("KAN-6")])
    #expect(unassigned().isDisjoint(with: fixture.sessions))
    let dismissed = Set(model.projection?.dismissed.map(\.id) ?? [])
    #expect(dismissed.isSuperset(of: fixture.sessions))

    let notice = try #require(model.unassignedNotice)
    await model.undo(notice)?.value
    #expect(catchUp() == fixture.rows + [.task("KAN-6")])
    #expect(unassigned().isSuperset(of: fixture.sessions))

    await model.click(fixture.rows[1], .toggle)
    await hosted.window.update()
    let mixed = try menu(at: try catchUpRow(starting: "Mark 2 as Seen", in: hosted), in: hosted)
    #expect(mixed.shown == [.init(title: "Mark 2 as Seen")])

    let unselected = try menu(at: found[6], in: hosted)
    #expect(unselected.shown.first == .init(title: "Open"))
    try unselected.run("Mark as Seen")
    #expect(
      await eventually(in: hosted.window) { !catchUp().contains(fixture.rows[6]) }, "Catch Up reads \(catchUp())")
    #expect(model.selection(on: .catchUp)?.rows == [.task("KAN-6"), fixture.rows[1]], "the row acted alone")

    try mixed.run("Mark 2 as Seen")
    #expect(
      await eventually(in: hosted.window) { catchUp() == [fixture.rows[0]] + fixture.rows[2..<6] },
      "Catch Up reads \(catchUp())")
  }

  @Test(arguments: [NSScroller.Style.overlay, .legacy])
  func restoringSeveralFromTheDismissedListHasOneUndo(scrollers: NSScroller.Style) async throws {
    let (hosted, fixture) = try await hostReturned()
    defer { hosted.close() }
    let model = hosted.model
    try Self.sessionListsScroll(in: hosted).scrollerStyle = scrollers
    let restoring = Array(fixture.sessions[4...])
    await model.dismiss(sessions: restoring).value
    model.dismissedExpanded = true
    for key in restoring { await model.click(session: key, in: .dismissed, .toggle) }
    try await waitForTheSessionListsToSettle(in: hosted)
    let lists = try Self.sessionLists(in: hosted)
    let band = try #require(
      try Self.menuBands(in: hosted, x: lists.minX + 50, from: lists.maxY - 1, to: lists.minY) {
        $0.first?.title == "Restore 3 Sessions"
      }.first)
    try menu(at: NSPoint(x: lists.minX + 50, y: band.upperBound - 2), in: hosted).run("Restore 3 Sessions")
    #expect(
      await eventually(in: hosted.window) {
        guard case .restored(let keys) = model.unassignedNotice else { return false }
        return Set(keys) == Set(restoring)
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(!model.noticeOnCatchUp, "the sidebar shows the notice of what it did")
    #expect(model.projection?.dismissed.contains { restoring.contains($0.id) } == false)

    let notice = try #require(model.unassignedNotice)
    await model.undo(notice)?.value
    let dismissed = Set(model.projection?.dismissed.map(\.id) ?? [])
    #expect(dismissed.isSuperset(of: restoring))
  }

  @Test func shiftJExtendsReturnAndEscLeaveSeveralRowsAndDeleteDismissesOnlySessions() async throws {
    let (hosted, fixture) = try await hostReturned()
    defer { hosted.close() }
    let model = hosted.model
    func selected() -> Set<DetailTarget> { model.selection(on: .catchUp)?.rows ?? [] }
    let shiftJ = TypedKey(name: "⇧J", characters: "J", keyCode: 38, modifiers: .shift)
    let shiftUp = TypedKey(
      name: "⇧↑", characters: String(UnicodeScalar(NSUpArrowFunctionKey)!), keyCode: 126,
      modifiers: [.function, .numericPad, .shift])

    try await hosted.press(PaletteWindowTests.j)
    try await hosted.press(shiftJ)
    try await hosted.press(shiftJ)
    #expect(selected() == Set(fixture.rows[0..<3]))
    try await hosted.press(.returnKey)
    #expect(model.page == .catchUp, "Return opens none of several rows")
    try await hosted.press(.escape)
    #expect(selected() == [fixture.rows[2]])
    #expect(model.page == .catchUp)
    try await hosted.press(shiftUp)
    #expect(selected() == Set(fixture.rows[1..<3]))

    try await hosted.press(.delete)
    #expect(
      await eventually(in: hosted.window) {
        guard case .dismissed(let keys) = model.unassignedNotice else { return false }
        return Set(keys) == Set(fixture.sessions[1..<3])
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    await model.undo(try #require(model.unassignedNotice))?.value
    #expect(model.projection?.catchUpRows.count == 8)

    await model.click(.task("KAN-6"), .toggle)
    await model.click(fixture.rows[0], .toggle)
    for key in [TypedKey.delete, .commandDelete] {
      try await hosted.press(key)
      #expect(model.claimingSessions.isEmpty, "a task in the selection leaves every row alone")
    }
    #expect(model.unassignedNotice == nil)
    #expect(model.projection?.catchUpRows.count == 8)

    model.unassignedExpanded = true
    await model.click(session: fixture.sessions[3], in: .unassigned, .toggle)
    await model.click(session: fixture.sessions[4], in: .unassigned, .toggle)
    try await hosted.press(.commandDelete)
    #expect(
      await eventually(in: hosted.window) {
        guard case .dismissed(let keys) = model.unassignedNotice else { return false }
        return Set(keys) == Set(fixture.sessions[3...4])
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(!model.noticeOnCatchUp)
    #expect(hosted.window.alertSounds == 0)
  }

  @Test func deleteWorksDownUnassignedOneSessionPageAtATimeAlsoWithCapsLock() async throws {
    let (hosted, _) = try await hostReturned()
    defer { hosted.close() }
    let model = hosted.model
    model.unassignedExpanded = true
    let rows = model.sessionRows(.unassigned)
    let (first, second, third) = (rows[0], rows[1], rows[2])
    let capsLockDelete = TypedKey(name: "⇪Delete", characters: "\u{7f}", keyCode: 51, modifiers: .capsLock)

    await model.click(session: first, in: .unassigned, .open)
    try await hosted.press(.delete)
    #expect(
      await eventually(in: hosted.window) {
        model.unassignedNotice == .dismissed([first]) && model.page == .session(second)
      }, "the notice reads \(String(describing: model.unassignedNotice)) on \(model.page)")
    #expect(model.sessionSelection == nil, "the page moved on with nothing selected")

    try await hosted.press(capsLockDelete)
    #expect(
      await eventually(in: hosted.window) {
        model.unassignedNotice == .dismissed([second]) && model.page == .session(third)
      }, "the notice reads \(String(describing: model.unassignedNotice)) on \(model.page)")
    #expect(model.projection?.unassigned.contains { [first, second].contains($0.id) } == false)
    #expect(hosted.window.alertSounds == 0)
  }

  /// The Catch Up scroll view, scrolled to its end once the lazy stack has measured its rows.
  private func scrollCatchUpToTheEnd(in hosted: Hosted) async throws {
    func all(_ view: NSView) -> [NSScrollView] {
      [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap(all)
    }
    let scroll = try #require(
      all(hosted.host).first { $0.convert($0.bounds, to: nil).contains(NSPoint(x: Self.catchUpColumn, y: 200)) })
    let clip = scroll.contentView
    for _ in 0..<10 {
      let end = clip.constrainBoundsRect(NSRect(origin: NSPoint(x: 0, y: 100_000), size: clip.bounds.size)).origin
      clip.scroll(to: end)
      scroll.reflectScrolledClipView(clip)
      for _ in 0..<3 { await hosted.window.update() }
    }
  }

  /// How far above the bottom of the window the last row of Catch Up, KAN-6's, ends once the page is scrolled to its
  /// end.
  private func lastRowsHeight(in hosted: Hosted) async throws -> CGFloat {
    try await scrollCatchUpToTheEnd(in: hosted)
    let task: [ShownMenuItem] = [.init(title: "Open"), .init(title: "Mark as Seen")]
    let band = try #require(
      try Self.menuBands(in: hosted, x: Self.catchUpColumn) { $0 == task }.last, "no task row on Catch Up")
    return band.lowerBound
  }

  @Test func catchUpsNoticeLeavesTheLastRowReachable() async throws {
    let (hosted, fixture) = try await hostReturned(sessions: 12)
    defer { hosted.close() }
    let model = hosted.model
    let before = try await lastRowsHeight(in: hosted)

    await model.click(fixture.rows[0], .toggle)
    try await hosted.press(.delete)
    #expect(await eventually(in: hosted.window) { model.catchUpShowsNotice })
    let after = try await lastRowsHeight(in: hosted)
    #expect(after >= before + 40, "the notice moved the end of the list up from \(before) to \(after)")
  }

  /// An Unassigned row leaves its menu out while it names a new task by giving the menu no items. The title field opens
  /// from the Assign menu, which a test can't choose from, so this checks a row made without its menu, as the
  /// popover's rows are.
  @Test func aRowMenuWithNoItemsOpensNoMenu() async throws {
    let hosted = try await host(showing: .board())
    defer { hosted.close() }
    hosted.board.snapshot = Self.sidebarSnapshot
    await hosted.model.refresh()
    let item = try #require(hosted.model.projection?.unassigned.first)
    for hasRowMenu in [false, true] {
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 300, height: 80), styleMask: [.titled], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let row = NSHostingView(
        rootView: UnassignedRow(item: item, model: hosted.model, hasRowMenu: hasRowMenu) {}.frame(width: 300))
      window.contentView = row
      for _ in 0..<5 { await window.update() }
      let menu = try row.contextMenu(at: NSPoint(x: 100, y: row.bounds.midY))
      #expect((menu != nil) == hasRowMenu, "\(String(describing: menu?.shown))")
    }
  }
}
