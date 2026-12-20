import SwiftUI

struct KeyboardShortcutsLayer: View {
  let model: BoardModel
  @Environment(\.overlayFade) private var fade

  var body: some View {
    ZStack(alignment: .top) {
      if model.shortcutsOpen {
        Color.clear
          .contentShape(Rectangle())
          .onTapGesture { model.shortcutsOpen = false }
          .accessibilityHidden(true)
        KeyboardShortcutsView { model.shortcutsOpen = false }
          .padding(.top, Theme.Metric.shortcutsTopInset)
          .padding(.bottom, Theme.Metric.shortcutsBottomInset)
          .transition(.opacity)
          .zIndex(1)
          .id(model.shortcutsOpenings)
      }
    }
    .ignoresSafeArea()
    .allowsHitTesting(model.shortcutsOpen)
    .animation(.easeOut(duration: fade), value: model.shortcutsOpen)
  }
}

struct KeyboardShortcutsView: View {
  typealias Row = (title: String, keys: [String])

  let close: () -> Void
  @Environment(Keymap.self) private var keymap
  @Environment(\.appearsActive) private var appearsActive
  @FocusState private var focused: Bool

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.paletteRadius)
    VStack(alignment: .leading, spacing: 16) {
      Text("Keyboard Shortcuts")
        .font(Theme.Font.paletteQuery.weight(.semibold))
        .accessibilityAddTraits(.isHeader)
      Hairline()
      // A scroll view takes all the height it is offered, so it stands in only when the groups don't fit.
      ViewThatFits(in: .vertical) {
        groups
        ScrollView(.vertical) { groups }
      }
    }
    .padding(20)
    .frame(width: Theme.Metric.paletteWidth)
    // Clicks on the padding belong to the panel, even where there is no row.
    .background { shape.fill(Theme.card).onTapGesture {} }
    .overlay { shape.strokeBorder(Theme.cardBorderStrong).allowsHitTesting(false) }
    .focusable()
    .focusEffectDisabled()
    .focused($focused)
    .onAppear { focused = true }
    .onChange(of: appearsActive) { if appearsActive { focused = true } }
    .onKeyPress { press in
      if Self.dismisses(on: ShortcutPress(press), keymap: keymap) {
        close()
        return .handled
      }
      return press.modifiers.contains(.command) ? .ignored : .handled
    }
    .accessibilityAction(.escape, close)
  }

  private var groups: some View {
    Grid(alignment: .topLeading, horizontalSpacing: 24, verticalSpacing: 16) {
      // With the default keys, seven rows beside the board's seven, so the project keys add no height to the sheet. A
      // rebound project key splits its row, and the sheet may then scroll.
      GridRow {
        group("Board and lists") {
          shortcuts(Self.pageRows(in: .board, keymap: keymap))
        }
        group("Anywhere in the window") {
          shortcuts("Toggle command palette", [.commandPalette])
          shortcuts("New task", [.newTask])
          shortcuts("Refresh", [.refresh])
          shortcuts(Self.numberedRows("Go to section", BoardSection.allCases.map(\.keyAction), keymap: keymap))
          shortcuts(Self.numberedRows("Go to All projects / a favorite", KeyAction.projectKeys, keymap: keymap))
          shortcuts("Next / previous project", [.nextProject, .previousProject])
          shortcuts("Back / forward", [.back, .forward])
        }
      }
      GridRow {
        group("Task or session") {
          shortcuts(Self.pageRows(in: .detail, keymap: keymap))
        }
        group("Command palette") {
          shortcuts(Self.pageRows(in: .palette, keymap: keymap))
        }
      }
      // Beside the global group, so the sheet grows no taller with both global shortcuts bound.
      GridRow {
        group("Selected rows") {
          shortcuts(Self.selectionRows(keymap: keymap))
        }
        let global = Self.globalRows(keymap: keymap)
        if !global.isEmpty {
          group("Anywhere on your Mac") { shortcuts(global) }
        }
      }
    }
  }

  private func group<Rows: View>(_ title: String, @ViewBuilder rows: () -> Rows) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(title)
        .font(Theme.Font.heading)
        .accessibilityAddTraits(.isHeader)
      rows()
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func shortcuts(_ title: String, _ actions: [KeyAction]) -> some View {
    shortcuts(Self.rows(title, actions, keymap: keymap))
  }

  private func shortcuts(_ rows: [Row]) -> some View {
    ForEach(rows, id: \.title) { shortcut($0.title, $0.keys) }
  }

  static func dismisses(on press: ShortcutPress, keymap: Keymap) -> Bool {
    guard press.phase == .down else { return false }
    if press.key == .escape, !press.hasShortcutModifiers { return true }
    return keymap.action(for: press, in: .board) == .boardShortcuts
  }

  static func pageRows(in scope: KeyScope, keymap: Keymap) -> [Row] {
    func group(_ title: String, _ actions: [KeyAction], before: [String] = [], after: [String] = []) -> [Row] {
      rows(title, actions, keymap: keymap, before: before, after: after).filter { !$0.keys.isEmpty }
    }

    var result: [Row]
    switch scope {
    case .board, .list:
      result = group("Move between cards", [.boardCursorDown, .boardCursorUp], after: ["↓", "↑"])
      if scope == .board {
        result += group("Move between columns", [.boardCursorLeft, .boardCursorRight], after: ["←", "→"])
      }
      result += group("First / last card", [.boardFirst, .boardLast])
    case .detail:
      result = group("Next / previous task or session", [.detailNext, .detailPrevious])
    case .palette:
      return group("Move selection", [.paletteDown, .paletteUp], before: ["↓", "↑"]) + [
        ("Next / previous", ["⌃N", "⌃P", "Tab", "⇧Tab"]),
        ("Run selected entry", ["↩"]),
        ("Copy resume command", ["⌘↩"]),
        ("Close command palette", ["esc"]),
      ]
    case .global, .app:
      return []
    }
    result += group("Scroll half a page down / up", [.boardHalfPageDown, .boardHalfPageUp])
    if scope == .detail {
      result.append(("Close task or session", ["esc"]))
    } else {
      result += group("Open selected card", [.boardOpen], before: ["↩"])
    }
    result += group("Open command palette", [.boardPalette])
    result += group("Toggle keyboard shortcuts", [.boardShortcuts])
    return result
  }

  /// Extending works on Catch Up, and dismissing also in the sidebar's Unassigned list.
  static func selectionRows(keymap: Keymap) -> [Row] {
    rows("Extend selection", [.listExtendDown, .listExtendUp], keymap: keymap, after: ["⇧↓", "⇧↑"])
      + [("Dismiss selected sessions", ["⌫", "⌘⌫"])]
  }

  /// Keys on consecutive digits with the same modifiers read as one keycap, such as ⌥⌘1–6, so the row fits the sheet.
  static func numberedRows(_ title: String, _ actions: [KeyAction], keymap: Keymap) -> [Row] {
    let chords = actions.compactMap(keymap.chord)
    let digits = chords.compactMap(\.key.wholeNumberValue)
    guard let first = chords.first, let last = digits.last, chords.count == actions.count,
      digits.count == chords.count, chords.allSatisfy({ $0.modifiers == first.modifiers }),
      zip(digits, digits.dropFirst()).allSatisfy({ $1 == $0 + 1 })
    else { return rows(title, actions, keymap: keymap) }
    return [(title, ["\(first.display)–\(last)"])]
  }

  static func globalRows(keymap: Keymap) -> [Row] {
    KeyAction.allCases.filter { $0.scopes.contains(.global) }.compactMap { action in
      keymap.display(action).map { (action.title, [$0]) }
    }
  }

  static func rows(
    _ title: String, _ actions: [KeyAction], keymap: Keymap, before: [String] = [], after: [String] = [],
    title rowTitle: (KeyAction) -> String = { $0.title }, display: ((KeyAction) -> String?)? = nil
  ) -> [Row] {
    let display = display ?? keymap.display
    guard actions.count > 1, !actions.allSatisfy(keymap.isDefault) else {
      return [(title, before + actions.compactMap(display) + after)]
    }
    let fixed = before + after
    let actionRows = actions.map { (rowTitle($0), display($0).map { [$0] } ?? []) }
    return fixed.isEmpty ? actionRows : actionRows + [(title, fixed)]
  }

  @ViewBuilder private func shortcut(_ action: String, _ keys: [String]) -> some View {
    if !keys.isEmpty {
      HStack(spacing: 4) {
        Text(action)
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkSecondary)
        Spacer(minLength: 4)
        ForEach(keys, id: \.self) { Keycap(text: $0) }
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(([action] + keys).joined(separator: ", "))
    }
  }
}

extension KeyEquivalent {
  /// AppKit's `NSBackTabCharacter`, which Shift-Tab types.
  static let backTab = KeyEquivalent("\u{19}")
}
