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

/// The issue on the board and in the detail, in windows. Part of the serialized `PaletteWindowTests`, because these
/// tests host the board window.
extension PaletteWindowTests {
  private final class Settings { var opened = 0 }

  @MainActor private struct IssueWindow {
    let board: IssueBoard
    let window: NSWindow
    let host: NSView
    let settings: Settings
    var model: BoardModel { board.model }

    func close() {
      window.close()
      board.directory.remove()
    }
  }

  private func hostIssues(
    _ tasks: [TaskView], servers: [IssueSystem] = [.jira, .gitea], open: String? = nil, onScreen: Bool = false
  ) async throws -> IssueWindow {
    let board = try IssueBoard(tasks, servers: servers)
    await board.model.refresh()
    if let open { await board.model.open(open) }
    let settings = Settings()
    let host = NSHostingView(
      rootView: BoardWindowView(model: board.model).environment(TemporaryKeymap().keymap)
        .opensIssueSettings { settings.opened += 1 })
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
    return IssueWindow(board: board, window: window, host: host, settings: settings)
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

  @Test func theDetailShowsEachStateOfTheIssue() async throws {
    let f = try await hostIssues([Self.working("KAN-35", nil)], open: "KAN-35")
    defer { f.close() }
    func show(_ issue: TaskIssue?) async {
      f.board.board.link("KAN-35", issue)
      await f.model.refresh()
    }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.speaks("Not linked to an issue.") })
      #expect(!f.window.speaks("Checked"))
      try f.window.press("Link Issue…")
      #expect(f.model.linkSheet?.taskID == "KAN-35")
      f.model.linkSheet = nil

      await show(taskIssue("AUTH-123", readMs: Self.now - 2 * 60_000))
      #expect(await eventually(in: f.window) { f.window.speaks("Open AUTH-123 in Jira") })
      for text in [
        "Issue", "Login redirect drops the query string", "In Jira", "In Progress", "Assignee", "Dana Reyes", "Checked",
        "2 minutes ago", "Actions for AUTH-123",
      ] { #expect(f.window.speaks(text), "\(text)") }
      #expect(!f.window.speaks("Not linked to an issue.") && !f.window.speaks("Open Settings…"))
      try f.window.press("Open AUTH-123 in Jira")
      #expect(f.board.opened == ["https://jira.acme.test/browse/AUTH-123"])

      await show(Self.read("AUTH-123", problem: .noAnswer))
      #expect(
        await eventually(in: f.window) {
          f.window.speaks("jira.acme.test didn’t answer. These are the last known values.")
        })
      #expect(f.window.speaks("3 hours ago") && !f.window.speaks("Open Settings…"))

      await show(Self.read("AUTH-123", problem: .tokenRefused))
      #expect(await eventually(in: f.window) { f.window.speaks("Jira refused the token.") })
      try f.window.press("Open Settings…")
      #expect(f.settings.opened == 1)

      await show(Self.read("AUTH-123", problem: .notFound))
      #expect(await eventually(in: f.window) { f.window.speaks("Deleted, or your token can’t see it.") })
      #expect(f.window.speaks("Not found") && !f.window.speaks("In Progress"))

