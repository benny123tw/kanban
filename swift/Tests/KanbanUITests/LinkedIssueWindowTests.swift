import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Asks the window for what a pointer would, which no test has: the help at a point and a click.
@MainActor
enum Pointer {
  struct Help: Equatable {
    let text: String
    /// The frame of the view that has the help, in the host's coordinates.
    let frame: CGRect
  }

  /// SwiftUI keeps help texts in a manager of its own, so no `NSView` has them.
  static func help(at point: CGPoint, in host: NSView) -> Help? {
    typealias Read = @convention(c) (AnyObject, Selector, CGPoint, UnsafeMutablePointer<CGRect>) -> AnyObject?
    let (manager, read) = (
      NSSelectorFromString("_dynamicToolTipManager"), NSSelectorFromString("dynamicToolTipStringAtPoint:trackingRect:")
    )
    guard host.responds(to: manager), let tips = host.perform(manager)?.takeUnretainedValue() as? NSObject,
      tips.responds(to: read)
    else { return nil }
    var frame = CGRect.zero
    let text = unsafeBitCast(tips.method(for: read), to: Read.self)(tips, read, point, &frame) as? String
    return text.map { Help(text: $0, frame: frame) }
  }

  /// Every help beside the sidebar, top to bottom. The smallest view with one is 10 points wide.
  static func help(in host: NSView) -> [Help] {
    var found: [Help] = []
    for y in stride(from: 0, to: host.bounds.maxY, by: 8) {
      for x in stride(from: Theme.Metric.sidebarWidth, to: host.bounds.maxX, by: 8) {
        if let help = help(at: CGPoint(x: x, y: y), in: host), !found.contains(help) { found.append(help) }
      }
    }
    return found
  }

  static func click(_ point: CGPoint, in host: NSView) async throws {
    let window = try #require(host.window)
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      window.sendEvent(
        try #require(
          NSEvent.mouseEvent(
            with: type, location: host.convert(point, to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 1, pressure: 1)))
      await window.update()
    }
  }

  /// SwiftUI takes clicks only in a window that is on. This one has no title bar, which would make macOS move it onto
  /// the screen, and it is far off the screen.
  static func window(_ size: CGSize, _ host: NSView) -> NSWindow {
    _ = NSApplication.shared
    let window = NSWindow(
      contentRect: NSRect(origin: NSPoint(x: -20_000, y: -20_000), size: size), styleMask: [.borderless],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    window.orderFrontRegardless()
    return window
  }

  private final class Clicks { var count = 0 }

  /// Whether this Mac lets a test click and read help, which some runners don't.
  static func isAvailable() async -> Bool {
    let clicks = Clicks()
    let button = Button("Click") { clicks.count += 1 }.buttonStyle(.plain).frame(width: 60, height: 30).help("Help")
    let host = NSHostingView(rootView: button)
    let window = Pointer.window(CGSize(width: 60, height: 30), host)
    defer { window.close() }
    await window.update()
    let center = CGPoint(x: 30, y: 15)
    try? await click(center, in: host)
    return clicks.count == 1 && help(at: center, in: host)?.text == "Help"
  }
}

/// The issue on the board, in windows. Part of the serialized `PaletteWindowTests`, because these
/// tests host the board window.
extension PaletteWindowTests {
  @MainActor private struct IssueWindow {
    let board: IssueBoard
    let window: NSWindow
    let host: NSView
    var model: BoardModel { board.model }

    func close() {
      window.close()
      board.directory.remove()
    }
  }

