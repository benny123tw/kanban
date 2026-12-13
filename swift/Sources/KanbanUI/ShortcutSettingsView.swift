import AppKit
import SwiftUI

struct ShortcutSettingsSection: View {
  @Environment(Keymap.self) private var keymap
  @Environment(GlobalHotKeys.self) private var hotKeys: GlobalHotKeys?
  @State private var recorder = ShortcutRecorder()
  @FocusState private var focusedRecorder: KeyAction?

  static let groups: [(title: String, actions: [KeyAction])] = {
    let scopes: [(String, Set<KeyScope>)] = [
      ("Global", [.global]), ("Commands", [.app]), ("Board", [.board]), ("Board and task detail", [.board, .detail]),
      ("Task detail", [.detail]), ("Command palette", [.palette]),
    ]
    return scopes.map { title, scopes in (title, KeyAction.allCases.filter { $0.scopes == scopes }) }
  }()

  var body: some View {
    SettingsSection(title: "Keyboard Shortcuts") {
      ForEach(Self.groups, id: \.title) { group in
        groupHeading(group.title)
        ForEach(group.actions, id: \.self) { action in
          if action.isFixed { fixedRow(action) } else { row(action) }
        }
      }
      SettingsRow {
        Text("Changes apply right away, in the menu bar and in every window.")
          .font(Theme.Font.meta).foregroundStyle(Theme.inkSecondary)
      } trailing: {
        Button("Reset All") {
          recorder = ShortcutRecorder()
          keymap.resetAll()
          AccessibilityNotification.Announcement("All shortcuts reset.").post()
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .disabled(!keymap.isCustomized)
      }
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

  private func groupHeading(_ title: String) -> some View {
    Text(title)
      .font(Theme.Font.meta.weight(.semibold))
      .foregroundStyle(Theme.inkSecondary)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 14)
      .padding(.top, 14)
      .padding(.bottom, 6)
      .accessibilityAddTraits(.isHeader)
  }

  private func row(_ action: KeyAction) -> some View {
    SettingsRow {
      VStack(alignment: .leading, spacing: 6) {
        Text(action.title)
        if case .refused(action, let binding, let refusal, _) = recorder.state {
          refusalLine(action, binding, refusal)
        } else if let failure = hotKeys?.failures[action], let binding = keymap.binding(for: action) {
          problem(failure.message(action.display(binding)), spoken: failure.message(action.spoken(binding)))
        }
      }
    } trailing: {
      HStack(spacing: 4) {
        if let defaultBinding = action.defaultBinding, !keymap.isDefault(action) {
          Button("Reset") {
            send(.reset(action, refusal: keymap.refusal(for: defaultBinding.trigger, binding: action)))
          }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: Theme.Metric.rowButtonHeight))
          .accessibilityLabel("Reset \(action.title) to \(action.spoken(defaultBinding))")
        }
        Button("Clear") { send(.clear(action)) }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: Theme.Metric.rowButtonHeight))
          .disabled(keymap.binding(for: action) == nil)
          .accessibilityLabel("Clear \(action.title) shortcut")
        recorderField(action)
      }
    }
  }

  private func recorderField(_ action: KeyAction) -> some View {
    let recording = recorder.recording == action
    let binding = keymap.binding(for: action)
    return Button {
      send(recording ? .cancel : .arm(action))
    } label: {
      Text(recording ? "Type shortcut" : keymap.display(action) ?? "None")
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
    .focused($focusedRecorder, equals: action)
    .background(ShortcutKeyMonitor(armed: recording, action: action, key: handle) { send(.disarm) })
    .accessibilityLabel("\(action.title) shortcut")
    .accessibilityValue(recording ? "Recording" : binding.map(action.spoken) ?? "None")
    .accessibilityHint(
      recording ? "Press the new shortcut. Escape cancels, Delete clears." : "Records a new shortcut.")
  }

  private func refusalLine(_ action: KeyAction, _ binding: KeyBinding, _ refusal: ChordRefusal) -> some View {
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

  private func fixedRow(_ action: KeyAction) -> some View {
    let chord = action.defaultChord
    return SettingsRow {
      Text(action.title)
    } trailing: {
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

    func disarms(on click: NSEvent) -> Bool {
      guard let window, click.window === window else { return false }
      return !bounds.contains(convert(click.locationInWindow, from: nil))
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
        if let self, self.disarms(on: event) { self.configuration?.disarm() }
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
