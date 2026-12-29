import AppKit
import SwiftUI

public struct BoardWindowView: View {
  @Bindable var model: BoardModel
  @Environment(Keymap.self) private var keymap
  @FocusState private var keysFocused: Bool
  @State private var swipe = PageSwipe()
  @State private var swipeCancellations = 0
  @State private var unassignedTitleOpen = false
  @State private var gPrefix = BoardGPrefix()
  @State private var commandHold = CommandHoldTracker()
  @State private var boardWindow = WindowReference()

  public init(model: BoardModel) { self.model = model }

  public var body: some View {
    HStack(spacing: 0) {
      SidebarView(model: model)
        .frame(width: Theme.Metric.sidebarWidth)
      Hairline(axis: .vertical)
      VStack(spacing: 0) {
        ToolbarView(model: model, showsKeyHints: keyScopeAsideFromSwipe != nil, swipe: swipe)
        Hairline()
        content
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .background(pageNavigationReader)
      }
      .background(Theme.window)
    }
    .environment(\.showsShortcutBadges, commandHold.held && !model.pagesCovered)
    .environment(\.snoozeTimes, model.snoozeTimes)
    .background(Theme.window)
    .ignoresSafeArea(.container, edges: .top)
    .foregroundStyle(Theme.ink)
    .frame(minWidth: Theme.Metric.windowMinimum.width, minHeight: Theme.Metric.windowMinimum.height)
    .background(WindowReference.Reader(reference: boardWindow))
    // The root retains keyboard focus as Esc, J, or K replaces the detail.
    .focusable()
    .focusEffectDisabled()
    .focused($keysFocused)
    .onAppear { keysFocused = true }
    .onChange(of: model.openDetail) { reclaimKeys() }
    .onChange(of: model.navigation) { dropSwipe() }
    // Covering the pages stops the reader's running swipe without a `.finished` report.
    .onChange(of: model.pagesCovered) {
      if model.pagesCovered {
        deactivateCommandHold()
        dropSwipe()
      } else {
        reclaimKeys()
      }
    }
    .onChange(of: model.sheetOpen) {
      if model.sheetOpen { model.paletteOpen = false }
    }
    .onChange(of: model.navigation) { model.paletteOpen = false }
    .onDisappear {
      deactivateCommandHold()
      model.paletteOpen = false
      model.shortcutsOpen = false
    }
    .task(id: commandHold.deadline) { [deadline = commandHold.deadline] in
      guard let deadline else { return }
      let clock = ContinuousClock()
      do { try await clock.sleep(until: deadline) } catch { return }
      guard !Task.isCancelled, commandHold.deadline == deadline, !model.pagesCovered else { return }
      commandHold.tick(at: clock.now)
    }
    .onChange(of: model.draft == nil) { reclaimKeys() }
    .onPreferenceChange(UnassignedTitleEditing.self) { unassignedTitleOpen = $0 }
    .onChange(of: unassignedTitleOpen) {
      if !unassignedTitleOpen, model.draft == nil { reclaimKeys() }
    }
    .onChange(of: keyScopeAsideFromSwipe) { gPrefix.reset() }
    .onChange(of: keymap.binding(for: .boardFirst)) { gPrefix.reset() }
    .onKeyPress(.escape, phases: [.down, .repeat]) { press in
      guard !ShortcutPress(press).hasShortcutModifiers else { return .ignored }
      // A held Esc would cancel the edit and then close the detail.
      guard press.phase == .down else { return .handled }
      // An overlay handles its own Esc while it holds the keyboard, so Esc under one reaches the root
      // only after focus has left the overlay.
      if model.paletteOpen {
        model.paletteOpen = false
        return .handled
      }
      if model.shortcutsOpen {
        model.shortcutsOpen = false
        return .handled
      }
      guard !keysTaken else { return .ignored }
      // An open edit takes Esc even when its field has lost focus, so the draft is not dropped
      // together with the detail.
      if model.draft != nil {
        model.cancelEditing()
      } else if model.clearPickedRows() {
        return .handled
      } else if detailOpen {
        model.closeDetail()
      } else if !model.clearSelection() {
        // The window leaves full screen on `cancel:`. An Esc that the root ignores ends at SwiftUI's focused view,
        // which plays the alert sound instead.
        boardWindow.window?.doCommand(by: Selector(("cancel:")))
      }
      return .handled
    }
    .onKeyPress(action: handlePageKey)
    .accessibilityHidden(model.shortcutsOpen)
    // Outside the root's key handlers, so each overlay owns its Escape press while it holds the keyboard.
    .overlay { CommandPaletteLayer(model: model) }
    .overlay { KeyboardShortcutsLayer(model: model) }
    .sheet(isPresented: $model.newTaskRequested) {
      NewTaskSheet(model: model)
    }
    .sheet(item: $model.projectSheet) { request in
      ProjectSheet(request: request, model: model)
    }
    .sheet(item: $model.linkSheet) { LinkSheet(sheet: $0) }
    .sheet(item: $model.addPullSheet) { AddPullSheet(sheet: $0) }
    .sheet(item: $model.doneQuestion) { DoneSheet(question: $0, model: model) }
    .modifier(BranchQuestionAlert(model: model))
  }

  private var detailOpen: Bool { model.openDetail != nil }

  private var keysTaken: Bool {
    swipe.tracksKeys || model.pagesCovered || unassignedTitleOpen
  }

  /// Read when a key arrives, because the root does not observe a running swipe.
  private var pageKeyScope: KeyScope? { swipe.tracksKeys ? nil : keyScopeAsideFromSwipe }

  /// Key presses in descendant fields also reach the root's handlers.
  private var keyScopeAsideFromSwipe: KeyScope? {
    guard keysFocused, !model.pagesCovered, !unassignedTitleOpen, model.draft == nil, model.phase == .ready else {
      return nil
    }
    return model.page.keyScope
  }

  private func handlePageKey(_ press: KeyPress) -> KeyPress.Result {
    if pageKeyScope != nil, Self.dismissesSelection(press), !textViewHoldsKeys {
      if press.phase == .down { model.dismissSelectedSessions() }
      return .handled
    }
    guard let scope = pageKeyScope, let action = keymap.action(for: ShortcutPress(press), in: scope)
    else { return .ignored }
    switch action {
    case .boardCursorDown: model.moveCursor(.down)
    case .boardCursorUp: model.moveCursor(.up)
    case .boardCursorLeft: model.moveCursor(.left)
    case .boardCursorRight: model.moveCursor(.right)
    case .boardFirst:
      if case .doubleTap = keymap.binding(for: .boardFirst) {
        if gPrefix.press(at: .now, phase: press.phase) { model.moveCursor(.first) }
      } else {
        model.moveCursor(.first)
      }
    case .boardLast: model.moveCursor(.last)
    case .boardOpen: Task { await model.openCursor() }
    case .boardPalette: model.paletteOpen = true
    case .boardShortcuts: model.shortcutsOpen = true
    case .boardHalfPageDown: model.scrollHalfPage(.down)
    case .boardHalfPageUp: model.scrollHalfPage(.up)
    case .listExtendDown: model.extendSelection(.down)
    case .listExtendUp: model.extendSelection(.up)
    case .detailNext: Task { await model.openNeighbor(1) }
    case .detailPrevious: Task { await model.openNeighbor(-1) }
    default: return .ignored
    }
    return .handled
  }

