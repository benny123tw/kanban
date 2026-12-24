import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Serialized, because a view that takes the keyboard in another offscreen window can keep this one's from taking it.
/// Every suite that hosts a window extends this one for that reason.
@MainActor
@Suite(.serialized, .endsHangs) struct PaletteWindowTests {
  enum Layer {
    case palette, shortcuts
    case measuredPalette(MeasuredSize)
    /// With `reduceMotion`, a half-page scroll jumps to its target: an offscreen window may never run the scroll's
    /// animation.
    case board(
      openTask: String? = nil, overlayFade: TimeInterval = Theme.Motion.hoverDuration, reduceMotion: Bool = false)
    case setupRoot(SetupGate)
  }

  enum Overlay: Sendable {
    case palette, shortcuts
  }

  /// Stands in for AppKit where it plays the alert sound, past the end of a window's responder chain.
  final class AlertSounds: NSResponder {
    var count = 0
    override func keyDown(with event: NSEvent) { count += 1 }
    override func doCommand(by selector: Selector) { count += 1 }

    /// Ends the chain as the app does when `window` becomes key, which no window of a test run does by itself.
    func count(pastTheKeysOf window: NSWindow, takenBy unusedKeys: UnusedKeys) {
      unusedKeys.takeKeys(in: window)
      unusedKeys.nextResponder = self
    }
  }

  /// AppKit reports a window as key only while its app is active, and a test run never is.
  final class SwitchingWindow: DismissibleWindow {
    private var key: Bool?
    private let unusedKeys = UnusedKeys()
    private let sounds = AlertSounds()
    fileprivate(set) var alertSounds: Int {
      get { sounds.count }
      set { sounds.count = newValue }
    }

    override init(
      contentRect: NSRect, styleMask: NSWindow.StyleMask, backing: NSWindow.BackingStoreType, defer flag: Bool
    ) {
      super.init(contentRect: contentRect, styleMask: styleMask, backing: backing, defer: flag)
      sounds.count(pastTheKeysOf: self, takenBy: unusedKeys)
      unusedKeys.currentEvent = { [weak self] in self?.currentKey }
    }

    /// NSApp has a current event only while its event loop runs, and a test run has none.
    private var currentKey: NSEvent?
    override func sendEvent(_ event: NSEvent) {
      currentKey = event
      super.sendEvent(event)
      currentKey = nil
    }

    override var isKeyWindow: Bool { key ?? super.isKeyWindow }
    /// An Esc that no view takes reaches the window's `cancelOperation(_:)`, which passes it on only while the window
    /// is visible, as the app's window always is when it gets keys.
    override var isVisible: Bool { true }
    private var shown = false
    override var occlusionState: NSWindow.OcclusionState { shown ? .visible : super.occlusionState }

    func reportShown() {
      shown = true
      NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: self)
    }

    /// The window passes on an Esc that no view takes as `cancel:`, which makes AppKit leave full screen.
    override func doCommand(by selector: Selector) {
      if selector == Selector(("cancel:")), fullScreen {
        fullScreenExits += 1
      } else {
        super.doCommand(by: selector)
      }
    }

    var fullScreen = false
    fileprivate(set) var fullScreenExits = 0
    override var styleMask: NSWindow.StyleMask {
      get { fullScreen ? super.styleMask.union(.fullScreen) : super.styleMask }
      set { super.styleMask = newValue }
    }

