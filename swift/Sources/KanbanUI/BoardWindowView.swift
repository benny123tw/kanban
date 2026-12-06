import SwiftUI

/// The single board window (docs/m2-app-ui.md §4).
public struct BoardWindowView: View {
  @Bindable var model: BoardModel
  @FocusState private var keysFocused: Bool

  public init(model: BoardModel) { self.model = model }

  public var body: some View {
    HStack(spacing: 0) {
      SidebarView(model: model)
        .frame(width: Theme.Metric.sidebarWidth)
      Hairline(axis: .vertical)
      VStack(spacing: 0) {
        ToolbarView(model: model)
        Hairline()
        content
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
      .background(Theme.window)
    }
    .background(Theme.window)
    // The title bar is hidden: content starts at the window top, as in the design. The toolbar
    // shares the traffic lights' row, and the sidebar leaves room for the lights itself.
    .ignoresSafeArea(.container, edges: .top)
    .foregroundStyle(Theme.ink)
    .frame(minWidth: Theme.Metric.windowMinimum.width, minHeight: Theme.Metric.windowMinimum.height)
    .preferredColorScheme(.dark)
    // Keys live on the root, which never leaves the window. On the detail view they lost focus
    // as soon as Esc removed it or J/K replaced its content, so the next key went nowhere.
    .focusable()
    .focusEffectDisabled()
    .focused($keysFocused)
    .onAppear { keysFocused = true }
    .onChange(of: model.openTaskID) { keysFocused = true }
    .onChange(of: model.newTaskRequested) { if !model.newTaskRequested { keysFocused = true } }
    .onKeyPress(.escape) {
      guard detailOpen else { return .ignored }
      model.closeDetail()
      return .handled
    }
    .onKeyPress(characters: ["j", "k"]) { press in
      guard detailOpen else { return .ignored }
      Task { await model.openNeighbor(press.characters == "j" ? 1 : -1) }
      return .handled
    }
    .sheet(isPresented: $model.newTaskRequested) {
      NewTaskSheet(model: model)
    }
  }

  private var detailOpen: Bool { model.section == .board && model.openTaskID != nil }

  @ViewBuilder private var content: some View {
    switch model.phase {
    case .failed(let message):
      FailureView(message: message) { Task { await model.refresh() } }
    case .loading, .ready:
      let projection = model.projection ?? .empty(now: 0)
      switch model.section {
      case .board where model.openTaskID != nil:
        TaskDetailView(model: model)
      case .board:
        BoardContentView(model: model, projection: projection, loading: model.projection == nil)
      case .needsYou:
        NeedsYouListView(model: model, projection: projection)
      }
    }
  }
}

// MARK: - Sidebar

private struct SidebarView: View {
  @Bindable var model: BoardModel

  var body: some View {
    let projection = model.projection
    VStack(alignment: .leading, spacing: 14) {
      // Room for the window controls drawn over the hidden title bar: the design's 12 pt top
      // padding plus their 18 pt row, so the app mark sits 44 pt from the top.
      Color.clear.frame(height: 30)
      HStack(spacing: 8) {
        AppMark()
        Text("Kanban").font(Theme.Font.heading)
      }
      .padding(.horizontal, 6)

      VStack(spacing: 1) {
        NavRow(title: "Board", count: nil, selected: model.section == .board, shortcut: "1") {
          BoardGlyph()
        } action: {
          model.section = .board
        }
        NavRow(
          title: "Needs you", count: projection?.counts.attention, countColor: Theme.needsYou,
          selected: model.section == .needsYou, shortcut: "2"
        ) {
          StatusGlyph(.needsYou)
        } action: {
          model.section = .needsYou
        }
      }

      // Only the unassigned list scrolls, so navigation and the footer stay in the window.
      ScrollView(.vertical) {
        UnassignedSection(model: model)
      }
      .scrollIndicators(.automatic)
      .frame(maxHeight: .infinity, alignment: .top)

      // Outside the scroll area: the result of Create shows without scrolling, even when the
      // list is long or a conflict has just emptied it.
      if let notice = model.unassignedNotice {
        UnassignedNotice(text: notice) { model.unassignedNotice = nil }
          .padding(.leading, 8)
      }

      VStack(alignment: .leading, spacing: 4) {
        if let skipped = projection?.skippedLines, skipped > 0 {
          Text("\(skipped) log \(skipped == 1 ? "line" : "lines") skipped")
            .font(Theme.Font.small)
            .foregroundStyle(Theme.inkTertiary)
        }
        Text(model.dataDirectory)
          .font(Theme.Font.monoSmall)
          .foregroundStyle(Theme.inkTertiary)
          .textSelection(.enabled)
          .accessibilityLabel("Data directory \(model.dataDirectory)")
      }
      .padding(.horizontal, 8)
    }
    .padding(.horizontal, 10)
    .padding(.bottom, 12)
    .frame(maxHeight: .infinity, alignment: .top)
    .background(Theme.sidebar)
  }
}

private struct AppMark: View {
  var body: some View {
    RoundedRectangle(cornerRadius: 5)
      .fill(Color(hex: 0x1F2024))
      .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Color.white.opacity(0.08)))
      .overlay {
        HStack(alignment: .top, spacing: 1.1) {
          ForEach([9.0, 6.0, 3.5], id: \.self) { height in
            RoundedRectangle(cornerRadius: 1).fill(Theme.avatarInk).frame(width: 2.6, height: height)
          }
        }
        .frame(height: 9, alignment: .top)
      }
      .frame(width: 20, height: 20)
      .accessibilityHidden(true)
  }
}

