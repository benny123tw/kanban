import Foundation
import Observation
import SwiftUI

/// Bindings in overlapping scopes can't share a chord.
public enum KeyScope: Hashable, Sendable {
  /// A system-wide hot key, which macOS takes before any app sees the key, Kanban included.
  case global
  case app
  /// The board window's pages: the board, the list pages below it in the sidebar, and a task's or session's detail.
  case board, list, detail
  /// The command palette's search field, which types bare keys.
  case palette

  /// A hot key or a menu command takes its chord before a page or the palette's field sees it.
  private var takesChordFirst: Bool { self == .global || self == .app }

  var isPage: Bool { self == .board || self == .list || self == .detail }

  func overlaps(_ other: KeyScope) -> Bool { self == other || takesChordFirst || other.takesChordFirst }

  func refusal(for chord: KeyChord) -> ChordRefusal? {
    switch self {
    case .global: chord.modifiers.isDisjoint(with: [.command, .option, .control]) ? .needsShortcutModifier : nil
    case .app: chord.modifiers.contains(.command) ? nil : .needsCommand
    case .board, .list, .detail: chord.modifiers.contains(.command) ? .noCommand : nil
    case .palette: chord.modifiers == .control || chord.modifiers == [.control, .shift] ? nil : .needsControl
    }
  }
}

/// The keymap's table. Every view and menu that shows or handles one of these keys reads it
/// through `Keymap`.
public enum KeyAction: String, CaseIterable, Sendable {
  case globalShowBoard = "global.showBoard"
  case globalCommandPalette = "global.commandPalette"

  case commandPalette = "app.commandPalette"
  case newTask = "app.newTask"
  case refresh = "app.refresh"
  case showBoard = "app.showBoard"
  case showNeedsYou = "app.showNeedsYou"
  case showWorking = "app.showWorking"
  case showWaiting = "app.showWaiting"
  case showDone = "app.showDone"
  case showCatchUp = "app.showCatchUp"
  case showAllProjects = "app.showAllProjects"
  case showFavorite1 = "app.showFavorite1"
  case showFavorite2 = "app.showFavorite2"
  case showFavorite3 = "app.showFavorite3"
  case showFavorite4 = "app.showFavorite4"
  case showFavorite5 = "app.showFavorite5"
  case showFavorite6 = "app.showFavorite6"
  case showFavorite7 = "app.showFavorite7"
  case showFavorite8 = "app.showFavorite8"
  case showFavorite9 = "app.showFavorite9"
  case back = "app.back"
  case forward = "app.forward"
  case settings = "app.settings"
  case openBoard = "app.openBoard"

  case boardCursorDown = "board.cursorDown"
  case boardCursorUp = "board.cursorUp"
  case boardCursorLeft = "board.cursorLeft"
  case boardCursorRight = "board.cursorRight"
  case boardFirst = "board.first"
  case boardLast = "board.last"
  case boardOpen = "board.open"
  case boardPalette = "board.palette"
  case boardShortcuts = "board.shortcuts"
  case boardHalfPageDown = "board.halfPageDown"
  case boardHalfPageUp = "board.halfPageUp"
  case nextProject = "board.nextProject"
  case previousProject = "board.previousProject"
  case listExtendDown = "list.extendDown"
  case listExtendUp = "list.extendUp"
  case detailNext = "detail.next"
  case detailPrevious = "detail.previous"
  case paletteDown = "palette.down"
  case paletteUp = "palette.up"