    func switchAppsAndBack() async {
      key = false
      resignKey()
      await update()
      key = true
      becomeKey()
      await update()
    }
  }

  final class MeasuredSize {
    var size: CGSize = .zero
  }

  final class Snapshots: @unchecked Sendable {
    private let lock = NSLock()
    private var current: BoardSnapshot

    init(_ snapshot: BoardSnapshot) { current = snapshot }

    var snapshot: BoardSnapshot {
      get { lock.withLock { current } }
      set { lock.withLock { current = newValue } }
    }
  }

  @MainActor struct Hosted {
    let window: SwitchingWindow
    let host: NSView
    let model: BoardModel
    let board: Snapshots
    let copied: CopiedText
    let folders: FolderStandIn
    let keymap: TemporaryKeymap
    let directory: URL

    /// The window need not be key or on screen for `sendEvent` to reach the focused field.
    func send(_ characters: String, keyCode: UInt16, _ modifiers: NSEvent.ModifierFlags = []) throws {
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, characters: characters,
          charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode))
      window.sendEvent(event)
    }

    func press(_ characters: String, keyCode: UInt16, _ modifiers: NSEvent.ModifierFlags = []) async throws {
      try send(characters, keyCode: keyCode, modifiers)
      await window.update()
    }

    func sendEscape() throws { try send("\u{1b}", keyCode: 53) }

    func pressEscape() async throws {
      try sendEscape()
      await window.update()
    }

    func sendOpenKey(for overlay: Overlay) throws {
      switch overlay {
      case .palette: try send("/", keyCode: 44)
      case .shortcuts: try send("?", keyCode: 44, .shift)
      }
    }

    func pressOpenKey(for overlay: Overlay) async throws {
      try sendOpenKey(for: overlay)
      await window.update()
    }

    func open(_ overlay: Overlay) async throws {
      try await pressOpenKey(for: overlay)
      if overlay == .palette { try await waitForTheSearchField() }
    }

    func waitForTheSearchField() async throws {
      try #require(
        await eventually(in: window) { window.firstResponder is NSTextView }, "the search field never took focus")
    }

    func waitForTheBoardToTakeKeys() async throws {
      // At the top of a page, scrolling up changes nothing but this count. An overlay that fades out can still take
      // the key, so a press without an alert sound says nothing about the board.
      let scrollUp = try event(PaletteWindowTests.controlU)
      let (presses, sounds) = (model.halfPagePresses.count, window.alertSounds)
      defer { window.alertSounds = sounds }
      try #require(
        await eventually(in: window) {
          if !(window.firstResponder is NSTextView) { window.sendEvent(scrollUp) }
          return model.halfPagePresses.count > presses
        }, "the board never took the keyboard")
    }

    /// AppKit hands the keyboard to the hosting view, and no view inside it takes it, so the overlay's keys go
    /// unhandled.
    func dropTheKeyboard() async {
      window.makeFirstResponder(nil)
      window.makeFirstResponder(host)
      await window.update()
    }

    func close() {
      window.close()
      try? FileManager.default.removeItem(at: directory)
    }
  }

  func host(_ tasks: [TaskView] = [], showing layer: Layer = .palette, fromLogs: Bool = false) async throws -> Hosted {
    _ = NSApplication.shared
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    if fromLogs { try LiveFixture.write(to: directory) }
    let board = Snapshots(snapshot(tasks: tasks))
    let copied = CopiedText()
    let folders = FolderStandIn()
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false,
      readSnapshot: { fromLogs ? try $0.snapshot() : board.snapshot },
      readDetail: taskReads { logs, taskID in
        guard fromLogs else { throw BoardError.NotFound(message: taskID) }
        return try logs.taskDetail(taskId: taskID)
      }, copyText: copied.copy, chooseFolder: folders.choose, revealInFinder: folders.reveal)
    await model.refresh()
    let keymap = TemporaryKeymap()
    let window = SwitchingWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.windowMinimum), styleMask: [.titled, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    let root: AnyView
    var overlayFade = Theme.Motion.hoverDuration
    switch layer {
    case .palette:
      model.paletteOpen = true
      root = AnyView(CommandPaletteLayer(model: model))
    case .shortcuts:
      model.shortcutsOpen = true
      root = AnyView(KeyboardShortcutsLayer(model: model))
    case .measuredPalette(let measured):
      model.paletteOpen = true
      root = AnyView(
        CommandPaletteView(model: model).onGeometryChange(for: CGSize.self, of: \.size) { measured.size = $0 })
    case .board(let openTask, let fade, let reduceMotion):
      if let openTask { await model.open(openTask) }
      overlayFade = fade
      root =
        reduceMotion
        ? AnyView(BoardWindowView(model: model).environment(\._accessibilityReduceMotion, true))
        : AnyView(BoardWindowView(model: model))
    case .setupRoot(let gate):
      root = AnyView(SetupRoot(model: model, setup: gate))
    }
    let host = NSHostingView(rootView: root.environment(keymap.keymap).environment(\.overlayFade, overlayFade))
    host.sizingOptions = []
    window.contentView = host
    let hosted = Hosted(
      window: window, host: host, model: model, board: board, copied: copied, folders: folders, keymap: keymap,
      directory: directory)
    if model.paletteOpen { try await hosted.waitForTheSearchField() }
    if case .board = layer { try await hosted.waitForTheBoardToTakeKeys() }
    await window.update()
    return hosted
  }

  static func first<View: NSView>(_ type: View.Type, in view: NSView) -> View? {
    (view as? View) ?? view.subviews.lazy.compactMap { first(type, in: $0) }.first
  }

  private static func all<View: NSView>(_ type: View.Type, in view: NSView) -> [View] {
    [view as? View].compactMap(\.self) + view.subviews.flatMap { all(type, in: $0) }
  }

  /// The palette's surface has no AppKit view under Reduce Transparency, so the frame comes from the two views every
  /// palette with results has: the list spans the palette's width, the search field is centered in the top row, and a
  /// hairline and the footer sit below the list.
  private static func paletteFrame(in host: NSView) throws -> NSRect {
    let field = try #require(first(NSTextField.self, in: host))
    let list = try #require(first(NSScrollView.self, in: host))
    let fieldFrame = field.convert(field.bounds, to: nil)
    let listFrame = list.convert(list.bounds, to: nil)
    let top = fieldFrame.midY + Theme.Metric.paletteFieldHeight / 2
    let bottom = listFrame.minY - 1 - Theme.Metric.paletteFooterHeight
    // Converting through the view tree leaves errors near 1e-13 pt.
    func snapped(_ value: CGFloat) -> CGFloat { (value * 1_000).rounded() / 1_000 }
    return NSRect(
      x: snapped(listFrame.minX), y: snapped(bottom), width: snapped(listFrame.width), height: snapped(top - bottom))
  }

  private static func visibleRows(of list: NSScrollView) -> ClosedRange<CGFloat> {
    list.documentVisibleRect.minY.rounded()...list.documentVisibleRect.maxY.rounded()
  }

  @Test func thePaletteIsCenteredBelowTheTopAndFitsTheSmallestWindow() async throws {
    let hosted = try await host((1...30).map { task("KAN-\($0)", .idle, updated: UInt64($0)) })
    defer { hosted.close() }
    let size = Theme.Metric.windowMinimum
    #expect(hosted.host.frame.size == size)

    let palette = try Self.paletteFrame(in: hosted.host)
    #expect(palette.width == Theme.Metric.paletteWidth)
    #expect(palette.midX == size.width / 2)
    #expect(size.height - palette.maxY == Theme.Metric.paletteTopInset)
    #expect(palette.minY >= 0, "the palette runs \(-palette.minY) pt past the bottom of the window")
  }

  @Test func theSelectedRowAndItsSectionsHeaderStayInView() async throws {
    let hosted = try await host((1...11).map { task("KAN-\($0)", .idle, updated: UInt64($0)) })
    defer { hosted.close() }
    try await hosted.press("t", keyCode: 17)
    let results = PaletteResults(query: "t", entries: hosted.model.paletteEntries)
    #expect(results.sections.map(\.kind) == [.tasks, .actions])
    #expect(results.sections.first?.entries.count == 11)
    let list = try #require(Self.first(NSScrollView.self, in: hosted.host))
    let down = String(UnicodeScalar(NSDownArrowFunctionKey)!)
    let up = String(UnicodeScalar(NSUpArrowFunctionKey)!)
    let moves = Array(repeating: 1, count: results.rows.count - 1) + Array(repeating: -1, count: results.rows.count - 1)

    var selected = 0
    for move in moves {
      if move > 0 {
        try await hosted.press(down, keyCode: 125, [.function, .numericPad])
      } else {
        try await hosted.press(up, keyCode: 126, [.function, .numericPad])
      }
      selected += move
      let span = Self.span(ofRow: selected, in: results)
      #expect(
        await eventually(in: hosted.window) {
          let visible = Self.visibleRows(of: list)
          return visible.contains(span.lowerBound) && visible.contains(span.upperBound)
        }, "\(results.rows[selected].title) spans \(span) but the list shows \(Self.visibleRows(of: list))")
    }
  }

  private static func span(ofRow index: Int, in results: PaletteResults) -> ClosedRange<CGFloat> {
    var top = Theme.Metric.palettePadding
    var remaining = index
    for (position, section) in results.sections.enumerated() {
      let rowHeight =
        section.kind == .tasks ? Theme.Metric.paletteTaskRowHeight : Theme.Metric.paletteActionRowHeight
      let headerTop = top + (position == 0 ? 0 : Theme.Metric.paletteSectionGap)
      let firstRowTop = headerTop + Theme.Metric.paletteHeaderHeight
      if remaining < section.entries.count {
        let rowTop = firstRowTop + CGFloat(remaining) * rowHeight
        return (remaining == 0 ? headerTop : rowTop)...(rowTop + rowHeight)
      }
      remaining -= section.entries.count
      top = firstRowTop + CGFloat(section.entries.count) * rowHeight
    }
    return top...top
  }

  @Test func anUnmatchedQueryKeepsTheEmptyStateToOneLine() async throws {
    let measured = MeasuredSize()
    let hosted = try await host([task("KAN-1", .idle)], showing: .measuredPalette(measured))
    defer { hosted.close() }
    try await hosted.press("zq", keyCode: 6)
    #expect(await eventually(in: hosted.window) { Self.first(NSScrollView.self, in: hosted.host) == nil })
    let short = measured.size
    #expect(short.width == Theme.Metric.paletteWidth)

    try await hosted.press(String(repeating: "zq ", count: 1_000), keyCode: 6)
    #expect(measured.size == short)
  }

  /// Both global hotkeys bound makes the sheet's last group as tall as it gets.
  @Test func keyboardShortcutsIsThePalettesWidthAndFitsTheSmallestWindow() throws {
    let keymap = TemporaryKeymap()
    #expect(keymap.keymap.bind(KeyChord("p", [.control, .option, .command]), to: .globalCommandPalette) == nil)
    let sheet = NSHostingView(rootView: KeyboardShortcutsView {}.environment(keymap.keymap))

    #expect(sheet.fittingSize.width == Theme.Metric.paletteWidth)
    let height = Theme.Metric.shortcutsTopInset + sheet.fittingSize.height + Theme.Metric.shortcutsBottomInset
    #expect(height <= Theme.Metric.windowMinimum.height, "the sheet is \(sheet.fittingSize.height) pt tall")
  }

  @Test func keyboardShortcutsScrollsItsGroupsWhenTheyDoNotFitTheWindow() async throws {
    let hosted = try await host(showing: .shortcuts)
    defer { hosted.close() }
    let keymap = hosted.keymap.keymap
    #expect(keymap.bind(KeyChord("p", [.control, .option, .command]), to: .globalCommandPalette) == nil)
    #expect(keymap.bind(KeyChord("j", [.control, .shift]), to: .paletteDown) == nil)

    #expect(await eventually(in: hosted.window) { Self.first(NSScrollView.self, in: hosted.host) != nil })
    await hosted.window.update()
    let groups = try #require(Self.first(NSScrollView.self, in: hosted.host), "the groups do not scroll")
    let shown = groups.convert(groups.bounds, to: nil)
    let content = try #require(groups.documentView).frame
    #expect(shown.minY >= Theme.Metric.shortcutsBottomInset, "the groups run past the bottom of the window")
    #expect(shown.maxY <= Theme.Metric.windowMinimum.height - Theme.Metric.shortcutsTopInset)
    #expect(content.height > shown.height)
  }

  enum Key: Sendable {
    case down, returnKey, commandReturn
  }

  enum Outcome: Equatable, Sendable {
    case copied(String)
    case opened(String)
    case stayedOpen
  }

  @Test(arguments: [
    ([Key.commandReturn], Outcome.copied("claude --resume a1")),
    ([.down, .commandReturn], .copied("codex resume c3")),
    ([.down, .down, .commandReturn], .stayedOpen),
    ([.returnKey], .opened("KAN-1")),
  ])
  func commandReturnCopiesTheSelectedTasksResumeCommandAndReturnOpensIt(keys: [Key], outcome: Outcome) async throws {
    let hosted = try await host([
      task("KAN-1", .needsYou, updated: 5, sessions: [session("a1", state: .needsInput, resume: "claude --resume a1")]),
      task("KAN-3", .working, updated: 3, sessions: [session("c3", state: .working, resume: "codex resume c3")]),
    ])
    defer { hosted.close() }

    for key in keys {
      switch key {
      case .down:
        try await hosted.press(String(UnicodeScalar(NSDownArrowFunctionKey)!), keyCode: 125, [.function, .numericPad])
      case .returnKey: try await hosted.press("\r", keyCode: 36)
      case .commandReturn: try await hosted.press("\r", keyCode: 36, .command)
      }
    }

    if outcome != .stayedOpen { #expect(await eventually(in: hosted.window) { !hosted.model.paletteOpen }) }
    let copied = hosted.copied.latest
    switch outcome {
    case .copied(let command):
      #expect(copied == command)
      #expect(hosted.model.page == .board)
    case .opened(let taskID):
      #expect(copied == nil)
      #expect(hosted.model.page == .task(taskID))
    case .stayedOpen:
      #expect(copied == nil)
      #expect(hosted.model.paletteOpen)
    }
  }

  enum LiveChange: Sendable {
    case pushedPastTheCap, archived
  }

  @Test(arguments: [LiveChange.pushedPastTheCap, .archived])
  func returnAndCommandReturnRunNothingOnceTheSelectedRowLeavesTheList(change: LiveChange) async throws {
    let open = (1...5).map { number in
      task(
        "KAN-\(number)", .idle, updated: UInt64(10 - number),
        sessions: [session("s\(number)", resume: "codex resume s\(number)")])
    }
    let hosted = try await host(open)
    defer { hosted.close() }
    let down = String(UnicodeScalar(NSDownArrowFunctionKey)!)
    for _ in 0..<4 { try await hosted.press(down, keyCode: 125, [.function, .numericPad]) }

    let firstRow: String
    switch change {
    case .pushedPastTheCap:
      let needsYou = task(
        "KAN-6", .needsYou, updated: 1, sessions: [session("s6", state: .needsInput, resume: "claude --resume s6")])
      hosted.board.snapshot = snapshot(tasks: [needsYou] + open)
      firstRow = "KAN-6"
    case .archived:
      var archived = open[4]
      archived.archivedMs = 20
      hosted.board.snapshot = snapshot(tasks: Array(open.prefix(4)), archived: [archived])
      firstRow = "KAN-1"
    }
    await hosted.model.refresh()
    await hosted.window.update()
    #expect(!PaletteResults(query: "", entries: hosted.model.paletteEntries).rows.contains { $0.taskID == "KAN-5" })

    try await hosted.press("\r", keyCode: 36, .command)
    try await hosted.press("\r", keyCode: 36)
    #expect(hosted.copied.latest == nil)
    #expect(hosted.model.paletteOpen)
    #expect(hosted.model.page == .board)

    try await hosted.press(down, keyCode: 125, [.function, .numericPad])
    try await hosted.press("\r", keyCode: 36)
    #expect(
      await eventually(in: hosted.window) { hosted.model.page == .task(firstRow) },
      "a move from no selection selects the first row")
  }

  private func expectHoldsTheKeyboard(_ overlay: Overlay, in hosted: Hosted) async throws {
    switch overlay {
    case .palette:
      try await hosted.waitForTheSearchField()
      try await hosted.press("k", keyCode: 40)
      let field = try #require(
        Self.all(NSTextField.self, in: hosted.host).first { $0.currentEditor() != nil }, "no search field took the k")
      #expect(field.stringValue == "k")
    case .shortcuts:
      try #require(hosted.model.shortcutsOpen)
      #expect(
        try await eventually(in: hosted.window) {
          try hosted.sendOpenKey(for: .shortcuts)
          return !hosted.model.shortcutsOpen
        })
    }
  }

  @Test(arguments: [Overlay.palette, .shortcuts])
  func anOverlayReopenedWhileItFadesOutStartsFreshWithTheKeyboard(overlay: Overlay) async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board(overlayFade: 3_600))
    defer { hosted.close() }
    try await hosted.open(overlay)
    try await hosted.press("z", keyCode: 6)

    try await hosted.pressEscape()
    try #require(!hosted.model.pagesCovered)
    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.pressOpenKey(for: overlay)
    try #require(hosted.model.pagesCovered, "the open key did not reach the board")
    try await expectHoldsTheKeyboard(overlay, in: hosted)
  }

  @Test(arguments: [Overlay.palette, .shortcuts])
  func anOverlayTakesTheKeyboardBackWhenTheWindowBecomesKeyAgain(overlay: Overlay) async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board())
    defer { hosted.close() }
    try await hosted.open(overlay)
    await hosted.dropTheKeyboard()

    await hosted.window.switchAppsAndBack()
    try await expectHoldsTheKeyboard(overlay, in: hosted)
  }

  @Test(arguments: [Overlay.palette, .shortcuts])
  func escClosesAnOverlayBeforeItTakesTheKeyboardAndLeavesTheDetailOpen(overlay: Overlay) async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board(openTask: "KAN-1"))
    defer { hosted.close() }
    try hosted.sendOpenKey(for: overlay)
    try #require(hosted.model.pagesCovered)
    try hosted.sendEscape()
    await hosted.window.update()
    #expect(!hosted.model.pagesCovered)
    #expect(hosted.model.openTaskID == "KAN-1")

    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.pressEscape()
    #expect(hosted.model.openTaskID == nil)
  }
}