  private var textViewHoldsKeys: Bool { boardWindow.window?.firstResponder is NSText }

  /// ⌫ and ⌘⌫ are fixed keys: the recorder takes Delete to clear a binding, so it can't record it.
  static func dismissesSelection(_ press: KeyPress) -> Bool {
    let modifiers = press.modifiers.subtracting(.capsLock)
    return press.key == KeyEquivalent("\u{7F}") && (modifiers.isEmpty || modifiers == .command)
  }

  /// The project keys act here, because SwiftUI's focus handling takes ⌃Tab before the root's key handlers.
  private func observeKeyDown(_ event: NSEvent) -> Bool {
    commandHold.keyDown(event.modifierFlags)
    let press = ShortcutPress(event)
    if press.map(keymap.matchesBoardFirstPrefix) != true { gPrefix.reset() }
    guard let scope = pageKeyScope, !textViewHoldsKeys, let press else { return false }
    switch keymap.action(for: press, in: scope) {
    case .nextProject: model.chooseNextScope(1)
    case .previousProject: model.chooseNextScope(-1)
    // AppKit gives ⌃Esc to SwiftUI's focused view before the root's key handlers, and an unused Esc plays the alert
    // sound there.
    case nil: return press.key == .escape && press.hasShortcutModifiers && !press.modifiers.contains(.command)
    default: return false
    }
    return true
  }

  private func observeFlagsChanged(_ event: NSEvent) {
    if model.pagesCovered {
      commandHold.deactivate(event.modifierFlags)
    } else {
      commandHold.flagsChanged(event.modifierFlags, at: ContinuousClock.now)
    }
  }

  private func deactivateCommandHold() {
    var updated = commandHold
    updated.deactivate(NSEvent.modifierFlags)
    if updated != commandHold { commandHold = updated }
  }

  /// Any write to `keysFocused`, `false` included, takes the keyboard from the field that holds
  /// it, so nothing is written while the Unassigned title field is open.
  private func reclaimKeys() {
    guard !unassignedTitleOpen, !model.pagesCovered else { return }
    keysFocused = model.draft == nil
  }

  @ViewBuilder private var content: some View {
    switch model.phase {
    case .failed(let message):
      FailureView(message: message) { Task { await model.refresh() } }
    case .loading, .ready:
      PageStack(model: model, swipe: swipe)
    }
  }

  private var pageNavigationReader: PageNavigationReader {
    let navigationEnabled = switch model.phase {
    case .failed: false
    case .loading, .ready: true
    }
    return PageNavigationReader(
      navigationEnabled: navigationEnabled,
      swipesEnabled: navigationEnabled && model.pageTurn == nil && !model.pagesCovered,
      scrollSwipeDirections: model.page == .board ? model.boardSwipeDirections : [.back, .forward],
      canGoBack: model.canGoBack && !model.pagesCovered, canGoForward: model.canGoForward && !model.pagesCovered,
      cancellation: swipeCancellations, update: swiped, keyDown: observeKeyDown,
      flagsChanged: observeFlagsChanged, keyWindowChanged: deactivateCommandHold)
  }

  private func dropSwipe() {
    guard swipe.running else { return }
    swipe.end()
    swipeCancellations += 1
  }

  /// The revealed page is already in place, so the swap must not animate.
  private func swiped(_ update: PageNavigationUpdate) {
    switch update {
    case .progress(let amount):
      guard model.pageTurn == nil else { return }
      if !swipe.running {
        if gPrefix.isPending { gPrefix.reset() }
        swipe.begin(
          SwipeStart(
            navigation: model.navigation, back: model.backHistory.last, forward: model.forwardHistory.last))
      }
      swipe.move(to: amount)
    case .finished(let committed):
      let startedOn = swipe.start?.navigation
      var transaction = Transaction()
      transaction.disablesAnimations = true
      withTransaction(transaction) {
        swipe.end()
        if let committed, let startedOn, startedOn == model.navigation {
          model.stepHistory(committed, fromSwipe: true)
          if model.navigation != startedOn { swipe.landed(on: model.navigation) }
        }
      }
    case .swipeStep(let direction):
      model.stepHistory(direction, fromSwipe: true)
    case .mouseButton(let direction):
      model.stepHistory(direction, fromSwipe: false)
    }
  }
}

/// A running swipe changes only `PageSwipe.amount`, which only `SwipeMotion` reads, so the pages and the window around
/// them are not laid out again on every frame.
private struct PageStack: View {
  let model: BoardModel
  let swipe: PageSwipe
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var pageWidth: CGFloat = 0

  /// An interrupted turn keeps its moving layers behind the new destination until the cross-fade covers them.
  var body: some View {
    let pendingTurn = model.pageTurn
    let turn = pageWidth > 0 ? pendingTurn : nil
    let tracking = pendingTurn == nil && swipe.start?.navigation == model.navigation
    let direction = tracking ? swipe.direction : nil
    let revealed = direction.flatMap { direction in
      swipe.start?.page(toward: direction).map {
        StackedPage(revealing: $0, toward: direction, landingOn: model.navigation + 1)
      }
    }
    let current = PageTurn.Layer(
      id: model.navigation, page: model.page, history: nil, placement: turn?.arrival ?? .resting)
    let layers = ((turn?.covered ?? []) + [current]).map { StackedPage($0, landedBySwipe: $0.id == swipe.landing) }
    return ZStack(alignment: .topLeading) {
      ForEach((revealed.map { [$0] } ?? []) + layers) { stacked in
        let swipeRole: SwipeMotion.Role? =
          if stacked.revealedToward != nil {
            .revealed
          } else if tracking && stacked.layer.id == current.id {
            .current(revealsPage: revealed != nil)
          } else {
            nil
          }
        pageLayer(stacked, swipeRole: swipeRole)
      }
    }
    .transaction(value: pendingTurn?.id) { transaction in
      guard let pendingTurn else { return }
      if transaction.disablesAnimations || turn == nil {
        transaction.animation = nil
      } else {
        let fading = reduceMotion || pendingTurn.arrival == .crossFade
        transaction.animation = fading ? Theme.Motion.hover : Theme.Motion.disclosure
      }
      transaction.addAnimationCompletion { model.finishPageTurn(pendingTurn.id) }
    }
    // SwiftUI keeps a closed window's pages, so they do not disappear, and can add pages to a window that is closed.
    .background(
      WindowVisibilityReader(
        onChange: { if $0 { model.setPagePresentationActive(true) } },
        onClose: { model.setPagePresentationActive(false) })
    )
    .onDisappear { model.setPagePresentationActive(false) }
    .clipped()
    .onGeometryChange(for: CGFloat.self) {
      $0.size.width
    } action: {
      pageWidth = $0
    }
  }

