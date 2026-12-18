import KanbanBindings
import SwiftUI

/// What the board window's content area shows.
public enum Page: Hashable, Sendable {
  case board, needsYou, working, waiting, done, catchUp
  case task(String)
  case session(String)
}

extension Page {
  var scrollKeys: Set<ScrollKey> {
    switch self {
    case .board: [.board, .columns]
    case .needsYou: [.needsYou]
    case .working: [.working]
    case .waiting: [.waiting]
    case .done: [.done]
    case .catchUp: [.catchUp]
    case .task, .session: [.detailMain, .detailProperties]
    }
  }
}

/// The scroll views whose offsets a page keeps when the user leaves it and comes back.
public enum ScrollKey: Hashable, Sendable {
  case board, columns, needsYou, working, waiting, done, catchUp, detailMain, detailProperties

  /// Detail offsets belong to one detail; the board and the list pages keep theirs across pages.
  var belongsToDetail: Bool { self == .detailMain || self == .detailProperties }

  /// Each page's main scroll view.
  var scrollsByHalfPage: Bool {
    switch self {
    case .board, .needsYou, .working, .waiting, .done, .catchUp, .detailMain: true
    case .columns, .detailProperties: false
    }
  }
}

enum HalfPage {
  case down, up

  /// Where `presses` take the view from `current`, in order. Each moves half the visible height and
  /// stops at the top or bottom of the content on its own. Nil when they end where the view is.
  static func offset(
    from current: CGFloat, after presses: some Sequence<HalfPage>, visible: CGFloat, content: CGFloat
  ) -> CGFloat? {
    let bottom = max(content - visible, 0)
    let target = presses.reduce(current) { offset, press in
      min(max(offset + (press == .down ? visible : -visible) / 2, 0), bottom)
    }
    return target == current ? nil : target
  }
}

/// Half-page presses in order. A scroll view applies the presses added since its last update, so
/// presses that arrive between two updates each count.
struct HalfPagePresses: Equatable {
  /// A scroll view updates long before this many presses arrive, so older ones are dropped.
  private static let kept = 64
  private(set) var count = 0
  private var newest: [HalfPage] = []

  mutating func append(_ press: HalfPage) {
    count += 1
    newest.append(press)
    if newest.count > Self.kept { newest.removeFirst() }
  }

  func added(since earlier: HalfPagePresses) -> ArraySlice<HalfPage> {
    newest.suffix(count - earlier.count)
  }
}

/// Where a scroll view was left.
public struct ScrollSpot: Equatable, Sendable {
  public var offset: CGPoint
  /// The lazy row at the top edge, when one is there. A lazy stack estimates the heights of rows
  /// it has not drawn, so the same offset can land on a different row once the page is rebuilt.
  public var topRow: TopRow?

  public init(offset: CGPoint, topRow: TopRow? = nil) {
    self.offset = offset
    self.topRow = topRow
  }
}

public struct TopRow: Equatable, Sendable {
  public let id: DetailProjection.ActivityRowID
  /// How far into the row the top edge was.
  public let depth: CGFloat
}

/// One visited page of the board window, with what it takes to show it again as it was left.
public struct HistoryEntry {
  /// The sidebar item, which an open detail covers.
  public let section: BoardSection
  public let openDetail: DetailTarget?
  public let selectedTaskID: String?
  let listSelection: ListSelection?
  /// The detail on screen when the page was left, drawn while a swipe reveals the page and
  /// until its detail loads again.
  public let detail: LoadedDetail?
  public let scroll: [ScrollKey: ScrollSpot]

  public var page: Page {
    switch openDetail {
    case .task(let taskID): return .task(taskID)
    case .session(let key): return .session(key)
    case nil: break
    }
    switch section {
    case .board: return .board
    case .needsYou: return .needsYou
    case .working: return .working
    case .waiting: return .waiting
    case .done: return .done
    case .catchUp: return .catchUp
    }
  }
}

struct PageTurn {
  enum Placement: Equatable {
    case resting
    case departing(PageDirection)
    case arriving(PageDirection)
    case crossFade

