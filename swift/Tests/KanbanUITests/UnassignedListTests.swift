import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests host the board too.
extension PaletteWindowTests {
  /// The newest session comes first, so `s-1` is the last row.
  private func hostSessions(_ count: Int) async throws -> Hosted {
    let hosted = try await host(showing: .board())
    hosted.board.snapshot = snapshot(
      tasks: Self.listBoard, unassigned: (1...count).map { session("s-\($0)", last: UInt64($0)) })
    await hosted.model.refresh()
    await hosted.window.update()
    return hosted
  }

  /// The fastest of three openings of Unassigned, each from closed.
  private static func timeToOpen(_ model: BoardModel, in view: NSView) async -> Duration {
    let window = view.window
    var fastest = Duration.seconds(60)
    for _ in 0..<3 {
      model.unassignedExpanded = false
      view.layoutSubtreeIfNeeded()
      await window?.update()
      let start = ContinuousClock.now
      model.unassignedExpanded = true
      view.layoutSubtreeIfNeeded()
      await window?.update()
      view.layoutSubtreeIfNeeded()
      fastest = min(fastest, ContinuousClock.now - start)
    }
    return fastest
  }

  /// Before the rows were lazy, 370 sessions took about 26 times as long as 10.
  private static func expectNoGrowth(short: Duration, long: Duration, _ list: String) {
    #expect(long < short * 4 + .milliseconds(50), "\(list): 10 sessions open in \(short), 370 in \(long)")
  }

  @Test func theSidebarOpensALongUnassignedListAsFastAsAShortOne() async throws {
    var times: [Duration] = []
    for count in [10, 370] {
      let hosted = try await hostSessions(count)
      defer { hosted.close() }
      times.append(await Self.timeToOpen(hosted.model, in: hosted.host))
    }
    Self.expectNoGrowth(short: times[0], long: times[1], "sidebar")
  }

  @Test func thePopoverOpensALongUnassignedListAsFastAsAShortOne() async throws {
    var times: [Duration] = []
    for count in [10, 370] {
      let hosted = try await hostSessions(count)
      defer { hosted.close() }
      let window = NSWindow(
        contentRect: NSRect(origin: .zero, size: CGSize(width: Theme.Metric.popoverWidth, height: 700)),
        styleMask: [.titled], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      let popover = NSHostingView(
        rootView: PopoverView(model: hosted.model, presentBoard: {}, presentSettings: {}, updateStatus: nil)
          .environment(hosted.keymap.keymap))
      window.contentView = popover
      await window.update()
      times.append(await Self.timeToOpen(hosted.model, in: popover))
    }
    Self.expectNoGrowth(short: times[0], long: times[1], "popover")
  }

  private static func leftmostScrollView(in view: NSView) -> NSScrollView? {
    func all(_ view: NSView) -> [NSScrollView] {
      [view as? NSScrollView].compactMap(\.self) + view.subviews.flatMap(all)
    }
    return all(view).min { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
  }

  /// J, K, and Dismiss on a session's page can open a session whose row the lazy list hasn't built yet. Neither end of
  /// the list is a session's row, so the sidebar stops a little short of it.
  @Test func openingASessionScrollsTheSidebarToARowNotYetBuilt() async throws {
    let hosted = try await hostSessions(185)
    defer { hosted.close() }
    hosted.model.unassignedExpanded = true
    await hosted.window.update()
    let sidebar = try #require(Self.leftmostScrollView(in: hosted.host))
    #expect(sidebar.documentVisibleRect.minY == 0)

    await hosted.model.open(.session("codex:s-1"))
    #expect(
      await eventually(in: hosted.window) {
        sidebar.documentVisibleRect.maxY > 0.95 * (sidebar.documentView?.bounds.height ?? .infinity)
      }, "the sidebar didn't reach the last row")

    await hosted.model.open(.session("codex:s-185"))
    #expect(
      await eventually(in: hosted.window) {
        sidebar.documentVisibleRect.minY < 0.05 * (sidebar.documentView?.bounds.height ?? 0)
      }, "the sidebar didn't return to the first row")
  }
}

extension PaletteWindowTests {
  /// A lazy list rebuilds a row's views when it scrolls back into view, and the row's state outlives them.
  @Test func aTypedTitleSurvivesScrollingOutOfViewAndBack() async throws {
    let hosted = try await hostSessions(1)
    defer { hosted.close() }
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 240, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let model = hosted.model
    window.contentView = NSHostingView(
      rootView: ScrollView {
        LazyVStack(spacing: 0) {
          NewTaskTitleField(sessionKey: "codex:s-1", sessionTitle: "Session s-1", model: model, placement: .sidebar) {}
          ForEach(1..<200, id: \.self) { Text("Row \($0)").frame(height: 30) }
        }
      })
    #expect(await eventually(in: window) { (window.firstResponder as? NSTextView)?.string == "Session s-1" })
    let editor = try #require(window.firstResponder as? NSTextView)
    editor.selectAll(nil)
    editor.insertText("Keep me", replacementRange: editor.selectedRange())
    let content = try #require(window.contentView)
    let scroll = try #require(Self.leftmostScrollView(in: content))

    for y in [4_000.0, 0.0] {
      scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
      scroll.reflectScrolledClipView(scroll.contentView)
      await window.update()
    }

    #expect(
      await eventually(in: window) {
        Self.textFields(in: scroll).map(\.stringValue) == ["Keep me"]
      }, "the field shows \(Self.textFields(in: scroll).map(\.stringValue))")
  }

  private static func textFields(in view: NSView) -> [NSTextField] {
    [view as? NSTextField].compactMap(\.self).filter(\.isEditable) + view.subviews.flatMap { textFields(in: $0) }
  }
}