  private var entry: (title: String, scopes: Set<KeyScope>, binding: KeyBinding?, fixed: Bool) {
    switch self {
    case .globalShowBoard: ("Show board", [.global], .chord(KeyChord("k", [.control, .option, .command])), false)
    case .globalCommandPalette: ("Open command palette", [.global], nil, false)
    case .commandPalette: ("Command Palette", [.app], .chord(KeyChord("k")), false)
    case .newTask: ("New Task", [.app], .chord(KeyChord("n")), false)
    case .refresh: ("Refresh", [.app], .chord(KeyChord("r")), false)
    case .showBoard: ("Go to \(BoardSection.board.title)", [.app], .chord(KeyChord("1", .optionCommand)), false)
    case .showNeedsYou: ("Go to \(BoardSection.needsYou.title)", [.app], .chord(KeyChord("2", .optionCommand)), false)
    case .showWorking: ("Go to \(BoardSection.working.title)", [.app], .chord(KeyChord("3", .optionCommand)), false)
    case .showWaiting: ("Go to \(BoardSection.waiting.title)", [.app], .chord(KeyChord("4", .optionCommand)), false)
    case .showDone: ("Go to \(BoardSection.done.title)", [.app], .chord(KeyChord("5", .optionCommand)), false)
    case .showCatchUp: ("Go to \(BoardSection.catchUp.title)", [.app], .chord(KeyChord("6", .optionCommand)), false)
    case .showAllProjects: ("Go to All projects", [.app], .chord(KeyChord("0")), false)
    case .showFavorite1, .showFavorite2, .showFavorite3, .showFavorite4, .showFavorite5, .showFavorite6,
      .showFavorite7, .showFavorite8, .showFavorite9:
      ("Go to favorite project \(favoriteSlot! + 1)", [.app], .chord(KeyChord(Character("\(favoriteSlot! + 1)"))), false)
    case .back: ("Back", [.app], .chord(KeyChord("[")), false)
    case .forward: ("Forward", [.app], .chord(KeyChord("]")), false)
    case .settings: ("Settings", [.app], .chord(KeyChord(",")), true)
    case .openBoard: ("Open Board from the menu bar", [.app], .chord(KeyChord("o")), true)
    case .boardCursorDown: ("Move down", [.board, .list], .chord(KeyChord("j", [])), false)
    case .boardCursorUp: ("Move up", [.board, .list], .chord(KeyChord("k", [])), false)
    case .boardCursorLeft: ("Move left", [.board], .chord(KeyChord("h", [])), false)
    case .boardCursorRight: ("Move right", [.board], .chord(KeyChord("l", [])), false)
    case .boardFirst: ("First card", [.board, .list], .doubleTap(KeyChord("g", [])), false)
    case .boardLast: ("Last card", [.board, .list], .chord(KeyChord("g", .shift)), false)
    case .boardOpen: ("Open selected card", [.board, .list], .chord(KeyChord("o", [])), false)
    case .boardPalette: ("Open command palette", [.board, .list, .detail], .chord(KeyChord("/", [])), false)
    case .boardShortcuts: ("Toggle keyboard shortcuts", [.board, .list, .detail], .chord(KeyChord("/", .shift)), false)
    case .boardHalfPageDown: ("Scroll half a page down", [.board, .list, .detail], .chord(KeyChord("d", .control)), false)
    case .boardHalfPageUp: ("Scroll half a page up", [.board, .list, .detail], .chord(KeyChord("u", .control)), false)
    case .nextProject: ("Next project", [.board, .list, .detail], .chord(KeyChord("\t", .control)), false)
    case .previousProject:
      ("Previous project", [.board, .list, .detail], .chord(KeyChord("\t", [.control, .shift])), false)
    case .listExtendDown: ("Extend selection down", [.list], .chord(KeyChord("j", .shift)), false)
    case .listExtendUp: ("Extend selection up", [.list], .chord(KeyChord("k", .shift)), false)
    case .detailNext: ("Next task or session", [.detail], .chord(KeyChord("j", [])), false)
    case .detailPrevious: ("Previous task or session", [.detail], .chord(KeyChord("k", [])), false)
    case .paletteDown: ("Move selection down", [.palette], .chord(KeyChord("j", .control)), false)
    case .paletteUp: ("Move selection up", [.palette], .chord(KeyChord("k", .control)), false)
    }
  }

  public static let favoriteSlots: [KeyAction] = [
    .showFavorite1, .showFavorite2, .showFavorite3, .showFavorite4, .showFavorite5, .showFavorite6, .showFavorite7,
    .showFavorite8, .showFavorite9,
  ]

  static let projectKeys: [KeyAction] = [.showAllProjects] + favoriteSlots

  /// Which favorite the action shows, counting from 0 in the sidebar's order.
  var favoriteSlot: Int? { Self.favoriteSlots.firstIndex(of: self) }

  public var title: String { entry.title }
  public var scopes: Set<KeyScope> { entry.scopes }
  public var defaultBinding: KeyBinding? { entry.binding }
  public var defaultChord: KeyChord? { defaultBinding?.trigger }
  /// A fixed action keeps its default, and still blocks its chord for the others.
  public var isFixed: Bool { entry.fixed }

  var acceptsRepeat: Bool {
    switch self {
    case .boardOpen, .boardPalette, .boardShortcuts, .nextProject, .previousProject: false
    default: true
    }
  }

  /// SwiftUI's focus handling takes ⌃Tab and ⌃⇧Tab before the board's key handlers. The board window's key monitor
  /// sees them first, and it handles only these actions.
  var takesTabChords: Bool { self == .nextProject || self == .previousProject }

  var isPageAction: Bool { scopes.contains(where: \.isPage) }