private struct NavRow<Glyph: View>: View {
  let title: String
  let count: Int?
  var countColor = Theme.inkTertiary
  let selected: Bool
  let shortcut: KeyEquivalent
  @ViewBuilder let glyph: Glyph
  let action: () -> Void
  @State private var hovering = false

  var body: some View {
    Button(action: action) {
      HStack(spacing: 10) {
        glyph
        Text(title).font(Theme.Font.title)
        Spacer()
        if let count, count > 0 {
          Text("\(count)").font(Theme.Font.meta).monospacedDigit().foregroundStyle(countColor)
        }
      }
      .foregroundStyle(selected ? Theme.ink : Theme.inkNav)
      .padding(.horizontal, 8)
      .frame(height: Theme.Metric.navRowHeight)
      .background(
        RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
          .fill(selected ? Theme.rowSelected : hovering ? Theme.rowHover : .clear)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .keyboardShortcut(shortcut, modifiers: .command)
    .onHover { hovering = $0 }
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help("\(title) (⌘\(String(shortcut.character)))")
  }
}

private struct UnassignedSection: View {
  @Bindable var model: BoardModel

  var body: some View {
    let items = model.projection?.unassigned ?? []
    VStack(alignment: .leading, spacing: 2) {
      Button {
        model.unassignedNotice = nil
        withAnimation(Theme.Motion.disclosure) { model.unassignedExpanded.toggle() }
      } label: {
        HStack(spacing: 8) {
          Image(systemName: "chevron.right")
            .font(.system(size: 8.5, weight: .bold))
            .rotationEffect(.degrees(model.unassignedExpanded ? 90 : 0))
          Text("Unassigned").font(.system(size: 12, weight: .medium))
          Spacer()
          Text("\(items.count)").font(Theme.Font.meta).monospacedDigit()
        }
        .foregroundStyle(Theme.inkTertiary)
        .padding(.horizontal, 8)
        .frame(height: Theme.Metric.navRowHeight)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .disabled(items.isEmpty)
      .accessibilityLabel("Unassigned, \(items.count) sessions")
      .accessibilityValue(model.unassignedExpanded ? "expanded" : "collapsed")

      if model.unassignedExpanded && !items.isEmpty {
        ForEach(items) { item in
          UnassignedRow(item: item, model: model)
        }
      }
      if model.unassignedExpanded && !items.isEmpty {
        Text("Unassigned sessions never notify.")
          .font(.system(size: 11))
          .foregroundStyle(Theme.inkTertiary)
          .padding(.leading, 25)
          .padding(.top, 4)
      }
    }
  }
}

// MARK: - Toolbar

private struct Breadcrumb: View {
  let taskID: String
  let back: () -> Void
  @State private var hovering = false

  var body: some View {
    HStack(spacing: 8) {
      Button("Board", action: back)
        .buttonStyle(.plain)
        .foregroundStyle(hovering ? Theme.ink : Theme.inkNav)
        .onHover { hovering = $0 }
        .accessibilityLabel("Back to the board")
      Text("›").foregroundStyle(Theme.done)
      Text(taskID).foregroundStyle(Theme.inkTertiary)
    }
    .font(.system(size: 13))
  }
}

private struct DetailKeyHints: View {
  var body: some View {
    HStack(spacing: 6) {
      Keycap(text: "esc")
      Text("back")
      Keycap(text: "J").padding(.leading, 8)
      Keycap(text: "K")
      Text("next task")
    }
    .font(Theme.Font.meta)
    .foregroundStyle(Theme.inkTertiary)
    .accessibilityHidden(true)
  }
}

private struct ToolbarView: View {
  @Bindable var model: BoardModel

  var body: some View {
    HStack(spacing: 10) {
      if let taskID = model.openTaskID, model.section == .board {
        Breadcrumb(taskID: taskID) { model.closeDetail() }
        Spacer()
        DetailKeyHints()
          .padding(.trailing, 6)
      } else {
        Text(model.section == .board ? "Board" : "Needs you").font(Theme.Font.heading)
        Text(subtitle).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
        Spacer()
      }
      Button {
        Task { await model.refresh() }
      } label: {
        RefreshIcon(model: model)
        ShortcutLabel(title: "Refresh", keys: "⌘R")
      }
      .buttonStyle(KanbanButtonStyle(kind: .secondary))
      .keyboardShortcut("r", modifiers: .command)
      .disabled(model.isRefreshing)

      Button {
        model.newTaskRequested = true
      } label: {
        ShortcutLabel(title: "New Task", keys: "⌘N", onLight: true)
      }
      .buttonStyle(KanbanButtonStyle(kind: .primary))
      .keyboardShortcut("n", modifiers: .command)
    }
    .padding(.horizontal, 16)
    .frame(height: Theme.Metric.toolbarHeight)
  }

  private var subtitle: String {
    switch model.section {
    case .board:
      let count = model.projection?.openTaskCount ?? 0
      return "\(count) open \(count == 1 ? "task" : "tasks")"
    case .needsYou:
      return "Agents waiting on you"
    }
  }
}

// MARK: - Board

private struct BoardContentView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection
  let loading: Bool
  @State private var width: CGFloat = 0

  var body: some View {
    ScrollView(.vertical) {
      VStack(alignment: .leading, spacing: 0) {
        attention
          .padding(.horizontal, 8)
          .padding(.top, 8)
          .padding(.bottom, 4)
        columns
      }
    }
    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
  }

  private var attention: some View {
    VStack(spacing: 0) {
      GroupHeader(status: .needsYou, title: "Needs you", count: projection.attention.count)
      if projection.attention.isEmpty {
        Text(loading ? " " : "Nothing needs you.")
          .font(Theme.Font.body)
          .foregroundStyle(Theme.inkTertiary)
          .frame(maxWidth: .infinity, minHeight: Theme.Metric.attentionRowHeight, alignment: .leading)
          .padding(.horizontal, 10)
      }
      ForEach(projection.attention) { item in
        AttentionRow(item: item, now: projection.nowMs) { Task { await model.open(item.id) } }
      }
    }
  }

  private var columnWidth: CGFloat {
    let count = CGFloat(BoardColumn.allCases.count)
    let available = width - 32 - Theme.Metric.columnGap * (count - 1)
    return max(Theme.Metric.columnMinWidth, (available / count).rounded(.down))
  }

  private var columns: some View {
    ScrollView(.horizontal) {
      HStack(alignment: .top, spacing: Theme.Metric.columnGap) {
        ForEach(BoardColumn.allCases) { column in
          ColumnView(
            column: column,
            cards: projection.cards(in: column),
            overflow: column == .done ? projection.doneOverflow : 0,
            now: projection.nowMs,
            showEmpty: !loading && projection.taskCount > 0,
            selectedTaskID: model.selectedTaskID
          ) { id in Task { await model.open(id) } }
          // Leading, not the default center: an empty column's header and "No tasks" would float.
          .frame(width: columnWidth, alignment: .topLeading)
        }
      }
      .padding(.horizontal, 16)
      .padding(.top, 12)
      .padding(.bottom, 20)
      .overlay {
        if !loading && projection.taskCount == 0 {
          Text("No tasks yet. Create one with ⌘N or `kan new`.")
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkTertiary)
            .padding(.top, 60)
        }
      }
    }
    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
  }
}

private struct ColumnView: View {
  let column: BoardColumn
  let cards: [TaskCard]
  let overflow: Int
  let now: UInt64
  let showEmpty: Bool
  let selectedTaskID: String?
  let select: (String) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: Theme.Metric.cardStackGap) {
      HStack(spacing: 9) {
        StatusGlyph(column.status)
        Text(column.title).font(Theme.Font.title)
        Text("\(cards.count + overflow)").font(Theme.Font.meta).monospacedDigit().foregroundStyle(Theme.inkTertiary)
      }
      .padding(.horizontal, 4)
      .frame(height: Theme.Metric.groupHeaderHeight)
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(.isHeader)

      if cards.isEmpty && showEmpty {
        Text("No tasks")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.horizontal, 4)
          .padding(.vertical, 8)
      }
      ForEach(cards) { card in
        TaskCardView(card: card, now: now, selected: card.id == selectedTaskID) { select(card.id) }
      }
      if overflow > 0 {
        Text("\(overflow) more")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.horizontal, 4)
          .padding(.top, 2)
      }
    }
  }
}

