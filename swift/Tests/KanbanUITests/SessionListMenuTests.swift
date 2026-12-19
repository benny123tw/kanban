import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// A menu item as AppKit would show it. A separator reads as “—”.
struct ShownMenuItem: Equatable, CustomStringConvertible {
  let title: String
  var enabled = true

  static let separator = Self(title: "—", enabled: false)

  var description: String { enabled ? title : "\(title) (disabled)" }
}

extension NSView {
  /// The context menu a right-click at `point`, in window coordinates, would open. A test's window never tracks a menu,
  /// so a click on the `…` button opens nothing, but the context menu holds the same items and can run them.
  @MainActor func contextMenu(at point: NSPoint) throws -> NSMenu? {
    let event = try #require(
      NSEvent.mouseEvent(
        with: .rightMouseDown, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    return menu(for: event)
  }
}

extension NSMenu {
  var shown: [ShownMenuItem] {
    items.map { $0.isSeparatorItem ? .separator : ShownMenuItem(title: $0.title, enabled: $0.isEnabled) }
  }

  func run(_ title: String) throws {
    performActionForItem(at: try #require(items.firstIndex { $0.title == title }, "no item “\(title)” in \(shown)"))
  }
}

extension PaletteWindowTests {
  /// The scroll view of the sidebar's lists.
  static func sessionListsScroll(in hosted: Hosted) throws -> NSScrollView {
    func all(_ view: NSView) -> [NSScrollView] {
      [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap(all)
    }
    return try #require(
      all(hosted.host).min { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX })
  }

  /// The sidebar's lists in window coordinates.
  static func sessionLists(in hosted: Hosted) throws -> NSRect {
    let scroll = try sessionListsScroll(in: hosted)
    return scroll.convert(scroll.bounds, to: nil)
  }

  /// Unassigned holds `codex:loose` and the ended `codex:done-1` and `codex:done-2`.
  private func hostEndedSessions() async throws -> Hosted {
    let hosted = try await host(showing: .board(), fromLogs: true)
    try appendEndedSessions(to: hosted.directory)
    await hosted.model.refresh()
    await hosted.window.update()
    return hosted
  }

  @Test func theSidebarHeadersMenusActOnTheirWholeLists() async throws {
    let hosted = try await hostEndedSessions()
    defer { hosted.close() }
    let model = hosted.model
    let lists = try Self.sessionLists(in: hosted)
    let unassignedHeader = NSPoint(x: lists.minX + 50, y: lists.maxY - Theme.Metric.navRowHeight / 2)
    // Below the collapsed Unassigned header and the 8 pt between the lists.
    let dismissedHeader = NSPoint(x: unassignedHeader.x, y: unassignedHeader.y - Theme.Metric.navRowHeight - 8)
    let ended: Set = ["codex:done-1", "codex:done-2"]

    let unassigned = try #require(try hosted.host.contextMenu(at: unassignedHeader))
    #expect(
      unassigned.shown == [.init(title: "Dismiss 2 Ended Sessions"), .separator, .init(title: "Expand Unassigned")])
    try unassigned.run("Dismiss 2 Ended Sessions")
    #expect(
      await eventually(in: hosted.window) {
        guard case .dismissed(let hidden) = model.unassignedNotice else { return false }
        return Set(hidden) == ended
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(keys(model.projection?.dismissed) == ended)
    await hosted.window.update()
    #expect(
      try hosted.host.contextMenu(at: unassignedHeader)?.shown == [
        .init(title: "No Ended Sessions", enabled: false), .separator, .init(title: "Expand Unassigned"),
      ])

    let dismissed = try #require(try hosted.host.contextMenu(at: dismissedHeader))
    #expect(dismissed.shown == [.init(title: "Restore All 2 Sessions"), .separator, .init(title: "Expand Dismissed")])
    try dismissed.run("Expand Dismissed")
    #expect(model.dismissedExpanded)
    try dismissed.run("Restore All 2 Sessions")
    #expect(
      await eventually(in: hosted.window) {
        guard case .restored(let returned) = model.unassignedNotice else { return false }
        return Set(returned) == ended
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(model.projection?.dismissed.isEmpty == true)
    await hosted.window.update()

    try #require(try hosted.host.contextMenu(at: unassignedHeader)).run("Expand Unassigned")
    #expect(model.unassignedExpanded)
    #expect(model.unassignedNotice == nil, "Expand left the notice that a click on the header closes")
    await hosted.window.update()
    let expanded = try hosted.host.contextMenu(at: unassignedHeader)?.shown
    #expect(expanded?.last == .init(title: "Collapse Unassigned"), "the menu reads \(String(describing: expanded))")
  }