  func display(_ binding: KeyBinding) -> String {
    guard isPageAction, case .chord(let chord) = binding else { return binding.display }
    if chord == .questionMark { return "?" }
    if self == .boardLast, binding == defaultBinding { return "G" }
    return chord.modifiers.isEmpty && chord.isRecordable ? String(chord.key) : chord.display
  }

  func spoken(_ binding: KeyBinding) -> String {
    switch binding {
    case .chord(let chord): isPageAction && chord == .questionMark ? "Question mark" : chord.spoken
    case .doubleTap(let chord): "\(chord.spoken) \(chord.spoken)"
    }
  }
}

public enum KeyBinding: Equatable, Sendable {
  case chord(KeyChord)
  case doubleTap(KeyChord)

  var trigger: KeyChord {
    switch self {
    case .chord(let chord), .doubleTap(let chord): chord
    }
  }

  var display: String {
    switch self {
    case .chord(let chord): chord.display
    case .doubleTap(let chord): String(repeating: String(chord.key), count: 2)
    }
  }
}

extension Page {
  var keyScope: KeyScope {
    switch self {
    case .board: .board
    case .needsYou, .working, .waiting, .done, .catchUp: .list
    case .task, .session: .detail
    }
  }
}

extension BoardSection {
  var keyAction: KeyAction {
    switch self {
    case .board: .showBoard
    case .needsYou: .showNeedsYou
    case .working: .showWorking
    case .waiting: .showWaiting
    case .done: .showDone
    case .catchUp: .showCatchUp
    }
  }
}

public enum ChordRefusal: Equatable, Sendable {
  case needsShortcutModifier
  case needsCommand
  case needsControl
  case noCommand
  case unsupportedKey
  case keypadKey
  case fnKey
  case reservedBySystem
  case usedByMenu(String)
  case usedBy(KeyAction)
  case usedByMultiple([KeyAction])
  case usedByFixedKey
  case takesKey(TakenKey)

  public var replaceable: KeyAction? {
    if case .usedBy(let action) = self, !action.isFixed { action } else { nil }
  }

  func message(_ chord: String) -> String {
    switch self {
    case .needsShortcutModifier: "Global shortcuts need Command, Option, or Control."
    case .needsCommand: "Shortcuts that work anywhere need the Command key."
    case .needsControl: "Palette shortcuts need Control, and may add Shift."
    case .noCommand: "Board, list, task, and session shortcuts can’t use the Command key."
    case .unsupportedKey: "\(chord) can’t be used as a shortcut."
    case .keypadKey: "\(chord) on the keypad can’t be used as a shortcut."
    case .fnKey: "\(chord) with Fn can’t be used as a shortcut."
    case .reservedBySystem: "\(chord) is reserved by macOS."
    case .usedByMenu(let item): "\(chord) is used by \(item) in the menu bar."
    case .usedBy(let action): "\(chord) is used by \(action.title)."
    case .usedByMultiple(let actions): "\(chord) is used by \(actions.map(\.title).joined(separator: ", "))."
    case .usedByFixedKey: "\(chord) is used by a fixed key."
    case .takesKey(let key): key.message(chord)
    }
  }
}

/// A board, task detail, or palette key that a global chord would take on the current keyboard
/// layout, although the two chords type different characters.
public enum TakenKey: Equatable, Sendable {
  case action(KeyAction)
  case fixed

