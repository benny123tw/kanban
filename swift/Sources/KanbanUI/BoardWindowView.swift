import SwiftUI

public struct BoardWindowView: View {
  @Bindable var model: BoardModel
  @FocusState private var keysFocused: Bool
  /// The running swipe's amount: positive reveals the previous page, negative the next.
  @State private var swipe: CGFloat?
  /// The page a running swipe started on, and the neighbors it can reveal.
  @State private var swipeStart: SwipeStart?
  @State private var swipeCancellations = 0
  @State private var pageWidth: CGFloat = 0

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
    // Extending into the title bar relies on the sidebar's spacer to clear the window controls.
    .ignoresSafeArea(.container, edges: .top)
    .foregroundStyle(Theme.ink)
    .frame(minWidth: Theme.Metric.windowMinimum.width, minHeight: Theme.Metric.windowMinimum.height)
    .preferredColorScheme(.dark)
    // The root retains keyboard focus as Esc, J, or K replaces the detail.
    .focusable()
    .focusEffectDisabled()
    .focused($keysFocused)
    .onAppear { keysFocused = true }
    .onChange(of: model.openTaskID) { keysFocused = true }
    .onChange(of: model.page) {
      // Another input changed the page during a swipe, which must not then commit on top of it.
      guard swipeStart != nil else { return }
      swipe = nil
      swipeStart = nil
      swipeCancellations += 1
    }
    .onChange(of: model.newTaskRequested) {
      if !model.newTaskRequested { keysFocused = model.draft == nil }
    }
    // The root lets go while an edit is open, so the editor's field can take the keyboard.
    .onChange(of: model.draft == nil) { keysFocused = model.draft == nil }
    // Key repeat is left out: a held Esc would cancel the edit and then close the detail.
    .onKeyPress(.escape, phases: .down) { _ in
      guard detailOpen, swipe == nil else { return .ignored }
      // An open edit takes Esc even when its field has lost focus, so the draft is not dropped
      // together with the detail.
      if model.draft != nil {
        model.cancelEditing()
      } else {
        model.closeDetail()
      }
      return .handled
    }
    .onKeyPress(characters: ["j", "k"]) { press in
      guard detailOpen, swipe == nil, model.draft == nil else { return .ignored }
      Task { await model.openNeighbor(press.characters == "j" ? 1 : -1) }
      return .handled
    }
    .sheet(isPresented: $model.newTaskRequested) {
      NewTaskSheet(model: model)
    }
  }

  /// The sheet is its own window, but the board window still sees events outside it. The Go menu
  /// is disabled the same way.
  private var sheetOpen: Bool { model.newTaskRequested }

  private var detailOpen: Bool { model.section == .board && model.openTaskID != nil }

  @ViewBuilder private var content: some View {
    switch model.phase {
    case .failed(let message):
      FailureView(message: message) { Task { await model.refresh() } }
    case .loading, .ready:
      pages
    }
  }

  /// The current page, and while a swipe runs, the page it reveals. The lower page stays still
  /// under a shade: going back slides the current page off to the right, and going forward slides
  /// the next page in from the right over it.
  private var pages: some View {
    let amount = swipe ?? 0
    let revealed = amount > 0 ? swipeStart?.back : amount < 0 ? swipeStart?.forward : nil
    let progress = min(abs(amount), 1)
    let currentOffset = amount < 0 && revealed != nil ? 0 : amount * pageWidth
    let revealedOffset = amount > 0 ? 0 : pageWidth * (1 - progress)
    return ZStack(alignment: .topLeading) {
      if let revealed {
        PageView(model: model, page: revealed.page, revealing: revealed)
          .equatable()
          .overlay { if amount > 0 { Theme.swipeShade.opacity(1 - progress) } }
          .overlay(alignment: .leading) {
            if amount < 0 { SwipeEdgeShadow(edge: revealedOffset, pageWidth: pageWidth) }
          }
          .offset(x: revealedOffset)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
          .zIndex(amount > 0 ? 0 : 2)
      }
      PageView(model: model, page: model.page, revealing: nil)
        .equatable()
        .id(model.page)
        .overlay { if amount < 0, revealed != nil { Theme.swipeShade.opacity(progress) } }
        .overlay(alignment: .leading) {
          if amount > 0 { SwipeEdgeShadow(edge: currentOffset, pageWidth: pageWidth) }
        }
        .offset(x: currentOffset)
        .allowsHitTesting(swipe == nil)
        .zIndex(1)
    }
    .clipped()
    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pageWidth = $0 }
    .background(
      PageNavigationReader(
        swipesEnabled: !sheetOpen && (model.page != .board || !BoardContentView.columnsOverflow(in: pageWidth)),
        canGoBack: model.canGoBack && !sheetOpen, canGoForward: model.canGoForward && !sheetOpen,
        cancellation: swipeCancellations, update: swiped))
  }

  /// A finished swipe swaps the pages without animation: the revealed page is already in place.
  private func swiped(_ update: PageNavigationUpdate) {
    switch update {
    case .progress(let amount):
      if swipeStart == nil {
        swipeStart = SwipeStart(
          page: model.page, back: model.backHistory.last, forward: model.forwardHistory.last)
      }
      swipe = amount
    case .finished(let committed):
      let startedOn = swipeStart?.page
      var transaction = Transaction()
      transaction.disablesAnimations = true
      withTransaction(transaction) {
        swipe = nil
        swipeStart = nil
        if startedOn == model.page { go(committed) }
      }
    case .step(let direction):
      go(direction)
    }
  }

  private func go(_ direction: PageDirection?) {
    switch direction {
    case .back: model.goBack()
    case .forward: model.goForward()
    case nil: break
    }
  }
}