    func acceptsInput(reduceMotion: Bool) -> Bool {
      self == .resting || (self == .arriving(.forward) && !reduceMotion)
    }
  }

  struct Layer: Identifiable {
    let id: Int
    let page: Page
    let history: HistoryEntry?
    let placement: Placement
  }

  let id: Int
  let covered: [Layer]
  let arrival: Placement

  init(id: Int, direction: PageDirection, from: HistoryEntry, replacing previous: PageTurn?) {
    self.id = id
    // Keep each covered layer's identity and placement so its in-flight animation can finish
    // underneath the new destination.
    let departure = Layer(
      id: id - 1, page: from.page, history: from,
      placement: previous?.arrival ?? .departing(direction))
    covered = (previous?.covered ?? []) + [departure]
    arrival = previous == nil ? .arriving(direction) : .crossFade
  }
}

/// A detail page before and after its read. The snapshot's `Partial` stands in until then.
enum DetailPage<Loaded, Partial> {
  case loaded(Loaded)
  case partial(Partial)
  case failed(String)
  case loading

  var failure: String? {
    if case .failed(let message) = self { message } else { nil }
  }
}

extension DetailPage: Equatable where Loaded: Equatable, Partial: Equatable {}

/// Where a page's scroll views start, and where they report their offsets while the page is the
/// current one. A page drawn under a swipe starts at its saved offsets and reports nothing.
@MainActor
struct PageScroll {
  let initial: [ScrollKey: ScrollSpot]
  let record: (@MainActor (ScrollKey, ScrollSpot) -> Void)?
  let recordBoardSwipes: (@MainActor (Set<PageDirection>) -> Void)?
  /// Read by the scroll view that acts on it rather than by the page, so a press redraws only that
  /// scroll view. Nil for a page drawn under a swipe, which never scrolls by key.
  let halfPagePresses: @MainActor () -> HalfPagePresses?

  /// A page that was just left can still report as its rows go away, after the model has cleared
  /// the offsets for the next page, so only the page on screen writes.
  static func current(_ model: BoardModel, page: Page) -> PageScroll {
    PageScroll(
      initial: model.scroll,
      record: { [weak model] key, spot in
        guard let model, model.page == page else { return }
        model.scroll[key] = spot
      },
      recordBoardSwipes: { [weak model] directions in
        guard let model, model.page == page else { return }
        model.boardSwipeDirections = directions
      },
      halfPagePresses: { [weak model] in model?.halfPagePresses })
  }

  static func revealed(_ entry: HistoryEntry) -> PageScroll {
    PageScroll(initial: entry.scroll, record: nil, recordBoardSwipes: nil, halfPagePresses: { nil })
  }
}

/// Not observed, so scrolling does not redraw the scroll view that keeps it.
@MainActor
private final class HalfPageScroller {
  private var geometry: ScrollGeometry?
  /// Where a running ⌃D or ⌃U animation is headed. A press during it continues from there, so quick
  /// presses and key repeat each move a full half page. The animation's completion runs before the
  /// scroll lands, so the scroll phase marks the end instead.
  private var flight: CGFloat?

  func update(_ geometry: ScrollGeometry) {
    self.geometry = geometry
  }

  /// The phase leaves `.animating` when the scroll lands, when the user scrolls, and when another
  /// scroll, such as the board's scroll to the cursor, stops the animation short of its target.
  func update(_ phase: ScrollPhase) {
    if phase != .animating { flight = nil }
  }

  func target(after presses: some Sequence<HalfPage>, animated: Bool) -> CGFloat? {
    guard let geometry,
      let target = HalfPage.offset(
        from: flight ?? geometry.contentOffset.y, after: presses, visible: geometry.containerSize.height,
        content: geometry.contentSize.height)
    else { return nil }
    flight = animated ? target : nil
    return target
  }
}

