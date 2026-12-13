import Carbon.HIToolbox
import Observation

/// Why macOS didn't register a global binding. The binding stays saved either way.
public enum HotKeyFailure: Equatable, Sendable {
  /// Another app, or the other Kanban build, registered the chord exclusively first.
  case usedByAnotherApp
  /// No key on the current keyboard layout types the chord's character.
  case notOnLayout
  case refused(OSStatus)

  func message(_ chord: String) -> String {
    switch self {
    case .usedByAnotherApp: "\(chord) is used by another app."
    case .notOnLayout: "\(chord) isn’t on the current keyboard layout."
    case .refused(let status): "macOS refused \(chord) (error \(status))."
    }
  }
}

@MainActor
protocol HotKeyRegistrar: AnyObject {
  func register(_ chord: KeyChord, for action: KeyAction) -> HotKeyFailure?
  func unregister(_ action: KeyAction)
}

@MainActor @Observable
public final class GlobalHotKeys {
  public private(set) var failures: [KeyAction: HotKeyFailure] = [:]
  @ObservationIgnored private var registered: [KeyAction: KeyChord] = [:]
  @ObservationIgnored private let registrar: any HotKeyRegistrar

  init(registrar: any HotKeyRegistrar) {
    self.registrar = registrar
  }

  public convenience init(pressed: @escaping @MainActor (KeyAction) -> Void) {
    self.init(registrar: CarbonHotKeyRegistrar(pressed: pressed))
  }

  /// Also tries again each chord that macOS refused before.
  public func update(from keymap: Keymap) {
    for action in KeyAction.allCases where action.scopes.contains(.global) {
      let chord = keymap.chord(for: action)
      if let chord, registered[action] == chord { continue }
      if registered.removeValue(forKey: action) != nil { registrar.unregister(action) }
      let failure = chord.flatMap { registrar.register($0, for: action) }
      if failure == nil { registered[action] = chord }
      failures[action] = failure
    }
  }

  /// A hot key is registered by key code, and the key that types a character depends on the
  /// keyboard layout, so a layout change registers every binding again.
  public func reregister(from keymap: Keymap) {
    pause()
    update(from: keymap)
  }

  /// Unregisters every hot key until the next `update(from:)`. While Settings records a shortcut,
  /// a registered chord would run its action instead of reaching the recorder.
  func pause() {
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

  /// The ID is the action's position in the table.
  static func hotKeyID(for action: KeyAction) -> EventHotKeyID {
    EventHotKeyID(signature: signature, id: KeyAction.allCases.firstIndex(of: action).map(UInt32.init) ?? .max)
  }

  func register(_ chord: KeyChord, for action: KeyAction) -> HotKeyFailure? {
    guard let keyCode = Self.keyCode(typing: chord.key) else { return .notOnLayout }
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

  /// The key that types `character` with ⌘ on the current layout, which is how the recorder reads a
  /// global binding. Main keys have lower key codes than keypad keys that type the same character.
  static func keyCode(typing character: Character) -> UInt16? {
    guard let source = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
      let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData)
    else { return nil }
    let layoutData = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue() as Data
    let modifierState = UInt32(cmdKey >> 8) & 0xFF
    return layoutData.withUnsafeBytes { bytes -> UInt16? in
      guard let layout = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress else { return nil }
      for keyCode in UInt16(0)..<128 {
        var deadKeyState: UInt32 = 0
        var length = 0
        var characters = [UniChar](repeating: 0, count: 4)
        let status = UCKeyTranslate(
          layout, keyCode, UInt16(kUCKeyActionDown), modifierState, UInt32(LMGetKbdType()),
          OptionBits(kUCKeyTranslateNoDeadKeysBit), &deadKeyState, characters.count, &length, &characters)
        if status == noErr, String(utf16CodeUnits: characters, count: length).lowercased() == String(character) {
          return keyCode
        }
      }
      return nil
    }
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
