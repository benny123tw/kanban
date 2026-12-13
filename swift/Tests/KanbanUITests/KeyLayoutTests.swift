import Carbon.HIToolbox
import Testing

@testable import KanbanUI

/// Reads layouts that ship with macOS without selecting them, so the user's input source never changes.
@MainActor
@Suite(.needsInstalledLayouts)
struct KeyLayoutTests {
  @Test func theLookupFindsTheMainKeyAndSkipsTheKeypad() throws {
    let layout = try #require(KeyLayout(id: abc))
    #expect(layout.keyCode(typingWithCommand: "k") == UInt16(kVK_ANSI_K))
    #expect(layout.keyCode(typingWithCommand: "1") == UInt16(kVK_ANSI_1))
    #expect(layout.keyCode(typingWithCommand: "/") == UInt16(kVK_ANSI_Slash))
    #expect(layout.keyCode(typingWithCommand: "☃") == nil)

    // ABNT2 types / on keypad key 75 and on main key 94, left of the right Shift.
    let abnt2 = try #require(KeyLayout(id: "com.apple.keylayout.Brazilian-ABNT2"))
    #expect(abnt2.keyCode(typingWithCommand: "/") == 94)
  }

  /// Dvorak – QWERTY ⌘ types QWERTY letters with ⌘ and Dvorak letters without it, so the key that
  /// types C with ⌘ types J under Control.
  @Test func pageKeysReadAGlobalChordsKeyWithoutCommand() throws {
    let control: KeyModifiers = .control
    let layout = try #require(KeyLayout(id: abc))
    #expect(layout.pageChord(forKeyOf: KeyChord("c", control)) == KeyChord("c", control))
    let dvorak = try #require(KeyLayout(id: dvorakQwertyCommand))
    #expect(dvorak.pageChord(forKeyOf: KeyChord("c", control)) == KeyChord("j", control))
    #expect(dvorak.pageChord(forKeyOf: KeyChord("c", [.control, .shift])) == KeyChord("j", [.control, .shift]))
    #expect(dvorak.pageChord(forKeyOf: KeyChord("☃", control)) == nil)
  }

  @Test func aDeadKeyStillNamesItsKey() throws {
    let azerty = try #require(KeyLayout(id: "com.apple.keylayout.ABC-AZERTY"))
    #expect(azerty.keyCode(typingWithCommand: "^") == UInt16(kVK_ANSI_LeftBracket))
  }
}

private let abc = "com.apple.keylayout.ABC"
let dvorakQwertyCommand = "com.apple.keylayout.DVORAK-QWERTYCMD"

extension Trait where Self == ConditionTrait {
  /// A sandboxed session may not read input sources, so these tests skip there instead of failing.
  static var needsInstalledLayouts: Self {
    .enabled("needs the installed keyboard layouts") {
      await MainActor.run { KeyLayout(id: abc) != nil && KeyLayout(id: dvorakQwertyCommand) != nil }
    }
  }
}