private struct SwipeStart {
  let page: Page
  let back: HistoryEntry?
  let forward: HistoryEntry?
}

/// One page of the content area. It reads the model itself and compares equal while it shows the
/// same page, so the many updates of a running swipe move it without rebuilding its contents.
private struct PageView: View, @MainActor Equatable {
  let model: BoardModel
  let page: Page
  /// The history entry the page is drawn from while a swipe reveals it.
  let revealing: HistoryEntry?

  static func == (lhs: PageView, rhs: PageView) -> Bool {
    lhs.model === rhs.model && lhs.page == rhs.page && (lhs.revealing == nil) == (rhs.revealing == nil)
  }

  /// Each page paints its own background, so a swipe moves a whole page rather than its content.
  var body: some View {
    content
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(Theme.window)
  }

  @ViewBuilder private var content: some View {
    let projection = model.projection ?? .empty(now: 0)
    let scroll = revealing.map(PageScroll.revealed) ?? .current(model, page: page)
    switch page {
    case .board:
      BoardContentView(
        model: model, projection: projection, loading: model.projection == nil,
        selectedTaskID: revealing.map(\.selectedTaskID) ?? model.selectedTaskID, scroll: scroll)
    case .needsYou:
      NeedsYouListView(model: model, projection: projection, scroll: scroll)
    case .working:
      StatusListView(
        model: model, status: .working,
        groups: projection.cards(in: .working).isEmpty
          ? [] : [TaskGroup(title: "Working", cards: projection.cards(in: .working))],
        empty: "No agent is working on a task right now.",
        footnote:
          "Newest activity first. A session with no events for 10 minutes is stale, and a task moves to Waiting for next once none of its sessions is working.",
        scrollKey: .working, scroll: scroll)
    case .waiting:
      StatusListView(
        model: model, status: .waiting, groups: projection.waitingGroups,
        empty: "Nothing is waiting for its next step.",
        footnote:
          "Idle: a session is open and waiting for its next prompt. Stale: no events for 10 minutes. Open: no session running.",
        scrollKey: .waiting, scroll: scroll)
    case .done:
      StatusListView(
        model: model, status: .done, groups: projection.doneGroups(now: model.nowMs),
        empty: "No finished tasks yet. Use Mark done in a task, or run kan done.",
        footnote: "A done task no longer binds its branch, so new sessions on that branch are not assigned to it.",
        scrollKey: .done, scroll: scroll)
    case .task(let taskID):
      TaskDetailView(
        model: model, taskID: taskID, detail: revealing.map(\.detail) ?? model.detail,
        error: revealing == nil ? model.detailError : nil, now: model.nowMs, scroll: scroll,
        interactive: revealing == nil
      ) { Task { await model.refresh() } }
    }
  }
}

