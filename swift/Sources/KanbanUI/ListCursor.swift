/// The sidebar pages below Board. Each lists tasks in groups and has a keyboard selection of its own.
enum ListPage: CaseIterable, Hashable, Sendable {
  case needsYou, working, waiting, done

  var scrollKey: ScrollKey {
    switch self {
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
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
    case .board, .task, .session: nil
    }
  }
}

extension BoardProjection {
  /// The task IDs of a list page in the order its rows are drawn. Group headers are not rows. Done's day groups
  /// split the newest-first done tasks without reordering them, so Done's order needs neither cards nor the clock,
  /// and a refresh does not build a card for every done and archived task.
  func listOrder(_ list: ListPage, showingArchived: Bool) -> [String] {
    switch list {
    case .needsYou: (needsInput + blockedAttention).map(\.id)
    case .working: cards(in: .working).map(\.id)
    case .waiting: waitingGroups.flatMap(\.cards).map(\.id)
    case .done: (doneTasks + (showingArchived ? archivedTasks : [])).map(\.id)
    }
  }
}

/// A list page's selected row. `index` is where the task's row was last drawn, so when the task leaves the page,
/// the row that takes its place becomes the selection.
struct ListSelection: Equatable, Sendable {
  let taskID: String
  let index: Int

  private init(taskID: String, index: Int) {
    self.taskID = taskID
    self.index = index
  }

  init?(_ taskID: String, in rows: [String]) {
    guard let index = rows.firstIndex(of: taskID) else { return nil }
    self.init(taskID: taskID, index: index)
  }

  /// The same task where it is drawn now, or once it left, the row at its last place or the last row.
  func resolved(in rows: [String]) -> ListSelection? {
    if let moved = ListSelection(taskID, in: rows) { return moved }
    guard !rows.isEmpty else { return nil }
    let index = min(index, rows.count - 1)
    return ListSelection(taskID: rows[index], index: index)
  }

  /// Down and up stop at the ends. Without a selection, every move selects the first row, except Last, which
  /// selects the last. A list has no columns, so left and right keep the selection.
  static func target(_ move: CursorMove, from selection: ListSelection?, in rows: [String]) -> ListSelection? {
    guard !rows.isEmpty else { return nil }
    guard let current = selection.flatMap({ rows.firstIndex(of: $0.taskID) }) else {
      let index = move == .last ? rows.count - 1 : 0
      return ListSelection(taskID: rows[index], index: index)
    }
    let index =
      switch move {
      case .down: min(current + 1, rows.count - 1)
      case .up: max(current - 1, 0)
      case .first: 0
      case .last: rows.count - 1
      case .left, .right: current
      }
    return ListSelection(taskID: rows[index], index: index)
  }
}
