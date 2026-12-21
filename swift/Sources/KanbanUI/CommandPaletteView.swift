import SwiftUI

struct CommandPaletteLayer: View {
  let model: BoardModel
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.overlayFade) private var fade

  var body: some View {
    ZStack(alignment: .top) {
      if model.paletteOpen {
        Theme.paletteScrim
          .contentShape(Rectangle())
          .onTapGesture { model.paletteOpen = false }
          .accessibilityHidden(true)
          .transition(.opacity)
        CommandPaletteView(model: model)
          .padding(.top, Theme.Metric.paletteTopInset)
          .transition(
            reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: Theme.Motion.paletteScale, anchor: .top)))
          .id(model.paletteOpenings)
      }
    }
    .ignoresSafeArea()
    .animation(.easeOut(duration: fade), value: model.paletteOpen)
  }
}

/// Created each time the palette opens, so the query and selection start fresh.
struct CommandPaletteView: View {
  let model: BoardModel
  @Environment(Keymap.self) private var keymap
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.appearsActive) private var appearsActive
  @State private var query = ""
  @State private var selectedID: String?
  @FocusState private var queryFocused: Bool

  var body: some View {
    let results = results
    let selected = results.selection(selectedID)
    VStack(spacing: 0) {
      HStack(spacing: 12) {
        Image(systemName: "magnifyingglass")
          .font(.system(size: 14))
          .foregroundStyle(Theme.inkSecondary)
          .accessibilityHidden(true)
        TextField("Jump to a task or run an action…", text: $query)
          .textFieldStyle(.plain)
          .font(Theme.Font.paletteQuery)
          .foregroundStyle(Theme.ink)
          .focused($queryFocused)
          .reportsUndo(while: queryFocused)
          .onKeyPress { press in
            guard model.paletteOpen, queryFocused else { return .ignored }
            if press.key == .return, KeyModifiers(press.modifiers) == .command {
              if press.phase == .down { copyResumeCommand() }
              return .handled
            }
            switch keymap.action(for: ShortcutPress(press), in: .palette) {
            case .paletteDown: _ = move(1)
            case .paletteUp: _ = move(-1)
            default: return .ignored
            }
            return .handled
          }
          // The field does not take a new submit action when only the selection changes, so submit
          // reads the selection when it runs.
          .onSubmit(submit)
          .accessibilityLabel("Search tasks and actions")
        Keycap(text: "esc")
      }
      .padding(.horizontal, 18)
      .frame(height: Theme.Metric.paletteFieldHeight)
      Hairline()
      if results.rows.isEmpty {
        HStack(spacing: 0) {
          Text("No tasks or actions match “").fixedSize()
          Text(query.trimmingCharacters(in: .whitespacesAndNewlines)).truncationMode(.tail)
          Text("”.").fixedSize()
        }
        .lineLimit(1)
        .font(Theme.Font.emptyBody)
        .foregroundStyle(Theme.inkSecondary)
        .accessibilityElement(children: .combine)
        .padding(.horizontal, Theme.Metric.palettePadding + 12)
        .padding(.vertical, Theme.Metric.palettePadding + 18)
        .frame(maxWidth: .infinity, alignment: .leading)
      } else {
        list(results, selected: selected)
      }
      Hairline()
      PaletteFooter(copyEnabled: selected?.alternateAction != nil)
    }
    .frame(width: Theme.Metric.paletteWidth)
    .modifier(PaletteSurface(opaque: reduceTransparency))
    .accessibilityElement(children: .contain)
    .accessibilityLabel("Command palette")
    .onExitCommand { model.paletteOpen = false }
    .onKeyPress(.downArrow) { move(1) }
    .onKeyPress(.upArrow) { move(-1) }
    // Tab must stay handled even with no results: an ignored Tab hands the keyboard to the board behind
    // the palette, out of reach of these keys.
    .onKeyPress(keys: [.tab, .backTab]) { press in
      _ = move(press.key == .tab && !press.modifiers.contains(.shift) ? 1 : -1)
      return .handled
    }
    // In a key window, SwiftUI drops a request made in the update that shows the palette when ⌘K or `/` opened it,
    // so ask after that update.
    .task {
      await Task.yield()
      queryFocused = true
    }
    .onChange(of: appearsActive) { if appearsActive { queryFocused = true } }
    .onChange(of: query) { selectedID = nil }
  }

  private func list(_ results: PaletteResults, selected: PaletteEntry?) -> some View {
    let idTemplate = results.rows.compactMap(\.taskID).max { $0.count < $1.count } ?? ""
    return ScrollViewReader { proxy in
      ScrollView(.vertical) {
        LazyVStack(spacing: 0) {
          ForEach(Array(results.sections.enumerated()), id: \.element.kind) { index, section in
            ForEach(Array(section.entries.enumerated()), id: \.element.id) { position, entry in
              // The header and the first row scroll as one view, so selecting that row reveals both.
              VStack(spacing: 0) {
                if position == 0 {
                  PaletteSectionHeader(section: section.kind)
                    .padding(.top, index == 0 ? 0 : Theme.Metric.paletteSectionGap)
                }
                PaletteRow(
                  entry: entry, query: query, idTemplate: idTemplate, selected: entry.id == selected?.id,
                  run: { run(entry.action) }, runAlternate: entry.alternateAction.map { action in { run(action) } }
                )
              }
              .id(entry.id)
            }
          }
        }
        .padding(Theme.Metric.palettePadding)
      }
      .scrollBounceBehavior(.basedOnSize)
      .frame(height: min(Self.listHeight(results), Theme.Metric.paletteListMaxHeight))
      .onChange(of: selected?.id) {
        if let selected { proxy.scrollTo(selected.id) }
      }
      // A new query selects its first task or row, which can be the row that was already selected.
      .onChange(of: query) {
        if let first = results.rows.first { proxy.scrollTo(first.id, anchor: .top) }
        if let selected, selected.id != results.rows.first?.id { proxy.scrollTo(selected.id) }
      }
    }
  }

  private static func listHeight(_ results: PaletteResults) -> CGFloat {
    results.sections.enumerated().reduce(2 * Theme.Metric.palettePadding) { height, item in
      let (index, section) = item
      let rowHeight =
        switch section.kind {
        case .tasks: Theme.Metric.paletteTaskRowHeight
        case .actions, .scopes, .branches: Theme.Metric.paletteActionRowHeight
        }
      return height + (index == 0 ? 0 : Theme.Metric.paletteSectionGap) + Theme.Metric.paletteHeaderHeight
        + CGFloat(section.entries.count) * rowHeight
    }
  }

  private var results: PaletteResults { PaletteResults(query: query, entries: model.paletteEntries) }

  private func move(_ step: Int) -> KeyPress.Result {
    guard let id = results.id(movingFrom: selectedID, by: step) else { return .ignored }
    selectedID = id
    return .handled
  }

  private func submit() {
    if let entry = results.selection(selectedID) { run(entry.action) }
  }

  private func copyResumeCommand() {
    if let action = results.selection(selectedID)?.alternateAction { run(action) }
  }

  private func run(_ action: PaletteAction) {
    Task { await model.perform(action) }
  }
}