/// A gradient just outside the leading edge of the page a swipe moves, cheaper than a shadow of
/// the whole page. It sits outside the page, so it fades over its own width as that edge nears the
/// right side, or it would stay on screen after the page has left and vanish at once.
private struct SwipeEdgeShadow: View {
  let edge: CGFloat
  let pageWidth: CGFloat

  var body: some View {
    let width = Theme.Metric.swipeShadowWidth
    LinearGradient(colors: [.clear, Theme.swipeShadow], startPoint: .leading, endPoint: .trailing)
      .frame(width: width)
      .offset(x: -width)
      .opacity(min(max((pageWidth - edge) / width, 0), 1))
      .allowsHitTesting(false)
  }
}

private struct SidebarView: View {
  @Bindable var model: BoardModel

  var body: some View {
    let projection = model.projection
    VStack(alignment: .leading, spacing: 14) {
      // Clear the window controls where BoardWindowView ignores the top safe area.
      Color.clear.frame(height: 30)
      HStack(spacing: 8) {
        BoardMarkTile(
          size: 20, radius: 5, fill: Theme.markTile, markSize: 12, style: .filled(Theme.avatarInk))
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
        statusRow(.working, count: projection?.cards(in: .working).count, shortcut: "3")
        statusRow(.waiting, count: projection?.cards(in: .waiting).count, shortcut: "4")
        statusRow(.done, count: projection?.doneCount, shortcut: "5")
      }

      ScrollView(.vertical) {
        UnassignedSection(model: model)
      }
      .scrollIndicators(.automatic)
      .frame(maxHeight: .infinity, alignment: .top)

      if let notice = model.unassignedNotice {
        UnassignedNotice(text: notice) { model.unassignedNotice = nil }
          .padding(.leading, 8)
      }

      VStack(alignment: .leading, spacing: 4) {
        if let issue = model.issue {
          Text(issue)
            .font(Theme.Font.small)
            .foregroundStyle(Theme.blockedText)
            .lineLimit(3)
            .textSelection(.enabled)
        }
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

extension SidebarView {
  private func statusRow(_ section: BoardSection, count: Int?, shortcut: KeyEquivalent) -> some View {
    NavRow(title: section.title, count: count, selected: model.section == section, shortcut: shortcut) {
      section.status.map { StatusGlyph($0) }
    } action: {
      model.section = section
    }
  }
}

extension BoardSection {
  var title: String {
    switch self {
    case .board: "Board"
    case .needsYou: "Needs you"
    case .working: "Working"
    case .waiting: "Waiting for next"
    case .done: "Done"
    }
  }

  var status: StatusKind? {
    switch self {
    case .board: nil
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    }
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
      Text("board")
      Keycap(text: "J").padding(.leading, 8)
      Keycap(text: "K")
      Text("next task")
    }
    .font(Theme.Font.meta)
    .foregroundStyle(Theme.inkTertiary)
    .accessibilityHidden(true)
  }
}

/// Back and forward, as at the leading edge of a Finder or Safari toolbar. Their shortcuts live on
/// the Go menu, so the buttons only name them in their help.
private struct HistoryButtons: View {
  let model: BoardModel

  var body: some View {
    HStack(spacing: 2) {
      button("Back", systemImage: "chevron.left", keys: "⌘[", target: model.backHistory.last) {
        model.goBack()
      }
      button("Forward", systemImage: "chevron.right", keys: "⌘]", target: model.forwardHistory.last) {
        model.goForward()
      }
    }
  }

  private func button(
    _ title: String, systemImage: String, keys: String, target: HistoryEntry?, action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      Image(systemName: systemImage)
        .font(Theme.Font.historyIcon)
        .frame(width: Theme.Metric.historyIconWidth)
    }
    .buttonStyle(KanbanButtonStyle(kind: .ghost))
    .disabled(target == nil)
    .help("\(title) (\(keys))")
    .accessibilityLabel(target.map { "\(title) to \(Self.name(of: $0.page))" } ?? title)
  }

  private static func name(of page: Page) -> String {
    switch page {
    case .board: BoardSection.board.title
    case .needsYou: BoardSection.needsYou.title
    case .working: BoardSection.working.title
    case .waiting: BoardSection.waiting.title
    case .done: BoardSection.done.title
    case .task(let taskID): taskID
    }
  }
}

private struct ToolbarView: View {
  @Bindable var model: BoardModel

  var body: some View {
    HStack(spacing: 10) {
      HistoryButtons(model: model)
      if let taskID = model.openTaskID, model.section == .board {
        Breadcrumb(taskID: taskID) { model.closeDetail() }
        Spacer()
        DetailKeyHints()
          .padding(.trailing, 6)
      } else {
        Text(model.section.title).font(Theme.Font.heading)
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
    case .working:
      return "At least one session running"
    case .waiting:
      return "Your move"
    case .done:
      return "Finished tasks, newest first"
    }
  }
}

private struct BoardContentView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection
  let loading: Bool
  let selectedTaskID: String?
  let scroll: PageScroll
  @State private var width: CGFloat = 0

  /// When the columns are wider than the page, horizontal scrolls move them instead of swiping.
  static func columnsOverflow(in width: CGFloat) -> Bool {
    let count = CGFloat(BoardColumn.allCases.count)
    return (width - 32 - Theme.Metric.columnGap * (count - 1)) / count < Theme.Metric.columnMinWidth
  }

  var body: some View {
    Group {
      if isEmpty {
        emptyBoard
      } else {
        ScrollView(.vertical) {
          VStack(alignment: .leading, spacing: 0) {
            attention
              .padding(.horizontal, 8)
              .padding(.top, 8)
              .padding(.bottom, 4)
            columnScroller
          }
        }
        .remembersScroll(.board, in: scroll)
      }
    }
    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
  }

  private var isEmpty: Bool { !loading && projection.taskCount == 0 }

  // No vertical scroller: the block centers in the remaining height, and the 960 × 600 window minimum leaves room for it.
  private var emptyBoard: some View {
    VStack(spacing: 0) {
      columnScroller
      EmptyBoardBlock { model.newTaskRequested = true }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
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
        AttentionRow(item: item, now: model.nowMs) { Task { await model.open(item.id) } }
      }
    }
  }

  private var columnWidth: CGFloat {
    let count = CGFloat(BoardColumn.allCases.count)
    let available = width - 32 - Theme.Metric.columnGap * (count - 1)
    return max(Theme.Metric.columnMinWidth, (available / count).rounded(.down))
  }

  private var columnScroller: some View {
    ScrollView(.horizontal) {
      HStack(alignment: .top, spacing: Theme.Metric.columnGap) {
        ForEach(BoardColumn.allCases) { column in
          ColumnView(
            column: column,
            cards: projection.cards(in: column),
            dropSession: column == .done ? nil : { key, taskID in model.dropSession(key, on: taskID) },
            overflow: column == .done ? projection.doneOverflow : 0,
            now: model.nowMs,
            showEmpty: !loading && projection.taskCount > 0,
            dimmed: isEmpty,
            selectedTaskID: selectedTaskID
          ) { id in Task { await model.open(id) } }
          .frame(width: columnWidth, alignment: .topLeading)
        }
      }
      .padding(.horizontal, 16)
      .padding(.top, 12)
      .padding(.bottom, isEmpty ? 0 : 20)
    }
    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    .remembersScroll(.columns, in: scroll)
  }
}

private struct EmptyBoardBlock: View {
  let newTask: () -> Void

