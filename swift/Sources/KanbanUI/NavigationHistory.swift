import KanbanBindings
import SwiftUI

/// What the board window's content area shows.
public enum Page: Hashable, Sendable {
  case board, needsYou, working, waiting, done
  case task(String)
}

extension Page {
  var scrollKeys: Set<ScrollKey> {
    switch self {
    case .board: [.board, .columns]
    case .needsYou: [.needsYou]
    case .working: [.working]
    case .waiting: [.waiting]
    case .done: [.done]
    case .task: [.detailMain, .detailProperties]
    }
  }
}

/// The scroll views whose offsets a page keeps when the user leaves it and comes back.
public enum ScrollKey: Hashable, Sendable {
  case board, columns, needsYou, working, waiting, done, detailMain, detailProperties

  /// Detail offsets belong to one task; the board and the status lists keep theirs across pages.
  var belongsToTask: Bool { self == .detailMain || self == .detailProperties }
}

/// One visited page of the board window, with what it takes to show it again as it was left.
public struct HistoryEntry {
  public let section: BoardSection
  public let openTaskID: String?
  public let selectedTaskID: String?
  /// The detail on screen when the page was left, drawn while a swipe reveals the page and
  /// until its detail loads again.
  public let detail: TaskDetail?
  public let scroll: [ScrollKey: CGPoint]

  public var page: Page {
    switch section {
    case .needsYou: return .needsYou
    case .working: return .working
    case .waiting: return .waiting
    case .done: return .done
    case .board: return openTaskID.map(Page.task) ?? .board
    }
  }
}

/// Where a page's scroll views start, and where they report their offsets while the page is the
/// current one. A page drawn under a swipe starts at its saved offsets and reports nothing.
@MainActor
struct PageScroll {
  let initial: [ScrollKey: CGPoint]
  let record: (@MainActor (ScrollKey, CGPoint) -> Void)?

  static func current(_ model: BoardModel) -> PageScroll {
    PageScroll(initial: model.scroll) { [weak model] key, offset in model?.scroll[key] = offset }
  }

  static func revealed(_ entry: HistoryEntry) -> PageScroll {
    PageScroll(initial: entry.scroll, record: nil)
  }
}

extension View {
  func remembersScroll(_ key: ScrollKey, in scroll: PageScroll) -> some View {
    modifier(RememberedScroll(key: key, scroll: scroll))
  }
}

private struct RememberedScroll: ViewModifier {
  let key: ScrollKey
  let scroll: PageScroll
  @State private var position: ScrollPosition

  init(key: ScrollKey, scroll: PageScroll) {
    self.key = key
    self.scroll = scroll
    _position = State(initialValue: scroll.initial[key].map { ScrollPosition(point: $0) } ?? ScrollPosition())
  }

  func body(content: Content) -> some View {
    content
      .scrollPosition($position)
      .onScrollGeometryChange(for: CGPoint.self) { $0.contentOffset } action: { _, offset in
        scroll.record?(key, offset)
      }
  }
}
