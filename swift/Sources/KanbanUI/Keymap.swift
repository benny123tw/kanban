import Foundation
import Observation
import SwiftUI

/// Bindings in overlapping scopes can't share a chord.
public enum KeyScope: Sendable {
  case app
  case board, detail
  /// The command palette's search field, which types bare keys.
  case palette

  func overlaps(_ other: KeyScope) -> Bool { self == other || self == .app || other == .app }

  func refusal(for chord: KeyChord) -> ChordRefusal? {
    switch self {
    case .app: chord.modifiers.contains(.command) ? nil : .needsCommand
    case .board, .detail: nil
    case .palette: chord.modifiers == .control || chord.modifiers == [.control, .shift] ? nil : .needsControl
    }
  }
}

/// The keymap's table. Every view and menu that shows or handles one of these keys reads it
/// through `Keymap`.
public enum KeyAction: String, CaseIterable, Sendable {
  case commandPalette = "app.commandPalette"
  case newTask = "app.newTask"
  case refresh = "app.refresh"
  case showBoard = "app.showBoard"
  case showNeedsYou = "app.showNeedsYou"
  case showWorking = "app.showWorking"
  case showWaiting = "app.showWaiting"
  case showDone = "app.showDone"
  case back = "app.back"
  case forward = "app.forward"
  case settings = "app.settings"
  case openBoard = "app.openBoard"

  private var entry: (title: String, scope: KeyScope, chord: KeyChord, fixed: Bool) {
    switch self {
    case .commandPalette: ("Command Palette", .app, KeyChord("k"), false)
    case .newTask: ("New Task", .app, KeyChord("n"), false)
    case .refresh: ("Refresh", .app, KeyChord("r"), false)
    case .showBoard: ("Go to \(BoardSection.board.title)", .app, KeyChord("1"), false)
    case .showNeedsYou: ("Go to \(BoardSection.needsYou.title)", .app, KeyChord("2"), false)
    case .showWorking: ("Go to \(BoardSection.working.title)", .app, KeyChord("3"), false)
    case .showWaiting: ("Go to \(BoardSection.waiting.title)", .app, KeyChord("4"), false)
    case .showDone: ("Go to \(BoardSection.done.title)", .app, KeyChord("5"), false)
    case .back: ("Back", .app, KeyChord("["), false)
    case .forward: ("Forward", .app, KeyChord("]"), false)
    case .settings: ("Settings", .app, KeyChord(","), true)
    case .openBoard: ("Open Board from the menu bar", .app, KeyChord("o"), true)
    }
  }

  public var title: String { entry.title }
  public var scope: KeyScope { entry.scope }
  public var defaultChord: KeyChord { entry.chord }
  /// A fixed action keeps its default, and still blocks its chord for the others.
  public var isFixed: Bool { entry.fixed }
}

extension BoardSection {
  var keyAction: KeyAction {
    switch self {
    case .board: .showBoard
    case .needsYou: .showNeedsYou
    case .working: .showWorking
    case .waiting: .showWaiting
    case .done: .showDone
    }
  }
}

public enum ChordRefusal: Equatable, Sendable {
  case needsCommand
  case needsControl
  case unsupportedKey
  case reservedBySystem
  case usedByMenu(String)
  case usedBy(KeyAction)

  public var replaceable: KeyAction? {
    if case .usedBy(let action) = self, !action.isFixed { action } else { nil }
  }

  func message(_ chord: String) -> String {
    switch self {
    case .needsCommand: "Shortcuts that work anywhere need the Command key."
    case .needsControl: "Palette shortcuts need Control, and may add Shift."
    case .unsupportedKey: "\(chord) can’t be used as a shortcut."
    case .reservedBySystem: "\(chord) is reserved by macOS."
    case .usedByMenu(let item): "\(chord) is used by \(item) in the menu bar."
    case .usedBy(let action): "\(chord) is used by \(action.title)."
    }
  }
}

extension KeyChord {
  /// Chords that macOS takes before the app sees them, or that keep their system meaning.
  /// People can change macOS shortcuts, so this list can't be complete.
  static let reservedBySystem: Set<KeyChord> = [
    KeyChord("q"), KeyChord("w"), KeyChord("h"), KeyChord("h", [.option, .command]), KeyChord("m"),
    KeyChord("\t"), KeyChord(" "), KeyChord("`"), KeyChord("\u{1B}", [.option, .command]),
    KeyChord("q", [.control, .command]), KeyChord("f", [.control, .command]),
    KeyChord("3", [.shift, .command]), KeyChord("4", [.shift, .command]), KeyChord("5", [.shift, .command]),
  ]