  private func pageLayer(_ stacked: StackedPage, swipeRole: SwipeMotion.Role?) -> some View {
    let layer = stacked.layer
    let current = layer.history == nil
    let acceptsInput = current && layer.placement.acceptsInput(reduceMotion: reduceMotion)
    let offset = layer.placement == .departing(.back) && !reduceMotion ? pageWidth : 0
    let insertion: AnyTransition
    var depth: Double
    switch layer.placement {
    case .resting:
      (insertion, depth) = (.identity, 1)
    case .departing:
      (insertion, depth) = (.identity, offset > 0 ? 2 : 0)
    case .arriving(let direction):
      if reduceMotion {
        insertion = .opacity
      } else {
        insertion = direction == .forward ? .offset(x: pageWidth, y: 0) : .identity
      }
      depth = 1
    case .crossFade:
      (insertion, depth) = (.opacity, Double(layer.id) + 3)
    }
    if let revealedToward = stacked.revealedToward { depth = revealedToward == .back ? 0 : 2 }
    return PageView(model: model, page: layer.page, revealing: layer.history)
      .equatable()
      .modifier(SwipeMotion(swipe: swipe, role: swipeRole, pageWidth: pageWidth))
      .offset(x: current ? 0 : offset)
      .allowsHitTesting(acceptsInput && !swipe.running)
      .accessibilityHidden(!acceptsInput)
      .transition(.asymmetric(insertion: insertion, removal: .identity))
      .zIndex(depth)
  }
}

/// A committed swipe lands on the page it revealed. The revealed page takes the identity of the page it will land on,
/// so the commit keeps its views instead of building the page again. Other navigation during a swipe also takes the
/// next navigation number, so only a page that a swipe landed on can take over the revealed page's views and state.
private struct StackedPage: Identifiable {
  enum ID: Hashable {
    case navigation(Int)
    case swipeLanding(Int)
  }

  let id: ID
  let layer: PageTurn.Layer
  let revealedToward: PageDirection?

  init(_ layer: PageTurn.Layer, landedBySwipe: Bool) {
    id = landedBySwipe ? .swipeLanding(layer.id) : .navigation(layer.id)
    self.layer = layer
    revealedToward = nil
  }

  init(revealing entry: HistoryEntry, toward direction: PageDirection, landingOn navigation: Int) {
    id = .swipeLanding(navigation)
    layer = PageTurn.Layer(id: navigation, page: entry.page, history: entry, placement: .resting)
    revealedToward = direction
  }
}

/// Moves a page with the swipe as a visual effect, which leaves the page's layout alone. An `offset` would place every
/// view in the page again on each frame.
private struct SwipeMotion: ViewModifier {
  enum Role {
    case current(revealsPage: Bool)
    case revealed
  }

  let swipe: PageSwipe
  let role: Role?
  let pageWidth: CGFloat

  func body(content: Content) -> some View {
    let amount = role == nil ? 0 : swipe.amount
    let progress = min(abs(amount), 1)
    let shift: CGFloat
    let shade: CGFloat
    let shadowEdge: CGFloat?
    switch role {
    case nil:
      (shift, shade, shadowEdge) = (0, 0, nil)
    case .current(let revealsPage):
      shift = amount < 0 && revealsPage ? 0 : amount * pageWidth
      shade = amount < 0 && revealsPage ? progress : 0
      shadowEdge = amount > 0 ? shift : nil
    case .revealed:
      shift = amount > 0 ? 0 : pageWidth * (1 - progress)
      shade = amount > 0 ? 1 - progress : 0
      shadowEdge = amount < 0 ? shift : nil
    }
    return
      content
      .overlay { if shade > 0 { Theme.swipeShade.opacity(shade) } }
      .overlay(alignment: .leading) {
        if let shadowEdge { SwipeEdgeShadow(edge: shadowEdge, pageWidth: pageWidth) }
      }
      .visualEffect { content, _ in content.offset(x: shift) }
  }
}

@Observable @MainActor
private final class PageSwipe {
  /// Positive reveals the previous page, negative the next. Only `SwipeMotion` reads it.
  private(set) var amount: CGFloat = 0
  /// The page that `amount` reveals, which changes far less often than the amount.
  private(set) var direction: PageDirection?
  private(set) var start: SwipeStart?
  private(set) var landing: Int?

  /// Untracked, so the root, which reads it only to turn keys away during a swipe, is not rendered again when a swipe
  /// starts or ends. The toolbar reads `running` to hide its key hints.
  @ObservationIgnored private(set) var tracksKeys = false

  var running: Bool { start != nil }

  func begin(_ start: SwipeStart) {
    self.start = start
    tracksKeys = true
    move(to: 0)
  }

  func move(to amount: CGFloat) {
    self.amount = amount
    let direction: PageDirection? = amount > 0 ? .back : amount < 0 ? .forward : nil
    if direction != self.direction { self.direction = direction }
  }

  func end() {
    start = nil
    tracksKeys = false
    move(to: 0)
  }

  func landed(on navigation: Int) {
    landing = navigation
  }
}

private struct SwipeStart {
  let navigation: Int
  let back: HistoryEntry?
  let forward: HistoryEntry?

  func page(toward direction: PageDirection) -> HistoryEntry? {
    switch direction {
    case .back: back
    case .forward: forward
    }
  }
}

/// SwiftUI does not expose the window that hosts a view.
final class WindowReference {
  weak var window: NSWindow?

  struct Reader: NSViewRepresentable {
    let reference: WindowReference

    func makeNSView(context: Context) -> ReaderView {
      let view = ReaderView()
      view.reference = reference
      return view
    }

    func updateNSView(_ view: ReaderView, context: Context) {
      view.reference = reference
    }
  }

  final class ReaderView: NSView {
    var reference: WindowReference?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      reference?.window = window
    }
  }
}

struct BoardGPrefix {
  private var deadline: ContinuousClock.Instant?

  var isPending: Bool { deadline != nil }

  mutating func press(at time: ContinuousClock.Instant, phase: KeyPress.Phases = .down) -> Bool {
    guard phase == .down else { return false }
    if let deadline, time < deadline {
      reset()
      return true
    }
    deadline = time + .seconds(1)
    return false
  }

  mutating func reset() {
    deadline = nil
  }
}