// MARK: - Needs you

private struct NeedsYouListView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection

  var body: some View {
    ScrollView(.vertical) {
      VStack(alignment: .leading, spacing: 0) {
        if projection.attention.isEmpty {
          Text(model.projection == nil ? " " : "All clear. You will get a notification when an agent asks.")
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 14)
        } else {
          group("Needs input", status: .needsYou, items: projection.needsInput)
          group("Blocked", status: .blocked, items: projection.blockedAttention)
          Text(
            "These are the tasks that send notifications. A row leaves once the agent gets its answer or the task is unblocked."
          )
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.horizontal, 10)
          .padding(.top, 14)
        }
      }
      .padding(.horizontal, 8)
      .padding(.vertical, 8)
    }
  }

  @ViewBuilder
  private func group(_ title: String, status: StatusKind, items: [AttentionItem]) -> some View {
    if !items.isEmpty {
      GroupHeader(status: status, title: title, count: items.count)
        .padding(.top, 8)
      ForEach(items) { item in
        AttentionRow(item: item, now: projection.nowMs, height: Theme.Metric.listRowHeight) {
          Task { await model.open(item.id) }
        }
      }
    }
  }
}

// MARK: - New task and failure

private struct NewTaskSheet: View {
  let model: BoardModel
  @Environment(\.dismiss) private var dismiss
  @State private var title = ""
  @State private var error: String?
  @State private var pending = false
  @FocusState private var focused: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("New task").font(Theme.Font.heading)
      TextField("Task title", text: $title)
        .textFieldStyle(.plain)
        .font(Theme.Font.title)
        .padding(.horizontal, 10)
        .frame(height: 32)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
        .focused($focused)
        .disabled(pending)
        .onSubmit(create)
        .accessibilityLabel("Task title")
      if let error {
        Text(error).font(Theme.Font.meta).foregroundStyle(Theme.blockedText)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .keyboardShortcut(.cancelAction)
        Button("Create", action: create)
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || pending)
      }
    }
    .padding(20)
    .frame(width: 420)
    .background(Theme.card)
    .preferredColorScheme(.dark)
    .onAppear { focused = true }
  }

  private func create() {
    guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !pending else { return }
    pending = true
    Task {
      switch await model.createTask(title: title) {
      case .created: dismiss()
      case .failed(let message): error = message
      }
      pending = false
    }
  }
}

struct FailureView: View {
  var title = "Couldn’t read Kanban logs"
  let message: String
  let retry: () -> Void

  var body: some View {
    VStack(spacing: 10) {
      Text(title).font(Theme.Font.heading)
      Text(message)
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkSecondary)
        .multilineTextAlignment(.center)
        .textSelection(.enabled)
        .frame(maxWidth: 480)
      Button("Try again", action: retry)
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .padding(.top, 4)
    }
    .padding(24)
  }
}