  /// The key equivalents that SwiftUI and AppKit add to Kanban's menu bar outside the keymap,
  /// as AppKit stores them: the character, and the modifiers other than the Shift that typing it
  /// takes. A new menu item with a key equivalent belongs here, or a recording could take its chord.
  static let usedByMenu: [KeyChord: String] = [
    KeyChord("z"): "Undo", KeyChord("z", [.shift, .command]): "Redo", KeyChord("x"): "Cut",
    KeyChord("c"): "Copy", KeyChord("v"): "Paste", KeyChord("a"): "Select All",
    KeyChord(" ", [.control, .command]): "Emoji & Symbols", KeyChord("w", [.option, .command]): "Close All",
    KeyChord("m", [.option, .command]): "Minimize All", KeyChord("s", [.option, .command]): "Toggle Sidebar",
    KeyChord("?"): "Help",
  ]

  /// AppKit matches a menu item against the character the key types with Shift, so where Shift
  /// and comma type `?`, ⇧⌘, runs Help. `typed` is that character, read from the key press.
  func menuItem(typing typed: Character?) -> String? {
    if let item = Self.usedByMenu[self] { return item }
    guard let typed, modifiers.contains(.shift) else { return nil }
    return Self.usedByMenu[KeyChord(typed, modifiers.subtracting(.shift))]
  }
}

@MainActor @Observable
public final class Keymap {
  public static let defaultsKey = "keyBindings"

  /// The effective chords. A cleared action has none.
  private var chords: [KeyAction: KeyChord]
  /// Stored entries this version doesn't edit, written back unchanged.
  @ObservationIgnored private var preserved: [String: Any]
  private let defaults: UserDefaults
  private let didChange: @MainActor () -> Void

  public init(defaults: UserDefaults = .standard, didChange: @escaping @MainActor () -> Void = {}) {
    let stored = KeyBindingsStorage.decode(defaults.object(forKey: Self.defaultsKey))
    chords = Self.resolve(stored.overrides)
    preserved = stored.preserved
    self.defaults = defaults
    self.didChange = didChange
  }

  public func chord(for action: KeyAction) -> KeyChord? { chords[action] }

  public func display(_ action: KeyAction) -> String? { chords[action]?.display }

  func help(_ title: String, for action: KeyAction) -> String {
    display(action).map { "\(title) (\($0))" } ?? title
  }

  public func keyboardShortcut(for action: KeyAction) -> KeyboardShortcut? {
    guard let chord = chords[action] else { return nil }
    // A default keeps SwiftUI's remapping for layouts that move keys such as [ and ]. A recorded
    // chord already comes from the user's layout.
    return KeyboardShortcut(
      KeyEquivalent(chord.key), modifiers: chord.modifiers.eventModifiers,
      localization: chord == action.defaultChord ? .automatic : .custom)
  }

  public func isDefault(_ action: KeyAction) -> Bool { chords[action] == action.defaultChord }

  public var isCustomized: Bool { !KeyAction.allCases.allSatisfy(isDefault) }

  /// `typed` is the character the key types with Shift and no other modifier, when the chord
  /// comes from a key press.
  public func refusal(for chord: KeyChord, typing typed: Character? = nil, binding action: KeyAction)
    -> ChordRefusal?
  {
    if let refusal = Self.ruleRefusal(chord, typing: typed, for: action) { return refusal }
    return Self.owner(of: chord, besides: action, in: chords).map(ChordRefusal.usedBy)
  }

  /// With `replacing`, a chord that an editable action holds moves in the same write that
  /// clears that action.
  @discardableResult
  public func bind(_ chord: KeyChord, to action: KeyAction, replacing: Bool = false) -> ChordRefusal? {
    precondition(!action.isFixed, "\(action) is fixed")
    var updated = chords
    if let refusal = refusal(for: chord, binding: action) {
      guard replacing, let other = refusal.replaceable else { return refusal }
      updated[other] = nil
    }
    updated[action] = chord
    commit(updated)
    return nil
  }

  public func clear(_ action: KeyAction) {
    precondition(!action.isFixed, "\(action) is fixed")
    var updated = chords
    updated[action] = nil
    commit(updated)
  }

