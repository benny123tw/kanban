import KanbanBindings
import SwiftUI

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

public enum ScrollKey: Hashable, Sendable {
  case board, columns, needsYou, working, waiting, done, catchUp, detailMain, detailProperties

  var belongsToDetail: Bool { self == .detailMain || self == .detailProperties }

  var scrollsByHalfPage: Bool {
    switch self {
    case .board, .needsYou, .working, .waiting, .done, .catchUp, .detailMain: true
    case .columns, .detailProperties: false
    }
  }
}

enum HalfPage {
  case down, up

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

/// Presses that arrive between two updates of a scroll view each count.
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

public struct ScrollSpot: Equatable, Sendable {
  public var offset: CGPoint
  public var topRow: TopRow?

  public init(offset: CGPoint, topRow: TopRow? = nil) {
    self.offset = offset
    self.topRow = topRow
  }
}

public struct TopRow: Equatable, Sendable {
  public let id: DetailProjection.ActivityRowID
  public let depth: CGFloat
}

public struct HistoryEntry {
  public let section: BoardSection
  public let openDetail: DetailTarget?
  public let selectedTaskID: String?
  let listSelection: ListSelection?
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

@MainActor
struct PageScroll {
  let initial: [ScrollKey: ScrollSpot]
  let record: (@MainActor (ScrollKey, ScrollSpot) -> Void)?
  let recordBoardSwipes: (@MainActor (Set<PageDirection>) -> Void)?
  /// Read by the scroll view that acts on it rather than by the page, so a press redraws only that scroll view.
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

  var records: Bool { record != nil }
}

/// Not observed, so scrolling does not redraw the scroll view that keeps it.
@MainActor
private final class HalfPageScroller {
  private var geometry: ScrollGeometry?
  /// The animation's completion runs before the scroll lands, so the scroll phase marks the end instead.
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

/// Not observed: rows write their frames as they lay out, and a row's place in the content does not change as the view
/// scrolls, so scrolling writes only the offset.
@MainActor
final class LazyRowFrames {
  typealias ID = DetailProjection.ActivityRowID
  nonisolated static let space = "lazyRowContent"
  private var spans: [ID: Range<CGFloat>] = [:]
  private var offset: CGPoint = .zero
  private var reported: TopRow?
  /// Rows that the offset brings in report their frames after the scroll does, so the row can change after the offset.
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
  /// Runs `action` as `onScrollGeometryChange` does, and again when the page starts to record. A page records what its
  /// scroll view shows when it appears, and a revealed page keeps its views when its swipe commits, so it records then.
  func onPageScrollChange<Value: Equatable>(
    in scroll: PageScroll, of transform: @escaping (ScrollGeometry) -> Value, action: @escaping (Value) -> Void
  ) -> some View {
    onScrollGeometryChange(for: RecordingValue<Value>.self) {
      RecordingValue(value: transform($0), records: scroll.records)
    } action: { _, new in
      action(new.value)
    }
  }

  /// Runs `action` when the selection changes while the page records. A revealed page shows the selection its history
  /// kept, and the model resolves that selection against the rows drawn now when the swipe commits, so the page a swipe
  /// lands on sees a change that a page built with the resolved selection does not.
  func onPageSelectionChange<Selection: Equatable>(
    _ selection: Selection, in scroll: PageScroll, action: @escaping (Selection) -> Void
  ) -> some View {
    onChange(of: RecordingValue(value: selection, records: scroll.records)) { old, new in
      if old.records && new.records { action(new.value) }
    }
  }

  /// The rows' frames must be read in `LazyRowFrames.space`, set on the scroll view's content.
  func remembersScroll(_ key: ScrollKey, in scroll: PageScroll, rows: LazyRowFrames? = nil) -> some View {
    modifier(RememberedScroll(key: key, scroll: scroll, rows: rows))
  }
}

private struct RecordingValue<Value: Equatable>: Equatable {
  let value: Value
  let records: Bool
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
      .onPageScrollChange(in: scroll, of: \.contentOffset) { offset in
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