  private func hostIssues(
    _ tasks: [TaskView], servers: [IssueSystem] = [.jira, .gitea], onScreen: Bool = false
  ) async throws -> IssueWindow {
    let board = try IssueBoard(tasks, servers: servers)
    await board.model.refresh()
    let host = NSHostingView(
      rootView: BoardWindowView(model: board.model).environment(TemporaryKeymap().keymap))
    host.sizingOptions = []
    let window: NSWindow
    if onScreen {
      window = Pointer.window(Theme.Metric.windowMinimum, host)
    } else {
      window = SwitchingWindow(
        contentRect: NSRect(origin: .zero, size: Theme.Metric.windowMinimum),
        styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = host
    }
    await window.update()
    return IssueWindow(board: board, window: window, host: host)
  }

  private static let hour: UInt64 = 3_600_000
  /// The clock of `IssueBoard`
  private static let now: UInt64 = 1_000_000_000

  private static func working(_ id: String, _ issue: TaskIssue?) -> TaskView {
    task(id, .working, updated: now, issue: issue)
  }

  private static func read(_ key: String, _ status: String? = "In Progress", problem: IssueProblem? = nil) -> TaskIssue
  {
    taskIssue(key, status: status, readMs: now - 3 * hour, tried: now, problem: problem)
  }

  @Test(.enabled("this Mac takes no clicks in a test", { await Pointer.isAvailable() }))
  func aClickOnTheKeyOpensTheIssueAndTheRestOfTheCardOpensTheTask() async throws {
    let f = try await hostIssues([Self.working("KAN-35", Self.read("AUTH-123"))], onScreen: true)
    defer { f.close() }
    let help = Pointer.help(in: f.host)
    let key = try #require(help.first { $0.text.hasPrefix("Login redirect") }, "no key in \(help)")
    let tag = try #require(help.first { $0.text == "In Progress" }, "no status in \(help)")

    try await Pointer.click(CGPoint(x: key.frame.midX, y: key.frame.midY), in: f.host)
    #expect(f.board.opened == ["https://jira.acme.test/browse/AUTH-123"])
    #expect(f.model.openDetail == nil)

    try await Pointer.click(CGPoint(x: tag.frame.midX, y: tag.frame.midY), in: f.host)
    #expect(await eventually(in: f.window) { f.model.detail?.task.id == "KAN-35" })
    #expect(f.board.opened.count == 1)
  }

  @Test(.enabled("this Mac shows no help in a test", { await Pointer.isAvailable() }))
  func aCardsIssueFitsItsColumnAndSaysTheRestInItsHelp() async throws {
    let long = "acme-platform/web-frontend#1234"
    let f = try await hostIssues([
      Self.working("KAN-1", Self.read(long, "Waiting for customer review", problem: .unavailable))
    ])
    defer { f.close() }
    let help = Pointer.help(in: f.host)
    let line = help.filter {
      $0.text.hasPrefix("Login redirect") || $0.text == "Waiting for customer review" || $0.text.hasPrefix("Last read")
    }.sorted { $0.frame.minX < $1.frame.minX }
    #expect(
      line.map(\.text) == [
        "Login redirect drops the query string\nDana Reyes", "Waiting for customer review",
        "Last read 3h ago. git.acme.test can’t answer right now. It may be restarting or busy.",
      ])
    for (left, right) in zip(line, line.dropFirst()) { #expect(left.frame.maxX <= right.frame.minX) }
    let ends = (line.first?.frame.minX ?? 0, line.last?.frame.maxX ?? 0)
    #expect(ends.1 - ends.0 <= 200 - 2 * 12, "the column at the window's minimum width")

    f.board.board.link("KAN-1", Self.read("AUTH-9", problem: .notFound))
    await f.model.refresh()
    await f.window.update()
    let gone = Pointer.help(in: f.host).map(\.text)
    #expect(gone.contains("Deleted, or your token can’t see it."))
    #expect(!gone.contains { $0.hasPrefix("Last read") }, "\(gone)")
  }

  @Test func voiceOverReadsTheIssueInTheCardAndCanOpenIt() async throws {
    let f = try await hostIssues([
      Self.working("KAN-35", Self.read("AUTH-123", problem: .noAnswer)), Self.working("KAN-36", nil),
    ])
    defer { f.close() }
    try await withVoiceOver {
      let label =
        "KAN-35, Task KAN-35, Working, Jira issue AUTH-123, In Progress, "
        + "Last read 3 hours ago. jira.acme.test didn’t answer., No sessions, updated just now"
      #expect(await eventually(in: f.window) { f.window.speaks(label) })
      #expect(!f.window.speaks("AUTH-123"), "the card is one element")
      #expect(f.window.actions(of: label) == ["Open AUTH-123 in Jira"])
      #expect(f.window.actions(of: "KAN-36, Task KAN-36, Working, No sessions, updated just now") == [])
      try f.window.perform("Open AUTH-123 in Jira", of: label)
      #expect(f.board.opened == ["https://jira.acme.test/browse/AUTH-123"])
      #expect(f.model.openDetail == nil)
    }
  }
}

extension NSWindow {
  @MainActor private func customActions(of text: String) -> [NSAccessibilityCustomAction] {
    element(text)?.accessibilityCustomActions?() ?? []
  }

  /// The named actions that VoiceOver offers for the element
  @MainActor func actions(of text: String) -> [String] { customActions(of: text).map(\.name) }

  @MainActor func perform(_ action: String, of text: String) throws {
    let found = try #require(
      customActions(of: text).first { $0.name == action }, "no \(action) in \(actions(of: text))")
    if let handler = found.handler {
      try #require(handler())
    } else {
      let (target, selector) = (try #require(found.target as? NSObject), try #require(found.selector))
      target.perform(selector, with: found)
    }
  }
}
