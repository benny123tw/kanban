import AppKit
import Carbon.HIToolbox
import SwiftUI
import Testing

@testable import KanbanUI

/// Drives the recorder and the keymap the way a Settings row does.
@MainActor
private final class Recording {
  let keymap: Keymap
  private var recorder = ShortcutRecorder()

  init(_ keymap: Keymap) { self.keymap = keymap }

  @discardableResult
  func send(_ event: ShortcutRecorder.Event) -> ShortcutRecorder.Outcome? {
    let outcome = recorder.send(event)
    outcome?.apply(to: keymap)
    return outcome
  }

  @discardableResult
  func press(_ event: NSEvent, for action: KeyAction) -> ShortcutRecorder.Outcome? {
    if recorder.recording != action { send(.arm(action)) }
    return RecorderKey(event, for: action).event(recording: action, keymap: keymap).flatMap { send($0) }
  }

  @discardableResult
  func reset(_ action: KeyAction) -> ShortcutRecorder.Outcome? {
    send(.reset(action, refusal: action.defaultChord.flatMap { keymap.refusal(for: $0, binding: action) }))
  }
}

@MainActor
@Suite struct ShortcutSettingsTests {
  @Test func settingsListsEveryActionOnceUnderTheSheetsHeadings() {
    let groups = ShortcutSettingsView.groups
    #expect(
      groups.map(\.title) == [
        "Global", "Commands", "Board and lists", "Board", "Lists", "Every page", "Task or session", "Command palette",
      ])
    #expect(
      groups.map(\.note) == [
        "From any app", "While Kanban is active", "Single keys on the board and the list pages",
        "Single keys while the board has focus", "Single keys on the list pages",
        "On the board, the lists, and in a task or session",
        "While a task or session is open", "While the palette is open",
      ])
    #expect(
      groups.map(\.actions) == [
        [.globalShowBoard, .globalCommandPalette],
        [
          .commandPalette, .newTask, .refresh, .showBoard, .showNeedsYou, .showWorking, .showWaiting, .showDone,
          .showCatchUp, .showAllProjects,
        ] + KeyAction.favoriteSlots + [.back, .forward, .settings, .openBoard],
        [.boardCursorDown, .boardCursorUp, .boardFirst, .boardLast, .boardOpen],
        [.boardCursorLeft, .boardCursorRight],
        [.listExtendDown, .listExtendUp],
        [.boardPalette, .boardShortcuts, .boardHalfPageDown, .boardHalfPageUp, .nextProject, .previousProject],
        [.detailNext, .detailPrevious],
        [.paletteDown, .paletteUp],
      ])
    #expect(groups.flatMap(\.actions).count == KeyAction.allCases.count)
    #expect(Set(groups.flatMap(\.actions)) == Set(KeyAction.allCases))
  }

  @Test func pageRowsShowKeysAsTheSheetDoesAndSpellThemOutForVoiceOver() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let actions = ShortcutSettingsView.groups.dropFirst(2).flatMap(\.actions)
    #expect(
      actions.map { keymap.display($0) }
        == [
          "j", "k", "gg", "G", "o", "h", "l", "⇧J", "⇧K", "/", "?", "⌃D", "⌃U", "⌃Tab", "⌃⇧Tab", "j", "k", "⌃J", "⌃K",
        ])
    #expect(
      actions.map { action in keymap.binding(for: action).map(action.spoken) } == [
        "J", "K", "G G", "Shift G", "O", "H", "L", "Shift J", "Shift K", "Slash", "Question mark", "Control D",
        "Control U", "Control Tab", "Control Shift Tab", "J", "K", "Control J", "Control K",
      ])
  }

  @Test func boardAndDetailRowsReadKeysAsTheirHandlersDo() throws {
    func key(
      _ code: Int, _ characters: String, _ flags: NSEvent.ModifierFlags = [], ignoring: String? = nil,
      for action: KeyAction
    ) throws -> RecorderKey {
      RecorderKey(try keyEvent(code, characters, flags, ignoringModifiers: ignoring), for: action)
    }
    #expect(try key(kVK_ANSI_N, "n", for: .boardOpen) == .chord(KeyChord("n", []), typing: "n"))
    #expect(try key(kVK_ANSI_J, "J", .capsLock, for: .detailNext) == .chord(KeyChord("j", []), typing: "J"))
    #expect(try key(kVK_ANSI_G, "G", .shift, for: .boardFirst) == .chord(KeyChord("g", .shift), typing: "G"))
    #expect(try key(kVK_ANSI_Slash, "/", for: .boardPalette) == .chord(KeyChord("/", []), typing: "/"))
    #expect(try key(kVK_ANSI_Slash, "?", .shift, for: .boardShortcuts) == .chord(.questionMark, typing: "?"))
    // ⇧, types ? on a French layout.
    #expect(try key(kVK_ANSI_Comma, "?", .shift, for: .boardShortcuts) == .chord(.questionMark, typing: "?"))
    #expect(
      try key(kVK_ANSI_D, "\u{4}", .control, ignoring: "d", for: .boardHalfPageDown)
        == .chord(KeyChord("d", .control), typing: "d"))
    #expect(try key(kVK_Escape, "\u{1B}", for: .boardOpen) == .cancel)
    #expect(try key(kVK_Tab, "\t", for: .boardOpen) == .leave)
    #expect(
      try key(kVK_Tab, "\t", .control, for: .nextProject) == .chord(KeyChord("\t", .control), typing: "\t"))
    #expect(
      try key(kVK_Tab, "\u{19}", [.control, .shift], for: .previousProject)
        == .chord(KeyChord("\t", [.control, .shift]), typing: "\u{19}"))
    #expect(try key(kVK_Tab, "\t", for: .nextProject) == .leave)
    #expect(try key(kVK_Tab, "\t", .control, for: .boardOpen) == .leave)
    #expect(try key(kVK_Delete, "\u{7F}", for: .boardOpen) == .clear)
    #expect(try key(kVK_ANSI_Keypad1, "1", .numericPad, for: .boardOpen) == .refused(KeyChord("1", []), .keypadKey))
    #expect(try key(kVK_ANSI_B, "b", .function, for: .boardOpen) == .refused(KeyChord("b", []), .fnKey))
    #expect(
      try key(kVK_DownArrow, "\u{F701}", [.function, .numericPad], for: .boardOpen)
        == .refused(KeyChord("\u{F701}", []), .unsupportedKey))
  }

  @Test func keysThePageHandlerDropsAreRefusedAndKeepTheBinding() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)
    let dropped: [(NSEvent, KeyAction, String)] = [
      (try keyEvent(kVK_ANSI_Keypad1, "1", .numericPad), .boardOpen, "1 on the keypad can’t be used as a shortcut."),
      (try keyEvent(kVK_ANSI_B, "b", .function), .detailNext, "B with Fn can’t be used as a shortcut."),
      (
        try keyEvent(kVK_ANSI_Keypad1, "1", [.control, .numericPad]), .paletteUp,
        "Control 1 on the keypad can’t be used as a shortcut."
      ),
    ]
    for (event, action, announcement) in dropped {
      let press = try #require(ShortcutPress(event))
      for scope in action.scopes { #expect(keymap.action(for: press, in: scope) == nil, "\(action)") }
      let outcome = recording.press(event, for: action)
      #expect(outcome?.announcement == announcement)
      #expect(keymap.isDefault(action))
    }
    #expect(temporary.stored == nil)

    let mainRow = try keyEvent(kVK_ANSI_1, "1", [])
    #expect(recording.press(mainRow, for: .boardOpen) == .captured(.boardOpen, .chord(KeyChord("1", []))))
    #expect(try keymap.action(for: #require(ShortcutPress(mainRow)), in: .board) == .boardOpen)
  }

  @Test func aRecordedBareKeyIsWhatTheBoardAndDetailMatch() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)

    let n = try recording.press(keyEvent(kVK_ANSI_N, "n", []), for: .boardOpen)
    #expect(n == .captured(.boardOpen, .chord(KeyChord("n", []))))
    #expect(n?.announcement == "Open selected card set to N.")
    #expect(keymap.action(for: ShortcutPress(key: "n", characters: "n"), in: .board) == .boardOpen)
    #expect(keymap.action(for: ShortcutPress(key: "o", characters: "o"), in: .board) == nil)
    #expect(keymap.display(.boardOpen) == "n")

    keymap.clear(.boardShortcuts)
    let question = try recording.press(keyEvent(kVK_ANSI_Comma, "?", .shift), for: .boardPalette)
    #expect(question == .captured(.boardPalette, .chord(.questionMark)))
    #expect(question?.announcement == "Open command palette set to Question mark.")
    #expect(keymap.display(.boardPalette) == "?")
    for scope in [KeyScope.board, .detail] {
      let typed = ShortcutPress(key: "/", characters: "?", modifiers: .shift)
      #expect(keymap.action(for: typed, in: scope) == .boardPalette)
    }
    #expect(
      temporary.stored?["bindings"] as? NSDictionary == [
        "board.open": ["key": "n", "modifiers": [String]()],
        "board.palette": ["key": "/", "modifiers": ["shift"]],
        "board.shortcuts": "none",
      ])
  }

  @Test func keysThatCantBeRecordedAreRefusedByName() throws {
    let temporary = TemporaryKeymap()
    let recording = Recording(temporary.keymap)
    let keys: [(Int, String, NSEvent.ModifierFlags, String)] = [
      (kVK_Return, "\r", [], "Return"),
      (kVK_ANSI_KeypadEnter, "\u{3}", .numericPad, "Enter"),
      (kVK_Space, " ", [], "Space"),
      (kVK_DownArrow, "\u{F701}", [.function, .numericPad], "↓"),
      (kVK_F5, "\u{F708}", .function, "F5"),
      (kVK_Home, "\u{F729}", .function, "Home"),
    ]
    for (code, characters, flags, name) in keys {
      let outcome = try recording.press(keyEvent(code, characters, flags), for: .boardOpen)
      #expect(outcome?.announcement == "\(name) can’t be used as a shortcut.", "\(name)")
    }
    #expect(try recording.press(keyEvent(kVK_Escape, "\u{1B}", []), for: .boardOpen) == .cancelled(.boardOpen))
    #expect(temporary.keymap.isDefault(.boardOpen))
    #expect(temporary.stored == nil)
  }

  @Test func refusalLinesNameKeysThatTypeNothingVisible() throws {
    let temporary = TemporaryKeymap()
    let recording = Recording(temporary.keymap)
    func line(_ event: NSEvent, for action: KeyAction) -> String? {
      guard case .refused(let action, let binding, let refusal) = recording.press(event, for: action) else {
        return nil
      }
      return refusal.message(action.display(binding))
    }
    let keys: [(Int, String, NSEvent.ModifierFlags, String)] = [
      (kVK_Space, " ", [], "Space"),
      (kVK_Return, "\r", [], "Return"),
      (kVK_ANSI_KeypadEnter, "\u{3}", .numericPad, "Enter"),
      (kVK_F5, "\u{F708}", .function, "F5"),
      (kVK_DownArrow, "\u{F701}", [.function, .numericPad], "↓"),
      (kVK_Home, "\u{F729}", .function, "Home"),
    ]
    for action in [KeyAction.boardOpen, .detailNext] {
      for (code, characters, flags, name) in keys {
        #expect(try line(keyEvent(code, characters, flags), for: action) == "\(name) can’t be used as a shortcut.")
      }
    }
    #expect(try line(keyEvent(kVK_ANSI_G, "g", []), for: .boardOpen) == "g is used by First card.")
    #expect(try line(keyEvent(kVK_ANSI_J, "j", []), for: .detailPrevious) == "j is used by Next task or session.")
  }

  @Test func paletteRowsTakeControlWithOptionalShiftAndLeaveTheFixedKeys() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)
    func press(_ code: Int, _ characters: String, _ flags: NSEvent.ModifierFlags, ignoring: String) throws
      -> ShortcutRecorder.Outcome?
    {
      try recording.press(keyEvent(code, characters, flags, ignoringModifiers: ignoring), for: .paletteUp)
    }

    let needsControl = "Palette shortcuts need Control, and may add Shift."
    #expect(try press(kVK_ANSI_I, "i", [], ignoring: "i")?.announcement == needsControl)
    #expect(try press(kVK_ANSI_I, "ˆ", [.control, .option], ignoring: "i")?.announcement == needsControl)
    #expect(try press(kVK_ANSI_I, "i", .command, ignoring: "i")?.announcement == needsControl)
    #expect(
      try press(kVK_ANSI_N, "\u{E}", .control, ignoring: "n")?.announcement == "Control N is used by a fixed key.")
    #expect(
      try press(kVK_ANSI_J, "\n", .control, ignoring: "j")?.announcement
        == "Control J is used by Move selection down. Replace is available.")
    #expect(keymap.isDefault(.paletteUp))

    #expect(
      try press(kVK_ANSI_I, "\t", [.control, .shift], ignoring: "I")
        == .captured(.paletteUp, .chord(KeyChord("i", [.control, .shift]))))
    #expect(keymap.display(.paletteUp) == "⌃⇧I")
    let typed = ShortcutPress(key: "I", characters: "I", modifiers: [.control, .shift])
    #expect(keymap.action(for: typed, in: .palette) == .paletteUp)
  }

  /// Menus take a ⌘ key before the board sees it, including by the character it types with Shift,
  /// so a page key with ⌘ could be swallowed by a command such as New Task on ⌘!.
  @Test func boardAndDetailRowsLeaveCommandToTheMenus() throws {
    let temporary = TemporaryKeymap(stored: [
      "version": 1, "bindings": ["board.cursorDown": ["key": "j", "modifiers": ["command"]]],
    ])
    let keymap = temporary.keymap
    #expect(keymap.isDefault(.boardCursorDown))
    #expect(keymap.bind(KeyChord("!", .command), to: .newTask) == nil)

    let recording = Recording(keymap)
    let noCommand = "Board, list, task, and session shortcuts can’t use the Command key."
    let shiftCommandOne = try keyEvent(kVK_ANSI_1, "!", [.shift, .command])
    #expect(recording.press(shiftCommandOne, for: .boardOpen)?.announcement == noCommand)
    #expect(try recording.press(keyEvent(kVK_ANSI_J, "j", .command), for: .detailNext)?.announcement == noCommand)
    #expect(
      try recording.press(keyEvent(kVK_ANSI_D, "d", [.control, .command]), for: .boardHalfPageDown)?.announcement
        == noCommand)
    #expect(
      try recording.press(keyEvent(kVK_ANSI_C, "c", .command), for: .boardOpen)?.announcement
        == "Command C is used by Copy in the menu bar.")
    #expect(keymap.isDefault(.boardOpen))
    #expect(keymap.isDefault(.detailNext))
    #expect(keymap.isDefault(.boardHalfPageDown))
  }

  @Test func aBareGForAnotherBoardKeyIsRefusedUntilReplaceClearsTheDoubleTap() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)
    let g = try keyEvent(kVK_ANSI_G, "g", [])
    #expect(recording.press(g, for: .detailNext) == .captured(.detailNext, .chord(KeyChord("g", []))))

    let refused = recording.press(g, for: .boardOpen)
    #expect(refused == .refused(.boardOpen, .chord(KeyChord("g", [])), .usedBy(.boardFirst)))
    #expect(refused?.announcement == "G is used by First card. Replace is available.")
    #expect(keymap.binding(for: .boardFirst) == .doubleTap(KeyChord("g", [])))

    #expect(recording.send(.replace) == .replaced(.boardOpen, .chord(KeyChord("g", [])), cleared: .boardFirst))
    #expect(keymap.binding(for: .boardFirst) == nil)
    #expect(keymap.action(for: ShortcutPress(key: "g", characters: "g"), in: .board) == .boardOpen)
    #expect(!keymap.matchesBoardFirstPrefix(ShortcutPress(key: "g", characters: "g")))
  }

  @Test func theFirstCardRowReplacesClearsAndRestoresTheDoubleTap() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)
    let doubleTap = KeyBinding.doubleTap(KeyChord("g", []))
    let controlA = KeyChord("a", .control)

    let recorded = try recording.press(
      keyEvent(kVK_ANSI_A, "\u{1}", .control, ignoringModifiers: "a"), for: .boardFirst)
    #expect(recorded == .captured(.boardFirst, .chord(controlA)))
    #expect(keymap.display(.boardFirst) == "⌃A")
    #expect(temporary.stored?["bindings"] as? NSDictionary == ["board.first": ["key": "a", "modifiers": ["control"]]])
    #expect(temporary.reopened().binding(for: .boardFirst) == .chord(controlA))

    let single = try recording.press(keyEvent(kVK_ANSI_G, "g", []), for: .boardFirst)
    #expect(single == .captured(.boardFirst, .chord(KeyChord("g", []))))
    #expect(keymap.display(.boardFirst) == "g")
    #expect(!keymap.isDefault(.boardFirst))
    let reopened = temporary.reopened()
    #expect(reopened.binding(for: .boardFirst) == .chord(KeyChord("g", [])))
    #expect(reopened.action(for: ShortcutPress(key: "g", characters: "g"), in: .board) == .boardFirst)
    #expect(!reopened.matchesBoardFirstPrefix(ShortcutPress(key: "g", characters: "g")))

    #expect(recording.send(.clear(.boardFirst)) == .cleared(.boardFirst))
    #expect(keymap.display(.boardFirst) == nil)
    #expect(temporary.stored?["bindings"] as? NSDictionary == ["board.first": "none"])
    #expect(temporary.reopened().binding(for: .boardFirst) == nil)

    let reset = recording.reset(.boardFirst)
    #expect(reset == .captured(.boardFirst, doubleTap))
    #expect(reset?.announcement == "First card set to G G.")
    #expect(keymap.binding(for: .boardFirst) == doubleTap)
    #expect(keymap.display(.boardFirst) == "gg")
    #expect(temporary.stored == nil)
  }

  @Test func resetOfTheDoubleTapOffersReplaceWhenGIsTaken() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let recording = Recording(keymap)
    let doubleTap = KeyBinding.doubleTap(KeyChord("g", []))
    keymap.bind(KeyChord("g", []), to: .boardOpen, replacing: true)

    let refused = recording.reset(.boardFirst)
    #expect(refused == .refused(.boardFirst, doubleTap, .usedBy(.boardOpen)))
    #expect(refused?.announcement == "G G is used by Open selected card. Replace is available.")
    #expect(keymap.binding(for: .boardFirst) == nil)

    #expect(recording.send(.replace) == .replaced(.boardFirst, doubleTap, cleared: .boardOpen))
    #expect(keymap.binding(for: .boardFirst) == doubleTap)
    #expect(keymap.binding(for: .boardOpen) == nil)
    #expect(temporary.stored?["bindings"] as? NSDictionary == ["board.open": "none"])
  }

  @Test func resetAllRestoresPageBindingsAndTheDoubleTap() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    keymap.bind(KeyChord("g", []), to: .boardOpen, replacing: true)
    keymap.bind(KeyChord("i", [.control, .shift]), to: .paletteUp)
    keymap.clear(.detailNext)
    keymap.resetAll()
    #expect(KeyAction.allCases.allSatisfy(keymap.isDefault))
    #expect(keymap.binding(for: .boardFirst) == .doubleTap(KeyChord("g", [])))
    #expect(temporary.stored == nil)
  }
}
