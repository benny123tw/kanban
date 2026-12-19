import AppKit
import Carbon.HIToolbox
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Suite struct PageKeymapTests {
  @Test func boardAndDetailMovementDefaultsMatchDownAndRepeat() throws {
    let temporary = TemporaryKeymap()
    let cases: [(KeyEquivalent, String, SwiftUI.EventModifiers, KeyScope, KeyAction)] = [
      ("j", "j", [], .board, .boardCursorDown),
      ("k", "k", [], .board, .boardCursorUp),
      ("h", "h", [], .board, .boardCursorLeft),
      ("l", "l", [], .board, .boardCursorRight),
      ("g", "g", [], .board, .boardFirst),
      ("g", "G", .shift, .board, .boardLast),
      ("J", "J", .capsLock, .board, .boardCursorDown),
      ("G", "G", .capsLock, .board, .boardFirst),
      ("g", "g", [.capsLock, .shift], .board, .boardLast),
      (.downArrow, "", [], .board, .boardCursorDown),
      (.upArrow, "", [], .board, .boardCursorUp),
      (.leftArrow, "", [], .board, .boardCursorLeft),
      (.rightArrow, "", [], .board, .boardCursorRight),
      ("j", "j", [], .detail, .detailNext),
      ("k", "k", [], .detail, .detailPrevious),
      ("K", "K", .capsLock, .detail, .detailPrevious),
    ]
    for (key, characters, modifiers, scope, action) in cases {
      for phase in [KeyPress.Phases.down, .repeat] {
        let press = ShortcutPress(key: key, characters: characters, modifiers: modifiers, phase: phase)
        #expect(temporary.keymap.action(for: press, in: scope) == action)
      }
    }

    for (key, characters, modifiers) in [
      (KeyEquivalent("j"), "J", SwiftUI.EventModifiers.shift),
      ("g", "g", .control),
      ("g", "g", .numericPad),
      (.downArrow, "", .command),
    ] {
      let press = ShortcutPress(key: key, characters: characters, modifiers: modifiers)
      #expect(temporary.keymap.action(for: press, in: .board) == nil)
      #expect(temporary.keymap.action(for: press, in: .detail) == nil)
    }
  }

  @Test func openAndOverlayDefaultsOnlyActOnKeyDown() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let board: [(KeyEquivalent, String, SwiftUI.EventModifiers, KeyAction)] = [
      ("o", "o", [], .boardOpen),
      (.return, "\r", [], .boardOpen),
    ]
    let shared: [(KeyEquivalent, String, SwiftUI.EventModifiers, KeyAction)] = [
      ("/", "/", [], .boardPalette),
      ("7", "/", .shift, .boardPalette),
      ("/", "?", .shift, .boardShortcuts),
      ("?", "?", .shift, .boardShortcuts),
      (",", "?", .shift, .boardShortcuts),
      ("?", "?", [], .boardShortcuts),
    ]
    for scope in [KeyScope.board, .detail] {
      for (key, characters, modifiers, action) in shared + (scope == .board ? board : []) {
        let down = ShortcutPress(key: key, characters: characters, modifiers: modifiers)
        let held = ShortcutPress(key: key, characters: characters, modifiers: modifiers, phase: .repeat)
        #expect(keymap.action(for: down, in: scope) == action)
        #expect(keymap.action(for: held, in: scope) == nil)
        #expect(KeyboardShortcutsView.dismisses(on: down, keymap: keymap) == (action == .boardShortcuts))
        #expect(!KeyboardShortcutsView.dismisses(on: held, keymap: keymap))
      }
    }
    let detailReturn = ShortcutPress(key: .return, characters: "\r")
    #expect(keymap.action(for: detailReturn, in: .detail) == nil)
    let shiftSlashWithAnotherSymbol = ShortcutPress(key: "/", characters: ":", modifiers: .shift)
    #expect(keymap.action(for: shiftSlashWithAnotherSymbol, in: .board) == nil)
    let commandQuestion = ShortcutPress(key: "/", characters: "?", modifiers: [.shift, .command])
    #expect(keymap.action(for: commandQuestion, in: .board) == nil)
  }

  @Test func listPagesTakeTheBoardsVerticalKeysOpenAndTheKeysOfEveryPage() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    let acting: [(KeyEquivalent, String, SwiftUI.EventModifiers, KeyAction)] = [
      ("j", "j", [], .boardCursorDown),
      ("k", "k", [], .boardCursorUp),
      (.downArrow, "", [], .boardCursorDown),
      (.upArrow, "", [], .boardCursorUp),
      ("g", "g", [], .boardFirst),
      ("g", "G", .shift, .boardLast),
      ("o", "o", [], .boardOpen),
      (.return, "\r", [], .boardOpen),
      ("/", "/", [], .boardPalette),
      ("/", "?", .shift, .boardShortcuts),
      ("d", "\u{4}", .control, .boardHalfPageDown),
      ("u", "\u{15}", .control, .boardHalfPageUp),
      ("j", "J", .shift, .listExtendDown),
      ("k", "K", .shift, .listExtendUp),
      (.downArrow, "", .shift, .listExtendDown),
      (.upArrow, "", .shift, .listExtendUp),
    ]
    for (key, characters, modifiers, action) in acting {
      #expect(keymap.action(for: ShortcutPress(key: key, characters: characters, modifiers: modifiers), in: .list) == action)
    }
    for (key, characters) in [(KeyEquivalent("h"), "h"), ("l", "l"), (.leftArrow, ""), (.rightArrow, ""), ("x", "x")] {
      #expect(keymap.action(for: ShortcutPress(key: key, characters: characters), in: .list) == nil, "\(characters)")
    }
    let shiftDown = ShortcutPress(key: .downArrow, characters: "", modifiers: .shift)
    let shiftUp = ShortcutPress(key: .upArrow, characters: "", modifiers: .shift)
    #expect(keymap.action(for: shiftDown, in: .board) == .boardCursorDown)
    #expect(keymap.action(for: shiftUp, in: .board) == .boardCursorUp)
    #expect(keymap.action(for: ShortcutPress(key: "j", characters: "J", modifiers: .shift), in: .board) == nil)
    #expect(Page.needsYou.keyScope == .list)
    #expect(Page.done.keyScope == .list)
    #expect(Page.board.keyScope == .board)
    #expect(Page.task("KAN-1").keyScope == .detail)
  }

  @Test func savedAndNewBindingsApplyOnTheListPages() throws {
    let temporary = try configured(["board.cursorDown": entry("n"), "board.palette": entry("p")])
    let keymap = temporary.keymap
    #expect(keymap.action(for: ShortcutPress(key: "n", characters: "n"), in: .list) == .boardCursorDown)
    #expect(keymap.action(for: ShortcutPress(key: "j", characters: "j"), in: .list) == nil)
    #expect(keymap.action(for: ShortcutPress(key: "p", characters: "p"), in: .list) == .boardPalette)
    #expect(keymap.action(for: ShortcutPress(key: "/", characters: "/"), in: .list) == nil)

    #expect(keymap.bind(KeyChord("e", []), to: .boardOpen) == nil)
    #expect(keymap.action(for: ShortcutPress(key: "e", characters: "e"), in: .list) == .boardOpen)
    #expect(keymap.action(for: ShortcutPress(key: .return, characters: "\r"), in: .list) == .boardOpen)
    keymap.clear(.boardShortcuts)
    #expect(keymap.action(for: ShortcutPress(key: "/", characters: "?", modifiers: .shift), in: .list) == nil)
  }

  /// The list scope overlaps only itself, so the defaults keep every chord, and a chord a list action holds is refused
  /// to the actions that share a page with it.
  @Test func theListScopeAddsNoConflictsAndGuardsItsChords() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    #expect(Keymap.resolve([:]) == Keymap.defaultBindings)
    for action in KeyAction.allCases where action.scopes.contains(.list) {
      let chord = try #require(action.defaultChord)
      #expect(keymap.refusal(for: chord, binding: action) == nil, "\(action)")
    }
    #expect(keymap.refusal(for: KeyChord("o", []), binding: .boardPalette) == .usedBy(.boardOpen))
    #expect(keymap.refusal(for: KeyChord("j", .shift), binding: .boardCursorDown) == .usedBy(.listExtendDown))
    #expect(keymap.refusal(for: KeyChord("k", .shift), binding: .boardHalfPageUp) == .usedBy(.listExtendUp))
    #expect(keymap.refusal(for: KeyChord("j", .shift), binding: .boardCursorLeft) == nil, "the board has no list keys")
    #expect(keymap.refusal(for: KeyChord("j", .shift), binding: .detailNext) == nil)
    #expect(keymap.refusal(for: KeyChord("j", .command), binding: .boardCursorDown) == .noCommand)
    #expect(keymap.refusal(for: KeyChord("o", []), binding: .detailNext) == nil, "lists do not overlap task detail")
  }

  @Test func doubleTapUsesOnlySeparateMatchingPressesAndTheMonitorCanCancelIt() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    #expect(keymap.binding(for: .boardFirst) == .doubleTap(KeyChord("g", [])))
    #expect(keymap.display(.boardFirst) == "gg")
    var prefix = BoardGPrefix()
    let start = ContinuousClock.now
    let initialTap = prefix.press(at: start)
    let repeatingTap = prefix.press(at: start + .milliseconds(500), phase: .repeat)
    #expect(!initialTap)
    #expect(!repeatingTap)

    let held = try #require(ShortcutPress(try keyEvent(kVK_ANSI_G, "g", [], repeat: true)))
    let caps = try #require(ShortcutPress(try keyEvent(kVK_ANSI_G, "G", .capsLock)))
    #expect(keymap.matchesBoardFirstPrefix(held))
    #expect(keymap.matchesBoardFirstPrefix(caps))

    let menuKey = try #require(ShortcutPress(try keyEvent(kVK_ANSI_K, "k", .command)))
    let shiftedG = try #require(ShortcutPress(try keyEvent(kVK_ANSI_G, "G", .shift)))
    #expect(!keymap.matchesBoardFirstPrefix(menuKey))
    #expect(!keymap.matchesBoardFirstPrefix(shiftedG))
    if !keymap.matchesBoardFirstPrefix(menuKey) { prefix.reset() }
    let tapAfterMenu = prefix.press(at: start + .milliseconds(600))
    let secondTap = prefix.press(at: start + .milliseconds(700))
    #expect(!tapAfterMenu)
    #expect(secondTap)
  }

  @Test func storedOverridesChangeMatchingAndLeaveFixedAliasesAvailable() throws {
    let temporary = try configured([
      "board.cursorDown": entry("n"),
      "board.first": entry("a", ["control"]),
      "board.open": "none",
      "board.shortcuts": entry("i", ["control"]),
      "board.palette": entry("p"),
      "detail.previous": entry("h"),
      "palette.down": entry("j", ["control", "shift"]),
      "palette.up": "none",
    ])
    let keymap = temporary.keymap
    #expect(keymap.action(for: ShortcutPress(key: "n", characters: "n"), in: .board) == .boardCursorDown)
    #expect(keymap.action(for: ShortcutPress(key: "j", characters: "j"), in: .board) == nil)
    #expect(keymap.action(for: ShortcutPress(key: "j", characters: "j"), in: .detail) == .detailNext)
    #expect(keymap.action(for: ShortcutPress(key: "h", characters: "h"), in: .detail) == .detailPrevious)
    #expect(keymap.action(for: ShortcutPress(key: .downArrow, characters: ""), in: .board) == .boardCursorDown)
    #expect(keymap.action(for: ShortcutPress(key: .return, characters: "\r"), in: .board) == .boardOpen)
    let g = ShortcutPress(key: "g", characters: "g")
    #expect(keymap.action(for: g, in: .board) == nil)
    #expect(!keymap.matchesBoardFirstPrefix(g))
    let controlA = ShortcutPress(key: "a", characters: "\u{1}", modifiers: .control)
    #expect(keymap.action(for: controlA, in: .board) == .boardFirst)
    #expect(!keymap.matchesBoardFirstPrefix(controlA))
    #expect(keymap.binding(for: .boardFirst) == .chord(KeyChord("a", .control)))

    let question = ShortcutPress(key: "/", characters: "?", modifiers: .shift)
    let replacement = ShortcutPress(key: "i", characters: "i", modifiers: .control)
    for scope in [KeyScope.board, .detail] {
      #expect(keymap.action(for: question, in: scope) == nil)
      #expect(keymap.action(for: replacement, in: scope) == .boardShortcuts)
      #expect(keymap.action(for: ShortcutPress(key: "p", characters: "p"), in: scope) == .boardPalette)
      #expect(keymap.action(for: ShortcutPress(key: "/", characters: "/"), in: scope) == nil)
    }
    #expect(!KeyboardShortcutsView.dismisses(on: question, keymap: keymap))
    #expect(KeyboardShortcutsView.dismisses(on: replacement, keymap: keymap))
    #expect(KeyboardShortcutsView.dismisses(on: ShortcutPress(key: .escape, characters: ""), keymap: keymap))

    #expect(keymap.action(for: ShortcutPress(key: "k", characters: "k", modifiers: .control), in: .palette) == nil)
    #expect(keymap.action(for: ShortcutPress(key: "p", characters: "p", modifiers: .control), in: .palette) == .paletteUp)
    #expect(keymap.action(for: ShortcutPress(key: "n", characters: "n", modifiers: .control), in: .palette) == .paletteDown)
    #expect(keymap.action(for: ShortcutPress(key: "j", characters: "j", modifiers: .control), in: .palette) == nil)
    let shiftJ = ShortcutPress(key: "J", characters: "J", modifiers: [.control, .shift])
    #expect(keymap.action(for: shiftJ, in: .palette) == .paletteDown)

    keymap.resetAll()
    #expect(keymap.matchesBoardFirstPrefix(g))
    #expect(keymap.binding(for: .boardFirst) == .doubleTap(KeyChord("g", [])))
    #expect(temporary.stored == nil)
  }

  @Test func conflictsIncludeSharedScopesTheDoubleTapTriggerAndFixedKeys() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    #expect(keymap.refusal(for: KeyChord("j", []), binding: .boardCursorLeft) == .usedBy(.boardCursorDown))
    #expect(keymap.refusal(for: KeyChord("j", []), binding: .boardPalette)
      == .usedByMultiple([.boardCursorDown, .detailNext]))
    #expect(keymap.refusal(for: KeyChord("h", []), binding: .detailNext) == nil)
    #expect(keymap.refusal(for: KeyChord("g", []), binding: .boardOpen) == .usedBy(.boardFirst))
    #expect(keymap.refusal(for: KeyChord("?", []), binding: .boardOpen) == .usedBy(.boardShortcuts))
    #expect(keymap.refusal(for: KeyChord("j", []), binding: .refresh) == .needsCommand)
    #expect(keymap.refusal(for: KeyChord("j", .control), binding: .paletteUp) == .usedBy(.paletteDown))
    for key in [Character("n"), "p", "a", "e"] {
      #expect(keymap.refusal(for: KeyChord(key, .control), binding: .paletteDown) == .usedByFixedKey)
    }
    for key in [Character("\r"), "\u{1B}", "\t", "\u{F700}"] {
      #expect(keymap.refusal(for: KeyChord(key, []), binding: .boardOpen) == .unsupportedKey)
    }
    #expect(keymap.refusal(for: KeyChord("j", [.control, .option]), binding: .paletteUp) == .needsControl)
  }

  /// First card's restored `gg` yields to Move down's stored `g`, as any default yields to an override.
  @Test func storedConflictsFallBackTogetherAndRestoredDefaultsYieldToOverrides() throws {
    let temporary = try configured([
      "board.cursorDown": entry("g"),
      "board.open": entry("n"),
      "board.first": entry("n"),
      "board.palette": entry("j"),
      "board.halfPageDown": entry("u", ["control"]),
      "board.shortcuts": entry("?"),
      "detail.previous": entry("h"),
      "palette.up": entry("p", ["control"]),
    ])
    let keymap = temporary.keymap
    for action in [KeyAction.boardOpen, .boardShortcuts, .paletteUp] {
      #expect(keymap.isDefault(action), "\(action)")
    }
    #expect(keymap.binding(for: .boardFirst) == nil)
    #expect(keymap.chord(for: .boardCursorDown) == KeyChord("g", []))
    #expect(keymap.chord(for: .boardPalette) == KeyChord("j", []))
    #expect(keymap.chord(for: .boardHalfPageDown) == KeyChord("u", [.control]))
    #expect(keymap.binding(for: .boardHalfPageUp) == nil)
    #expect(keymap.chord(for: .detailPrevious) == KeyChord("h", []))

    let swapped = try configured(["board.cursorDown": entry("k"), "board.cursorUp": entry("j")])
    #expect(swapped.keymap.chord(for: .boardCursorDown) == KeyChord("k", []))
    #expect(swapped.keymap.chord(for: .boardCursorUp) == KeyChord("j", []))
  }

  @Test func hintsAndTheSheetKeepDefaultGroupsAndShowEffectiveKeysAfterOverrides() throws {
    let temporary = TemporaryKeymap()
    let keymap = temporary.keymap
    func hints(_ page: Page) -> [String] {
      PageKeyHints.rows(on: page, keymap: keymap).map { ([$0.title] + $0.keys).joined(separator: " ") }
    }
    func sheet(_ scope: KeyScope) -> [String] {
      KeyboardShortcutsView.pageRows(in: scope, keymap: keymap).map { ([$0.title] + $0.keys).joined(separator: " ") }
    }
    #expect(hints(.board) == ["move j k", "open ↩", "keys ?"])
    #expect(hints(.task("KAN-1")) == ["close esc", "next task J K", "keys ?"])
    #expect(hints(.session("codex:s1")) == ["close esc", "next session J K", "keys ?"])
    #expect(sheet(.board) == [
      "Move between cards j k ↓ ↑", "Move between columns h l ← →", "First / last card gg G",
      "Scroll half a page down / up ⌃D ⌃U", "Open selected card ↩ o", "Open command palette /",
      "Toggle keyboard shortcuts ?",
    ])
    #expect(sheet(.detail) == [
      "Next / previous task or session j k", "Scroll half a page down / up ⌃D ⌃U", "Close task or session esc",
      "Open command palette /", "Toggle keyboard shortcuts ?",
    ])
    #expect(sheet(.list) == [
      "Move between cards j k ↓ ↑", "First / last card gg G", "Scroll half a page down / up ⌃D ⌃U",
      "Open selected card ↩ o", "Open command palette /", "Toggle keyboard shortcuts ?",
    ])
    #expect(sheet(.palette).first == "Move selection ↓ ↑ ⌃J ⌃K")

    keymap.bind(KeyChord("n", []), to: .boardCursorDown)
    keymap.bind(KeyChord("i", []), to: .boardOpen)
    keymap.bind(KeyChord("f", .control), to: .boardHalfPageDown)
    keymap.bind(KeyChord("a", .control), to: .boardFirst)
    keymap.clear(.detailNext)
    keymap.clear(.boardShortcuts)
    keymap.clear(.paletteUp)
    #expect(hints(.board) == ["move down n", "move up k", "open ↩ i"])
    #expect(hints(.task("KAN-1")) == ["close esc", "previous task K"])
    #expect(hints(.session("codex:s1")) == ["close esc", "previous session K"])
    #expect(sheet(.board) == [
      "Move down n", "Move up k", "Move between cards ↓ ↑", "Move between columns h l ← →",
      "First card ⌃A", "Last card G", "Scroll half a page down ⌃F", "Scroll half a page up ⌃U",
      "Open selected card ↩ i", "Open command palette /",
    ])
    #expect(sheet(.detail) == [
      "Previous task or session k", "Scroll half a page down ⌃F", "Scroll half a page up ⌃U", "Close task or session esc",
      "Open command palette /",
    ])
    #expect(sheet(.palette) == [
      "Move selection down ⌃J", "Move selection ↓ ↑", "Next / previous ⌃N ⌃P Tab ⇧Tab",
      "Run selected entry ↩", "Copy resume command ⌘↩", "Close command palette esc",
    ])
  }

  private func configured(_ bindings: [String: Any]) throws -> TemporaryKeymap {
    TemporaryKeymap(stored: ["version": 1, "bindings": bindings])
  }

  private func entry(_ key: String, _ modifiers: [String] = []) -> [String: Any] {
    ["key": key, "modifiers": modifiers]
  }
}