/// Where the drawn Activity rows sit in their scroll view's content, and which of them is at the
/// top edge. It is not observed: rows write their frames as they lay out, and a row's place in the
/// content does not change as the view scrolls, so scrolling writes only the offset.
@MainActor
final class LazyRowFrames {
  typealias ID = DetailProjection.ActivityRowID
  nonisolated static let space = "lazyRowContent"
  private var spans: [ID: Range<CGFloat>] = [:]
  private var offset: CGPoint = .zero
  private var reported: TopRow?
  /// Called with the offset and the row at the top edge. Rows that the offset brings in report
  /// their frames after the scroll does, so the row can change after the offset.
  var report: (@MainActor (ScrollSpot) -> Void)?

  func set(_ id: ID, minY: CGFloat, maxY: CGFloat) {
    spans[id] = maxY > minY ? minY..<maxY : nil
    sendIfMoved()
  }

  func remove(_ id: ID) {
    spans[id] = nil
    sendIfMoved()
  }

  func scrolled(to offset: CGPoint) {
    self.offset = offset
    send(topRow())
  }

  func span(of id: ID) -> Range<CGFloat>? { spans[id] }

  private func topRow() -> TopRow? {
    spans.first { $0.value.contains(offset.y) }.map { TopRow(id: $0.key, depth: offset.y - $0.value.lowerBound) }
  }

  private func sendIfMoved() {
    let top = topRow()
    if top != reported { send(top) }
  }

  private func send(_ top: TopRow?) {
    reported = top
    report?(ScrollSpot(offset: offset, topRow: top))
  }
}

extension View {
  /// With `rows`, the view returns to the row that was at its top edge rather than to its offset.
  /// The rows' frames must be read in `LazyRowFrames.space`, set on the scroll view's content.
  func remembersScroll(_ key: ScrollKey, in scroll: PageScroll, rows: LazyRowFrames? = nil) -> some View {
    modifier(RememberedScroll(key: key, scroll: scroll, rows: rows))
  }
}

private struct RememberedScroll: ViewModifier {
  let key: ScrollKey
  let scroll: PageScroll
  let rows: LazyRowFrames?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var position: ScrollPosition
  @State private var halfPages = HalfPageScroller()
  private let savedRow: TopRow?

  init(key: ScrollKey, scroll: PageScroll, rows: LazyRowFrames?) {
    self.key = key
    self.scroll = scroll
    self.rows = rows
    let saved = scroll.initial[key]
    savedRow = saved?.topRow
    _position = State(initialValue: saved.map { ScrollPosition(point: $0.offset) } ?? ScrollPosition())
  }

  func body(content: Content) -> some View {
    content
      .scrollPosition($position)
      .onScrollGeometryChange(for: CGPoint.self) { $0.contentOffset } action: { _, offset in
        guard let rows else {
          scroll.record?(key, ScrollSpot(offset: offset))
          return
        }
        rows.report = { [record = scroll.record, key] spot in record?(key, spot) }
        rows.scrolled(to: offset)
      }
      .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { halfPages.update($1) }
      .onScrollPhaseChange { halfPages.update($1) }
      .onChange(of: key.scrollsByHalfPage ? scroll.halfPagePresses() : nil) { old, new in
        guard let old, let new, let target = halfPages.target(after: new.added(since: old), animated: !reduceMotion)
        else { return }
        withAnimation(reduceMotion ? nil : Theme.Motion.halfPageScroll) { position.scrollTo(y: target) }
      }
      .task { await returnToSavedRow() }
  }

  /// The saved offset alone can land rows away, because a rebuilt lazy stack estimates the heights
  /// of the rows above it. The offset draws the rows near it, and once the saved row is drawn, its
  /// measured place puts the view back where it was. When the offset lands too far for the row to
  /// be drawn, scrolling to the row by id draws it first.
  private func returnToSavedRow() async {
    guard let savedRow, let rows else { return }
    for attempt in 0..<20 {
      if let span = rows.span(of: savedRow.id) {
        // The row may have wrapped shorter since, as when the window got wider.
        let depth = min(savedRow.depth, span.upperBound - span.lowerBound - 1)
        position.scrollTo(point: CGPoint(x: 0, y: span.lowerBound + max(depth, 0)))
        return
      }
      if attempt == 9 { position.scrollTo(id: savedRow.id, anchor: .top) }
      try? await Task.sleep(for: .milliseconds(16))
    }
  }
}
