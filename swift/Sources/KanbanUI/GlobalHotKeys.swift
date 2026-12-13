import Carbon.HIToolbox
import Observation

/// Why macOS didn't register a global binding. The binding stays saved either way.
public enum HotKeyFailure: Equatable, Sendable {
  /// Another app, or the other Kanban build, registered the chord exclusively first.
  case usedByAnotherApp
  /// No key on the current keyboard layout types the chord's character.
  case notOnLayout
  /// Kanban leaves the chord unregistered, so the page or palette key keeps working.
  case takesKey(TakenKey)
  case refused(OSStatus)

  func message(_ chord: String) -> String {
    switch self {
    case .usedByAnotherApp: "\(chord) is used by another app."
    case .notOnLayout: "\(chord) isn’t on the current keyboard layout."
    case .takesKey(let key): key.message(chord)
    case .refused(let status): "macOS refused \(chord) (error \(status))."
    }
  }
}

@MainActor
protocol HotKeyRegistrar: AnyObject {
  var layout: KeyLayout? { get }
  func register(_ chord: KeyChord, for action: KeyAction) -> HotKeyFailure?
  func unregister(_ action: KeyAction)
}

@MainActor @Observable
public final class GlobalHotKeys {
  public private(set) var failures: [KeyAction: HotKeyFailure] = [:]
  @ObservationIgnored private var registered: [KeyAction: KeyChord] = [:]
  @ObservationIgnored private var suspended = false
  @ObservationIgnored private let registrar: any HotKeyRegistrar

  init(registrar: any HotKeyRegistrar) {
    self.registrar = registrar
  }

  public convenience init(pressed: @escaping @MainActor (KeyAction) -> Void) {
    self.init(registrar: CarbonHotKeyRegistrar(pressed: pressed))
  }

  /// Also tries again each chord that macOS refused before.
  public func update(from keymap: Keymap) {
    guard !suspended else { return }
    let layout = registrar.layout
    var wanted: [KeyAction: KeyChord] = [:]
    var failures: [KeyAction: HotKeyFailure] = [:]
    for action in KeyAction.allCases where action.scopes.contains(.global) {
      guard let chord = keymap.chord(for: action) else { continue }
      if let taken = layout.flatMap({ keymap.keyTaken(by: chord, on: $0) }) {
        failures[action] = .takesKey(taken)
      } else {
        wanted[action] = chord
      }
    }
    // Every release comes first, so a chord that moves to another action is free when it registers again.
    for (action, chord) in registered where wanted[action] != chord {
      registrar.unregister(action)
      registered[action] = nil
    }
    for action in KeyAction.allCases {
      guard let chord = wanted[action], registered[action] == nil else { continue }
      if let failure = registrar.register(chord, for: action) {
        failures[action] = failure
      } else {
        registered[action] = chord
      }
    }
    self.failures = failures
  }

  /// A hot key is registered by key code, and the key that types a character depends on the
  /// keyboard layout, so a layout change registers every binding again.
  public func reregister(from keymap: Keymap) {
    releaseAll()
    update(from: keymap)
  }

  /// While Settings records a shortcut, a registered chord would run its action instead of reaching
  /// the recorder, so every hot key stays off until `resume(from:)`, through any update or layout change.
  func suspend() {
    suspended = true
    releaseAll()
  }

  func resume(from keymap: Keymap) {
    suspended = false
    update(from: keymap)
  }

  private func releaseAll() {
    for action in registered.keys { registrar.unregister(action) }
    registered = [:]
  }
}

@MainActor
final class CarbonHotKeyRegistrar: HotKeyRegistrar {
  private nonisolated static let signature: OSType = 0x4B6E_626E  // "Knbn"

  private let pressed: @MainActor (KeyAction) -> Void
  private var hotKeys: [KeyAction: EventHotKeyRef] = [:]
  private var handler: EventHandlerRef?

  init(pressed: @escaping @MainActor (KeyAction) -> Void) {
    self.pressed = pressed
    var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    // The handler gets `self` unretained, so deinit removes it before `self` goes away.
    InstallEventHandler(
      GetEventDispatcherTarget(),
      { _, event, userData in
        var hotKeyID = EventHotKeyID()
        guard let event, let userData,
          GetEventParameter(
            event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
            MemoryLayout<EventHotKeyID>.size, nil, &hotKeyID) == noErr,
          hotKeyID.signature == CarbonHotKeyRegistrar.signature
        else { return OSStatus(eventNotHandledErr) }
        let registrar = Unmanaged<CarbonHotKeyRegistrar>.fromOpaque(userData).takeUnretainedValue()
        let id = hotKeyID.id
        MainActor.assumeIsolated { registrar.handlePress(id) }
        return noErr
      }, 1, &spec, Unmanaged.passUnretained(self).toOpaque(), &handler)
  }

  isolated deinit {
    for hotKey in hotKeys.values { UnregisterEventHotKey(hotKey) }
    if let handler { RemoveEventHandler(handler) }
  }

  var layout: KeyLayout? { KeyLayout.current() }

  /// The ID is the action's position in the table.
  static func hotKeyID(for action: KeyAction) -> EventHotKeyID {
    EventHotKeyID(signature: signature, id: KeyAction.allCases.firstIndex(of: action).map(UInt32.init) ?? .max)
  }

  func register(_ chord: KeyChord, for action: KeyAction) -> HotKeyFailure? {
    guard let keyCode = KeyLayout.current()?.keyCode(typingWithCommand: chord.key) else { return .notOnLayout }
    var hotKey: EventHotKeyRef?
    // Exclusive, so the second of Kanban and Kanban Dev to register a chord learns that the other has it.
    let status = RegisterEventHotKey(
      UInt32(keyCode), chord.modifiers.carbonFlags, Self.hotKeyID(for: action), GetEventDispatcherTarget(),
      OptionBits(kEventHotKeyExclusive), &hotKey)
    switch status {
    case noErr:
      hotKeys[action] = hotKey
      return nil
    case OSStatus(eventHotKeyExistsErr): return .usedByAnotherApp
    default: return .refused(status)
    }
  }

  func unregister(_ action: KeyAction) {
    if let hotKey = hotKeys.removeValue(forKey: action) { UnregisterEventHotKey(hotKey) }
  }

  private func handlePress(_ id: UInt32) {
    guard KeyAction.allCases.indices.contains(Int(id)) else { return }
    pressed(KeyAction.allCases[Int(id)])
  }
}

extension KeyModifiers {
  var carbonFlags: UInt32 {
    var flags = 0
    if contains(.control) { flags |= controlKey }
    if contains(.option) { flags |= optionKey }
    if contains(.shift) { flags |= shiftKey }
    if contains(.command) { flags |= cmdKey }
    return UInt32(flags)
  }
}