  public func resetAll() { commit(Self.defaultChords) }

  private func commit(_ updated: [KeyAction: KeyChord]) {
    guard updated != chords else { return }
    chords = updated
    if let value = KeyBindingsStorage.encode(chords, preserving: preserved) {
      defaults.set(value, forKey: Self.defaultsKey)
    } else {
      defaults.removeObject(forKey: Self.defaultsKey)
    }
    didChange()
  }

  static let defaultChords = Dictionary(uniqueKeysWithValues: KeyAction.allCases.map { ($0, $0.defaultChord) })

  static func ruleRefusal(_ chord: KeyChord, typing typed: Character? = nil, for action: KeyAction) -> ChordRefusal? {
    if KeyChord.reservedBySystem.contains(chord) { return .reservedBySystem }
    if let item = chord.menuItem(typing: typed) { return .usedByMenu(item) }
    if let refusal = action.scope.refusal(for: chord) { return refusal }
    return chord.isRecordable ? nil : .unsupportedKey
  }

  private static func owner(of chord: KeyChord, besides action: KeyAction, in chords: [KeyAction: KeyChord])
    -> KeyAction?
  {
    KeyAction.allCases.first { $0 != action && $0.scope.overlaps(action.scope) && chords[$0] == chord }
  }

  /// Stored overrides that break a rule, or that share a chord with another action, fall back to
  /// their defaults. Every conflicting override falls back together, so the result doesn't
  /// depend on the order the entries were read in.
  static func resolve(_ overrides: [KeyAction: KeyChord?]) -> [KeyAction: KeyChord] {
    var accepted = overrides.filter { action, chord in
      !action.isFixed && chord.map { ruleRefusal($0, for: action) == nil } ?? true
    }
    while true {
      var chords = defaultChords
      for (action, chord) in accepted { chords[action] = chord }
      let conflicting = accepted.keys.filter { action in
        chords[action].map { owner(of: $0, besides: action, in: chords) != nil } ?? false
      }
      if conflicting.isEmpty { return chords }
      for action in conflicting { accepted.removeValue(forKey: action) }
    }
  }
}

/// The `keyBindings` value holds overrides only:
/// `["version": 1, "bindings": [actionID: ["key": "t", "modifiers": ["shift", "command"]] or "none"]]`.
enum KeyBindingsStorage {
  static let version = 1
  static let cleared = "none"

  static func decode(_ value: Any?) -> (overrides: [KeyAction: KeyChord?], preserved: [String: Any]) {
    guard let value = value as? [String: Any], value["version"] as? Int == version,
      let bindings = value["bindings"] as? [String: Any]
    else { return ([:], [:]) }
    var overrides: [KeyAction: KeyChord?] = [:]
    var preserved: [String: Any] = [:]
    for (id, entry) in bindings {
      guard let action = KeyAction(rawValue: id), !action.isFixed else {
        preserved[id] = entry
        continue
      }
      if entry as? String == cleared {
        overrides.updateValue(nil, forKey: action)
      } else if let chord = chord(from: entry) {
        overrides[action] = chord
      }
    }
    return (overrides, preserved)
  }

  static func encode(_ chords: [KeyAction: KeyChord], preserving preserved: [String: Any]) -> [String: Any]? {
    var bindings = preserved
    for action in KeyAction.allCases where !action.isFixed && chords[action] != action.defaultChord {
      bindings[action.rawValue] = chords[action].map(entry) ?? cleared
    }
    return bindings.isEmpty ? nil : ["version": version, "bindings": bindings]
  }

  private static func entry(_ chord: KeyChord) -> [String: Any] {
    [
      "key": String(chord.key),
      "modifiers": KeyModifiers.ordered.filter { chord.modifiers.contains($0.modifier) }.map(\.name),
    ]
  }

  private static func chord(from entry: Any) -> KeyChord? {
    guard let entry = entry as? [String: Any], let key = entry["key"] as? String, key.count == 1,
      let names = entry["modifiers"] as? [String]
    else { return nil }
    var modifiers: KeyModifiers = []
    for name in names {
      guard let modifier = KeyModifiers.ordered.first(where: { $0.name == name })?.modifier else { return nil }
      modifiers.insert(modifier)
    }
    return key.first.map { KeyChord($0, modifiers) }
  }
}
