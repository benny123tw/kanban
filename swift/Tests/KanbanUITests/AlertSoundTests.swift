import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

extension PaletteWindowTests {
  struct TypedKey: Sendable, CustomTestStringConvertible {
    let name: String
    let characters: String
    let keyCode: UInt16
    var modifiers: NSEvent.ModifierFlags = []
    var ignoringModifiers: String?
    var isRepeat = false

    var testDescription: String { name }

    static let letter = TypedKey(name: "x", characters: "x", keyCode: 7)
    static let digit = TypedKey(name: "5", characters: "5", keyCode: 23)
    static let punctuation = TypedKey(name: ";", characters: ";", keyCode: 41)
    static let shifted = TypedKey(name: "⇧X", characters: "X", keyCode: 7, modifiers: .shift)
    static let space = TypedKey(name: "Space", characters: " ", keyCode: 49)
    static let delete = TypedKey(name: "Delete", characters: "\u{7f}", keyCode: 51)
    static let commandDelete = TypedKey(name: "⌘Delete", characters: "\u{7f}", keyCode: 51, modifiers: .command)
    static let escape = TypedKey(name: "Esc", characters: "\u{1b}", keyCode: 53)
    static let repeatedEscape = TypedKey(name: "a held Esc", characters: "\u{1b}", keyCode: 53, isRepeat: true)
    static let optionEscape = TypedKey(name: "⌥Esc", characters: "\u{1b}", keyCode: 53, modifiers: .option)
    static let controlEscape = TypedKey(name: "⌃Esc", characters: "\u{1b}", keyCode: 53, modifiers: .control)
    static let returnKey = TypedKey(name: "Return", characters: "\r", keyCode: 36)
    static let tab = TypedKey(name: "Tab", characters: "\t", keyCode: 48)
    static let pageDown = function("Page Down", NSPageDownFunctionKey, 121)
    static let home = function("Home", NSHomeFunctionKey, 115)
    static let f5 = function("F5", NSF5FunctionKey, 96)
    static let up = arrow("↑", NSUpArrowFunctionKey, 126)
    static let down = arrow("↓", NSDownArrowFunctionKey, 125)
    static let left = arrow("←", NSLeftArrowFunctionKey, 123)
    static let right = arrow("→", NSRightArrowFunctionKey, 124)
    static let controlH = TypedKey(
      name: "⌃H", characters: "\u{8}", keyCode: 4, modifiers: .control, ignoringModifiers: "h")
    static let optionJ = TypedKey(name: "⌥J", characters: "∆", keyCode: 38, modifiers: .option, ignoringModifiers: "j")
    static let controlShiftX = TypedKey(
      name: "⌃⇧X", characters: "\u{18}", keyCode: 7, modifiers: [.control, .shift], ignoringModifiers: "X")
    static let controlOptionX = TypedKey(
      name: "⌃⌥X", characters: "\u{18}", keyCode: 7, modifiers: [.control, .option], ignoringModifiers: "x")
    static let optionShiftJ = TypedKey(
      name: "⌥⇧J", characters: "Ô", keyCode: 38, modifiers: [.option, .shift], ignoringModifiers: "J")
    static let optionDown = TypedKey(
      name: "⌥↓", characters: String(UnicodeScalar(NSDownArrowFunctionKey)!), keyCode: 125,
      modifiers: [.option, .function, .numericPad])
    static let commandJ = TypedKey(name: "⌘J", characters: "j", keyCode: 38, modifiers: .command)
    static let controlCommandX = TypedKey(
      name: "⌃⌘X", characters: "\u{18}", keyCode: 7, modifiers: [.control, .command], ignoringModifiers: "x")

    private static func function(_ name: String, _ character: Int, _ keyCode: UInt16) -> TypedKey {
      TypedKey(name: name, characters: String(UnicodeScalar(character)!), keyCode: keyCode, modifiers: .function)
    }

    private static func arrow(_ name: String, _ character: Int, _ keyCode: UInt16) -> TypedKey {
      TypedKey(
        name: name, characters: String(UnicodeScalar(character)!), keyCode: keyCode,
        modifiers: [.function, .numericPad])
    }

    static let unbound = [
      letter, digit, punctuation, shifted, space, delete, pageDown, home, f5, controlH, optionJ, controlShiftX,
      controlOptionX, optionShiftJ, optionDown,
    ]
  }

