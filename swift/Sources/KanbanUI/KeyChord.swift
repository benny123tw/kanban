import AppKit
import SwiftUI

public struct KeyModifiers: OptionSet, Hashable, Sendable {
  public let rawValue: Int
  public init(rawValue: Int) { self.rawValue = rawValue }

  public static let control = Self(rawValue: 1 << 0)
  public static let option = Self(rawValue: 1 << 1)
  public static let shift = Self(rawValue: 1 << 2)
  public static let command = Self(rawValue: 1 << 3)
  public static let optionCommand: Self = [.option, .command]

  /// In the order macOS draws them. The names are the stored form, so renaming one loses stored
  /// bindings.
  static let ordered: [(modifier: KeyModifiers, symbol: String, name: String)] = [
    (.control, "⌃", "control"), (.option, "⌥", "option"), (.shift, "⇧", "shift"), (.command, "⌘", "command"),
  ]

  init(_ flags: NSEvent.ModifierFlags) {
    self = []
    if flags.contains(.control) { insert(.control) }
    if flags.contains(.option) { insert(.option) }
    if flags.contains(.shift) { insert(.shift) }
    if flags.contains(.command) { insert(.command) }
  }

  init(_ flags: EventModifiers) {
    self = []
    if flags.contains(.control) { insert(.control) }
    if flags.contains(.option) { insert(.option) }
    if flags.contains(.shift) { insert(.shift) }
    if flags.contains(.command) { insert(.command) }
  }

  var eventModifiers: EventModifiers {
    var modifiers: EventModifiers = []
    if contains(.control) { modifiers.insert(.control) }
    if contains(.option) { modifiers.insert(.option) }
    if contains(.shift) { modifiers.insert(.shift) }
    if contains(.command) { modifiers.insert(.command) }
    return modifiers
  }
}

struct ShortcutPress {
  let key: KeyEquivalent
  let characters: String
  let modifiers: EventModifiers
  let phase: KeyPress.Phases

  init(key: KeyEquivalent, characters: String, modifiers: EventModifiers = [], phase: KeyPress.Phases = .down) {
    self.key = key
    self.characters = characters
    self.modifiers = modifiers
    self.phase = phase
  }

  init(_ press: KeyPress) {
    self.init(key: press.key, characters: press.characters, modifiers: press.modifiers, phase: press.phase)
  }

  /// Keeps the keypad and Fn flags, as `KeyPress` does, so `chord(in:)` drops the same keys for a
  /// recording as for the board.
  init?(_ event: NSEvent) {
    guard let characters = event.characters, let base = event.charactersIgnoringModifiers?.first else { return nil }
    let flags = event.modifierFlags
    var modifiers = KeyModifiers(flags).eventModifiers
    if flags.contains(.numericPad) { modifiers.insert(.numericPad) }
    if flags.contains(.function) { modifiers.insert(.function) }
    self.init(
      key: KeyEquivalent(base), characters: characters, modifiers: modifiers, phase: event.isARepeat ? .repeat : .down)
  }

  var hasShortcutModifiers: Bool { !modifiers.isDisjoint(with: [.command, .control, .option]) }

  func chord(in scope: KeyScope) -> KeyChord? {
    guard modifiers.isSubset(of: [.control, .option, .shift, .command, .capsLock]) else { return nil }
    let modifiers = KeyModifiers(modifiers)
    if scope.isPage, !hasShortcutModifiers {
      switch characters {
      case "?": return .questionMark
      case "/": return KeyChord("/", [])
      default: break
      }
    }
    // Shift-Tab types the back-tab character, and a binding stores it as Tab with Shift.
    let base = key == .backTab ? "\t" : key.character
    let chord = KeyChord(base.lowercased().first ?? base, modifiers)
    if scope.isPage, chord == .questionMark {
      // On layouts where this chord types another symbol, it must not open the shortcuts sheet.
      return nil
    }
    return chord
  }
}

/// The key is what it types without Shift, so Shift is always explicit. `G` is `g` with Shift.
public struct KeyChord: Hashable, Sendable {
  public let key: Character
  public let modifiers: KeyModifiers

  /// The board and task detail match `?` by the character it types, and store it as ⇧/ whatever
  /// the layout.
  static let questionMark = KeyChord("/", .shift)

  public init(_ key: Character, _ modifiers: KeyModifiers = .command) {
    if key.isUppercase, let lower = key.lowercased().first, lower != key {
      self.key = lower
      self.modifiers = modifiers.union(.shift)
    } else {
      self.key = key
      self.modifiers = modifiers
    }
  }

  /// Caps Lock makes AppKit report an uppercase letter without Shift, and it never adds Shift.
  init?(characters: String, flags: NSEvent.ModifierFlags) {
    guard characters.count == 1, var key = characters.first else { return nil }
    if flags.contains(.capsLock), !flags.contains(.shift) { key = key.lowercased().first ?? key }
    self.init(key, KeyModifiers(flags))
  }

  /// The layout's Command table gives the key without Shift or Caps Lock, and gives the Latin
  /// letters that ⌘ shortcuts use on layouts such as Russian. It turns arrows and other function
  /// keys into control characters, so those keep the character AppKit gives them.
  init?(event: NSEvent) {
    let functionKey = event.modifierFlags.contains(.function) ? event.charactersIgnoringModifiers : nil
    guard
      let characters = functionKey ?? event.characters(byApplyingModifiers: .command)
        ?? event.charactersIgnoringModifiers
    else { return nil }
    self.init(characters: characters, flags: event.modifierFlags)
  }

  /// ⌃Tab or ⌃⇧Tab. Tab and ⇧Tab move focus, and other modifiers with Tab belong to the system.
  var isTabChord: Bool { key == "\t" && (modifiers == .control || modifiers == [.control, .shift]) }

  var isRecordable: Bool {
    let functionKeys: ClosedRange<UInt32> = 0xF700...0xF8FF
    return !key.isWhitespace
      && !key.unicodeScalars.contains { $0.properties.generalCategory == .control || functionKeys.contains($0.value) }
  }

  public var display: String {
    KeyModifiers.ordered.filter { modifiers.contains($0.modifier) }.map(\.symbol).joined() + keyName
  }

  /// VoiceOver reads ⌘ and ⇧ as symbol names, so announcements spell the modifiers out.
  public var spoken: String {
    let name = key == "/" ? "Slash" : keyName
    return (KeyModifiers.ordered.filter { modifiers.contains($0.modifier) }.map { $0.name.capitalized } + [name])
      .joined(separator: " ")
  }

  private var keyName: String {
    switch key {
    case " ": "Space"
    case "\t": "Tab"
    case "\r": "Return"
    case "\u{1B}": "Esc"
    case "\u{3}": "Enter"
    case "\u{7F}": "Delete"
    case "\u{F700}": "↑"
    case "\u{F701}": "↓"
    case "\u{F702}": "←"
    case "\u{F703}": "→"
    case "\u{F728}": "Forward Delete"
    case "\u{F729}": "Home"
    case "\u{F72B}": "End"
    case "\u{F72C}": "Page Up"
    case "\u{F72D}": "Page Down"
    default:
      if let scalar = key.unicodeScalars.first?.value, (0xF704...0xF726).contains(scalar) {
        "F\(scalar - 0xF703)"
      } else {
        String(key).uppercased()
      }
    }
  }
}
