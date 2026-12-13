import SwiftUI

enum PaletteSelectionMove: Int {
  case down = 1
  case up = -1

  init?(key: KeyEquivalent, modifiers: EventModifiers) {
    guard modifiers.subtracting(.capsLock) == .control else { return nil }
    switch key.character.lowercased() {
    case "j", "n": self = .down
    case "k", "p": self = .up
    default: return nil
    }
  }
}

/// Created each time the palette opens, so the query and selection start fresh.
struct CommandPaletteView: View {
  let model: BoardModel
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @State private var query = ""
  @State private var selectedID: String?
  @FocusState private var queryFocused: Bool

  private static let visibleRows = 8
  /// AppKit's `NSBackTabCharacter`, which Shift-Tab types.
  private static let backTab = KeyEquivalent("\u{19}")

  var body: some View {
    let results = results
    let selected = selection(in: results)
    VStack(spacing: 0) {
      HStack(spacing: 10) {
        Image(systemName: "magnifyingglass")
          .foregroundStyle(Theme.inkTertiary)
          .accessibilityHidden(true)
        TextField("Search tasks and commands", text: $query)
          .textFieldStyle(.plain)
          .font(Theme.Font.paletteQuery)
          .foregroundStyle(Theme.ink)
          .focused($queryFocused)
          .onKeyPress { press in
            guard model.paletteOpen, queryFocused,
              let movement = PaletteSelectionMove(key: press.key, modifiers: press.modifiers)
            else { return .ignored }
            _ = move(movement.rawValue)
            return .handled
          }
          // The field does not take a new submit action when only the selection changes, so submit
          // reads the selection when it runs.
          .onSubmit(submit)
          .accessibilityLabel("Search tasks and commands")
      }
      .padding(.horizontal, 16)
      .frame(height: Theme.Metric.paletteFieldHeight)
      Hairline()
      if results.isEmpty {
        Text("No matches")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.horizontal, 16)
          .frame(
            maxWidth: .infinity, minHeight: Theme.Metric.paletteRowHeight + 2 * Theme.Metric.palettePadding,
            alignment: .leading)
      } else {
        list(results, selected: selected)
      }
    }
    .frame(width: Theme.Metric.paletteWidth)
    .modifier(PaletteSurface(opaque: reduceTransparency))
    .onExitCommand { model.paletteOpen = false }
    .onKeyPress(.downArrow) { move(1) }
    .onKeyPress(.upArrow) { move(-1) }
    // Tab must stay handled even with no results: an ignored Tab hands the keyboard to the board behind
    // the palette, out of reach of these keys.
    .onKeyPress(keys: [.tab, Self.backTab]) { press in
      _ = move(press.key == .tab && !press.modifiers.contains(.shift) ? 1 : -1)
      return .handled
    }
    .onAppear { queryFocused = true }
    .onChange(of: query) { selectedID = nil }
  }

  private func list(_ results: [PaletteEntry], selected: PaletteEntry?) -> some View {
    let rows = CGFloat(min(results.count, Self.visibleRows))
    return ScrollViewReader { proxy in
      ScrollView(.vertical) {
        LazyVStack(spacing: 0) {
          ForEach(results) { entry in
            PaletteRow(entry: entry, selected: entry.id == selected?.id) { run(entry) }
              .id(entry.id)
          }
        }
        .padding(Theme.Metric.palettePadding)
      }
      .scrollBounceBehavior(.basedOnSize)
      .frame(height: rows * Theme.Metric.paletteRowHeight + 2 * Theme.Metric.palettePadding)
      .onChange(of: selected?.id) {
        if let id = selected?.id { proxy.scrollTo(id) }
      }
      // A new query selects its first result, which can be the entry that was already selected.
      .onChange(of: query) {
        if let id = results.first?.id { proxy.scrollTo(id) }
      }
    }
  }

  private var results: [PaletteEntry] { PaletteSearch.results(for: query, in: model.paletteEntries) }

  private func selection(in results: [PaletteEntry]) -> PaletteEntry? {
    results.first { $0.id == selectedID } ?? results.first
  }

  private func move(_ step: Int) -> KeyPress.Result {
    let results = results
    guard let selected = selection(in: results), let index = results.firstIndex(of: selected) else {
      return .ignored
    }
    selectedID = results[min(max(index + step, 0), results.count - 1)].id
    return .handled
  }

  private func submit() {
    if let entry = selection(in: results) { run(entry) }
  }

  private func run(_ entry: PaletteEntry) {
    Task { await model.perform(entry.action) }
  }
}

private struct PaletteRow: View {
  let entry: PaletteEntry
  let selected: Bool
  let action: () -> Void
  @Environment(Keymap.self) private var keymap
  @State private var hovering = false

  var body: some View {
    Button(action: action) {
      HStack(spacing: 10) {
        if let status = entry.status {
          StatusGlyph(status)
        } else {
          Color.clear.frame(width: 10, height: 10)
        }
        Text(entry.title)
          .font(Theme.Font.title)
          .foregroundStyle(Theme.ink)
          .lineLimit(1)
        if let detail = entry.detail {
          Text(detail)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .fixedSize()
        }
        Spacer(minLength: 12)
        if let keys = entry.keyAction.flatMap(keymap.display) {
          Keycap(text: keys)
        }
      }
      .padding(.horizontal, 10)
      .frame(height: Theme.Metric.paletteRowHeight)
      .background(
        RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
          .fill(selected ? Theme.rowSelected : hovering ? Theme.rowHover : .clear)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .accessibilityLabel(entry.accessibilityLabel)
    .accessibilityAddTraits(selected ? .isSelected : [])
  }
}

private struct PaletteSurface: ViewModifier {
  let opaque: Bool

  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.paletteRadius)
    if opaque {
      content
        .background(shape.fill(Theme.card))
        .overlay(shape.strokeBorder(Theme.cardBorderStrong))
    } else {
      content.glassEffect(.regular, in: shape)
    }
  }
}