/// Compares equal while it shows the same page, so the many updates of a running swipe move it without rebuilding its
/// contents.
private struct PageView: View, @MainActor Equatable {
  let model: BoardModel
  let page: Page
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
    let projection = model.scoped ?? .empty(now: 0)
    let scroll = revealing.map(PageScroll.revealed) ?? .current(model, page: page)
    let selection = revealing.map(\.listSelection) ?? page.listPage.flatMap(model.selection(on:))
    let listSelection = selection?.target
    switch page {
    case .board:
      BoardContentView(
        model: model, projection: projection, loading: model.projection == nil,
        selectedTaskID: revealing.map(\.selectedTaskID) ?? model.selectedTaskID, scroll: scroll)
    case .needsYou:
      NeedsYouListView(
        model: model, projection: model.projection(for: ListPage.needsYou) ?? .empty(now: 0), selection: listSelection,
        scroll: scroll)
    case .working:
      StatusListView(
        model: model, list: .working, status: .working,
        groups: projection.cards(in: .working).isEmpty
          ? [] : [TaskGroup(title: "Working", cards: projection.cards(in: .working))],
        empty: "No agent is working on a task right now.",
        footnote:
          "Newest activity first. A session with no events for 10 minutes is stale, and a task moves to Waiting for next once none of its sessions is working.",
        selection: listSelection, scroll: scroll)
    case .waiting:
      StatusListView(
        model: model, list: .waiting, status: .waiting, groups: projection.waitingGroups,
        empty: "Nothing is waiting for its next step.",
        footnote:
          "Idle: a session is open and waiting for its next prompt. Stale: no events for 10 minutes. Open: no session running.",
        selection: listSelection, scroll: scroll)
    case .done:
      StatusListView(
        model: model, list: .done, status: .done, groups: projection.doneGroups(now: model.nowMs),
        empty: projection.archivedCount == 0
          ? "No finished tasks yet. Use Mark done in a task, or run kan done."
          : "No done tasks on the board.",
        footnote: "A done task no longer binds its branch, so new sessions on that branch are not assigned to it.",
        selection: listSelection, scroll: scroll)
    case .catchUp:
      CatchUpView(model: model, projection: projection, selection: selection, scroll: scroll)
        .safeAreaInset(edge: .bottom, spacing: 0) {
          if revealing == nil { CatchUpNotice(model: model) }
        }
    case .task(let taskID):
      TaskDetailView(
        model: model, taskID: taskID, page: model.detailPage(for: taskID, revealing: revealing),
        now: model.nowMs, scroll: scroll, interactive: revealing == nil
      ) { Task { await model.refresh() } }
    case .session(let key):
      SessionDetailView(
        model: model, sessionKey: key, page: model.sessionPage(for: key, revealing: revealing),
        now: model.nowMs, scroll: scroll, interactive: revealing == nil
      ) { Task { await model.refresh() } }
    }
  }
}

