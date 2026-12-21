import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests give text fields the keyboard in offscreen windows.
extension PaletteWindowTests {
  /// Edit › Undo and Redo, and ⌘Z and ⇧⌘Z, send `undo:` and `redo:` up the responder chain from the key window's
  /// first responder. A test's window is never key, so the commands start at the field here.
  private nonisolated static let undoCommands: [[String]] = [["undo:"], ["undo:", "undo:", "redo:"]]

  /// Types each chunk as an undo step of its own, as a pause between words makes them. The first chunk replaces the
  /// field's text, as typing does after a click or Tab selects it.
  private static func type(_ chunks: [String], into editor: NSTextView, in window: NSWindow) async {
    editor.selectAll(nil)
    for chunk in chunks {
      editor.insertText(chunk, replacementRange: editor.selectedRange())
      editor.breakUndoCoalescing()
      await window.update()
    }
  }

  private static func send(_ commands: [String], to editor: NSTextView, in window: NSWindow) async throws {
    for command in commands {
      try #require(editor.tryToPerform(Selector(command), with: nil), "nothing took \(command)")
      await window.update()
    }
  }

  private static func editableFields(in window: NSWindow) -> [NSTextField] {
    window.contentView.map { all(NSTextField.self, in: $0).filter(\.isEditable) } ?? []
  }

  private static func all<View: NSView>(_ type: View.Type, in view: NSView) -> [View] {
    [view as? View].compactMap(\.self) + view.subviews.flatMap { all(type, in: $0) }
  }

  /// A field's editor takes the keyboard in a later update.
  private static func giveTheKeyboard(to field: NSTextField?, in window: NSWindow) async throws -> NSTextView {
    let field = try #require(field)
    window.makeFirstResponder(field)
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    return try #require(window.firstResponder as? NSTextView)
  }

