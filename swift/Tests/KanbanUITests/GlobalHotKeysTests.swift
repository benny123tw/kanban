import AppKit
import Carbon.HIToolbox
import Testing

@testable import KanbanUI

private let controlOptionCommand: KeyModifiers = [.control, .option, .command]
private let showBoardDefault = KeyChord("k", controlOptionCommand)

/// Stands in for macOS: holds the registered chords, refuses the ones a test names, and refuses a
/// chord that another action holds, as an exclusive registration does.
@MainActor
private final class FakeRegistrar: HotKeyRegistrar {
  var layout: KeyLayout?
  var refusals: [KeyChord: HotKeyFailure] = [:]
  private(set) var registered: [KeyAction: KeyChord] = [:]
  private(set) var calls = 0

  func register(_ chord: KeyChord, for action: KeyAction) -> HotKeyFailure? {
    calls += 1
    if let failure = refusals[chord] { return failure }
    if registered.values.contains(chord) { return .usedByAnotherApp }
    registered[action] = chord
    return nil
  }

  func unregister(_ action: KeyAction) {
    calls += 1
    registered[action] = nil
  }
}

@MainActor
@Suite struct GlobalHotKeysTests {
  @Test func globalChordsNeedCommandOptionOrControl() throws {
    #expect(KeyScope.global.refusal(for: KeyChord("k", [])) == .needsShortcutModifier)
    #expect(KeyScope.global.refusal(for: KeyChord("k", .shift)) == .needsShortcutModifier)
    for modifiers: KeyModifiers in [.command, .option, .control, [.option, .shift], controlOptionCommand] {
      #expect(KeyScope.global.refusal(for: KeyChord("k", modifiers)) == nil, "\(modifiers)")
    }

    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let refusal = { (chord: KeyChord) in keymap.refusal(for: chord, binding: .globalShowBoard) }
    #expect(refusal(KeyChord("k", .shift)) == .needsShortcutModifier)
    #expect(
      ChordRefusal.needsShortcutModifier.message("⇧K") == "Global shortcuts need Command, Option, or Control.")
    #expect(refusal(KeyChord("q")) == .reservedBySystem)
    #expect(refusal(KeyChord("h", [.option, .command])) == .reservedBySystem)
    #expect(refusal(KeyChord("c")) == .usedByMenu("Copy"))
    #expect(refusal(KeyChord("w", [.option, .command])) == .usedByMenu("Close All"))
    #expect(refusal(KeyChord("/", [.shift, .command])) == nil)
    #expect(keymap.refusal(for: KeyChord("/", [.shift, .command]), typing: "?", binding: .globalShowBoard)
      == .usedByMenu("Help"))
    #expect(refusal(KeyChord("\u{F700}", controlOptionCommand)) == .unsupportedKey)
    #expect(refusal(KeyChord("b", controlOptionCommand)) == nil)
  }

  /// A hot key takes its chord in every app, Kanban's own menus and the palette's field included.
  @Test func aGlobalChordConflictsWithEveryScope() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap

    #expect(keymap.refusal(for: KeyChord("k"), binding: .globalShowBoard) == .usedBy(.commandPalette))
    #expect(keymap.refusal(for: KeyChord("u", .control), binding: .globalShowBoard) == .usedBy(.boardHalfPageUp))
    #expect(keymap.refusal(for: KeyChord("j", .control), binding: .globalShowBoard) == .usedBy(.paletteDown))
    #expect(keymap.refusal(for: showBoardDefault, binding: .globalCommandPalette) == .usedBy(.globalShowBoard))
    #expect(keymap.refusal(for: showBoardDefault, binding: .newTask) == .usedBy(.globalShowBoard))
    #expect(keymap.refusal(for: KeyChord("o"), binding: .globalShowBoard) == .usedBy(.openBoard))

    // The palette's fixed Control keys and Cocoa's Control editing keys stay with the field.
    #expect(keymap.refusal(for: KeyChord("n", .control), binding: .globalShowBoard) == .usedByFixedKey)
    #expect(keymap.refusal(for: KeyChord("a", .control), binding: .globalShowBoard) == .usedByFixedKey)
    #expect(keymap.refusal(for: KeyChord("d", .control), binding: .globalShowBoard) == .usedByFixedKey)
    #expect(keymap.refusal(for: KeyChord("k", .control), binding: .globalShowBoard) == .usedByFixedKey)

    #expect(keymap.bind(KeyChord("k"), to: .globalCommandPalette, replacing: true) == nil)
    #expect(keymap.chord(for: .globalCommandPalette) == KeyChord("k"))
    #expect(keymap.chord(for: .commandPalette) == nil)

    #expect(keymap.bind(KeyChord("u", .option), to: .globalShowBoard) == nil)
    #expect(keymap.refusal(for: KeyChord("u", .option), binding: .boardOpen) == .usedBy(.globalShowBoard))
    #expect(keymap.refusal(for: KeyChord("u", .option), binding: .detailNext) == .usedBy(.globalShowBoard))
  }

  @Test func showBoardDefaultsToControlOptionCommandKAndStoresOnlyOverrides() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    #expect(keymap.binding(for: .globalShowBoard) == .chord(showBoardDefault))
    #expect(keymap.display(.globalShowBoard) == "⌃⌥⌘K")
    #expect(keymap.binding(for: .globalCommandPalette) == nil)
    #expect(keymap.isDefault(.globalCommandPalette))
    #expect(temporary.stored == nil)

    keymap.clear(.globalShowBoard)
    keymap.bind(KeyChord("p", controlOptionCommand), to: .globalCommandPalette)
    #expect(
      temporary.stored == [
        "version": 1,
        "bindings": [
          "global.showBoard": "none",
          "global.commandPalette": ["key": "p", "modifiers": ["control", "option", "command"]],
        ],
      ])
    let reopened = temporary.reopened()
    #expect(reopened.binding(for: .globalShowBoard) == nil)
    #expect(reopened.chord(for: .globalCommandPalette) == KeyChord("p", controlOptionCommand))

    keymap.resetAll()
    #expect(temporary.stored == nil)
    #expect(keymap.binding(for: .globalCommandPalette) == nil)
  }

  @Test func storedGlobalOverridesThatBreakARuleFallBack() throws {
    func load(_ entry: Any) throws -> [String?] {
      let temporary = try TemporaryKeymap(
        stored: ["version": 1, "bindings": ["global.showBoard": entry]] as [String: Any])
      defer { temporary.remove() }
      return [KeyAction.globalShowBoard, .commandPalette].map(temporary.keymap.display)
    }
    #expect(try load(["key": "k", "modifiers": ["shift"]]) == ["⌃⌥⌘K", "⌘K"])
    #expect(try load(["key": "n", "modifiers": ["control"]]) == ["⌃⌥⌘K", "⌘K"])
    #expect(try load(["key": "b", "modifiers": ["option"]]) == ["⌥B", "⌘K"])
    #expect(try load(["key": "k", "modifiers": ["command"]]) == ["⌘K", nil])
  }

  /// A user who bound ⌃⌥⌘K before Show board had it as its default keeps the binding.
  @Test func aNewDefaultNeverTakesAChordTheUserBound() throws {
    let newTaskOverride: [String: Any] = ["key": "k", "modifiers": ["control", "option", "command"]]
    let temporary = try TemporaryKeymap(
      stored: ["version": 1, "bindings": ["app.newTask": newTaskOverride]] as [String: Any])
    defer { temporary.remove() }
    let keymap = temporary.keymap
    #expect(keymap.chord(for: .newTask) == showBoardDefault)
    #expect(keymap.binding(for: .globalShowBoard) == nil)
    #expect(keymap.refusal(for: showBoardDefault, binding: .globalShowBoard) == .usedBy(.newTask))

    let registrar = FakeRegistrar()
    GlobalHotKeys(registrar: registrar).update(from: keymap)
    #expect(registrar.registered.isEmpty)

    keymap.clear(.refresh)
    #expect(
      temporary.stored
        == [
          "version": 1,
          "bindings": ["app.newTask": newTaskOverride, "app.refresh": "none", "global.showBoard": "none"],
        ])
    #expect(temporary.reopened().chord(for: .newTask) == showBoardDefault)
  }

  @Test func theRowWithoutADefaultResetsByClearing() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    keymap.bind(KeyChord("p", controlOptionCommand), to: .globalCommandPalette)

    var recorder = ShortcutRecorder()
    let reset = recorder.send(.reset(.globalCommandPalette, refusal: nil))
    #expect(reset == .cleared(.globalCommandPalette))
    reset?.apply(to: keymap)
    #expect(keymap.binding(for: .globalCommandPalette) == nil)
    #expect(temporary.stored == nil)
  }

  /// Carbon registers a key code, and the registrar finds it from the stored character, so a
  /// global row reads a key as a menu does and refuses the keypad.
  @Test func globalRowsReadKeysAsCommandRowsDo() throws {
    let event = try keyEvent(kVK_ANSI_K, "˚", [.control, .option, .command], ignoringModifiers: "k")
    let read = RecorderKey(event, for: .globalShowBoard)
    #expect(read == RecorderKey(event, for: .newTask))
    guard case .chord(let chord, _) = read else {
      Issue.record("\(read)")
      return
    }
    #expect(chord.modifiers == controlOptionCommand)

    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    func announcement(_ event: NSEvent) -> String? {
      var recorder = ShortcutRecorder()
      _ = recorder.send(.arm(.globalShowBoard))
      return RecorderKey(event, for: .globalShowBoard).event(recording: .globalShowBoard, keymap: temporary.keymap)
        .flatMap { recorder.send($0) }?.announcement
    }
    #expect(
      try announcement(keyEvent(kVK_ANSI_Keypad1, "1", [.control, .option, .command, .numericPad]))
        == "Control Option Command 1 on the keypad can’t be used as a shortcut.")
    #expect(
      try announcement(keyEvent(kVK_ANSI_K, "K", .shift)) == "Global shortcuts need Command, Option, or Control.")
    #expect(temporary.keymap.isDefault(.globalShowBoard))
  }

  /// On Dvorak – QWERTY ⌘, global ⌃C registers the key that the palette reads as ⌃J.
  @Test(.needsInstalledLayouts) func aGlobalChordThatTakesAPageOrPaletteKeyIsRefused() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let dvorak = try #require(KeyLayout(id: dvorakQwertyCommand))
    let abc = try #require(KeyLayout(id: "com.apple.keylayout.ABC"))
    #expect(keymap.keyTaken(by: KeyChord("c", .control), on: dvorak) == .action(.paletteDown))
    #expect(keymap.keyTaken(by: KeyChord("r", .control), on: dvorak) == .fixed)
    #expect(keymap.keyTaken(by: KeyChord("x", .control), on: dvorak) == nil)
    #expect(keymap.keyTaken(by: showBoardDefault, on: dvorak) == nil)
    #expect(keymap.keyTaken(by: KeyChord("c", .control), on: abc) == nil)

    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.globalShowBoard))
    let press = try keyEvent(kVK_ANSI_C, "\u{3}", .control, ignoringModifiers: "j")
    let event = try #require(
      RecorderKey(press, for: .globalShowBoard).event(recording: .globalShowBoard, keymap: keymap, layout: dvorak))
    #expect(
      recorder.send(event)?.announcement
        == "Control C uses the same key as Move selection down on this keyboard layout.")
    #expect(recorder.send(.replace) == nil)
    #expect(keymap.isDefault(.globalShowBoard))
  }

  /// A layout change, or a new page or palette binding, can make a saved global chord take a key.
  @Test(.needsInstalledLayouts) func registrationLeavesAChordThatTakesAPageOrPaletteKeyOff() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    let hotKeys = GlobalHotKeys(registrar: registrar)
    let controlC = KeyChord("c", .control)
    #expect(keymap.bind(controlC, to: .globalCommandPalette) == nil)
    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault, .globalCommandPalette: controlC])

    registrar.layout = try #require(KeyLayout(id: dvorakQwertyCommand))
    hotKeys.reregister(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault])
    #expect(hotKeys.failures == [.globalCommandPalette: .takesKey(.action(.paletteDown))])
    #expect(
      HotKeyFailure.takesKey(.action(.paletteDown)).message("⌃C")
        == "⌃C uses the same key as Move selection down on this keyboard layout.")

    #expect(keymap.bind(KeyChord("g", .control), to: .paletteDown) == nil)
    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault, .globalCommandPalette: controlC])
    #expect(hotKeys.failures.isEmpty)

    keymap.bind(KeyChord("j", .control), to: .paletteDown)
    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault])
  }

  @Test func registrationFollowsBindingChanges() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    let hotKeys = GlobalHotKeys(registrar: registrar)

    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault])
    #expect(hotKeys.failures.isEmpty)

    let calls = registrar.calls
    hotKeys.update(from: keymap)
    #expect(registrar.calls == calls)

    let controlOptionCommandB = KeyChord("b", controlOptionCommand)
    keymap.bind(controlOptionCommandB, to: .globalShowBoard)
    keymap.bind(KeyChord("p", controlOptionCommand), to: .globalCommandPalette)
    hotKeys.update(from: keymap)
    #expect(
      registrar.registered == [
        .globalShowBoard: controlOptionCommandB, .globalCommandPalette: KeyChord("p", controlOptionCommand),
      ])

    keymap.clear(.globalShowBoard)
    keymap.clear(.globalCommandPalette)
    hotKeys.update(from: keymap)
    #expect(registrar.registered.isEmpty)
  }

  /// Activation, a binding change, and a layout change each update the hot keys while a recorder is armed.
  @Test func recordingKeepsEveryHotKeyOffUntilItEnds() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    let hotKeys = GlobalHotKeys(registrar: registrar)
    hotKeys.update(from: keymap)

    hotKeys.suspend()
    #expect(registrar.registered.isEmpty)
    hotKeys.update(from: keymap)
    let controlOptionCommandB = KeyChord("b", controlOptionCommand)
    keymap.bind(controlOptionCommandB, to: .globalShowBoard)
    hotKeys.update(from: keymap)
    hotKeys.reregister(from: keymap)
    #expect(registrar.registered.isEmpty)

    hotKeys.resume(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: controlOptionCommandB])
  }

  /// Reset All moves ⌃⌥⌘K from Open command palette back to Show board, which comes first in the table.
  @Test func aChordThatMovesBetweenActionsRegistersForItsNewAction() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    let hotKeys = GlobalHotKeys(registrar: registrar)
    #expect(keymap.bind(showBoardDefault, to: .globalCommandPalette, replacing: true) == nil)
    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalCommandPalette: showBoardDefault])

    keymap.resetAll()
    hotKeys.update(from: keymap)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault])
    #expect(hotKeys.failures.isEmpty)
  }

  @Test func aRefusedChordStaysSavedAndShowsWhyUntilItRegisters() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    registrar.refusals[showBoardDefault] = .usedByAnotherApp
    let hotKeys = GlobalHotKeys(registrar: registrar)

    hotKeys.update(from: keymap)
    #expect(registrar.registered.isEmpty)
    #expect(hotKeys.failures == [.globalShowBoard: .usedByAnotherApp])
    #expect(keymap.chord(for: .globalShowBoard) == showBoardDefault)
    #expect(HotKeyFailure.usedByAnotherApp.message("⌃⌥⌘K") == "⌃⌥⌘K is used by another app.")

    let controlOptionCommandB = KeyChord("b", controlOptionCommand)
    keymap.bind(controlOptionCommandB, to: .globalShowBoard)
    hotKeys.update(from: keymap)
    #expect(hotKeys.failures.isEmpty)
    #expect(registrar.registered == [.globalShowBoard: controlOptionCommandB])

    keymap.resetAll()
    hotKeys.update(from: keymap)
    #expect(hotKeys.failures == [.globalShowBoard: .usedByAnotherApp])
    #expect(registrar.registered.isEmpty)

    registrar.refusals = [:]
    hotKeys.update(from: keymap)
    #expect(hotKeys.failures.isEmpty)
    #expect(registrar.registered == [.globalShowBoard: showBoardDefault])

    registrar.refusals[showBoardDefault] = .notOnLayout
    hotKeys.reregister(from: keymap)
    #expect(hotKeys.failures == [.globalShowBoard: .notOnLayout])
    #expect(registrar.registered.isEmpty)

    keymap.clear(.globalShowBoard)
    hotKeys.update(from: keymap)
    #expect(hotKeys.failures.isEmpty)
  }

  @Test func capturingARefusedChordAnnouncesWhy() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    let registrar = FakeRegistrar()
    let controlOptionCommandP = KeyChord("p", controlOptionCommand)
    registrar.refusals[controlOptionCommandP] = .usedByAnotherApp
    let hotKeys = GlobalHotKeys(registrar: registrar)

    hotKeys.update(from: keymap)
    hotKeys.suspend()

    let outcome = ShortcutRecorder.Outcome.captured(.globalCommandPalette, .chord(controlOptionCommandP))
    outcome.apply(to: keymap)
    hotKeys.update(from: keymap)
    hotKeys.resume(from: keymap)
    #expect(
      outcome.announcement(hotKeys: hotKeys)
        == "Open command palette set to Control Option Command P. Control Option Command P is used by another app.")
    #expect(outcome.announcement(hotKeys: nil) == "Open command palette set to Control Option Command P.")
  }

  @Test func theShortcutsSheetListsBoundGlobalKeys() throws {
    let temporary = try TemporaryKeymap()
    defer { temporary.remove() }
    let keymap = temporary.keymap
    func rows() -> [String] {
      KeyboardShortcutsView.globalRows(keymap: keymap).map { ([$0.title] + $0.keys).joined(separator: " ") }
    }
    #expect(rows() == ["Show board ⌃⌥⌘K"])
    keymap.bind(KeyChord("p", controlOptionCommand), to: .globalCommandPalette)
    #expect(rows() == ["Show board ⌃⌥⌘K", "Open command palette ⌃⌥⌘P"])
    keymap.clear(.globalShowBoard)
    keymap.clear(.globalCommandPalette)
    #expect(rows().isEmpty)
  }

  /// Registers a chord that nothing else on a Mac is likely to hold.
  @Test(.enabled("needs a session that can register ⌃⌥⇧⌘J") { await MainActor.run { canRegisterHotKeys() } })
  func carbonRegistersUnregistersAndDeliversAPress() throws {
    final class Presses { var actions: [KeyAction] = [] }
    let presses = Presses()
    let registrar = CarbonHotKeyRegistrar { presses.actions.append($0) }
    let unlikely = KeyChord("j", [.control, .option, .shift, .command])

    #expect(registrar.register(unlikely, for: .globalShowBoard) == nil)
    // macOS refuses a second exclusive registration of a chord, here from the same process.
    #expect(registrar.register(unlikely, for: .globalCommandPalette) == .usedByAnotherApp)
    registrar.unregister(.globalShowBoard)
    #expect(registrar.register(unlikely, for: .globalCommandPalette) == nil)
    #expect(registrar.register(KeyChord("☃", controlOptionCommand), for: .globalShowBoard) == .notOnLayout)

    var event: EventRef?
    try #require(
      CreateEvent(
        nil, OSType(kEventClassKeyboard), UInt32(kEventHotKeyPressed), GetCurrentEventTime(),
        EventAttributes(kEventAttributeNone), &event) == noErr)
    defer { ReleaseEvent(event) }
    var hotKeyID = CarbonHotKeyRegistrar.hotKeyID(for: .globalCommandPalette)
    try #require(
      SetEventParameter(
        event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
        MemoryLayout<EventHotKeyID>.size, &hotKeyID) == noErr)
    #expect(SendEventToEventTarget(event, GetEventDispatcherTarget()) == noErr)
    #expect(presses.actions == [.globalCommandPalette])

    registrar.unregister(.globalCommandPalette)
  }
}

/// A sandboxed session can refuse every hot key, with `eventInternalErr` for example. The probe
/// calls Carbon directly, so a fault in the registrar under test still fails the test. A chord that
/// another app holds also skips it, because the test needs that chord free.
@MainActor
private func canRegisterHotKeys() -> Bool {
  var hotKey: EventHotKeyRef?
  let status = RegisterEventHotKey(
    UInt32(kVK_ANSI_J), UInt32(controlKey | optionKey | shiftKey | cmdKey), EventHotKeyID(signature: 0, id: 0),
    GetEventDispatcherTarget(), OptionBits(kEventHotKeyExclusive), &hotKey)
  if let hotKey { UnregisterEventHotKey(hotKey) }
  return status == noErr
}
