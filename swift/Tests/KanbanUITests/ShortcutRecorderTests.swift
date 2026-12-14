import AppKit
import Carbon.HIToolbox
import SwiftUI
import Testing

@testable import KanbanUI

private let shiftCommandT = KeyChord("t", [.shift, .command])
private let commandR = KeyChord("r")

@Suite struct ShortcutRecorderTests {
  @Test func armingThenAFreeChordCapturesIt() {
    var recorder = ShortcutRecorder()
    #expect(recorder.send(.arm(.newTask)) == .armed(.newTask))
    #expect(recorder.recording == .newTask)
    #expect(recorder.send(.press(shiftCommandT, refusal: nil)) == .captured(.newTask, .chord(shiftCommandT)))
    #expect(recorder.state == .idle)
  }

  @Test func onlyOneActionRecordsAtATime() {
    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.newTask))
    #expect(recorder.send(.arm(.refresh)) == .armed(.refresh))
    #expect(recorder.recording == .refresh)
    #expect(recorder.send(.press(shiftCommandT, refusal: nil)) == .captured(.refresh, .chord(shiftCommandT)))
  }

  @Test func escapeCancelsAndDeleteClears() {
    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.newTask))
    #expect(recorder.send(.cancel) == .cancelled(.newTask))
    #expect(recorder.state == .idle)

    _ = recorder.send(.arm(.newTask))
    #expect(recorder.send(.clear(.newTask)) == .cleared(.newTask))
    #expect(recorder.state == .idle)
  }

  @Test func aConflictKeepsRecordingUntilReplaceOrAnotherChord() {
    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.newTask))
    #expect(
      recorder.send(.press(commandR, refusal: .usedBy(.refresh))) == .refused(.newTask, .chord(commandR), .usedBy(.refresh)))
    #expect(recorder.recording == .newTask)
    #expect(recorder.send(.press(shiftCommandT, refusal: nil)) == .captured(.newTask, .chord(shiftCommandT)))

    _ = recorder.send(.arm(.newTask))
    _ = recorder.send(.press(commandR, refusal: .usedBy(.refresh)))
    #expect(recorder.send(.replace) == .replaced(.newTask, .chord(commandR), cleared: .refresh))
    #expect(recorder.state == .idle)
  }

  @Test func replaceStaysReachableAfterFocusLeavesTheRecorder() {
    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.newTask))
    _ = recorder.send(.press(commandR, refusal: .usedBy(.refresh)))
    #expect(recorder.send(.disarm) == nil)
    #expect(recorder.recording == nil)
    #expect(recorder.state == .refused(.newTask, .chord(commandR), .usedBy(.refresh), recording: false))
    #expect(recorder.send(.press(shiftCommandT, refusal: nil)) == nil)
    #expect(recorder.send(.replace) == .replaced(.newTask, .chord(commandR), cleared: .refresh))
  }

  @Test func replaceNeverTakesAFixedChord() {
    var recorder = ShortcutRecorder()
    _ = recorder.send(.arm(.newTask))
    _ = recorder.send(.press(KeyChord(","), refusal: .usedBy(.settings)))
    #expect(recorder.send(.replace) == nil)
    #expect(recorder.recording == .newTask)
  }

  @Test func eventsOutsideARecordingDoNothing() {
    var recorder = ShortcutRecorder()
    #expect(recorder.send(.press(shiftCommandT, refusal: nil)) == nil)
    #expect(recorder.send(.cancel) == nil)
    #expect(recorder.send(.replace) == nil)
    #expect(recorder.send(.disarm) == nil)
    _ = recorder.send(.arm(.newTask))
    #expect(recorder.send(.disarm) == nil)
    #expect(recorder.state == .idle)
  }

  @Test func resetBindsTheDefaultOrShowsWhoHoldsIt() {
    var recorder = ShortcutRecorder()
    #expect(recorder.send(.reset(.refresh, refusal: nil)) == .captured(.refresh, .chord(commandR)))
    #expect(
      recorder.send(.reset(.refresh, refusal: .usedBy(.newTask))) == .refused(.refresh, .chord(commandR), .usedBy(.newTask)))
    #expect(recorder.recording == nil)
    #expect(recorder.send(.replace) == .replaced(.refresh, .chord(commandR), cleared: .newTask))
  }

  @Test func announcementsNameTheActionAndSpellTheChordOut() {
    typealias Outcome = ShortcutRecorder.Outcome
    #expect(Outcome.captured(.newTask, .chord(shiftCommandT)).announcement == "New Task set to Shift Command T.")
    #expect(
      Outcome.refused(.newTask, .chord(commandR), .usedBy(.refresh)).announcement
        == "Command R is used by Refresh. Replace is available.")
    #expect(
      Outcome.refused(.newTask, .chord(KeyChord("q")), .reservedBySystem).announcement
        == "Command Q is reserved by macOS.")
    #expect(
      Outcome.replaced(.newTask, .chord(commandR), cleared: .refresh).announcement
        == "New Task set to Command R. Refresh cleared.")
    #expect(Outcome.cleared(.refresh).announcement == "Refresh shortcut cleared.")
  }

  @MainActor
  @Test func recorderKeysCancelClearLeaveOrRecord() throws {
    func key(_ code: Int, _ characters: String, _ flags: NSEvent.ModifierFlags, repeat: Bool = false) throws
      -> RecorderKey
    {
      RecorderKey(try keyEvent(code, characters, flags, repeat: `repeat`), for: .newTask)
    }
    #expect(try key(kVK_Escape, "\u{1B}", []) == .cancel)
    #expect(try key(kVK_Escape, "\u{1B}", .command) == .cancel)
    #expect(try key(kVK_Delete, "\u{7F}", []) == .clear)
    #expect(try key(kVK_ForwardDelete, "\u{F728}", .function) == .clear)
    #expect(try key(kVK_Tab, "\t", []) == .leave)
    #expect(try key(kVK_Tab, "\u{19}", .shift) == .leave)
    #expect(try key(kVK_ANSI_K, "k", .command, repeat: true) == .ignore)
    guard case .chord(let chord, _) = try key(kVK_ANSI_K, "k", [.command, .capsLock]) else {
      Issue.record("⌘K should record a chord")
      return
    }
    #expect(chord.modifiers == .command)
    #expect(try key(kVK_Delete, "\u{7F}", .command) != .clear)
    guard case .chord(_, let typed) = try key(kVK_ANSI_Comma, "?", [.shift, .command]) else {
      Issue.record("⇧⌘, should record a chord")
      return
    }
    #expect(typed == "?")
  }

  @MainActor
  @Test func aClickOutsideTheArmedFieldDisarmsIt() throws {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    let field = ShortcutKeyMonitor.MonitorView(frame: NSRect(x: 20, y: 20, width: 96, height: 24))
    window.contentView?.addSubview(field)
    func click(_ x: CGFloat, _ y: CGFloat, in target: NSWindow? = nil) throws -> NSEvent {
      try #require(
        NSEvent.mouseEvent(
          with: .leftMouseDown, location: NSPoint(x: x, y: y), modifierFlags: [], timestamp: 0,
          windowNumber: (target ?? window).windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    }
    #expect(try !field.disarms(on: click(30, 30)))
    #expect(try field.disarms(on: click(200, 150)))
    let other = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    #expect(try !field.disarms(on: click(200, 150, in: other)))
  }
}

