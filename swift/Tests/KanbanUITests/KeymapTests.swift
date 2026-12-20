import AppKit
import Carbon.HIToolbox
import Foundation
import SwiftUI
import Testing

@testable import KanbanUI

/// A keymap that stores its bindings in memory, so no test touches the app's domain.
@MainActor
final class TemporaryKeymap {
  private final class Counter { var count = 0 }

  let defaults = MemoryDefaults()
  let keymap: Keymap
  private let changes = Counter()
  var writes: Int { changes.count }

  init(stored: Any? = nil) {
    if let stored { defaults.set(stored, forKey: Keymap.defaultsKey) }
    keymap = Keymap(defaults: defaults) { [changes] in changes.count += 1 }
  }

  var stored: NSDictionary? { defaults.dictionary(forKey: Keymap.defaultsKey).map(NSDictionary.init) }

  func reopened() -> Keymap { Keymap(defaults: defaults) }
}

private let shiftCommandT = KeyChord("t", [.shift, .command])

@MainActor
@Suite struct KeymapTests {
  @Test func theDefaultsAreTodaysKeysAndPassTheirOwnRules() throws {
    let keymap = TemporaryKeymap()
    #expect(
      KeyAction.allCases.filter { $0.scopes.contains(.app) }.map(keymap.keymap.display)
        == [
          "⌘K", "⌘N", "⌘R", "⌥⌘1", "⌥⌘2", "⌥⌘3", "⌥⌘4", "⌥⌘5", "⌥⌘6", "⌘0", "⌘1", "⌘2", "⌘3", "⌘4", "⌘5", "⌘6",
          "⌘7", "⌘8", "⌘9", "⌘[", "⌘]", "⌘,", "⌘O",
        ])
    #expect(keymap.keymap.display(.nextProject) == "⌃Tab")
    #expect(keymap.keymap.display(.previousProject) == "⌃⇧Tab")
    #expect(KeyAction.allCases.filter(\.isFixed) == [.settings, .openBoard])
    #expect(KeyAction.allCases.filter { $0.defaultBinding == nil } == [.globalCommandPalette])
    for action in KeyAction.allCases {
      guard let chord = action.defaultChord else { continue }
      #expect(keymap.keymap.refusal(for: chord, binding: action) == nil, "\(action)")
    }
    #expect(keymap.stored == nil)
  }

  /// The page keys and the project keys take ⌥⌘ and ⌘ with every digit, which macOS and the menu bar leave free.
  @Test func theDigitChordsCollideWithNothing() {
    for digit in "0123456789" {
      for chord in [KeyChord(digit), KeyChord(digit, .optionCommand)] {
        #expect(!KeyChord.reservedBySystem.contains(chord), "\(chord.display)")
        #expect(chord.menuItem(typing: nil) == nil, "\(chord.display)")
      }
    }
  }

  /// Shift-Tab types the back-tab character, so ⌃⇧Tab reads as Tab with Shift on every page.
  @Test func controlTabAndControlShiftTabStepThroughTheProjectsOnEveryPage() {
    let keymap = TemporaryKeymap().keymap
    let controlTab = ShortcutPress(key: .tab, characters: "\t", modifiers: .control)
    let controlShiftTab = ShortcutPress(key: .backTab, characters: "\u{19}", modifiers: [.control, .shift])
    let controlShiftTabAsTab = ShortcutPress(key: .tab, characters: "\u{19}", modifiers: [.control, .shift])
    for scope in [KeyScope.board, .list, .detail] {
      #expect(keymap.action(for: controlTab, in: scope) == .nextProject)
      #expect(keymap.action(for: controlShiftTab, in: scope) == .previousProject)
      #expect(keymap.action(for: controlShiftTabAsTab, in: scope) == .previousProject)
    }
    #expect(keymap.action(for: ShortcutPress(key: .tab, characters: "\t"), in: .board) == nil)
    #expect(keymap.action(for: ShortcutPress(key: .tab, characters: "\t", modifiers: .control), in: .palette) == nil)
    let held = ShortcutPress(key: .tab, characters: "\t", modifiers: .control, phase: .repeat)
    #expect(keymap.action(for: held, in: .board) == nil)
  }

  /// Only the window's key monitor sees ⌃Tab, and it handles only the project keys.
  @Test func onlyTheProjectKeysTakeATabChord() {
    let keymap = TemporaryKeymap().keymap
    #expect(keymap.refusal(for: KeyChord("\t", .control), binding: .boardOpen) == .unsupportedKey)
    #expect(keymap.refusal(for: KeyChord("\t", [.control, .option]), binding: .nextProject) == .unsupportedKey)
    #expect(keymap.refusal(for: KeyChord("\t", []), binding: .nextProject) == .unsupportedKey)
    #expect(keymap.refusal(for: KeyChord("\t", .control), binding: .previousProject) == .usedBy(.nextProject))
    #expect(keymap.bind(KeyChord("]", []), to: .nextProject) == nil)
    #expect(keymap.bind(KeyChord("\t", .control), to: .previousProject) == nil)
    #expect(keymap.display(.previousProject) == "⌃Tab")
  }

  @Test func shiftedAndUppercaseLettersStoreTheBaseLetterWithShift() {
    let shiftG = KeyChord("g", [.shift])
    #expect(KeyChord("G", []) == shiftG)
    #expect(KeyChord(characters: "G", flags: []) == shiftG)
    #expect(KeyChord(characters: "G", flags: .shift) == shiftG)
    #expect(KeyChord(characters: "g", flags: .shift) == shiftG)
    #expect(KeyChord("Z") == KeyChord("z", [.shift, .command]))
    #expect(KeyChord(characters: "", flags: .command) == nil)
    #expect(KeyChord(characters: "gg", flags: .command) == nil)
    #expect(shiftG.display == "⇧G")
    #expect(KeyChord("t", [.command, .shift, .option, .control]).display == "⌃⌥⇧⌘T")
    #expect(shiftCommandT.spoken == "Shift Command T")
  }

  @Test func capsLockNeverTakesPartInAChord() throws {
    #expect(KeyChord(characters: "G", flags: .capsLock) == KeyChord("g", []))
    #expect(KeyChord(characters: "K", flags: [.capsLock, .command]) == KeyChord("k"))
    #expect(KeyChord(characters: "G", flags: [.capsLock, .shift, .command]) == KeyChord("g", [.shift, .command]))
    #expect(KeyChord(characters: "k", flags: [.command, .function, .numericPad]) == KeyChord("k"))

    let plain = try #require(KeyChord(event: try keyEvent(kVK_ANSI_G, "g", .command)))
    #expect(plain.modifiers == .command)
    #expect(try KeyChord(event: keyEvent(kVK_ANSI_G, "G", [.command, .capsLock])) == plain)
    #expect(
      try KeyChord(event: keyEvent(kVK_ANSI_G, "G", [.command, .shift])) == KeyChord(plain.key, [.shift, .command]))
  }

  @Test func eachScopeHasItsOwnModifierRule() {
    #expect(KeyScope.app.refusal(for: KeyChord("k", [])) == .needsCommand)
    #expect(KeyScope.app.refusal(for: KeyChord("k", .control)) == .needsCommand)
    #expect(KeyScope.app.refusal(for: KeyChord("k", [.option, .command])) == nil)
    for scope in [KeyScope.board, .detail] {
      #expect(scope.refusal(for: KeyChord("j", [])) == nil)
      #expect(scope.refusal(for: KeyChord("d", .control)) == nil)
      #expect(scope.refusal(for: KeyChord("j", [.option, .shift])) == nil)
      #expect(scope.refusal(for: KeyChord("j", .command)) == .noCommand)
      #expect(scope.refusal(for: KeyChord("!", [.shift, .command])) == .noCommand)
    }
    #expect(KeyScope.palette.refusal(for: KeyChord("j", .control)) == nil)
    #expect(KeyScope.palette.refusal(for: KeyChord("j", [.control, .shift])) == nil)
    #expect(KeyScope.palette.refusal(for: KeyChord("j", [.control, .option])) == .needsControl)
    #expect(KeyScope.palette.refusal(for: KeyChord("j", .command)) == .needsControl)
    #expect(KeyScope.palette.refusal(for: KeyChord("j", [])) == .needsControl)
  }

  @Test func appCommandsRefuseSystemMenuAndUnrecordableChords() throws {
    let keymap = TemporaryKeymap()
    let refusal = { (chord: KeyChord) in keymap.keymap.refusal(for: chord, binding: .newTask) }
    #expect(refusal(KeyChord("t", [])) == .needsCommand)
    #expect(refusal(KeyChord("q")) == .reservedBySystem)
    #expect(refusal(KeyChord("h", [.option, .command])) == .reservedBySystem)
    #expect(refusal(KeyChord("4", [.shift, .command])) == .reservedBySystem)
    #expect(refusal(KeyChord(" ")) == .reservedBySystem)
    #expect(refusal(KeyChord("c")) == .usedByMenu("Copy"))
    #expect(refusal(KeyChord("Z")) == .usedByMenu("Redo"))
    #expect(refusal(KeyChord("w", [.option, .command])) == .usedByMenu("Close All"))
    #expect(refusal(KeyChord("m", [.option, .command])) == .usedByMenu("Minimize All"))
    #expect(
      keymap.keymap.refusal(for: KeyChord("/", [.shift, .command]), typing: "?", binding: .newTask)
        == .usedByMenu("Help"))
    #expect(refusal(KeyChord("\r")) == .unsupportedKey)
    #expect(refusal(KeyChord("\u{F700}")) == .unsupportedKey)
    #expect(refusal(shiftCommandT) == nil)
  }

  /// AppKit matches menu items by the character a key types with Shift, and layouts put `?` on
  /// different keys.
  @Test func menuItemsMatchTheCharacterTheKeyTypes() {
    let shiftCommand: KeyModifiers = [.shift, .command]
    #expect(KeyChord("/", shiftCommand).menuItem(typing: "?") == "Help")
    #expect(KeyChord(",", shiftCommand).menuItem(typing: "?") == "Help")
    #expect(KeyChord("ß", shiftCommand).menuItem(typing: "?") == "Help")
    #expect(KeyChord(",", shiftCommand).menuItem(typing: "<") == nil)
    #expect(KeyChord("/", [.option, .shift, .command]).menuItem(typing: "?") == nil)
    #expect(KeyChord("z", shiftCommand).menuItem(typing: "Z") == "Redo")
    #expect(KeyChord("z", .command).menuItem(typing: "z") == "Undo")
    #expect(KeyChord("t", shiftCommand).menuItem(typing: "T") == nil)
  }

  @Test func aChordInUseIsRefusedUntilReplaceMovesItInOneWrite() throws {
    let keymap = TemporaryKeymap()
    let commandR = KeyChord("r")

    #expect(keymap.keymap.bind(commandR, to: .newTask) == .usedBy(.refresh))
    #expect(keymap.keymap.chord(for: .newTask) == KeyChord("n"))
    #expect(keymap.keymap.chord(for: .refresh) == commandR)
    #expect(keymap.writes == 0)

    #expect(keymap.keymap.bind(commandR, to: .newTask, replacing: true) == nil)
    #expect(keymap.writes == 1)
    #expect(keymap.keymap.chord(for: .newTask) == commandR)
    #expect(keymap.keymap.chord(for: .refresh) == nil)
    let reopened = keymap.reopened()
    #expect(reopened.chord(for: .newTask) == commandR)
    #expect(reopened.chord(for: .refresh) == nil)

    #expect(keymap.keymap.refusal(for: commandR, binding: .refresh) == .usedBy(.newTask))
    #expect(keymap.keymap.refusal(for: commandR, binding: .newTask) == nil)
  }

  @Test func replaceNeverTakesAFixedOrRuleBreakingChord() throws {
    let keymap = TemporaryKeymap()
    #expect(keymap.keymap.bind(KeyChord(","), to: .newTask, replacing: true) == .usedBy(.settings))
    #expect(keymap.keymap.bind(KeyChord("o"), to: .refresh, replacing: true) == .usedBy(.openBoard))
    #expect(keymap.keymap.bind(KeyChord("c"), to: .refresh, replacing: true) == .usedByMenu("Copy"))
    #expect(ChordRefusal.usedBy(.settings).replaceable == nil)
    #expect(ChordRefusal.usedBy(.refresh).replaceable == .refresh)
    #expect(keymap.writes == 0)
    #expect(KeyAction.allCases.allSatisfy(keymap.keymap.isDefault))
  }

  @Test func overridesRoundTripAsAVersionedValueThatHoldsOnlyChanges() throws {
    let keymap = TemporaryKeymap()
    keymap.keymap.bind(shiftCommandT, to: .newTask)
    keymap.keymap.clear(.refresh)
    #expect(
      keymap.stored
        == [
          "version": 1,
          "bindings": ["app.newTask": ["key": "t", "modifiers": ["shift", "command"]], "app.refresh": "none"],
        ])

    let reopened = keymap.reopened()
    #expect(reopened.chord(for: .newTask) == shiftCommandT)
    #expect(reopened.chord(for: .refresh) == nil)
    #expect(reopened.isDefault(.back))
    #expect(reopened.isCustomized)

    reopened.bind(KeyChord("n"), to: .newTask)
    reopened.bind(KeyChord("r"), to: .refresh)
    #expect(keymap.stored == nil)
    #expect(!reopened.isCustomized)
  }

  @Test func resetAllRestoresEveryDefault() throws {
    let keymap = TemporaryKeymap()
    keymap.keymap.bind(KeyChord("r"), to: .newTask, replacing: true)
    keymap.keymap.clear(.back)
    keymap.keymap.resetAll()
    #expect(KeyAction.allCases.allSatisfy(keymap.keymap.isDefault))
    #expect(keymap.stored == nil)
  }

  @Test func entriesThisVersionDoesNotEditSurviveEveryWrite() throws {
    let unknown: [String: Any] = [
      "board.futureAction": ["key": "j", "modifiers": ["control"]],
      "palette.next": "none",
      "app.settings": ["key": "p", "modifiers": ["command"]],
    ]
    let keymap = TemporaryKeymap(stored: ["version": 1, "bindings": unknown] as [String: Any])
    #expect(keymap.keymap.chord(for: .settings) == KeyChord(","))

    keymap.keymap.clear(.refresh)
    var expected = unknown
    expected["app.refresh"] = "none"
    #expect(keymap.stored == ["version": 1, "bindings": expected])

    keymap.keymap.resetAll()
    #expect(keymap.stored == ["version": 1, "bindings": unknown])
  }

  @Test func corruptOrNewerValuesReadAsDefaults() throws {
    let values: [Any] = [
      "garbage", 42, ["version": "1"], ["version": 1], ["version": 1, "bindings": "none"] as [String: Any],
      ["version": 2, "bindings": ["app.newTask": ["key": "t", "modifiers": ["command"]]]] as [String: Any],
      [
        "version": 1,
        "bindings": [
          "app.newTask": ["key": "", "modifiers": ["command"]],
          "app.refresh": ["key": "t", "modifiers": ["hyper"]],
          "app.back": ["key": "tt", "modifiers": ["command"]],
          "app.forward": 7,
        ] as [String: Any],
      ] as [String: Any],
    ]
    for value in values {
      let keymap = TemporaryKeymap(stored: value)
      #expect(KeyAction.allCases.allSatisfy(keymap.keymap.isDefault), "\(value)")
    }

    let newer = TemporaryKeymap(stored: ["version": 2, "bindings": ["app.newTask": "none"]] as [String: Any])
    newer.keymap.clear(.refresh)
    #expect(newer.stored == ["version": 1, "bindings": ["app.refresh": "none"]])
  }

  @Test func storedOverridesFallBackForARuleOrAnotherOverrideAndKeepTheirChordsOverDefaults() throws {
    let defaults = ["⌘N", "⌘R", "⌘K", "⌘[", "⌘,"]
    func load(_ bindings: [String: Any]) throws -> [String?] {
      let keymap = TemporaryKeymap(stored: ["version": 1, "bindings": bindings] as [String: Any])
      return [KeyAction.newTask, .refresh, .commandPalette, .back, .settings].map(keymap.keymap.display)
    }
    func entry(_ key: String, _ modifiers: [String] = ["command"]) -> [String: Any] {
      ["key": key, "modifiers": modifiers]
    }

    let shiftT = entry("t", ["shift", "command"])
    #expect(try load(["app.newTask": entry("r")]) == ["⌘R", nil, "⌘K", "⌘[", "⌘,"])
    #expect(try load(["app.newTask": shiftT, "app.refresh": shiftT]) == defaults)
    #expect(try load(["app.newTask": entry("r"), "app.refresh": entry("n")]) == ["⌘R", "⌘N", "⌘K", "⌘[", "⌘,"])
    #expect(try load(["app.refresh": entry("c"), "app.newTask": entry("r")]) == ["⌘R", nil, "⌘K", "⌘[", "⌘,"])
    #expect(try load(["app.commandPalette": "none", "app.back": entry("k")]) == ["⌘N", "⌘R", nil, "⌘K", "⌘,"])
    #expect(try load(["app.newTask": entry("t", [])]) == defaults)
    #expect(try load(["app.settings": entry("p")]) == defaults)
  }

  /// ⌘3 bound to New Task before the favorite keys existed keeps it from Go to favorite project 3, and a later write
  /// must not store that favorite as cleared, so it gets ⌘3 back once New Task lets go.
  @Test func aDefaultThatAStoredBindingDisplacesIsNotStoredAsCleared() throws {
    let commandThree = ["key": "3", "modifiers": ["command"]] as [String: Any]
    let temporary = TemporaryKeymap(stored: ["version": 1, "bindings": ["app.newTask": commandThree]] as [String: Any])
    let keymap = temporary.keymap
    #expect(keymap.display(.newTask) == "⌘3")
    #expect(keymap.display(.showFavorite3) == nil)

    #expect(keymap.bind(shiftCommandT, to: .refresh) == nil)
    let written = try #require(temporary.stored?["bindings"] as? [String: Any])
    #expect(written["app.showFavorite3"] == nil)
    #expect(temporary.reopened().display(.showFavorite3) == nil)

    #expect(keymap.bind(KeyChord("n"), to: .newTask) == nil)
    #expect(temporary.reopened().display(.showFavorite3) == "⌘3")

    keymap.clear(.showFavorite4)
    #expect(keymap.bind(KeyChord("4"), to: .newTask) == nil)
    #expect(keymap.bind(KeyChord("n"), to: .newTask) == nil)
    #expect(temporary.reopened().display(.showFavorite4) == nil, "a clear the user made stays")

    let cleared = TemporaryKeymap(stored: ["version": 1, "bindings": ["app.newTask": commandThree]] as [String: Any])
    cleared.keymap.clear(.showFavorite3)
    #expect((cleared.stored?["bindings"] as? [String: Any])?["app.showFavorite3"] as? String == "none")
  }

  @Test func helpAndShortcutsFollowTheEffectiveBinding() throws {
    let keymap = TemporaryKeymap()
    #expect(keymap.keymap.help("Refresh", for: .refresh) == "Refresh (⌘R)")
    #expect(keymap.keymap.keyboardShortcut(for: .refresh) == KeyboardShortcut("r"))

    keymap.keymap.bind(shiftCommandT, to: .refresh)
    #expect(keymap.keymap.help("Refresh", for: .refresh) == "Refresh (⇧⌘T)")
    #expect(
      keymap.keymap.keyboardShortcut(for: .refresh)
        == KeyboardShortcut("t", modifiers: [.shift, .command], localization: .custom))

    keymap.keymap.clear(.refresh)
    #expect(keymap.keymap.help("Refresh", for: .refresh) == "Refresh")
    #expect(keymap.keymap.keyboardShortcut(for: .refresh) == nil)
  }

  @Test func theShortcutsSheetSplitsAGroupOnceOneOfItsKeysChanges() throws {
    let keymap = TemporaryKeymap()
    func rows(_ actions: [KeyAction]) -> [String] {
      KeyboardShortcutsView.rows("Back / forward", actions, keymap: keymap.keymap)
        .map { ([$0.title] + $0.keys).joined(separator: " ") }
    }
    #expect(rows([.back, .forward]) == ["Back / forward ⌘[ ⌘]"])

    keymap.keymap.clear(.back)
    #expect(rows([.back, .forward]) == ["Back", "Forward ⌘]"])

    keymap.keymap.bind(shiftCommandT, to: .back)
    #expect(rows([.back, .forward]) == ["Back ⇧⌘T", "Forward ⌘]"])

    keymap.keymap.clear(.refresh)
    #expect(rows([.refresh]) == ["Back / forward"])
  }
}

/// `ignoringModifiers` is what the key types with Shift alone, such as `d` for ⌃D.
@MainActor
func keyEvent(
  _ keyCode: Int, _ characters: String, _ flags: NSEvent.ModifierFlags, ignoringModifiers: String? = nil,
  repeat: Bool = false
) throws -> NSEvent {
  try #require(
    NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
      characters: characters, charactersIgnoringModifiers: ignoringModifiers ?? characters, isARepeat: `repeat`,
      keyCode: UInt16(keyCode)))
}