private struct PaletteSectionHeader: View {
  let section: PaletteSection

  var body: some View {
    Text(section.title)
      .font(Theme.Font.paletteHeader)
      .foregroundStyle(Theme.inkSecondary)
      .padding(.horizontal, 12)
      .padding(.bottom, 4)
      .frame(maxWidth: .infinity, alignment: .bottomLeading)
      .frame(height: Theme.Metric.paletteHeaderHeight)
      .accessibilityAddTraits(.isHeader)
  }
}

private struct PaletteRow: View {
  let entry: PaletteEntry
  let query: String
  /// The longest task ID listed. Every row sizes its ID column to it, so titles line up and no ID
  /// is cut off.
  let idTemplate: String
  let selected: Bool
  let run: () -> Void
  let runAlternate: (() -> Void)?
  @Environment(Keymap.self) private var keymap
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @State private var hovering = false

  var body: some View {
    Button(action: run) {
      HStack(spacing: 12) {
        switch entry.kind {
        case .task(let taskID, let status, _, let issue):
          StatusGlyph(status)
          ZStack(alignment: .leading) {
            Text(idTemplate).hidden()
            Text(taskID)
          }
          .font(Theme.Font.meta.monospacedDigit())
          .foregroundStyle(Theme.inkTertiary)
          .frame(minWidth: Theme.Metric.paletteIDWidth, alignment: .leading)
          .fixedSize()
          title
          if let issue {
            issueTag(issue)
          } else {
            Text(status.name)
              .font(Theme.Font.meta)
              .foregroundStyle(Theme.inkTertiary)
              .fixedSize()
          }
        case .action(let shortcut):
          title
          if let keys = shortcut.flatMap(keymap.display) {
            Keycap(text: keys)
          }
        case .scope:
          icon("square.grid.2x2")
          Text(entry.title)
            .font(Theme.Font.paletteRow)
            .foregroundStyle(Theme.ink)
            .lineLimit(1)
            .fixedSize()
          detail
        case .branch:
          icon("arrow.triangle.branch")
          Text(entry.title)
            .font(Theme.Font.command)
            .foregroundStyle(Theme.ink)
            .lineLimit(1)
            .layoutPriority(1)
          detail
        }
      }
      .padding(.horizontal, 12)
      .frame(height: height)
      .background(
        RoundedRectangle(cornerRadius: Theme.Metric.paletteRowRadius)
          .fill(selected ? selectedFill : hovering ? Theme.rowHover : .clear)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .accessibilityLabel(entry.accessibilityLabel)
    .accessibilityAddTraits(selected ? .isSelected : [])
    .accessibilityActions {
      if let runAlternate {
        Button("Copy resume command", action: runAlternate)
      }
    }
  }

  /// The issue takes the place of the status, which the glyph also shows.
  private func issueTag(_ issue: LinkedIssue) -> some View {
    HStack(spacing: 7) {
      Image(systemName: issue.system.symbol).font(.system(size: 10))
      Text(issue.key).font(Theme.Font.meta).truncationMode(.middle)
      if let status = issue.status { IssueStatusTag(status) }
    }
    .lineLimit(1)
    .foregroundStyle(Theme.inkSecondary)
    .frame(maxWidth: Theme.Metric.paletteIssueMaxWidth, alignment: .trailing)
    .fixedSize()
  }

  private func icon(_ symbol: String) -> some View {
    Image(systemName: symbol)
      .font(.system(size: 11, weight: .medium))
      .foregroundStyle(Theme.inkTertiary)
      .frame(width: 14)
      .accessibilityHidden(true)
  }

  private var detail: some View {
    Text(entry.detail(for: query) ?? "")
      .font(Theme.Font.meta)
      .foregroundStyle(Theme.inkTertiary)
      .lineLimit(1)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  private var title: some View {
    Text(entry.title)
      .font(Theme.Font.paletteRow)
      .foregroundStyle(Theme.ink)
      .lineLimit(1)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  private var height: CGFloat {
    switch entry.kind {
    case .task: Theme.Metric.paletteTaskRowHeight
    case .action, .scope, .branch: Theme.Metric.paletteActionRowHeight
    }
  }

  private var selectedFill: Color { reduceTransparency ? Theme.rowSelected : Theme.paletteRowSelected }
}

struct PaletteFooter: View {
  struct Hint: Equatable {
    let title: String
    let keys: [String]
    var dimmed = false
  }

  let copyEnabled: Bool
  @Environment(Keymap.self) private var keymap

  var body: some View {
    HStack(spacing: 16) {
      ForEach(Self.hints(keymap: keymap, copyEnabled: copyEnabled), id: \.title) { hint in
        HStack(spacing: 6) {
          ForEach(hint.keys, id: \.self) { Keycap(text: $0) }
          Text(hint.title)
        }
        .opacity(hint.dimmed ? 0.5 : 1)
      }
      Spacer(minLength: 0)
    }
    .font(Theme.Font.small)
    .foregroundStyle(Theme.inkTertiary)
    .padding(.horizontal, 16)
    .frame(height: Theme.Metric.paletteFooterHeight)
    .accessibilityHidden(true)
  }

  static func hints(keymap: Keymap, copyEnabled: Bool) -> [Hint] {
    var hints = [Hint(title: "move", keys: ["↑", "↓"])]
    for (action, title) in [(KeyAction.paletteUp, "move up"), (.paletteDown, "move down")]
    where !keymap.isDefault(action) {
      if let keys = keymap.display(action) { hints.append(Hint(title: title, keys: [keys])) }
    }
    hints.append(Hint(title: "open", keys: ["↩"]))
    hints.append(Hint(title: "copy resume command", keys: ["⌘", "↩"], dimmed: !copyEnabled))
    return hints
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
