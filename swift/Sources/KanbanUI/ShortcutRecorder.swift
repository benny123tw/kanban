import AppKit
import Carbon.HIToolbox

struct ShortcutRecorder: Equatable {
  enum State: Equatable {
    case idle
    case recording(KeyAction)
    /// Why the last chord was refused. It outlasts the recording, so Tab can still reach Replace.
    case refused(KeyAction, KeyBinding, ChordRefusal, recording: Bool)
  }

  enum Event {
    case arm(KeyAction)
    /// `refusal` is the keymap's verdict on the chord for the recording action.
    case press(KeyChord, refusal: ChordRefusal?)
    /// `refusal` is the keymap's verdict on the action's default binding.
    case reset(KeyAction, refusal: ChordRefusal?)
    case replace
    case clear(KeyAction)
    case cancel
    case disarm
  }

  enum Outcome: Equatable {
    case armed(KeyAction)
    case captured(KeyAction, KeyBinding)
    case replaced(KeyAction, KeyBinding, cleared: KeyAction)
    case cleared(KeyAction)
    case cancelled(KeyAction)
    case refused(KeyAction, KeyBinding, ChordRefusal)

    var announcement: String {
      switch self {
      case .armed(let action): "Recording a shortcut for \(action.title). Press it now, or Escape to cancel."
      case .captured(let action, let binding): "\(action.title) set to \(action.spoken(binding))."
      case .replaced(let action, let binding, let other):
        "\(action.title) set to \(action.spoken(binding)). \(other.title) cleared."
      case .cleared(let action): "\(action.title) shortcut cleared."
      case .cancelled: "Recording cancelled."
      case .refused(let action, let binding, let refusal):
        refusal.message(action.spoken(binding)) + (refusal.replaceable == nil ? "" : " Replace is available.")
      }
    }

    /// Read after `apply(to:)` and after recording ends, so it also says when macOS refused the new
    /// global binding.
    @MainActor func announcement(hotKeys: GlobalHotKeys?) -> String {
      switch self {
      case .captured(let action, let binding), .replaced(let action, let binding, _):
        if let failure = hotKeys?.failures[action] { return "\(announcement) \(failure.message(action.spoken(binding)))" }
      case .armed, .cleared, .cancelled, .refused: break
      }
      return announcement
    }

    @MainActor func apply(to keymap: Keymap) {
      switch self {
      case .captured(let action, let binding): keymap.bind(binding, to: action)
      case .replaced(let action, let binding, _): keymap.bind(binding, to: action, replacing: true)
      case .cleared(let action): keymap.clear(action)
      case .armed, .cancelled, .refused: break
      }
    }
  }

  private(set) var state = State.idle

  var recording: KeyAction? {
    switch state {
    case .recording(let action), .refused(let action, _, _, recording: true): action
    case .idle, .refused: nil
    }
  }

  mutating func send(_ event: Event) -> Outcome? {
    switch event {
    case .arm(let action):
      state = .recording(action)
      return .armed(action)
    case .press(let chord, let refusal):
      guard let action = recording else { return nil }
      return settle(action, .chord(chord), refusal, recording: true)
    case .reset(let action, let refusal):
      guard let binding = action.defaultBinding else { return send(.clear(action)) }
      return settle(action, binding, refusal, recording: false)
    case .replace:
      guard case .refused(let action, let binding, let refusal, _) = state, let other = refusal.replaceable else {
        return nil
      }
      state = .idle
      return .replaced(action, binding, cleared: other)
    case .clear(let action):
      state = .idle
      return .cleared(action)
    case .cancel:
      guard let action = recording else { return nil }
      state = .idle
      return .cancelled(action)
    case .disarm:
      switch state {
      case .recording: state = .idle
      case .refused(let action, let binding, let refusal, recording: true):
        state = .refused(action, binding, refusal, recording: false)
      case .idle, .refused: break
      }
      return nil
    }
  }

  private mutating func settle(
    _ action: KeyAction, _ binding: KeyBinding, _ refusal: ChordRefusal?, recording: Bool
  ) -> Outcome {
    if let refusal {
      state = .refused(action, binding, refusal, recording: recording)
      return .refused(action, binding, refusal)
    }
    state = .idle
    return .captured(action, binding)
  }
}

enum RecorderKey: Equatable {
  /// `typing` is the character the key types with Shift and no other modifier, which AppKit
  /// matches menu items against.
  case chord(KeyChord, typing: Character?)
  /// A key that the action's handler never matches.
  case refused(KeyChord, ChordRefusal)
  case cancel
  case clear
  /// Tab and Shift-Tab end the recording and still move focus. An action that takes ⌃Tab records it instead.
  case leave
  case ignore

  init(_ event: NSEvent, for action: KeyAction) {
    let shortcutModifiers = !event.modifierFlags.isDisjoint(with: [.command, .control, .option])
    switch Int(event.keyCode) {
    case _ where event.isARepeat: self = .ignore
    case kVK_Escape: self = .cancel
    case kVK_Tab where !(action.takesTabChords && event.modifierFlags.contains(.control)): self = .leave
    case kVK_Delete, kVK_ForwardDelete: self = shortcutModifiers ? Self(chord: event, for: action) : .clear
    default: self = Self(chord: event, for: action)
    }
  }

  /// Menus match a key by the layout's Command table, and a global hot key registers the key that
  /// the table maps to the stored character. The board, task detail, and palette match a key with
  /// `ShortcutPress.chord(in:)`, so a recording for them uses that conversion too, and a key that
  /// the conversion drops is refused.
  private init(chord event: NSEvent, for action: KeyAction) {
    let typed = event.charactersIgnoringModifiers.flatMap { $0.count == 1 ? $0.first : nil }
    let named = KeyChord(event: event)
    if action.scopes.contains(.global), let named, named.isRecordable, event.modifierFlags.contains(.numericPad) {
      // The stored character maps back to the main key that types it, never to the keypad.
      self = .refused(named, .keypadKey)
    } else if !action.scopes.isDisjoint(with: [.global, .app]) {
      self = named.map { .chord($0, typing: typed) } ?? .ignore
    } else if let chord = ShortcutPress(event)?.chord(in: action.isPageAction ? .board : .palette) {
      self = .chord(chord, typing: typed)
    } else if let named {
      self = .refused(named, Self.unmatched(named, flags: event.modifierFlags))
    } else {
      self = .ignore
    }
  }

  private static func unmatched(_ chord: KeyChord, flags: NSEvent.ModifierFlags) -> ChordRefusal {
    guard chord.isRecordable else { return .unsupportedKey }
    if flags.contains(.numericPad) { return .keypadKey }
    return flags.contains(.function) ? .fnKey : .unsupportedKey
  }
}

extension RecorderKey {
  /// What the key does to a recording of `action`, with the keymap's verdict on a chord. A global
  /// chord is also checked against the page and palette keys of `layout`.
  @MainActor func event(
    recording action: KeyAction, keymap: Keymap, layout: @autoclosure () -> KeyLayout? = KeyLayout.current()
  ) -> ShortcutRecorder.Event? {
    switch self {
    case .chord(let chord, let typed):
      .press(
        chord,
        refusal: keymap.refusal(for: chord, typing: typed, binding: action)
          ?? (action.scopes.contains(.global) ? layout().flatMap { keymap.keyTaken(by: chord, on: $0) } : nil)
          .map(ChordRefusal.takesKey))
    case .refused(let chord, let refusal): .press(chord, refusal: refusal)
    case .cancel: .cancel
    case .clear: .clear(action)
    case .leave: .disarm
    case .ignore: nil
    }
  }
}