  func message(_ chord: String) -> String {
    switch self {
    case .action(let action): "\(chord) uses the same key as \(action.title) on this keyboard layout."
    case .fixed: "\(chord) uses the same key as a fixed key on this keyboard layout."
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

  var paletteSelectionAlias: KeyAction? {
    guard modifiers == .control else { return nil }
    switch key {
    case "n": return .paletteDown
    case "p": return .paletteUp
    default: return nil
    }
  }

  var isPaletteEditingKey: Bool {
    switch modifiers {
    case .control: "abdefhklotvy'/".contains(key)
    case [.control, .shift]: "abefnpv'\"".contains(key)
    default: false
    }
  }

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

  private var bindings: [KeyAction: KeyBinding]
  /// Stored entries this version doesn't edit, written back unchanged.
  @ObservationIgnored private var preserved: [String: Any]
  /// Defaults that a stored binding holds the chord of. They are unbound but not cleared, so a write leaves them out
  /// and they come back once the chord is free when the keymap is read again.
  @ObservationIgnored private var displaced: Set<KeyAction>
  private let defaults: UserDefaults
  private let didChange: @MainActor () -> Void

  public init(defaults: UserDefaults = .standard, didChange: @escaping @MainActor () -> Void = {}) {
    let stored = KeyBindingsStorage.decode(defaults.object(forKey: Self.defaultsKey))
    let resolved = Self.resolve(stored.overrides)
    bindings = resolved
    preserved = stored.preserved
    displaced = Set(
      Self.defaultBindings.keys.filter { action in
        resolved[action] == nil && stored.overrides[action].map { $0 != nil } ?? true
      })
    self.defaults = defaults
    self.didChange = didChange
  }

  public func binding(for action: KeyAction) -> KeyBinding? { bindings[action] }

  public func chord(for action: KeyAction) -> KeyChord? {
    guard case .chord(let chord) = bindings[action] else { return nil }
    return chord
  }

  public func display(_ action: KeyAction) -> String? { bindings[action].map(action.display) }

  func action(for press: ShortcutPress, in scope: KeyScope) -> KeyAction? {
    guard press.phase == .down || press.phase == .repeat else { return nil }
    if !press.hasShortcutModifiers, let alias = Self.fixedAlias(press, in: scope), alias.scopes.contains(scope) {
      return alias
    }
    guard let chord = press.chord(in: scope) else { return nil }
    if scope == .palette, let alias = chord.paletteSelectionAlias { return alias }
    return KeyAction.allCases.first {
      $0.scopes.contains(scope) && bindings[$0]?.trigger == chord && (press.phase == .down || $0.acceptsRepeat)
    }
  }

  /// Arrows and Return act wherever their action does, whatever its binding. On a list, ⇧↓ and ⇧↑ extend the selection.
  private static func fixedAlias(_ press: ShortcutPress, in scope: KeyScope) -> KeyAction? {
    let extending = scope == .list && press.modifiers.contains(.shift)
    return switch press.key {
    case .downArrow: extending ? .listExtendDown : .boardCursorDown
    case .upArrow: extending ? .listExtendUp : .boardCursorUp
    case .leftArrow: .boardCursorLeft
    case .rightArrow: .boardCursorRight
    case .return where press.phase == .down: .boardOpen
    default: nil
    }
  }

  func matchesBoardFirstPrefix(_ press: ShortcutPress) -> Bool {
    guard case .doubleTap(let chord) = bindings[.boardFirst] else { return false }
    return press.chord(in: .board) == chord
  }

  func help(_ title: String, for action: KeyAction) -> String {
    display(action).map { "\(title) (\($0))" } ?? title
  }

  public func keyboardShortcut(for action: KeyAction) -> KeyboardShortcut? {
    guard let chord = chord(for: action) else { return nil }
    // A default keeps SwiftUI's remapping for layouts that move keys such as [ and ]. A recorded
    // chord already comes from the user's layout.
    return KeyboardShortcut(
      KeyEquivalent(chord.key), modifiers: chord.modifiers.eventModifiers,
      localization: isDefault(action) ? .automatic : .custom)
  }

  public func isDefault(_ action: KeyAction) -> Bool { bindings[action] == action.defaultBinding }

  public var isCustomized: Bool { !KeyAction.allCases.allSatisfy(isDefault) }

  /// `typed` is the character the key types with Shift and no other modifier, when the chord
  /// comes from a key press.
  public func refusal(for chord: KeyChord, typing typed: Character? = nil, binding action: KeyAction)
    -> ChordRefusal?
  {
    let chord = Self.normalized(chord, for: action)
    if let refusal = Self.ruleRefusal(chord, typing: typed, for: action) { return refusal }
    let owners = Self.owners(of: chord, besides: action, in: bindings)
    if owners.count > 1 { return .usedByMultiple(owners) }
    return owners.first.map(ChordRefusal.usedBy)
  }

  /// The character checks in `refusal(for:typing:binding:)` hold on every layout. This one holds on
  /// `layout` only, so registration repeats it whenever the layout or a binding changes.
  func keyTaken(by chord: KeyChord, on layout: KeyLayout) -> TakenKey? {
    guard let read = layout.pageChord(forKeyOf: chord), read != chord else { return nil }
    let owner = KeyAction.allCases.first { action in
      action.scopes.isDisjoint(with: [.global, .app]) && bindings[action]?.trigger == read
    }
    if let owner { return .action(owner) }
    return read.paletteSelectionAlias != nil || read.isPaletteEditingKey ? .fixed : nil
  }

  @discardableResult
  public func bind(_ chord: KeyChord, to action: KeyAction, replacing: Bool = false) -> ChordRefusal? {
    bind(.chord(chord), to: action, replacing: replacing)
  }

  /// With `replacing`, a chord that an editable action holds moves in the same write that
  /// clears that action.
  @discardableResult
  func bind(_ binding: KeyBinding, to action: KeyAction, replacing: Bool = false) -> ChordRefusal? {
    precondition(!action.isFixed, "\(action) is fixed")
    var binding = binding
    if case .chord(let chord) = binding { binding = .chord(Self.normalized(chord, for: action)) }
    var updated = bindings
    if let refusal = refusal(for: binding.trigger, binding: action) {
      guard replacing, let other = refusal.replaceable else { return refusal }
      updated[other] = nil
    }
    updated[action] = binding
    displaced.remove(action)
    commit(updated)
    return nil
  }

  public func clear(_ action: KeyAction) {
    precondition(!action.isFixed, "\(action) is fixed")
    var updated = bindings
    updated[action] = nil
    let wasDisplaced = displaced.remove(action) != nil
    commit(updated, storing: wasDisplaced)
  }

  public func resetAll() {
    displaced = []
    commit(Self.defaultBindings)
  }

  /// `storing` writes even when no binding changes, as when the user clears a displaced default.
  private func commit(_ updated: [KeyAction: KeyBinding], storing: Bool = false) {
    guard updated != bindings || storing else { return }
    bindings = updated
    if let value = KeyBindingsStorage.encode(bindings, preserving: preserved, leavingOut: displaced) {
      defaults.set(value, forKey: Self.defaultsKey)
    } else {
      defaults.removeObject(forKey: Self.defaultsKey)
    }
    didChange()
  }

  static let defaultBindings = Dictionary(
    uniqueKeysWithValues: KeyAction.allCases.compactMap { action in action.defaultBinding.map { (action, $0) } })

  nonisolated static func normalized(_ chord: KeyChord, for action: KeyAction) -> KeyChord {
    action.isPageAction && chord.key == "?" && chord.modifiers.isSubset(of: .shift) ? .questionMark : chord
  }

  static func ruleRefusal(_ chord: KeyChord, typing typed: Character? = nil, for action: KeyAction) -> ChordRefusal? {
    if KeyChord.reservedBySystem.contains(chord) { return .reservedBySystem }
    if let item = chord.menuItem(typing: typed) { return .usedByMenu(item) }
    if let refusal = action.scopes.compactMap({ $0.refusal(for: chord) }).first { return refusal }
    guard chord.isRecordable || chord.isTabChord && action.takesTabChords else { return .unsupportedKey }
    if action.scopes.contains(where: { $0.overlaps(.palette) }),
      chord.paletteSelectionAlias != nil || chord.isPaletteEditingKey && action.defaultChord != chord
    {
      return .usedByFixedKey
    }
    return nil
  }

  private static func owners(of chord: KeyChord, besides action: KeyAction, in bindings: [KeyAction: KeyBinding])
    -> [KeyAction]
  {
    KeyAction.allCases.filter { other in
      other != action && bindings[other]?.trigger == chord
        && other.scopes.contains { scope in action.scopes.contains(where: scope.overlaps) }
    }
  }

  /// Stored overrides that break a rule fall back to their defaults. So do stored overrides that
  /// share a chord, all together, so the result doesn't depend on the order the entries were read
  /// in. A stored override keeps its chord over a default, which then resolves to unbound: a default
  /// that a later version adds must not take a chord the user already bound.
  static func resolve(_ overrides: [KeyAction: KeyChord?]) -> [KeyAction: KeyBinding] {
    var accepted = overrides.filter { action, chord in
      !action.isFixed && chord.map { ruleRefusal($0, for: action) == nil } ?? true
    }
    let stored = accepted.compactMapValues { $0.map(KeyBinding.chord) }
    for (action, binding) in stored where !owners(of: binding.trigger, besides: action, in: stored).isEmpty {
      accepted.removeValue(forKey: action)
    }
    var bindings = accepted.compactMapValues { $0.map(KeyBinding.chord) }
    let overridden = bindings
    for (action, binding) in defaultBindings
    where !accepted.keys.contains(action) && owners(of: binding.trigger, besides: action, in: overridden).isEmpty {
      bindings[action] = binding
    }
    return bindings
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
        overrides[action] = Keymap.normalized(chord, for: action)
      }
    }
    return (overrides, preserved)
  }

  static func encode(
    _ bindings: [KeyAction: KeyBinding], preserving preserved: [String: Any], leavingOut displaced: Set<KeyAction> = []
  ) -> [String: Any]? {
    var stored = preserved
    for action in KeyAction.allCases
    where !action.isFixed && !displaced.contains(action) && bindings[action] != action.defaultBinding {
      stored[action.rawValue] = bindings[action].map { entry($0.trigger) } ?? cleared
    }
    return stored.isEmpty ? nil : ["version": version, "bindings": stored]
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