  /// Expand would close the notice of the dismissal that emptied the list, and open the list once it fills again.
  @Test func theEmptyUnassignedHeadersMenuIsDisabled() async throws {
    let hosted = try await host(showing: .board())
    defer { hosted.close() }
    hosted.board.snapshot = snapshot(tasks: Self.listBoard, dismissed: [session("d-1", ended: true)])
    await hosted.model.refresh()
    await hosted.window.update()
    let lists = try Self.sessionLists(in: hosted)
    let header = NSPoint(x: lists.minX + 50, y: lists.maxY - Theme.Metric.navRowHeight / 2)

    #expect(
      try hosted.host.contextMenu(at: header)?.shown == [
        .init(title: "No Ended Sessions", enabled: false), .separator,
        .init(title: "Expand Unassigned", enabled: false),
      ])
  }

  private func hostPopover(_ hosted: Hosted) async -> (NSWindow, NSView) {
    let window = NSWindow(
      contentRect: NSRect(origin: .zero, size: CGSize(width: Theme.Metric.popoverWidth, height: 700)),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    let popover = NSHostingView(
      rootView: PopoverView(model: hosted.model, presentBoard: {}, presentSettings: {}, updateStatus: nil)
        .environment(hosted.keymap.keymap))
    window.contentView = popover
    await window.update()
    return (window, popover)
  }

  @Test func thePopoversUnassignedHeaderHasTheSameMenu() async throws {
    let hosted = try await hostEndedSessions()
    defer { hosted.close() }
    let (window, popover) = await hostPopover(hosted)
    defer { window.close() }
    let model = hosted.model

    // The header is the popover's only view with a context menu.
    let header = try #require(
      stride(from: popover.bounds.maxY, to: 0, by: -4).lazy.map { NSPoint(x: 100, y: $0) }.first {
        (try? popover.contextMenu(at: $0)) != nil
      })
    let menu = try #require(try popover.contextMenu(at: header))
    #expect(menu.shown == [.init(title: "Dismiss 2 Ended Sessions"), .separator, .init(title: "Expand Unassigned")])
    try menu.run("Expand Unassigned")
    #expect(model.unassignedExpanded)
    try menu.run("Dismiss 2 Ended Sessions")

    #expect(
      await eventually(in: window) {
        guard case .dismissed(let hidden) = model.unassignedNotice else { return false }
        return Set(hidden) == ["codex:done-1", "codex:done-2"]
      }, "the notice reads \(String(describing: model.unassignedNotice))")
    #expect(keys(model.projection?.unassigned) == ["codex:loose"])
  }

  /// No row of actions sits between the header and the sessions: two rows add twice what one does.
  @Test func thePopoversUnassignedListHoldsOnlySessionRows() async throws {
    let hosted = try await host(showing: .board())
    defer { hosted.close() }
    let (window, popover) = await hostPopover(hosted)
    defer { window.close() }
    let scroll = try #require(Self.scrollViews(in: popover).first)
    func added(byExpanding count: Int) async -> CGFloat {
      hosted.board.snapshot = snapshot(
        tasks: [], unassigned: (1...count).map { session("e-\($0)", last: UInt64($0), ended: true) })
      await hosted.model.refresh()
      var heights: [CGFloat] = []
      for expanded in [false, true] {
        hosted.model.unassignedExpanded = expanded
        for _ in 0..<5 { await window.update() }
        heights.append(scroll.documentView?.bounds.height ?? 0)
      }
      return heights[1] - heights[0]
    }

    let one = await added(byExpanding: 1)
    let two = await added(byExpanding: 2)

    #expect(one > 0)
    #expect(abs(two - 2 * one) < 0.5, "one row adds \(one) pt, two add \(two) pt")
  }

  private static func scrollViews(in view: NSView) -> [NSScrollView] {
    [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap { scrollViews(in: $0) }
  }
}

@MainActor
private func keys(_ items: [UnassignedItem]?) -> Set<String> {
  Set((items ?? []).map(\.id))
}
