import AppKit
import SwiftUI

struct ShortcutSettingsView: View {
  struct KeyGroup {
    let title: String
    /// Where the group's keys work.
    let note: String
    let actions: [KeyAction]
  }

  @Environment(Keymap.self) private var keymap
  @Environment(GlobalHotKeys.self) private var hotKeys: GlobalHotKeys?
  @State private var recorder = ShortcutRecorder()
  @State private var confirmingReset = false
  @FocusState private var focusedRecorder: KeyAction?

  static let groups: [KeyGroup] = {
    let scopes: [(String, String, Set<KeyScope>)] = [
      ("Global", "From any app", [.global]),
      ("Commands", "While Kanban is active", [.app]),
      ("Board and lists", "Single keys on the board and the list pages", [.board, .list]),
      ("Board", "Single keys while the board has focus", [.board]),
      ("Lists", "Single keys on the list pages", [.list]),
      ("Every page", "On the board, the lists, and in a task or session", [.board, .list, .detail]),
      ("Task or session", "While a task or session is open", [.detail]),
      ("Command palette", "While the palette is open", [.palette]),
    ]
    return scopes.map { title, note, scopes in
      KeyGroup(title: title, note: note, actions: KeyAction.allCases.filter { $0.scopes == scopes })
    }
  }()

  var body: some View {
    Form {
      ForEach(Array(Self.groups.enumerated()), id: \.element.title) { index, group in
        Section {
          ForEach(group.actions, id: \.self) { action in
            row(action).id(SettingsRowID.shortcut(action))
          }
        } header: {
          VStack(alignment: .leading, spacing: 14) {
            if index == 0 {
              Text("Click a shortcut to record a new one. Esc cancels, Delete clears.")
                .font(.subheadline)
                .fontWeight(.regular)
                .foregroundStyle(.secondary)
            }
            HStack(alignment: .firstTextBaseline, spacing: 8) {
              SettingsHeading(group.title)
              Text(group.note).font(.subheadline).fontWeight(.regular).foregroundStyle(.secondary)
            }
          }
        }
      }
      Section {
        LabeledContent {
          Button("Reset All…") { confirmingReset = true }
            .disabled(!keymap.isCustomized)
        } label: {
          Text("Reset all shortcuts")
          Text("Every action goes back to its default key.")
        }
        .id(SettingsRowID.resetShortcuts)
      }
    }
    .formStyle(.grouped)
    .confirmationDialog("Reset all shortcuts?", isPresented: $confirmingReset) {
      Button("Reset All", role: .destructive) {
        recorder = ShortcutRecorder()
        keymap.resetAll()
        AccessibilityNotification.Announcement("All shortcuts reset.").post()
      }
    } message: {
      Text("Every action goes back to its default key.")
    }
    .onChange(of: focusedRecorder) { previous, current in
      if let recording = recorder.recording, previous == recording, current != recording { send(.disarm) }
    }
    .onChange(of: recorder.recording == nil) { _, idle in
      if idle { hotKeys?.resume(from: keymap) } else { hotKeys?.suspend() }
    }
    // Another app may have released a chord since the last try, and these rows show the result.
    .onAppear { hotKeys?.update(from: keymap) }
    .onDisappear {
      send(.disarm)
      hotKeys?.resume(from: keymap)
    }
  }

  @ViewBuilder private func row(_ action: KeyAction) -> some View {
    if action.isFixed {
      fixedRow(action)
    } else {
      ShortcutRow(action: action, recorder: recorder, focusedRecorder: $focusedRecorder, send: send, key: handle)
    }
  }

  private func fixedRow(_ action: KeyAction) -> some View {
    let chord = action.defaultChord
    return HStack {
      Text(action.title).frame(maxWidth: .infinity, alignment: .leading)
      Keycap(text: chord?.display ?? "")
        .frame(width: Theme.Metric.shortcutFieldWidth, height: Theme.Metric.rowButtonHeight)
        .help("This shortcut can’t be changed.")
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(action.title), \(chord?.spoken ?? "None"), can’t be changed")
  }

  private func handle(_ key: RecorderKey) {
    guard let action = recorder.recording, let event = key.event(recording: action, keymap: keymap) else { return }
    send(event)
  }

  private func send(_ event: ShortcutRecorder.Event) {
    guard let outcome = recorder.send(event) else { return }
    outcome.apply(to: keymap)
    // The announcement reads whether macOS took a captured chord, so recording has to end first.
    if recorder.recording == nil { hotKeys?.resume(from: keymap) }
    AccessibilityNotification.Announcement(outcome.announcement(hotKeys: hotKeys)).post()
  }
}

/// Clear and Reset show while the pointer is over the row or keyboard focus is in it. VoiceOver
/// reaches them as actions on the recorder field.
private struct ShortcutRow: View {
  private enum RowButton { case reset, clear }

  let action: KeyAction
  let recorder: ShortcutRecorder
  let focusedRecorder: FocusState<KeyAction?>.Binding
  let send: (ShortcutRecorder.Event) -> Void
  let key: (RecorderKey) -> Void
  @Environment(Keymap.self) private var keymap
  @Environment(GlobalHotKeys.self) private var hotKeys: GlobalHotKeys?
  @State private var hovering = false
  @FocusState private var focusedButton: RowButton?

