import AppKit
import Carbon.HIToolbox

struct ShortcutRecorder: Equatable {
  enum State: Equatable {
    case idle
    case recording(KeyAction)
    /// Why the last chord was refused. It outlasts the recording, so Tab can still reach Replace.
    case refused(KeyAction, KeyChord, ChordRefusal, recording: Bool)
  }

  enum Event {
    case arm(KeyAction)
    /// `refusal` is the keymap's verdict on the chord for the recording action.
    case press(KeyChord, refusal: ChordRefusal?)
    /// `refusal` is the keymap's verdict on the action's default chord.
    case reset(KeyAction, refusal: ChordRefusal?)
    case replace
    case clear(KeyAction)
    case cancel
    case disarm
  }

  enum Outcome: Equatable {
    case armed(KeyAction)
    case captured(KeyAction, KeyChord)
    case replaced(KeyAction, KeyChord, cleared: KeyAction)
    case cleared(KeyAction)
    case cancelled(KeyAction)
    case refused(KeyAction, KeyChord, ChordRefusal)

    var announcement: String {
      switch self {
      case .armed(let action): "Recording a shortcut for \(action.title). Press it now, or Escape to cancel."
      case .captured(let action, let chord): "\(action.title) set to \(chord.spoken)."
      case .replaced(let action, let chord, let other):
        "\(action.title) set to \(chord.spoken). \(other.title) cleared."
      case .cleared(let action): "\(action.title) shortcut cleared."
      case .cancelled: "Recording cancelled."
      case .refused(_, let chord, let refusal):
        refusal.message(chord.spoken) + (refusal.replaceable == nil ? "" : " Replace is available.")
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
      return settle(action, chord, refusal, recording: true)
    case .reset(let action, let refusal):
      return settle(action, action.defaultChord, refusal, recording: false)
    case .replace:
      guard case .refused(let action, let chord, let refusal, _) = state, let other = refusal.replaceable else {
        return nil
      }
      state = .idle
      return .replaced(action, chord, cleared: other)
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
      case .refused(let action, let chord, let refusal, recording: true):
        state = .refused(action, chord, refusal, recording: false)
      case .idle, .refused: break
      }
      return nil
    }
  }

  private mutating func settle(
    _ action: KeyAction, _ chord: KeyChord, _ refusal: ChordRefusal?, recording: Bool
  ) -> Outcome {
    if let refusal {
      state = .refused(action, chord, refusal, recording: recording)
      return .refused(action, chord, refusal)
    }
    state = .idle
    return .captured(action, chord)
  }
}

enum RecorderKey: Equatable {
  /// `typing` is the character the key types with Shift and no other modifier, which AppKit
  /// matches menu items against.
  case chord(KeyChord, typing: Character?)
  case cancel
  case clear
  /// Tab and Shift-Tab end the recording and still move focus.
  case leave
  case ignore

  init(_ event: NSEvent) {
    let shortcutModifiers = !event.modifierFlags.isDisjoint(with: [.command, .control, .option])
    switch Int(event.keyCode) {
    case _ where event.isARepeat: self = .ignore
    case kVK_Escape: self = .cancel
    case kVK_Tab: self = .leave
    case kVK_Delete, kVK_ForwardDelete: self = shortcutModifiers ? Self(chord: event) : .clear
    default: self = Self(chord: event)
    }
  }

  private init(chord event: NSEvent) {
    guard let chord = KeyChord(event: event) else {
      self = .ignore
      return
    }
    let typed = event.charactersIgnoringModifiers.flatMap { $0.count == 1 ? $0.first : nil }
    self = .chord(chord, typing: typed)
  }
}