  enum Surface: Sendable, CaseIterable {
    case board, detail, needsYou, waiting

    var idleKeys: [TypedKey] {
      switch self {
      case .board: TypedKey.unbound + [.commandDelete, .escape, .returnKey]
      case .detail: TypedKey.unbound + [.commandDelete, .returnKey, .up, .down, .left, .right]
      case .needsYou, .waiting: TypedKey.unbound + [.commandDelete, .escape, .returnKey, .left, .right]
      }
    }

    var section: BoardSection {
      switch self {
      case .board, .detail: .board
      case .needsYou: .needsYou
      case .waiting: .waiting
      }
    }
  }

  @Test(arguments: Surface.allCases)
  func keysWithNothingToDoPlayNoAlertSound(on surface: Surface) async throws {
    let hosted = try await host(
      [task("KAN-1", .idle), task("KAN-2", .idle)], showing: .board(openTask: surface == .detail ? "KAN-1" : nil))
    defer { hosted.close() }
    if surface.section != .board { hosted.model.section = surface.section }
    try await hosted.waitForTheBoardToTakeKeys()
    let page = hosted.model.page

    for key in surface.idleKeys {
      let alertSounds = hosted.window.alertSounds
      try await hosted.press(key)
      #expect(hosted.window.alertSounds == alertSounds, "\(key.name) played the alert sound")
      #expect(hosted.model.page == page, "\(key.name) left the page")
      #expect(!hosted.model.pagesCovered, "\(key.name) opened an overlay")
    }
  }

  @Test(arguments: Surface.allCases)
  func aHeldEscPlaysNoAlertSound(on surface: Surface) async throws {
    let hosted = try await host(
      [task("KAN-1", .idle)], showing: .board(openTask: surface == .detail ? "KAN-1" : nil, overlayFade: 0))
    defer { hosted.close() }
    if surface.section != .board { hosted.model.section = surface.section }
    try await hosted.waitForTheBoardToTakeKeys()

    for overlay in [Overlay.palette, .shortcuts] {
      try await hosted.open(overlay)
      for key in [TypedKey.escape, .repeatedEscape, .repeatedEscape] { try await hosted.press(key) }
      #expect(!hosted.model.pagesCovered)
      #expect((hosted.model.openTaskID != nil) == (surface == .detail), "a held Esc closed more than the overlay")
    }
    for key in [TypedKey.escape, .repeatedEscape, .repeatedEscape] { try await hosted.press(key) }
    #expect(hosted.model.openTaskID == nil)
    #expect(hosted.window.alertSounds == 0)
  }