/// The board window and the popover bind their buttons through the keymap, so a rebinding must
/// reach SwiftUI's key equivalents without a relaunch.
@MainActor
@Test func popoverButtonsFollowARebindingWithoutRelaunch() async throws {
  let keymap = try TemporaryKeymap()
  defer { keymap.remove() }
  let model = BoardModel(dataDirectory: nil, launchError: "fixture")
  var boardPresented = 0
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
  window.contentView = NSHostingView(
    rootView: PopoverView(model: model, presentBoard: { boardPresented += 1 }, presentSettings: {})
      .environment(keymap.keymap))

  func press(_ keyCode: Int, _ characters: String, _ flags: NSEvent.ModifierFlags) async throws -> Bool {
    await window.settle(turns: 3)
    model.newTaskRequested = false
    let event = try keyEvent(keyCode, characters, flags)
    _ = window.contentView?.performKeyEquivalent(with: event)
    return model.newTaskRequested
  }

  #expect(try await press(kVK_ANSI_N, "n", .command))
  keymap.keymap.bind(shiftCommandT, to: .newTask)
  #expect(try await !press(kVK_ANSI_N, "n", .command))
  #expect(try await press(kVK_ANSI_T, "t", [.shift, .command]))
  keymap.keymap.clear(.newTask)
  #expect(try await !press(kVK_ANSI_N, "n", .command))
  #expect(try await !press(kVK_ANSI_T, "t", [.shift, .command]))
  keymap.keymap.resetAll()
  #expect(try await press(kVK_ANSI_N, "n", .command))
  #expect(boardPresented == 3)
}