  private static func window(showing view: some View) -> NSWindow {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 464, height: 360), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: view)
    return window
  }

  /// “2x” matches nothing, and “2” finds KAN-2 by its number. An empty query lists KAN-1 first, because it needs you.
  @Test(arguments: undoCommands)
  func returnInThePaletteRunsTheRowOfTheQueryItShowsAfterAnUndo(commands: [String]) async throws {
    let hosted = try await host([task("KAN-1", .needsYou), task("KAN-2", .idle)])
    defer { hosted.close() }
    let editor = try #require(hosted.window.firstResponder as? NSTextView)

    await Self.type(["2", "x"], into: editor, in: hosted.window)
    try await Self.send(commands, to: editor, in: hosted.window)
    try #require(editor.string == "2")
    try await hosted.press(.returnKey)
    #expect(await eventually(in: hosted.window) { hosted.model.page == .task("KAN-2") })
  }

  @Test(arguments: undoCommands)
  func newTaskCreatesTheTitleItShowsAfterAnUndo(commands: [String]) async throws {
    let hosted = try await host(showing: .board(), fromLogs: true)
    defer { hosted.close() }
    hosted.model.newTaskRequested = true
    try #require(
      await eventually(in: hosted.window) { hosted.window.attachedSheet?.firstResponder is NSTextView },
      "the title field never took focus")
    let sheet = try #require(hosted.window.attachedSheet)
    let editor = try #require(sheet.firstResponder as? NSTextView)

    await Self.type(["ab", " c"], into: editor, in: sheet)
    try await Self.send(commands, to: editor, in: sheet)
    try #require(editor.string == "ab")
    editor.insertNewline(nil)
    try #require(await eventually(in: hosted.window) { !hosted.model.newTaskRequested }, "Return created nothing")
    let titles = try Board(dataDir: hosted.directory.path).snapshot().tasks.map(\.title)
    #expect(titles.contains("ab") && !titles.contains("ab c"), "the board has \(titles)")
  }

  @Test(arguments: undoCommands)
  func aTaskFromASessionTakesTheTitleItShowsAfterAnUndo(commands: [String]) async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = BoardModel(dataDirectory: directory.path, loadNow: false)
    await model.refresh()
    var closed = false
    let window = Self.window(
      showing: NewTaskTitleField(
        sessionKey: "codex:loose", sessionTitle: "Loose session", model: model, placement: .sidebar
      ) { closed = true })
    defer { window.close() }
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    let editor = try #require(window.firstResponder as? NSTextView)

    await Self.type(["ab", " c"], into: editor, in: window)
    try await Self.send(commands, to: editor, in: window)
    try #require(editor.string == "ab")
    editor.insertNewline(nil)
    try #require(await eventually(in: window) { closed }, "Return created nothing")
    let task = try #require(try Board(dataDir: directory.path).snapshot().tasks.first { task in
      task.sessions.contains { $0.key == "codex:loose" }
    })
    #expect(task.title == "ab")
  }

  /// The picker starts at 9:00 tomorrow. “815” reads as 8:15 and “8” as 8:00.
  @Test(arguments: undoCommands)
  func snoozeEndsAtTheTimeTheFieldShowsAfterAnUndo(commands: [String]) async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(identifier: "America/New_York")!
    let times = SnoozeTimes(calendar: calendar, locale: Locale(identifier: "en_US"))
    // The fixture's board is read at the real time, so the clock must not run ahead of it.
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      snoozeTimes: times, clock: { .distantPast })
    await model.refresh()
    let window = Self.window(showing: SnoozeTimePicker(taskID: "KAN-2", model: model))
    defer { window.close() }
    await window.update()
    let editor = try await Self.giveTheKeyboard(to: Self.editableFields(in: window).first, in: window)

    await Self.type(["8", "15"], into: editor, in: window)
    try await Self.send(commands, to: editor, in: window)
    try #require(editor.string == "8")
    let press = try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r",
        isARepeat: false, keyCode: 36))
    try #require(window.performKeyEquivalent(with: press), "Return did not reach Snooze")
    try #require(await eventually(in: window) { model.projection?.task("KAN-2")?.snoozedUntilMs != nil })
    let eight = times.end(of: .tomorrow, from: model.now).addingTimeInterval(-3_600)
    #expect(model.projection?.task("KAN-2")?.snoozedUntilMs == UInt64(eight.timeIntervalSince1970 * 1_000))
  }

  /// Undo would bring a cleared token back.
  @Test func theTokenOfAServerIsNeverAnUndoStep() async throws {
    let fixture = try IssueServersFixture()
    defer { fixture.directory.remove() }
    let model = IssueServerSheetModel(.jira, address: IssueServersFixture.jira, servers: fixture.servers)
    let window = Self.window(showing: IssueServerSheet(model))
    defer { window.close() }
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    let editor = try #require(window.firstResponder as? NSTextView)

    await Self.type([IssueServersFixture.typed, "2"], into: editor, in: window)
    try #require(model.token == IssueServersFixture.typed + "2")
    #expect(editor.undoManager?.canUndo != true)

    let address = try await Self.giveTheKeyboard(to: Self.editableFields(in: window).first, in: window)
    await Self.type(["ab", "c"], into: address, in: window)
    try await Self.send(["undo:"], to: address, in: window)
    #expect(model.address == "ab")
    #expect(model.token == IssueServersFixture.typed + "2")
  }

  /// Each ⌘Z takes back one typed step and each ⇧⌘Z puts it back, and the pane follows the query the field shows: the
  /// results while it has one, and the pane again once it is empty.
  @Test func eachUndoAndRedoInTheSettingsSearchStepsThroughTheQuery() async throws {
    let keymap = TemporaryKeymap()
    let settings = SettingsModel(
      service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 900, height: 700), styleMask: [.titled, .resizable, .closable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, setUpBusy: false) {}.environment(keymap.keymap))
    func searchField() -> NSSearchField? {
      window.contentView?.superview.flatMap { Self.all(NSSearchField.self, in: $0).first }
    }
    try #require(await eventually(in: window) { searchField() != nil })
    let editor = try await Self.giveTheKeyboard(to: searchField(), in: window)

    let pane = settings.history.current.title

    await Self.type(["ab", "c"], into: editor, in: window)
    let steps = [("undo:", "ab"), ("undo:", ""), ("redo:", "ab"), ("redo:", "abc"), ("undo:", "ab")]
    for (command, shown) in steps {
      try await Self.send([command], to: editor, in: window)
      #expect(editor.string == shown, "\(command) gave “\(editor.string)”")
      #expect(window.title == (shown.isEmpty ? pane : "Search"), "after \(command) to “\(shown)”")
    }
  }

  /// A field without the modifier stands in for another field, so its binding follows an undo only when a modifier
  /// reaches it. A field that takes the keyboard in one test window ends the editing in another, so the field with the
  /// modifier in another window is told that it keeps the keyboard.
  @Test(arguments: [false, true])
  func anUndoInAnotherFieldIsLeftToThatField(inAnotherWindow: Bool) async throws {
    let other = RecordedText()
    let window = Self.window(
      showing: VStack {
        ReportingField(keepsTheKeyboard: inAnotherWindow)
        if !inAnotherWindow { other.field }
      })
    defer { window.close() }
    let otherWindow = inAnotherWindow ? Self.window(showing: other.field) : window
    defer { otherWindow.close() }
    await window.update()
    await otherWindow.update()
    let editor = try await Self.giveTheKeyboard(to: Self.editableFields(in: otherWindow).last, in: otherWindow)

    await Self.type(["ab", " c"], into: editor, in: otherWindow)
    try await Self.send(["undo:"], to: editor, in: otherWindow)
    try #require(editor.string == "ab")
    #expect(other.values.last == "ab c")
  }
}

private struct ReportingField: View {
  let keepsTheKeyboard: Bool
  @State private var text = ""
  @FocusState private var focused: Bool

  var body: some View {
    TextField("With the modifier", text: $text).focused($focused).reportsUndo(while: keepsTheKeyboard || focused)
  }
}

/// What a field without the modifier set its binding to.
@MainActor
private final class RecordedText {
  private(set) var values: [String] = []

  var field: some View {
    TextField("Without the modifier", text: Binding { self.values.last ?? "" } set: { self.values.append($0) })
  }
}