/// Cheaper than a shadow of the whole page. It sits outside the page, so it fades over its own width as that edge nears
/// the right side, or it would stay on screen after the page has left and vanish at once.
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
    let scoped = model.scoped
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
        NavRow(section: .board, count: nil, selected: model.section == .board) {
          BoardGlyph()
        } action: {
          model.section = .board
        }
        NavRow(
          section: .needsYou, count: projection?.counts.attention, countColor: Theme.needsYou,
          selected: model.section == .needsYou
        ) {
          StatusGlyph(.needsYou)
        } action: {
          model.section = .needsYou
        }
        statusRow(.working, count: scoped?.cards(in: .working).count)
        statusRow(.waiting, count: scoped?.cards(in: .waiting).count)
        statusRow(.done, count: scoped?.doneCount)
        NavRow(section: .catchUp, count: scoped?.catchUpRows.count, selected: model.section == .catchUp) {
          CatchUpGlyph()
        } action: {
          model.section = .catchUp
        }
      }

      ProjectsSection(model: model)

      SessionLists(model: model)
        .frame(maxHeight: .infinity, alignment: .top)

      if let notice = model.unassignedNotice, !model.catchUpShowsNotice {
        UnassignedNoticeRow(notice: notice, model: model)
          .padding(.leading, 8)
      }

      VStack(alignment: .leading, spacing: 4) {
        if let failure = model.liveUpdateFailure {
          Text(failure)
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
  private func statusRow(_ section: BoardSection, count: Int?) -> some View {
    NavRow(section: section, count: count, selected: model.section == section) {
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
    case .catchUp: "Catch Up"
    }
  }

  var status: StatusKind? {
    switch self {
    case .board, .catchUp: nil
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    }
  }
}

private struct NavRow<Glyph: View>: View {
  let section: BoardSection
  let count: Int?
  var countColor = Theme.inkTertiary
  let selected: Bool
  @ViewBuilder let glyph: Glyph
  let action: () -> Void
  @Environment(Keymap.self) private var keymap
  @State private var hovering = false

  var body: some View {
    Button(action: action) {
      SidebarRowLabel(
        title: section.title, count: count, countColor: countColor, selected: selected, hovering: hovering,
        keyAction: section.keyAction
      ) { glyph }
    }
    .buttonStyle(.plain)
    .keyboardShortcut(keymap.keyboardShortcut(for: section.keyAction))
    .onHover { hovering = $0 }
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help(keymap.help(section.title, for: section.keyAction))
  }
}

struct SidebarRowLabel<Glyph: View>: View {
  let title: String
  let count: Int?
  var countColor = Theme.inkTertiary
  var titleColor: Color?
  let selected: Bool
  let hovering: Bool
  var keyAction: KeyAction?
  @ViewBuilder let glyph: Glyph

  var body: some View {
    HStack(spacing: 10) {
      glyph
      Text(title).font(Theme.Font.title).lineLimit(1)
      Spacer()
        .overlay(alignment: .trailing) {
          if let keyAction { ShortcutBadge(keyAction) }
        }
      if let count, count > 0 {
        Text("\(count)").font(Theme.Font.meta).monospacedDigit().foregroundStyle(countColor)
      }
    }
    .foregroundStyle(titleColor ?? (selected ? Theme.ink : Theme.inkNav))
    .padding(.horizontal, 8)
    .frame(height: Theme.Metric.navRowHeight)
    .background(
      RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
        .fill(selected ? Theme.rowSelected : hovering ? Theme.rowHover : .clear)
    )
    .contentShape(Rectangle())
  }
}

private struct SessionLists: View {
  let model: BoardModel
  @State private var rowToUncover: String?
  @State private var openRowIsBuilt = false
  @State private var landingDismissedHeader = false

  static let rowGap: CGFloat = 2
  static let listGap: CGFloat = 8
  /// Positions in the scroll view can be off by a fraction of a point.
  nonisolated static let rounding: CGFloat = 0.5
  nonisolated static let content = "sessionListContent"

  var body: some View {
    ScrollViewReader { proxy in
      let uncovering = Uncovering(key: rowToUncover) {
        openRowIsBuilt = true
        proxy.scrollTo(UncoveredRow())
      } finish: {
        rowToUncover = nil
      }
      ScrollView(.vertical) {
        LazyVStack(alignment: .leading, spacing: Self.rowGap, pinnedViews: [.sectionHeaders]) {
          UnassignedSection(model: model, uncovering: uncovering) {
            proxy.scrollTo(ListTop(), anchor: .top)
          }
          DismissedSection(model: model, uncovering: uncovering) {
            // The lazy stack's estimate of where the content ends can be far off.
            landingDismissedHeader = true
            proxy.scrollTo(DismissedHeader(), anchor: .bottom)
          }
        }
        .coordinateSpace(.named(Self.content))
        .background(alignment: .top) { Color.clear.frame(height: 1).id(ListTop()) }
      }
      .scrollIndicators(.automatic)
      // The lazy stack measures the rows the scroll brings into view, which can move the open row out of view before it
      // is built.
      .onScrollGeometryChange(for: ScrollGeometry.self, of: { $0 }) { _, _ in
        if let rowToUncover, !openRowIsBuilt { proxy.scrollTo(rowToUncover) }
      }
      // The same measuring can push the Dismissed header below the view again.
      .onScrollGeometryChange(for: ListEnd.self, of: ListEnd.init) { old, new in
        guard landingDismissedHeader else { return }
        if new.inView {
          landingDismissedHeader = false
        } else if new.contentHeight != old.contentHeight {
          proxy.scrollTo(DismissedHeader(), anchor: .bottom)
        }
      }
      .onChange(of: model.openDetail) {
        rowToUncover = nil
        openRowIsBuilt = false
        landingDismissedHeader = false
        guard case .session(let key) = model.openDetail else { return }
        rowToUncover = key
        proxy.scrollTo(key)
      }
      // `scrollTo` leaves the phase idle, so only the user's own scrolling ends the wait here.
      .onScrollPhaseChange { _, phase in
        if phase == .tracking || phase == .interacting {
          rowToUncover = nil
          landingDismissedHeader = false
        }
      }
      .onChange(of: model.unassignedExpanded) {
        rowToUncover = nil
        landingDismissedHeader = false
      }
      .onChange(of: model.dismissedExpanded) {
        rowToUncover = nil
        // The collapse starts the landing from the header's own `onChange`, which can run before this one.
        if model.dismissedExpanded { landingDismissedHeader = false }
      }
    }
  }
}

private struct ListTop: Hashable {}

private struct DismissedHeader: Hashable {}

/// With Dismissed collapsed, its header is the last thing in the list.
private struct ListEnd: Equatable {
  /// A scroll can stop a pixel short of the end, which is a whole point on a 1x display.
  private static let pixel: CGFloat = 1

  let contentHeight: CGFloat
  /// False while the scroll view is past an end that the lazy stack's estimate put too early.
  let inView: Bool

  init(_ geometry: ScrollGeometry) {
    contentHeight = geometry.contentSize.height
    let below = geometry.contentSize.height - geometry.visibleRect.maxY
    inView = below >= -SessionLists.rounding && below <= Self.pixel + SessionLists.rounding
  }
}

private struct UncoveredRow: Hashable {}

/// `scrollTo(key)` puts a row that was above the view at the very top, under the pinned header, so the list then
/// scrolls to the open row's `UncoveredRow` mark. The mark exists only once the lazy stack has built the row.
private struct Uncovering {
  let key: String?
  let scroll: () -> Void
  let finish: () -> Void
}

/// `scrollTo` goes by the size a view reports, so this reports `extra` more than its height.
private struct ReachingAbove: Layout {
  let extra: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    CGSize(width: proposal.width ?? 0, height: (proposal.height ?? 0) + extra)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {}
}

private struct UncoverMark: View {
  let pending: Bool
  let uncovering: Uncovering
  @State private var inView = false

  var body: some View {
    ReachingAbove(extra: Theme.Metric.navRowHeight + SessionLists.rowGap) {}
      .id(UncoveredRow())
      .onGeometryChange(for: Bool.self) { geometry in
        guard let visible = geometry.bounds(of: .scrollView) else { return false }
        return visible.minY <= SessionLists.rounding && visible.maxY >= geometry.size.height - SessionLists.rounding
      } action: {
        inView = $0
        settle()
      }
      .onChange(of: pending, initial: true) { settle() }
  }

  private func settle() {
    guard pending else { return }
    if inView { uncovering.finish() } else { uncovering.scroll() }
  }
}

extension View {
  fileprivate func uncoversWhenOpened(_ open: Bool, key: String, _ uncovering: Uncovering) -> some View {
    background(alignment: .bottom) {
      if open { UncoverMark(pending: uncovering.key == key, uncovering: uncovering) }
    }
  }
}

private struct SessionDisclosure: View {
  let list: SessionListKind
  let count: Int
  let model: BoardModel
  let collapsedWhilePinned: () -> Void
  @State private var pinned = false

  var body: some View {
    let expanded = model.isExpanded(list)
    HStack(spacing: 2) {
      Button {
        model.toggle(list)
      } label: {
        HStack(spacing: 8) {
          Image(systemName: "chevron.right")
            .font(.system(size: 8.5, weight: .bold))
            .rotationEffect(.degrees(expanded ? 90 : 0))
          Text(list.title).font(.system(size: 12, weight: .medium))
          Spacer()
          Text("\(count)").font(Theme.Font.meta).monospacedDigit()
        }
        .foregroundStyle(Theme.inkTertiary)
        .padding(.leading, 8)
        .frame(height: Theme.Metric.navRowHeight)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel("\(list.title), \(count) sessions")
      .accessibilityValue(expanded ? "expanded" : "collapsed")
      SessionListMenu(list: list, model: model)
    }
    .padding(.trailing, 4)
    .contentShape(Rectangle())
    .contextMenu { SessionListMenuItems(list: list, model: model) }
    // Outside the context menu, so that its items are disabled too.
    .disabled(count == 0)
    .background(Theme.sidebar)
    .overlay(alignment: .bottom) {
      if pinned { Hairline() }
    }
    // The Unassigned header is also at the top of the scroll view before the list scrolls, but only that one is also at
    // the top of the content.
    .onGeometryChange(for: Bool.self) { geometry in
      let top = geometry.frame(in: .scrollView).minY
      return top <= SessionLists.rounding && top > -geometry.size.height
        && geometry.frame(in: .named(SessionLists.content)).minY > SessionLists.rounding
    } action: {
      pinned = $0
    }
    // Collapsing from under a pinned header would leave the view in the other list. The header still has its place from
    // before the collapse here.
    .onChange(of: expanded) {
      if !expanded && pinned { collapsedWhilePinned() }
    }
  }
}

private struct UnassignedSection: View {
  let model: BoardModel
  let uncovering: Uncovering
  let collapsedWhilePinned: () -> Void

  var body: some View {
    let items = model.scoped?.unassigned ?? []
    Section {
      if model.isExpanded(.unassigned) {
        let picked = model.pickedSessions(in: .unassigned)
        ForEach(items) { item in
          let selected = model.openDetail == .session(item.id)
          UnassignedRow(
            item: item, model: model, selected: selected, picked: picked.contains(item.id), hasRowMenu: true
          ) {
            let click = RowClick.current
            Task { await model.click(session: item.id, in: .unassigned, click) }
          }
          .uncoversWhenOpened(selected, key: item.id, uncovering)
        }
        Text("Unassigned sessions never notify.")
          .font(.system(size: 11))
          .foregroundStyle(Theme.inkTertiary)
          .padding(.leading, 25)
          .padding(.top, 4)
      }
    } header: {
      SessionDisclosure(list: .unassigned, count: items.count, model: model, collapsedWhilePinned: collapsedWhilePinned)
    } footer: {
      if model.scoped?.dismissed.isEmpty == false {
        Color.clear.frame(height: SessionLists.listGap - 2 * SessionLists.rowGap)
      }
    }
  }
}

private struct DismissedSection: View {
  let model: BoardModel
  let uncovering: Uncovering
  let collapsedWhilePinned: () -> Void

  var body: some View {
    let items = model.scoped?.dismissed ?? []
    if !items.isEmpty {
      Section {
        if model.dismissedExpanded {
          let picked = model.pickedSessions(in: .dismissed)
          ForEach(items) { item in
            let selected = model.openDetail == .session(item.id)
            DismissedRow(item: item, model: model, selected: selected, picked: picked.contains(item.id)) {
              let click = RowClick.current
              Task { await model.click(session: item.id, in: .dismissed, click) }
            }
            .contextMenu { SessionRowMenu(key: item.id, list: .dismissed, model: model) }
            .uncoversWhenOpened(selected, key: item.id, uncovering)
          }
        }
      } header: {
        SessionDisclosure(
          list: .dismissed, count: items.count, model: model, collapsedWhilePinned: collapsedWhilePinned
        )
        .id(DismissedHeader())
      }
    }
  }
}

private struct Breadcrumb: View {
  let section: BoardSection
  let detail: DetailTarget
  let close: () -> Void
  @State private var hovering = false

  var body: some View {
    HStack(spacing: 8) {
      Button(section.title, action: close)
        .buttonStyle(.plain)
        .foregroundStyle(hovering ? Theme.ink : Theme.inkNav)
        .onHover { hovering = $0 }
        .accessibilityLabel("Back to \(section.title)")
      Text("›").foregroundStyle(Theme.done)
      Text(detail.name).foregroundStyle(Theme.inkTertiary)
    }
    .font(.system(size: 13))
  }
}

struct PageKeyHints: View {
  let page: Page
  @Environment(Keymap.self) private var keymap

  var body: some View {
    HStack(spacing: 14) {
      ForEach(Self.rows(on: page, keymap: keymap), id: \.title) { row in
        HStack(spacing: 6) {
          ForEach(row.keys, id: \.self) { Keycap(text: $0) }
          Text(row.title)
        }
      }
    }
    .font(Theme.Font.meta)
    .foregroundStyle(Theme.inkTertiary)
    .accessibilityHidden(true)
  }

  static func rows(on page: Page, keymap: Keymap) -> [KeyboardShortcutsView.Row] {
    let detail: String? =
      switch page {
      case .task: "task"
      case .session: "session"
      case .board, .needsYou, .working, .waiting, .done, .catchUp: nil
      }
    func group(
      _ name: String, _ actions: [KeyAction], title: (KeyAction) -> String = { $0.title.lowercased() }
    ) -> [KeyboardShortcutsView.Row] {
      KeyboardShortcutsView.rows(name, actions, keymap: keymap, title: title) {
        keymap.display($0).map { detail == nil ? $0 : $0.uppercased() }
      }
    }
    var rows: [KeyboardShortcutsView.Row]
    if let detail {
      rows = [("close", ["esc"])]
        + group("next \(detail)", [.detailNext, .detailPrevious]) {
          "\($0 == .detailNext ? "next" : "previous") \(detail)"
        }
    } else {
      let open = keymap.isDefault(.boardOpen) ? nil : keymap.display(.boardOpen)
      rows = group("move", [.boardCursorDown, .boardCursorUp]) + [("open", ["↩"] + (open.map { [$0] } ?? []))]
    }
    rows += group("keys", [.boardShortcuts])
    return rows.filter { !$0.keys.isEmpty }
  }
}

private struct HistoryButtons: View {
  let model: BoardModel
  @Environment(Keymap.self) private var keymap

  var body: some View {
    HStack(spacing: 2) {
      button("Back", systemImage: "chevron.left", action: .back, target: model.backHistory.last) {
        model.goBack()
      }
      button("Forward", systemImage: "chevron.right", action: .forward, target: model.forwardHistory.last) {
        model.goForward()
      }
    }
  }

  private func button(
    _ title: String, systemImage: String, action keyAction: KeyAction, target: HistoryEntry?,
    perform: @escaping () -> Void
  ) -> some View {
    Button(action: perform) {
      Image(systemName: systemImage)
        .font(Theme.Font.historyIcon)
        .frame(width: Theme.Metric.historyIconWidth)
        .overlay {
          ShortcutBadge(keyAction)
            .offset(y: 15)
        }
    }
    .buttonStyle(KanbanButtonStyle(kind: .ghost))
    .disabled(target == nil)
    .help(keymap.help(title, for: keyAction))
    .accessibilityLabel(target.map { "\(title) to \(Self.name(of: $0.page))" } ?? title)
  }

  private static func name(of page: Page) -> String {
    switch page {
    case .board: BoardSection.board.title
    case .needsYou: BoardSection.needsYou.title
    case .working: BoardSection.working.title
    case .waiting: BoardSection.waiting.title
    case .done: BoardSection.done.title
    case .catchUp: BoardSection.catchUp.title
    case .task(let taskID): DetailTarget.task(taskID).name
    case .session(let key): DetailTarget.session(key).name
    }
  }
}

private struct ToolbarView: View {
  @Bindable var model: BoardModel
  let showsKeyHints: Bool
  /// Read here rather than in `showsKeyHints`, so a swipe that starts or ends renders the toolbar but not the root.
  let swipe: PageSwipe
  @Environment(Keymap.self) private var keymap
  @State private var archiveConfirmation: ArchiveDoneConfirmation?

  var body: some View {
    HStack(spacing: 10) {
      HStack(spacing: 10) {
        HistoryButtons(model: model)
        if let detail = model.openDetail {
          Breadcrumb(section: model.section, detail: detail) { model.closeDetail() }
        } else {
          Text(title).font(Theme.Font.heading)
          if model.section == .board, let project = model.projection?.index.repositoryChoice(for: model.scope) {
            RepositoryMenu(model: model, project: project)
          }
          Text(subtitle).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
        }
      }
      .fixedSize()
      keyHints
      HStack(spacing: 10) { actions }
        .fixedSize()
    }
    .padding(.horizontal, 16)
    .frame(height: Theme.Metric.toolbarHeight)
    .alert(
      archiveConfirmation?.title ?? "",
      isPresented: Binding(
        get: { archiveConfirmation != nil },
        set: { if !$0 { archiveConfirmation = nil } }),
      presenting: archiveConfirmation
    ) { confirmation in
      Button("Cancel", role: .cancel) {}
      Button("Archive") { Task { await model.archiveAllDone(confirmed: confirmation) } }
    } message: { _ in
      Text("You can unarchive them later.")
    }
  }

  private var keyHints: some View {
    HStack(spacing: 0) {
      Spacer(minLength: 0)
      if showsKeyHints {
        ViewThatFits(in: .horizontal) {
          PageKeyHints(page: model.page)
            .padding(.trailing, 6)
          Color.clear.frame(width: 0, height: 0)
        }
        .layoutPriority(1)
        // Hidden rather than removed, so that a swipe does not build them again when it ends.
        .opacity(swipe.running ? 0 : 1)
      }
    }
  }

  @ViewBuilder private var actions: some View {
    if model.page == .done {
      Button("Archive All Done…") { archiveConfirmation = model.archiveDoneConfirmation }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .disabled(model.archiveDoneConfirmation == nil)
    }
    if model.page == .catchUp {
      let marks = model.scoped?.catchUpMarks ?? []
      Button("Mark All as Seen") { Task { await model.markSeen(marks) } }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .disabled(marks.isEmpty)
    }
    Button {
      Task { await model.refreshWithIssues() }
    } label: {
      RefreshIcon(model: model)
      ShortcutLabel(title: "Refresh", keys: keymap.display(.refresh))
    }
    .buttonStyle(KanbanButtonStyle(kind: .secondary))
    .keyboardShortcut(keymap.keyboardShortcut(for: .refresh))
    .help(keymap.help("Refresh", for: .refresh))
    .disabled(model.isRefreshing)

    Button {
      model.requestNewTask()
    } label: {
      ShortcutLabel(title: "New Task", keys: keymap.display(.newTask), onPrimary: true)
    }
    .buttonStyle(KanbanButtonStyle(kind: .primary))
    .keyboardShortcut(keymap.keyboardShortcut(for: .newTask))
    .help(keymap.help("New Task", for: .newTask))
  }

  private var title: String {
    guard model.section == .board else { return model.section.title }
    return index.title(of: model.scope)
  }

  private var index: ProjectIndex { model.projection?.index ?? ProjectIndex.empty }

  private var subtitle: String {
    let scope = model.scope
    let line: String
    switch model.section {
    case .board:
      return index.subtitle(of: scope, openTasks: model.scoped?.openTaskCount ?? 0)
    case .needsYou:
      guard let scope, let name = index.name(of: scope) else { return "Agents waiting on you" }
      return "All projects · board shows \(name)"
    case .working: line = "At least one session running"
    case .waiting: line = "Your move"
    case .done: line = "Finished tasks, newest first"
    case .catchUp: line = "Since you last looked"
    }
    guard let scope, let name = index.name(of: scope) else { return line }
    return "\(name) · \(line)"
  }
}

/// The task's attention row in the same scroll view already has the bare task ID.
private struct CardScrollID: Hashable {
  let taskID: String
}

/// `scrollTo` moves only the innermost scroll view that holds its target, which for a card is the
/// columns' horizontal one. This marker spans the cursor card's rows in the page's vertical scroll
/// content, so the page can scroll to it too.
private struct CursorRowID: Hashable {}

private struct CursorCardBounds: PreferenceKey {
  static var defaultValue: Anchor<CGRect>? { nil }

  static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
    value = value ?? nextValue()
  }
}

private struct BoardContentView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection
  let loading: Bool
  let selectedTaskID: String?
  let scroll: PageScroll
  @State private var width: CGFloat = 0

  var body: some View {
    let formats = FormatKey(model.snoozeTimes)
    Group {
      if isEmpty {
        emptyBoard(formats)
      } else {
        ScrollViewReader { proxy in
          ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
              attention(formats)
                .padding(.horizontal, 8)
                .padding(.top, 8)
                .padding(.bottom, 4)
              columnScroller(formats)
            }
            .backgroundPreferenceValue(CursorCardBounds.self, alignment: .topLeading) { bounds in
              GeometryReader { geometry in
                if let bounds {
                  let rect = geometry[bounds]
                  VStack(spacing: 0) {
                    Color.clear.frame(height: rect.minY)
                    Color.clear.frame(width: 1, height: rect.height).id(CursorRowID())
                  }
                }
              }
            }
          }
          .remembersScroll(.board, in: scroll)
          .onChange(of: selectedTaskID) {
            guard let selectedTaskID else { return }
            proxy.scrollTo(CardScrollID(taskID: selectedTaskID))
            proxy.scrollTo(CursorRowID())
          }
        }
      }
    }
    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
  }

  private var isEmpty: Bool { !loading && projection.taskCount == 0 }

  // The 960 × 600 window minimum leaves room for this without a vertical scroller.
  private func emptyBoard(_ formats: FormatKey) -> some View {
    VStack(spacing: 0) {
      columnScroller(formats)
      EmptyBoardBlock(empty: model.projection?.index.emptyBoard(of: model.scope)) { model.requestNewTask() }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }

  private func attention(_ formats: FormatKey) -> some View {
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
        AttentionRow(item: item, model: model, now: model.nowMs, formats: formats) {
          Task { await model.open(item.id) }
        }
        .equatable()
      }
    }
  }

  private var columnWidth: CGFloat {
    let count = CGFloat(BoardColumn.allCases.count)
    let available = width - 32 - Theme.Metric.columnGap * (count - 1)
    return max(Theme.Metric.columnMinWidth, (available / count).rounded(.down))
  }

  private var repositories: [String: String] {
    model.projection?.index.cardRepositories(for: model.scope) ?? [:]
  }

  private func columnScroller(_ formats: FormatKey) -> some View {
    ScrollView(.horizontal) {
      ColumnsRow(
        columns: BoardColumn.allCases.map { column in
          ColumnView(
            column: column,
            cards: projection.cards(in: column),
            dropSession: column == .done ? nil : { key, taskID in model.dropSession(key, on: taskID) },
            overflow: column == .done ? projection.doneOverflow : 0,
            now: model.nowMs,
            times: model.snoozeTimes,
            formats: formats,
            showEmpty: !loading && projection.taskCount > 0,
            dimmed: isEmpty,
            selectedTaskID: selectedTaskID,
            repositories: repositories,
            openIssue: model.openIssue,
            openPull: model.openPull
          ) { id in Task { await model.open(id) } }
        },
        width: columnWidth
      )
      .equatable()
      .padding(.horizontal, 16)
      .padding(.top, 12)
      .padding(.bottom, isEmpty ? 0 : 20)
    }
    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    .remembersScroll(.columns, in: scroll)
    .onPageScrollChange(in: scroll, of: PageDirection.scrollSwipes(over:)) { scroll.recordBoardSwipes?($0) }
  }
}