  var body: some View {
    VStack(spacing: 14) {
      BoardMarkTile(
        size: Theme.Metric.emptyTileSize, radius: Theme.Metric.emptyTileRadius, fill: Theme.tile,
        markSize: 16, style: .outlined(Theme.inkTertiary))
      VStack(spacing: 6) {
        Text("No tasks yet")
          .font(Theme.Font.emptyTitle)
          .foregroundStyle(Theme.ink)
          .accessibilityAddTraits(.isHeader)
        Text("Create a task for the work you hand to an agent. Its sessions, branch, and questions show up here.")
          .font(Theme.Font.emptyBody)
          .foregroundStyle(Theme.inkSecondary)
          .lineSpacing(3)
      }
      .frame(maxWidth: Theme.Metric.emptyTextMaxWidth)
      HStack(spacing: 10) {
        Button(action: newTask) {
          ShortcutLabel(title: "New Task", keys: "⌘N")
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        Text("or run")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
        Text(#"kan new "Fix the login redirect""#)
          .font(Theme.Font.command)
          .foregroundStyle(Theme.inkBody)
          .textSelection(.enabled)
          .padding(.horizontal, 10)
          .frame(height: Theme.Metric.buttonHeight)
          .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.card))
          .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorder))
      }
      Text("Agent sessions that start without a task appear under Unassigned in the sidebar.")
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
        .lineSpacing(3)
        .frame(maxWidth: Theme.Metric.emptyTextMaxWidth)
        .padding(.top, 6)
    }
    .multilineTextAlignment(.center)
    .fixedSize(horizontal: false, vertical: true)
    .padding(.horizontal, 24)
    .padding(.top, 48)
    .padding(.bottom, 96)
  }
}

