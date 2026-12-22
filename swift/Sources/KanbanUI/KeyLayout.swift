import Carbon.HIToolbox
import Foundation

/// A global binding stores the character its key types with ⌘, but Carbon registers a key code.
@MainActor
struct KeyLayout {
  private let data: Data

  static func current() -> KeyLayout? {
    TISCopyCurrentKeyboardLayoutInputSource().flatMap { KeyLayout(source: $0.takeRetainedValue()) }
  }

  init?(id: String) {
    let filter = [kTISPropertyInputSourceID as String: id] as CFDictionary
    guard let sources = TISCreateInputSourceList(filter, true)?.takeRetainedValue() as? [TISInputSource],
      let source = sources.first
    else { return nil }
    self.init(source: source)
  }

  private init?(source: TISInputSource) {
    guard let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else { return nil }
    data = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue() as Data
  }

  /// The recorder refuses keypad keys, so the lookup skips them too.
  func keyCode(typingWithCommand character: Character) -> UInt16? {
    (UInt16(0)..<128).first { keyCode in
      !Self.keypad.contains(Int(keyCode)) && characters(keyCode, modifiers: cmdKey)?.lowercased() == String(character)
    }
  }

  /// Pages and the palette read a key without its modifiers, Shift aside. On a layout such as Dvorak – QWERTY ⌘ that
  /// table differs from the Command table.
  func pageChord(forKeyOf chord: KeyChord) -> KeyChord? {
    guard let keyCode = keyCode(typingWithCommand: chord.key),
      let typed = characters(keyCode, modifiers: chord.modifiers.contains(.shift) ? shiftKey : 0)?
        .lowercased().first
    else { return nil }
    return KeyChord(typed, chord.modifiers)
  }

  private func characters(_ keyCode: UInt16, modifiers: Int) -> String? {
    data.withUnsafeBytes { bytes -> String? in
      guard let layout = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress else { return nil }
      var deadKeyState: UInt32 = 0
      var length = 0
      var characters = [UniChar](repeating: 0, count: 4)
      // Without the mask, a dead key such as ^ on ABC – AZERTY starts a sequence and types nothing.
      let status = UCKeyTranslate(
        layout, keyCode, UInt16(kUCKeyActionDown), UInt32(modifiers >> 8) & 0xFF, UInt32(LMGetKbdType()),
        OptionBits(kUCKeyTranslateNoDeadKeysMask), &deadKeyState, characters.count, &length, &characters)
      return status == noErr ? String(utf16CodeUnits: characters, count: length) : nil
    }
  }

  private static let keypad: Set<Int> = [
    kVK_ANSI_KeypadDecimal, kVK_ANSI_KeypadMultiply, kVK_ANSI_KeypadPlus, kVK_ANSI_KeypadClear,
    kVK_ANSI_KeypadDivide, kVK_ANSI_KeypadEnter, kVK_ANSI_KeypadMinus, kVK_ANSI_KeypadEquals, kVK_ANSI_Keypad0,
    kVK_ANSI_Keypad1, kVK_ANSI_Keypad2, kVK_ANSI_Keypad3, kVK_ANSI_Keypad4, kVK_ANSI_Keypad5, kVK_ANSI_Keypad6,
    kVK_ANSI_Keypad7, kVK_ANSI_Keypad8, kVK_ANSI_Keypad9, kVK_JIS_KeypadComma,
  ]
}
