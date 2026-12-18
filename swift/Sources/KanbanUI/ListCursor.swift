/// The sidebar pages below Board. Each lists its rows in groups and has a keyboard selection of its own.
enum ListPage: CaseIterable, Hashable, Sendable {
  case needsYou, working, waiting, done, catchUp

  var scrollKey: ScrollKey {
    switch self {
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    case .catchUp: .catchUp
    }
  }
}

extension BoardSection {
  var listPage: ListPage? {
    switch self {
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    case .catchUp: .catchUp
    case .board: nil
    }
  }
}

extension Page {
  var listPage: ListPage? {
    switch self {
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    case .catchUp: .catchUp
    case .board, .task, .session: nil
    }
  }
}

extension BoardProjection {
  /// What the rows of a list page open, in the order they are drawn. Group headers are not rows. Done's day groups
  /// split the newest-first done tasks without reordering them, so Done's order needs neither cards nor the clock,
  /// and a refresh does not build a card for every done and archived task.
  func listOrder(_ list: ListPage, showingArchived: Bool) -> [DetailTarget] {
    switch list {
    case .needsYou: (needsInput + blockedAttention + snoozed).map { .task($0.id) }
    case .working: cards(in: .working).map { .task($0.id) }
    case .waiting: waitingGroups.flatMap(\.cards).map { .task($0.id) }
    case .done: (doneTasks + (showingArchived ? archivedTasks : [])).map { .task($0.id) }
    case .catchUp: catchUpRows.map(\.id)
    }
  }
}

/// A list page's selected row. `index` is where the row was last drawn, so when it leaves the page,
/// the row that takes its place becomes the selection.
struct ListSelection: Equatable, Sendable {
  let target: DetailTarget
  let index: Int

  private init(target: DetailTarget, index: Int) {
    self.target = target
    self.index = index
  }

  init?(_ target: DetailTarget, in rows: [DetailTarget]) {
    guard let index = rows.firstIndex(of: target) else { return nil }
    self.init(target: target, index: index)
  }

  /// The same row where it is drawn now, or once it left, the row at its last place or the last row.
  func resolved(in rows: [DetailTarget]) -> ListSelection? {
    if let moved = ListSelection(target, in: rows) { return moved }
    guard !rows.isEmpty else { return nil }
    let index = min(index, rows.count - 1)
    return ListSelection(target: rows[index], index: index)
  }

  /// Down and up stop at the ends. Without a selection, every move selects the first row, except Last, which
  /// selects the last. A list has no columns, so left and right keep the selection.
  static func target(_ move: CursorMove, from selection: ListSelection?, in rows: [DetailTarget]) -> ListSelection? {
    guard !rows.isEmpty else { return nil }
    guard let current = selection.flatMap({ rows.firstIndex(of: $0.target) }) else {
      let index = move == .last ? rows.count - 1 : 0
      return ListSelection(target: rows[index], index: index)
    }
    let index =
      switch move {
      case .down: min(current + 1, rows.count - 1)
      case .up: max(current - 1, 0)
      case .first: 0
      case .last: rows.count - 1
      case .left, .right: current
      }
    return ListSelection(target: rows[index], index: index)
  }
}