  var body: some View {
    let binding = keymap.binding(for: action)
    let resetBinding = action.defaultBinding.flatMap { keymap.isDefault(action) ? nil : $0 }
    let revealed = hovering || focusedButton != nil || focusedRecorder.wrappedValue == action
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 4) {
        Text(action.title).frame(maxWidth: .infinity, alignment: .leading)
        HStack(spacing: 4) {
          if let resetBinding {
            Button("Reset") { reset(to: resetBinding) }
              .focused($focusedButton, equals: .reset)
          }
          if binding != nil {
            Button("Clear") { send(.clear(action)) }
              .focused($focusedButton, equals: .clear)
          }
        }
        .buttonStyle(KanbanButtonStyle(kind: .ghost, height: Theme.Metric.rowButtonHeight))
        .opacity(revealed ? 1 : 0)
        .accessibilityHidden(true)
        recorderField(binding)
          .accessibilityActions {
            if binding != nil {
              Button("Clear \(action.title) shortcut") { send(.clear(action)) }
            }
            if let resetBinding {
              Button("Reset \(action.title) to \(action.spoken(resetBinding))") { reset(to: resetBinding) }
            }
          }
      }
      if case .refused(action, let binding, let refusal, _) = recorder.state {
        refusalLine(binding, refusal)
      } else if let failure = hotKeys?.failures[action], let binding {
        problem(failure.message(action.display(binding)), spoken: failure.message(action.spoken(binding)))
      }
    }
    .contentShape(Rectangle())
    .onHover { hovering = $0 }
  }

  private func reset(to binding: KeyBinding) {
    send(.reset(action, refusal: keymap.refusal(for: binding.trigger, binding: action)))
  }

  private func recorderField(_ binding: KeyBinding?) -> some View {
    let recording = recorder.recording == action
    return Button {
      send(recording ? .cancel : .arm(action))
    } label: {
      Text(recording ? "Type a shortcut…" : keymap.display(action) ?? "Record")
        .foregroundStyle(recording || binding == nil ? Theme.inkTertiary : Theme.ink)
        .frame(width: Theme.Metric.shortcutFieldWidth)
    }
    .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
    .overlay {
      if recording {
        RoundedRectangle(cornerRadius: Theme.Metric.buttonRadius)
          .strokeBorder(Theme.cardSelectionRing, lineWidth: 2)
          .allowsHitTesting(false)
      }
    }
    .focused(focusedRecorder, equals: action)
    .background(ShortcutKeyMonitor(armed: recording, action: action, key: key) { send(.disarm) })
    .accessibilityLabel("\(action.title) shortcut")
    .accessibilityValue(recording ? "Recording" : binding.map(action.spoken) ?? "None")
    .accessibilityHint(
      recording ? "Press the new shortcut. Escape cancels, Delete clears." : "Records a new shortcut.")
  }

  private func refusalLine(_ binding: KeyBinding, _ refusal: ChordRefusal) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      problem(refusal.message(action.display(binding)), spoken: refusal.message(action.spoken(binding)))
      if let other = refusal.replaceable {
        Button("Replace") { send(.replace) }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
          .accessibilityLabel("Replace: use \(action.spoken(binding)) for \(action.title) and clear \(other.title)")
      }
    }
  }

  private func problem(_ message: String, spoken: String) -> some View {
    Text(message)
      .font(Theme.Font.meta)
      .foregroundStyle(Theme.blockedText)
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityLabel(spoken)
  }
}

/// While its recorder field is armed, takes key presses in its window before the menu bar and
/// the window's key equivalents see them, so a chord such as ⌘K records instead of running.
/// Clicking the field arms it without focusing it, so SwiftUI's focus can't tell when a later
/// click moves on to another control. A click outside the field disarms it instead.
struct ShortcutKeyMonitor: NSViewRepresentable {
  let armed: Bool
  let action: KeyAction
  let key: (RecorderKey) -> Void
  let disarm: () -> Void

  func makeNSView(context: Context) -> MonitorView {
    let view = MonitorView()
    view.configuration = self
    return view
  }

  func updateNSView(_ view: MonitorView, context: Context) {
    view.configuration = self
    view.updateMonitors()
  }

  static func dismantleNSView(_ view: MonitorView, coordinator: ()) {
    view.stop()
  }

  final class MonitorView: NSView {
    var configuration: ShortcutKeyMonitor?
    private var monitors: [Any] = []
    private var observedWindow: NSWindow?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      stop()
      updateMonitors()
    }

    func updateMonitors() {
      let wanted = configuration?.armed == true && window != nil
      if wanted, monitors.isEmpty {
        start()
      } else if !wanted {
        stop()
      }
    }

    func disarms(onClickAt location: NSPoint, in clicked: NSWindow?) -> Bool {
      guard let window, clicked === window else { return false }
      return !bounds.contains(convert(location, from: nil))
    }

    private func start() {
      let keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard let self, let window = self.window, window.isKeyWindow, event.window === window,
          let configuration = self.configuration
        else { return event }
        let key = RecorderKey(event, for: configuration.action)
        configuration.key(key)
        return key == .leave ? event : nil
      }
      let clicks = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) {
        [weak self] event in
        if let self, self.disarms(onClickAt: event.locationInWindow, in: event.window) { self.configuration?.disarm() }
        return event
      }
      monitors = [keys, clicks].compactMap { $0 }
      observedWindow = window
      NotificationCenter.default.addObserver(
        self, selector: #selector(windowResignedKey), name: NSWindow.didResignKeyNotification, object: window)
    }

    func stop() {
      if let observedWindow {
        NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: observedWindow)
      }
      observedWindow = nil
      monitors.forEach(NSEvent.removeMonitor)
      monitors = []
    }

    @objc private func windowResignedKey(_ notification: Notification) {
      configuration?.disarm()
    }
  }
}