      await show(taskIssue("AUTH-123", readMs: Self.now, connected: false))
      #expect(
        await eventually(in: f.window) {
          f.window.speaks("Kanban isn’t connected to Jira. These are the last known values.")
        })
      #expect(f.window.speaks("Open Settings…"))

      await show(taskIssue("AUTH-123", status: nil))
      #expect(await eventually(in: f.window) { f.window.speaks("Not yet") })
      #expect(!f.window.speaks("In Jira") && !f.window.speaks("Assignee"))
    }
  }

  private func sheetWindow(of f: IssueWindow) async throws -> NSWindow {
    f.model.requestLink(of: "KAN-35")
    #expect(await eventually(in: f.window) { f.window.attachedSheet != nil })
    return try #require(f.window.attachedSheet)
  }

  private static func type(_ text: String, in window: NSWindow) throws {
    let field = try #require(window.firstResponder as? NSTextView, "no field has the keyboard")
    field.insertText(text, replacementRange: NSRange(location: 0, length: field.string.utf16.count))
  }

  @Test func theSheetReadsTheTextShowsTheIssueAndLinksIt() async throws {
    let f = try await hostIssues([Self.working("KAN-35", Self.read("AUTH-7"))])
    defer { f.close() }
    f.board.service.issues = [
      "KAN-7": .failure(.Typed(message: "KAN-7 is a task, not an issue.")),
      "acme/web#45": .success(
        taskIssue("acme/web#45", title: String(repeating: "Print view cuts off the last page. ", count: 9))),
    ]
    let sheet = try await sheetWindow(of: f)
    try await withVoiceOver {
      #expect(
        await eventually(in: sheet) { sheet.firstResponder is NSTextView && sheet.speaks("Link KAN-35 to an issue") })
      #expect(sheet.speaks("The link replaces AUTH-7."))
      #expect(sheet.isEnabled("Link") == false)

      try Self.type("KAN-7", in: sheet)
      #expect(await eventually(in: sheet) { sheet.speaks("KAN-7 is a task, not an issue.") })
      #expect(sheet.isEnabled("Link") == false)
      let height = sheet.frame.height

      try Self.type("acme/web#45", in: sheet)
      #expect(await eventually(in: sheet) { sheet.isEnabled("Link") == true })
      #expect(sheet.spoken.contains { $0.text.contains("Dana Reyes") }, "\(sheet.spoken)")
      #expect(await eventually(in: sheet) { sheet.frame.height > height }, "the sheet grows with a long title")
      #expect(sheet.contentView.map { $0.fittingSize.height <= sheet.frame.height + 1 } == true)

      try sheet.press("Link")
      #expect(await eventually(in: f.window) { f.window.attachedSheet == nil })
    }
    #expect(f.model.linkSheet == nil)
    #expect(f.model.projection?.task("KAN-35")?.issue?.key == "acme/web#45")
  }

  @Test func theSheetClosesOnCancelAndAsksForAServer() async throws {
    let f = try await hostIssues([Self.working("KAN-35", nil)], servers: [])
    defer { f.close() }
    let sheet = try await sheetWindow(of: f)
    try await withVoiceOver {
      #expect(await eventually(in: sheet) { sheet.speaks("Kanban isn’t connected to a Jira or Gitea server.") })
      try sheet.press("Open Settings…")
      #expect(f.settings.opened == 1)

      f.board.board.snapshot.issueServers = [issueServer(.jira)]
      await f.model.refresh()
      #expect(await eventually(in: sheet) { sheet.speaks("The issue shows here before you link it.") })
      #expect(await eventually(in: sheet) { sheet.firstResponder is NSTextView })
      try sheet.press("Cancel")
      #expect(await eventually(in: f.window) { f.window.attachedSheet == nil })
    }
    #expect(f.model.linkSheet == nil)
    #expect(f.board.service.calls.isEmpty)
  }

  @Test func theBoardsRefreshAndCommandRReadTheIssues() async throws {
    let f = try await hostIssues([Self.working("KAN-35", Self.read("AUTH-123"))])
    defer { f.close() }
    let (service, timer) = (f.board.service, f.board.timer)
    #expect(await eventually(in: f.window) { service.rounds == 1 && timer.sleeping == 1 })
    try await withVoiceOver { try f.window.press("Refresh") }
    #expect(await eventually(in: f.window) { service.rounds == 2 && timer.sleeping == 1 })
    let commandR = try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: .command, timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: f.window.windowNumber, context: nil, characters: "r", charactersIgnoringModifiers: "r",
        isARepeat: false, keyCode: 15))
    #expect(f.window.performKeyEquivalent(with: commandR))
    #expect(await eventually(in: f.window) { service.rounds == 3 && timer.sleeping == 1 })
    #expect(service.calls == [.refresh(.all), .refresh(.all), .refresh(.all)])
  }

  @Test func theSheetDropsTheIssueOfAServerThatWentAndSaysWhatIsLinked() async throws {
    let f = try await hostIssues([Self.working("KAN-35", Self.read("AUTH-123"))])
    defer { f.close() }
    f.board.service.issues = ["AUTH-123": .success(taskIssue("AUTH-123"))]
    let sheet = try await sheetWindow(of: f)
    try await withVoiceOver {
      #expect(await eventually(in: sheet) { sheet.firstResponder is NSTextView })
      try Self.type("AUTH-123", in: sheet)
      #expect(await eventually(in: sheet) { sheet.speaks("KAN-35 is already linked to AUTH-123.") })
      #expect(sheet.isEnabled("Link") == false)
      #expect(!sheet.speaks("The link replaces AUTH-123."))

      f.board.board.snapshot.issueServers = [issueServer(.jira, id: "new token")]
      await f.model.refresh()
      #expect(await eventually(in: sheet) { sheet.speaks("The issue shows here before you link it.") })
      #expect(await eventually(in: sheet) { sheet.speaks("KAN-35 is already linked to AUTH-123.") })
      let reads = f.board.service.calls.filter { if case .read = $0 { true } else { false } }
      #expect(reads == [.read("AUTH-123"), .read("AUTH-123")])
    }
  }

  @Test func thePaletteOpensOnTheTasksIssue() async throws {
    let f = try await hostIssues([Self.working("KAN-35", Self.read("AUTH-123")), Self.working("KAN-36", nil)])
    defer { f.close() }
    f.model.paletteOpen = true
    #expect(await eventually(in: f.window) { f.window.firstResponder is NSTextView })
    try Self.type("auth", in: f.window)
    try await withVoiceOver {
      #expect(
        await eventually(in: f.window) {
          f.window.speaks("Task KAN-35, KAN-35, Working, Jira issue AUTH-123, In Progress")
        })
      #expect(!f.window.spoken.contains { $0.text.hasPrefix("Task KAN-36, KAN-36") })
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