private struct EmptyBoardBlock: View {
  let empty: EmptyScope?
  let newTask: () -> Void
  @Environment(Keymap.self) private var keymap

  var body: some View {
    VStack(spacing: 14) {
      BoardMarkTile(
        size: Theme.Metric.emptyTileSize, radius: Theme.Metric.emptyTileRadius, fill: Theme.tile,
        markSize: 16, style: .outlined(Theme.inkTertiary))
      VStack(spacing: 6) {
        Text(empty?.title ?? "No tasks yet")
          .font(Theme.Font.emptyTitle)
          .foregroundStyle(Theme.ink)
          .accessibilityAddTraits(.isHeader)
        Text(
          empty?.body
            ?? "Create a task for the work you hand to an agent. Its sessions, branch, and questions show up here."
        )
        .font(Theme.Font.emptyBody)
        .foregroundStyle(Theme.inkSecondary)
        .lineSpacing(3)
      }
      .frame(maxWidth: Theme.Metric.emptyTextMaxWidth)
      HStack(spacing: 10) {
        Button(action: newTask) {
          ShortcutLabel(title: "New Task", keys: keymap.display(.newTask))
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        if empty == nil {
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
      }
      if empty == nil {
        Text("Agent sessions that start without a task appear under Unassigned in the sidebar.")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .lineSpacing(3)
          .frame(maxWidth: Theme.Metric.emptyTextMaxWidth)
          .padding(.top, 6)
      }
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
  var dropSession: ((String, String) -> Bool)? = nil
  let overflow: Int
  let now: UInt64
  let times: SnoozeTimes
  let formats: FormatKey
  let showEmpty: Bool
  let dimmed: Bool
  let selectedTaskID: String?
  var repositories: [String: String] = [:]
  let openIssue: (LinkedIssue) -> Void
  let openPull: (PullRequest) -> Void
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
          card: card, now: now, times: times, formats: formats, selected: card.id == selectedTaskID,
          repository: card.repositoryID.flatMap { repositories[$0] },
          dropSession: dropSession.map { drop in { key in drop(key, card.id) } },
          openIssue: openIssue, openPull: openPull, openTask: select
        ) { select(card.id) }
        .equatable()
        .id(CardScrollID(taskID: card.id))
        .anchorPreference(key: CursorCardBounds.self, value: .bounds) { card.id == selectedTaskID ? $0 : nil }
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

/// Any change to a card lays out every column again, so the row is skipped while no column shows anything new.
private struct ColumnsRow: View, @MainActor Equatable {
  let columns: [ColumnView]
  let width: CGFloat

  var body: some View {
    HStack(alignment: .top, spacing: Theme.Metric.columnGap) {
      ForEach(columns, id: \.column) { column in
        column.equatable().frame(width: width, alignment: .topLeading)
      }
    }
  }
}

/// An equal view keeps its closures from an earlier revision, so they must not capture what a revision changes.
extension ColumnView: @MainActor Equatable {
  static func == (lhs: ColumnView, rhs: ColumnView) -> Bool {
    lhs.column == rhs.column && lhs.formats == rhs.formats && lhs.overflow == rhs.overflow
      && lhs.showEmpty == rhs.showEmpty && lhs.dimmed == rhs.dimmed && lhs.selectedTaskID == rhs.selectedTaskID
      && lhs.repositories == rhs.repositories && (lhs.dropSession == nil) == (rhs.dropSession == nil)
      && lhs.cards.count == rhs.cards.count
      && zip(lhs.cards, rhs.cards).allSatisfy {
        $0.showsSame(as: $1, now: lhs.now, otherNow: rhs.now, times: lhs.times)
      }
  }
}

private struct NeedsYouListView: View {
  @Bindable var model: BoardModel
  let projection: BoardProjection
  let selection: DetailTarget?
  let scroll: PageScroll

  var body: some View {
    let formats = FormatKey(model.snoozeTimes)
    ScrollViewReader { proxy in
      ScrollView(.vertical) {
        VStack(alignment: .leading, spacing: 0) {
          if projection.attention.isEmpty {
            Text(model.projection == nil ? " " : "All clear. You will get a notification when an agent asks.")
              .font(Theme.Font.body)
              .foregroundStyle(Theme.inkSecondary)
              .padding(.horizontal, 10)
              .padding(.vertical, 14)
          } else {
            group(
              "Needs input", status: .needsYou, items: projection.needsInput, selection: selection, formats: formats,
              note: model.scope == nil ? nil : "Every project, whatever the board shows")
            group(
              "Blocked", status: .blocked, items: projection.blockedAttention, selection: selection, formats: formats)
            Text(
              "These are the tasks that send notifications. A row leaves once the agent gets its answer or the task is unblocked."
            )
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .padding(.horizontal, 10)
            .padding(.vertical, 14)
          }
          group("Snoozed", status: nil, items: projection.snoozed, selection: selection, formats: formats)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 8)
      }
      .remembersScroll(.needsYou, in: scroll)
      .onPageSelectionChange(selection, in: scroll) { selection in
        if case .task(let taskID) = selection { proxy.scrollTo(taskID) }
      }
    }
  }

  @ViewBuilder
  private func group(
    _ title: String, status: StatusKind?, items: [AttentionItem], selection: DetailTarget?, formats: FormatKey,
    note: String? = nil
  ) -> some View {
    if !items.isEmpty {
      GroupHeader(status: status, title: title, count: items.count, note: note)
        .padding(.top, 8)
      ForEach(items) { item in
        AttentionRow(
          item: item, model: model, now: model.nowMs, formats: formats, height: Theme.Metric.listRowHeight,
          selected: .task(item.id) == selection, tagged: true
        ) {
          Task { await model.open(item.id) }
        }
        .equatable()
      }
    }
  }
}

private struct StatusListView: View {
  @Bindable var model: BoardModel
  let list: ListPage
  let status: StatusKind
  let groups: [TaskGroup]
  let empty: String
  let footnote: String
  let selection: DetailTarget?
  let scroll: PageScroll

  var body: some View {
    ScrollViewReader { proxy in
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
                TaskListRow(card: card, status: status, now: model.nowMs, selected: .task(card.id) == selection) {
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
          if status == .done {
            archivedSection(selection: selection)
          }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 8)
      }
      .remembersScroll(list.scrollKey, in: scroll)
      .onPageSelectionChange(selection, in: scroll) { selection in
        if case .task(let taskID) = selection { proxy.scrollTo(taskID) }
      }
    }
  }

  @ViewBuilder private func archivedSection(selection: DetailTarget?) -> some View {
    if let error = model.archiveDoneError {
      Text(error)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.blockedText)
        .padding(.horizontal, 10)
        .padding(.top, 14)
    }
    if let label = model.archivedTasksLabel {
      HStack(spacing: 8) {
        Text(label)
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
        Button(model.showsArchivedTasks ? "Hide" : "Show") { model.showsArchivedTasks.toggle() }
          .buttonStyle(KanbanButtonStyle(kind: .ghost))
          .accessibilityLabel(model.showsArchivedTasks ? "Hide archived tasks" : "Show archived tasks")
      }
      .padding(.horizontal, 10)
      .padding(.top, 8)

      ForEach(model.visibleArchivedCards) { card in
        TaskListRow(
          card: card, status: .done, now: model.nowMs, selected: .task(card.id) == selection, dimmed: true
        ) {
          Task { await model.open(card.id) }
        }
      }
    }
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
      Text(model.newTaskProject.map { "New task in \($0.name)" } ?? "New task").font(Theme.Font.heading)
      TextField("Task title", text: $title)
        .sheetFieldStyle()
        .focused($focused)
        .reportsUndo(while: focused)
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
    .onAppear { focused = true }
  }

  private func create() {
    guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !pending else { return }
    pending = true
    Task {
      switch await model.createTask(title: title) {
      case .created, .assigned: dismiss()
      case .failed(let message): error = message
      case .cancelled, .quitting: break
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