private struct ColumnView: View {
  let column: BoardColumn
  let cards: [TaskCard]
  /// Session key and task ID. Nil for the Done column, which takes no sessions.
  var dropSession: ((String, String) -> Bool)? = nil
  let overflow: Int
  let now: UInt64
  let showEmpty: Bool
  let dimmed: Bool
  let selectedTaskID: String?
  let select: (String) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: Theme.Metric.cardStackGap) {
      HStack(spacing: 9) {
        StatusGlyph(column.status)
          .opacity(dimmed ? 0.5 : 1)
        // Dim text with inkTertiary, not opacity: opacity would take the counts below the contrast floor.
        Text(column.title).font(Theme.Font.title)
          .foregroundStyle(dimmed ? Theme.inkTertiary : Theme.ink)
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
        TaskCardView(
          card: card, now: now, selected: card.id == selectedTaskID,
          dropSession: dropSession.map { drop in { key in drop(key, card.id) } }
        ) { select(card.id) }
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

private struct NeedsYouListView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection
  let scroll: PageScroll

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
    .remembersScroll(.needsYou, in: scroll)
  }

  @ViewBuilder
  private func group(_ title: String, status: StatusKind, items: [AttentionItem]) -> some View {
    if !items.isEmpty {
      GroupHeader(status: status, title: title, count: items.count)
        .padding(.top, 8)
      ForEach(items) { item in
        AttentionRow(item: item, now: model.nowMs, height: Theme.Metric.listRowHeight) {
          Task { await model.open(item.id) }
        }
      }
    }
  }
}

private struct StatusListView: View {
  @Bindable var model: BoardModel
  let status: StatusKind
  let groups: [TaskGroup]
  let empty: String
  let footnote: String
  let scrollKey: ScrollKey
  let scroll: PageScroll

  var body: some View {
    ScrollView(.vertical) {
      LazyVStack(alignment: .leading, spacing: 0) {
        if groups.isEmpty {
          Text(model.projection == nil ? " " : empty)
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 14)
        } else {
          ForEach(groups) { group in
            GroupHeader(status: status, title: group.title, count: group.cards.count)
              .padding(.top, 8)
            ForEach(group.cards) { card in
              TaskListRow(card: card, status: status, now: model.nowMs) {
                Task { await model.open(card.id) }
              }
            }
          }
          Text(footnote)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .padding(.horizontal, 10)
            .padding(.top, 14)
        }
      }
      .padding(.horizontal, 8)
      .padding(.vertical, 8)
    }
    .remembersScroll(scrollKey, in: scroll)
  }
}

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
      case .created, .assigned: dismiss()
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
