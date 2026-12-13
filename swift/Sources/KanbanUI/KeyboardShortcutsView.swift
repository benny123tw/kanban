import SwiftUI

struct KeyboardShortcutsView: View {
  let close: () -> Void
  @Environment(Keymap.self) private var keymap
  @FocusState private var focused: Bool

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.paletteRadius)
    VStack(alignment: .leading, spacing: 16) {
      Text("Keyboard Shortcuts")
        .font(Theme.Font.paletteQuery.weight(.semibold))
        .accessibilityAddTraits(.isHeader)
      Hairline()
      Grid(alignment: .topLeading, horizontalSpacing: 24, verticalSpacing: 16) {
        GridRow {
          group("Board") {
            shortcut("Move between cards", ["j", "k", "↓", "↑"])
            shortcut("Move between columns", ["h", "l", "←", "→"])
            shortcut("First / last card", ["gg", "G"])
            shortcut("Scroll half a page down / up", ["⌃D", "⌃U"])
            shortcut("Open selected card", ["↩", "o"])
            shortcut("Open command palette", ["/"])
            shortcut("Toggle keyboard shortcuts", ["?"])
          }
          group("Task detail") {
            shortcut("Next / previous task", ["j", "k"])
            shortcut("Scroll half a page down / up", ["⌃D", "⌃U"])
            shortcut("Return to board", ["esc"])
            shortcut("Open command palette", ["/"])
            shortcut("Toggle keyboard shortcuts", ["?"])
          }
        }
        GridRow {
          group("Command palette") {
            shortcut("Move selection", ["↓", "↑", "⌃J", "⌃K"])
            shortcut("Next / previous", ["⌃N", "⌃P", "Tab", "⇧Tab"])
            shortcut("Run selected entry", ["↩"])
            shortcut("Close command palette", ["esc"])
          }
          group("Anywhere in the window") {
            shortcuts("Toggle command palette", [.commandPalette])
            shortcuts("New task", [.newTask])
            shortcuts("Refresh", [.refresh])
            shortcuts("Go to section", BoardSection.allCases.map(\.keyAction))
            shortcuts("Back / forward", [.back, .forward])
          }
        }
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
    .onKeyPress { press in
      guard !press.hasShortcutModifiers else { return .ignored }
      if press.phase == .down, press.key == .escape || press.characters == "?" { close() }
      return .handled
    }
    .accessibilityAction(.escape, close)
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
    ForEach(Self.rows(title, actions, keymap: keymap), id: \.title) { shortcut($0.title, $0.keys) }
  }

  /// A group shares one row while every action in it keeps its default. Once one changes, each
  /// action gets its own row, so no key reads as another action's.
  static func rows(_ title: String, _ actions: [KeyAction], keymap: Keymap) -> [(title: String, keys: [String])] {
    guard actions.count > 1, !actions.allSatisfy(keymap.isDefault) else {
      return [(title, actions.compactMap(keymap.display))]
    }
    return actions.map { ($0.title, keymap.display($0).map { [$0] } ?? []) }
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

extension KeyPress {
  var hasShortcutModifiers: Bool { !modifiers.isDisjoint(with: [.command, .control, .option]) }
}