  @Test func keysPlayNoAlertSoundWhileNothingInTheBoardWindowHoldsTheKeyboard() async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board())
    defer { hosted.close() }
    hosted.window.makeFirstResponder(nil)
    for key in TypedKey.unbound + [.escape, .returnKey, .down] {
      try hosted.send(key)
      #expect(hosted.window.alertSounds == 0, "\(key.name) played the alert sound")
    }
  }

  @Test(arguments: [BoardSection.board, .waiting])
  func escWithNothingToCloseLeavesFullScreen(on section: BoardSection) async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board())
    defer { hosted.close() }
    if section != .board { hosted.model.section = section }
    try await hosted.waitForTheBoardToTakeKeys()
    hosted.window.fullScreen = true
    func selection() -> DetailTarget? {
      section == .board ? hosted.model.selectedTaskID.map(DetailTarget.task) : hosted.model.listSelection(on: .waiting)
    }

    try await hosted.press(PaletteWindowTests.j)
    #expect(selection() == .task("KAN-1"))
    try await hosted.press(.escape)
    #expect(selection() == nil)
    #expect(hosted.window.fullScreenExits == 0)
    try await hosted.press(.escape)
    #expect(hosted.window.fullScreenExits == 1)
    #expect(hosted.window.alertSounds == 0)
  }

  @Test(arguments: [Overlay.palette, .shortcuts])
  func keysTheBoardGetsUnderAnOpeningOverlayPlayNoAlertSound(overlay: Overlay) async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board(openTask: "KAN-1"))
    defer { hosted.close() }
    try hosted.sendOpenKey(for: overlay)
    try #require(hosted.model.pagesCovered)
    for key in [TypedKey.letter, .down, .returnKey, .controlH, .optionJ] { try hosted.send(key) }
    await hosted.window.update()

    #expect(hosted.window.alertSounds == 0)
    #expect(hosted.model.pagesCovered)
    #expect(hosted.model.openTaskID == "KAN-1")
  }

  @Test func keysWithCommandPassTheBoardByAndNoKeyIsClaimedAsAKeyEquivalent() async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board())
    defer { hosted.close() }
    let keys = [
      TypedKey(name: "⌘Q", characters: "q", keyCode: 12, modifiers: .command),
      TypedKey(name: "⌘W", characters: "w", keyCode: 13, modifiers: .command),
      TypedKey(name: "⌘,", characters: ",", keyCode: 43, modifiers: .command),
      TypedKey(name: "⌘K", characters: "k", keyCode: 40, modifiers: .command),
      TypedKey(name: "⌃⌥⌘K", characters: "k", keyCode: 40, modifiers: [.control, .option, .command]),
      .controlH, .optionJ, .controlShiftX,
    ]
    for key in keys {
      #expect(try !hosted.host.performKeyEquivalent(with: hosted.event(key)), "the board took \(key.name)")
    }
    let newTask = TypedKey(name: "⌘N", characters: "n", keyCode: 45, modifiers: .command)
    #expect(try hosted.host.performKeyEquivalent(with: hosted.event(newTask)))
    #expect(hosted.model.newTaskRequested)
    hosted.model.newTaskRequested = false
    await hosted.window.update()

    let before = hosted.window.alertSounds
    try await hosted.press(.commandJ)
    try await hosted.press(.controlCommandX)
    #expect(hosted.window.alertSounds == before + 2)
  }

  @Test func controlAndOptionChordsBoundInTheKeymapStillAct() async throws {
    let hosted = try await host([task("KAN-1", .idle), task("KAN-2", .idle)], showing: .board())
    defer { hosted.close() }
    #expect(hosted.keymap.keymap.bind(KeyChord("e", .control), to: .boardCursorDown) == nil)
    #expect(hosted.keymap.keymap.bind(KeyChord("k", .option), to: .boardCursorUp) == nil)
    await hosted.window.update()
    let controlE = TypedKey(name: "⌃E", characters: "\u{5}", keyCode: 14, modifiers: .control, ignoringModifiers: "e")
    let optionK = TypedKey(name: "⌥K", characters: "˚", keyCode: 40, modifiers: .option, ignoringModifiers: "k")

    try await hosted.press(controlE)
    let first = try #require(hosted.model.selectedTaskID)
    try await hosted.press(controlE)
    let second = try #require(hosted.model.selectedTaskID)
    #expect(second != first)
    try await hosted.press(optionK)
    #expect(hosted.model.selectedTaskID == first)
    let controlD = TypedKey(name: "⌃D", characters: "\u{4}", keyCode: 2, modifiers: .control, ignoringModifiers: "d")
    let presses = hosted.model.halfPagePresses.count
    try await hosted.press(controlD)
    #expect(hosted.model.halfPagePresses.count == presses + 1, "⌃D did not reach its action")
    #expect(hosted.window.alertSounds == 0)
  }

  @Test func keyboardShortcutsTakesEveryKeyWithoutCommand() async throws {
    let hosted = try await host([task("KAN-1", .idle)], showing: .board())
    defer { hosted.close() }
    try await hosted.open(.shortcuts)

    for key in TypedKey.unbound + [.returnKey, .down, .tab] {
      try await hosted.press(key)
      #expect(hosted.window.alertSounds == 0, "\(key.name) played the alert sound")
      #expect(hosted.model.shortcutsOpen, "\(key.name) closed the sheet")
    }
    try await hosted.press(.commandJ)
    #expect(hosted.window.alertSounds == 1)
  }

  enum Elsewhere: CaseIterable {
    case settingsSidebar, popover, intro, setupGuide, snoozePicker
  }

  @Test(arguments: Elsewhere.allCases)
  func onlyKeysWithCommandPlayTheAlertSound(in place: Elsewhere) async throws {
    let keymap = TemporaryKeymap()
    let model = BoardModel(dataDirectory: nil, launchError: "fixture")
    let window: SwitchingWindow
    switch place {
    case .settingsSidebar:
      window = hostSettings(keymap)
      try #require(await eventually(in: window) { window.firstResponder is NSOutlineView })
    case .popover, .intro, .setupGuide, .snoozePicker:
      let gate = SetupGate(defaults: MemoryDefaults()) { SetupModel(service: FakeSetupService(), finish: $0) }
      if place == .intro { gate.launch() } else { gate.open() }
      let view: any View =
        switch place {
        case .popover: PopoverView(model: model, presentBoard: {}, presentSettings: {})
        case .snoozePicker: SnoozeTimePicker(taskID: "KAN-1", model: model)
        default: SetupRoot(model: model, setup: gate)
        }
      window = SwitchingWindow(
        contentRect: NSRect(origin: .zero, size: Theme.Metric.windowDefault), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = NSHostingView(rootView: AnyView(view).environment(keymap.keymap))
      await window.update()
    }
    defer { window.close() }

    func press(_ key: TypedKey) async throws {
      window.sendEvent(try key.event(in: window))
      await window.update()
    }
    for key: TypedKey in TypedKey.unbound + [.up, .left] {
      try await press(key)
      #expect(window.alertSounds == 0, "\(key.name) played the alert sound")
    }
    try await press(.commandJ)
    #expect(window.alertSounds == 1)
    try await press(.repeatedEscape)
    #expect(window.alertSounds == 1)
  }

  /// Stands in for the menu bar window. A panel answers an Esc that no view takes by closing, and without a close
  /// button that plays the alert sound.
  final class MenuBarPanel: NSPanel {
    private(set) var alertSounds = 0
    override func performClose(_ sender: Any?) { alertSounds += 1 }
    override var isVisible: Bool { true }
    override var canBecomeKey: Bool { true }

    func press(_ key: TypedKey) async throws {
      let event = try key.event(in: self)
      if !performKeyEquivalent(with: event) { sendEvent(event) }
      await update()
    }
  }

  private func menuBarPanel(showing content: some View) async -> MenuBarPanel {
    let panel = MenuBarPanel(
      contentRect: NSRect(origin: .zero, size: CGSize(width: Theme.Metric.popoverWidth, height: 700)),
      styleMask: [.titled], backing: .buffered, defer: false)
    panel.isReleasedWhenClosed = false
    panel.contentView = NSHostingView(rootView: content)
    await panel.update()
    return panel
  }

  @Test func escPlaysNoAlertSoundInThePopover() async throws {
    let keymap = TemporaryKeymap()
    let model = BoardModel(dataDirectory: nil, launchError: "fixture")
    let panel = await menuBarPanel(
      showing: PopoverView(model: model, presentBoard: {}, presentSettings: {}).environment(keymap.keymap))
    defer { panel.close() }

    for key in [TypedKey.escape, .repeatedEscape, .optionEscape, .controlEscape] {
      try await panel.press(key)
      #expect(panel.alertSounds == 0, "\(key.name) played the alert sound")
    }
  }

  /// The title opens from a menu, which a test can't open, so it stands below the popover instead of in its row.
  @Test func escCancelsATitleInThePopover() async throws {
    let keymap = TemporaryKeymap()
    let model = BoardModel(dataDirectory: nil, launchError: "fixture")
    var closed = false
    let panel = await menuBarPanel(
      showing: VStack {
        PopoverView(model: model, presentBoard: {}, presentSettings: {}).environment(keymap.keymap)
        NewTaskTitleField(sessionKey: "codex:s-1", sessionTitle: "Session s-1", model: model, placement: .popover) {
          closed = true
        }
      })
    defer { panel.close() }
    let title = Self.first(NSTextField.self, in: try #require(panel.contentView))
    #expect(try await Self.giveTheKeyboard(to: title, in: panel).string == "Session s-1")

    try await panel.press(.escape)
    #expect(closed)
    #expect(panel.alertSounds == 0)
  }

  @Test func aTextFieldPlaysTheAlertSoundOnlyForAnUnusedKeyWithCommand() async throws {
    let hosted = try await host()
    defer { hosted.close() }
    try await hosted.press(.commandJ)
    #expect(hosted.window.alertSounds == 1)
    try await hosted.press(
      TypedKey(name: "⌃X", characters: "\u{18}", keyCode: 7, modifiers: .control, ignoringModifiers: "x"))
    #expect(hosted.window.alertSounds == 1)
    #expect(hosted.model.paletteOpen)
  }

  @Test func everyWindowThatTakesTheKeyboardKeepsItsUnusedKeysQuiet() throws {
    let unusedKeys = UnusedKeys()
    let sounds = AlertSounds()
    unusedKeys.nextResponder = sounds
    unusedKeys.takeKeysInEveryWindow()
    let controller = NSWindowController(window: NSWindow())
    let window = try #require(controller.window)
    window.isReleasedWhenClosed = false
    defer { window.close() }

    for _ in 0..<2 { NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window) }
    window.sendEvent(try TypedKey.letter.event(in: window))
    #expect(sounds.count == 0)
    window.sendEvent(try TypedKey.commandJ.event(in: window))
    #expect(sounds.count == 1)
  }

  private func hostSettings(_ keymap: TemporaryKeymap) -> SwitchingWindow {
    let settings = SettingsModel(
      service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    let window = SwitchingWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.settingsDefault), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, setUpBusy: false) {}.environment(keymap.keymap))
    return window
  }

  @Test func settingsOpensWithTheSidebarHoldingTheKeyboard() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }

    #expect(await eventually(in: window) { window.firstResponder is NSOutlineView })
  }

  @Test func settingsReopensWithTheSidebarHoldingTheKeyboard() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }
    try #require(await eventually(in: window) { window.firstResponder is NSOutlineView })
    let field = try #require(window.contentView.flatMap { Self.first(NSSearchField.self, in: $0) })

    window.close()
    await window.update()
    window.makeKeyAndOrderFront(nil)
    // What AppKit does as the window opens again: the search field is the window's first key view.
    window.makeFirstResponder(field)
    window.reportShown()

    #expect(
      await eventually(in: window) { window.firstResponder is NSOutlineView },
      "\(String(describing: window.firstResponder)) holds the keyboard")
  }

  @Test func settingsComingIntoViewWithoutAReopenLeavesTheSearchFieldItsKeyboard() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }
    try #require(await eventually(in: window) { window.firstResponder is NSOutlineView })
    let field = try #require(window.contentView.flatMap { Self.first(NSSearchField.self, in: $0) })
    window.makeFirstResponder(field)
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")

    window.reportShown()
    for _ in 0..<5 { await window.update() }

    #expect(window.firstResponder is NSTextView, "\(String(describing: window.firstResponder)) holds the keyboard")
  }

  @Test func theSettingsSearchFieldTakesItsKeysQuietly() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }
    func searchField() -> NSSearchField? { window.contentView.flatMap { Self.first(NSSearchField.self, in: $0) } }
    try #require(await eventually(in: window) { searchField() != nil })
    let field = try #require(searchField())
    window.makeFirstResponder(field)
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    func press(_ key: TypedKey) async throws {
      window.sendEvent(try key.event(in: window))
      await window.update()
    }

    for key: TypedKey in [.letter, .delete, .delete, .letter, .left, .right, .up, .escape, .escape] {
      try await press(key)
      #expect(window.alertSounds == 0, "\(key.name) played the alert sound")
    }
    #expect(field.stringValue.isEmpty, "Esc left “\(field.stringValue)”")

    try await press(.letter)
    try await press(.returnKey)
    try #require(window.title == "Search")
    try await press(.down)
    #expect(await eventually(in: window) { window.firstResponder is NSOutlineView })
    #expect(field.stringValue.isEmpty)
    #expect(await eventually(in: window) { window.title == SettingsPane.agentsAndTools.title })
    #expect(window.alertSounds == 0)
  }

  @Test func aLongSettingsSearchKeepsTheCaretInView() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }
    func searchField() -> NSSearchField? { window.contentView.flatMap { Self.first(NSSearchField.self, in: $0) } }
    try #require(await eventually(in: window) { searchField() != nil })
    window.makeFirstResponder(searchField())
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    let editor = try #require(window.firstResponder as? NSTextView)

    editor.insertText("keyboard shortcut for the command palette", replacementRange: editor.selectedRange())
    await window.update()

    let end = NSRange(location: (editor.string as NSString).length, length: 0)
    let caretOnScreen = editor.firstRect(forCharacterRange: end, actualRange: nil)
    let caret = editor.convert(window.convertFromScreen(caretOnScreen), from: nil)
    let visible = editor.visibleRect
    #expect(visible.contains(NSPoint(x: caret.minX, y: caret.midY)), "caret \(caret) in \(visible)")
  }

  @Test func theSettingsSearchClearButtonEndsTheSearchWithoutTheKeyboard() async throws {
    let keymap = TemporaryKeymap()
    let window = hostSettings(keymap)
    defer { window.close() }
    func searchField() -> NSSearchField? { window.contentView.flatMap { Self.first(NSSearchField.self, in: $0) } }
    try #require(await eventually(in: window) { searchField() != nil })
    let field = try #require(searchField())
    window.makeFirstResponder(field)
    try #require(await eventually(in: window) { window.firstResponder is NSTextView }, "the field never took focus")
    window.sendEvent(try TypedKey.letter.event(in: window))
    await window.update()
    try #require(window.title == "Search")
    window.makeFirstResponder(nil)
    await window.update()

    let clear = try #require((field.cell as? NSSearchFieldCell)?.cancelButtonCell)
    // A click ends in this action. `performClick` would also stop the main run loop, which ends the test process.
    NSApp.sendAction(try #require(clear.action), to: clear.target, from: field)

    #expect(field.stringValue.isEmpty)
    #expect(await eventually(in: window) { window.title == SettingsPane.general.title })
  }

  @Test func tabMovesTheKeyboardFromTheBoardRootIntoAnOpenEdit() async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    try #require(hosted.model.detail?.task.id == "KAN-5")
    hosted.model.beginEditing(.nextStep)
    try await hosted.waitForTheEditField()
    await hosted.dropTheKeyboard()

    try await hosted.press(.tab)
    let alertSounds = hosted.window.alertSounds
    try await hosted.press(.letter)
    #expect(hosted.window.alertSounds == alertSounds)
    try await hosted.press(.tab)
    try await hosted.waitForTheEditField()
    try await hosted.press(TypedKey(name: "q", characters: "q", keyCode: 12))
    #expect(hosted.model.draft?.text == "q")
  }

  @Test func anOpenEditStillGetsTypingAndItsEditingKeys() async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    try #require(hosted.model.detail?.task.id == "KAN-5")
    hosted.model.beginEditing(.nextStep)
    try await hosted.waitForTheEditField()

    let a = TypedKey(name: "a", characters: "a", keyCode: 0)
    let b = TypedKey(name: "b", characters: "b", keyCode: 11)
    let j = TypedKey(name: "j", characters: "j", keyCode: 38)
    let controlA = TypedKey(name: "⌃A", characters: "\u{1}", keyCode: 0, modifiers: .control, ignoringModifiers: "a")
    for key in [a, .space, .digit, .shifted, j, .delete, .optionJ, controlA, b] { try await hosted.press(key) }
    #expect(hosted.model.draft?.text == "ba 5X∆")
    #expect(hosted.model.openTaskID == "KAN-5")
    #expect(hosted.window.alertSounds == 0)
  }
}

extension PaletteWindowTests.TypedKey {
  @MainActor
  func event(in window: NSWindow) throws -> NSEvent {
    try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, characters: characters,
        charactersIgnoringModifiers: ignoringModifiers ?? characters, isARepeat: isRepeat, keyCode: keyCode))
  }
}

extension PaletteWindowTests.Hosted {
  func event(_ key: PaletteWindowTests.TypedKey) throws -> NSEvent { try key.event(in: window) }

  func send(_ key: PaletteWindowTests.TypedKey) throws { window.sendEvent(try event(key)) }

  func press(_ key: PaletteWindowTests.TypedKey) async throws {
    try send(key)
    await window.update()
  }

  /// The second press counts only within a second of the first, and one update can take longer on a busy runner, so
  /// nothing settles in between.
  func pressGTwice() async throws {
    try send(PaletteWindowTests.g)
    try await press(PaletteWindowTests.g)
  }

  func waitForTheEditField() async throws {
    try #require(
      await eventually(in: window) { window.firstResponder is NSTextView }, "the edit's field never took focus")
  }
}
