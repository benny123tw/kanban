/// The sidebar pages below Board. Each lists its rows in groups and has a keyboard selection of its own.
enum ListPage: CaseIterable, Hashable, Sendable {
  case needsYou, working, waiting, done, catchUp

  /// Only Catch Up has actions that take several rows at once, so only it selects more than one.
  var selectsSeveralRows: Bool { self == .catchUp }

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

/// A list page's selection, which history saves with the page.
typealias ListSelection = RowSelection<DetailTarget>

/// The selected rows of a list, and its cursor among them. A click or a cursor key selects one row. On Catch Up and in
/// the sidebar's session lists, a ⌘-click adds or removes a row, and a ⇧-click, ⇧J, or ⇧K selects the rows from the
/// anchor to another row, in the order the list draws them.
struct RowSelection<Row: Hashable & Sendable>: Equatable, Sendable {
  /// The cursor: the row the last click or key reached. Return opens it, and it has the ring.
  let target: Row
  /// Where `target` was last drawn, so when it leaves the list, the row that takes its place becomes the selection.
  let index: Int
  /// Every selected row, `target` among them.
  let rows: Set<Row>
  /// Where a ⇧ range starts: the row of the last click or ⌘-click.
  private let anchor: Row
  /// Selected rows outside the anchor's range. A new range from the same anchor keeps them.
  private let kept: Set<Row>

  private init(target: Row, index: Int, rows: Set<Row>, anchor: Row, kept: Set<Row>) {
    self.target = target
    self.index = index
    self.rows = rows
    self.anchor = anchor
    self.kept = kept
  }

  init?(_ target: Row, in drawn: [Row]) {
    guard let index = drawn.firstIndex(of: target) else { return nil }
    self.init(target: target, index: index, rows: [target], anchor: target, kept: [])
  }

  var isMultiple: Bool { rows.count > 1 }

  /// The cursor's row alone.
  var single: Self { Self(target: target, index: index, rows: [target], anchor: target, kept: []) }

  /// The selected rows in the order the list draws them.
  func ordered(in drawn: [Row]) -> [Row] { drawn.filter(rows.contains) }

  /// Rows that left the list leave the selection. A cursor that left moves to the nearest selected row still drawn,
  /// or with none left, to the row drawn at its place, or past the end to the last row.
  func resolved(in drawn: [Row]) -> Self? {
    guard !drawn.isEmpty else { return nil }
    let remaining = rows.filter(drawn.contains)
    let place = min(index, drawn.count - 1)
    let target =
      if drawn.contains(self.target) {
        self.target
      } else {
        drawn[place...].first(where: remaining.contains) ?? drawn[..<place].last(where: remaining.contains)
          ?? drawn[place]
      }
    let rows = remaining.union([target])
    let anchor = rows.contains(self.anchor) ? self.anchor : target
    let kept = anchor == self.anchor ? kept.intersection(rows) : rows.subtracting([anchor])
    return Self(target: target, index: drawn.firstIndex(of: target) ?? place, rows: rows, anchor: anchor, kept: kept)
  }

  /// Rows that left the list leave the selection, which ends with the last of them. A list without a cursor uses this
  /// rather than `resolved(in:)`, so a row the user didn't pick never becomes selected.
  func keeping(_ drawn: [Row]) -> Self? {
    rows.contains(where: drawn.contains) ? resolved(in: drawn) : nil
  }

  /// A ⌘-click: adds `row` as the cursor and the anchor, or removes it. Removing the cursor's row moves the cursor to
  /// the next selected row, or else the one above. Nil once no row is selected.
  func toggling(_ row: Row, in drawn: [Row]) -> Self? {
    guard let position = drawn.firstIndex(of: row) else { return self }
    guard rows.contains(row) else {
      return Self(target: row, index: position, rows: rows.union([row]), anchor: row, kept: rows)
    }
    let remaining = rows.subtracting([row])
    let target =
      row == self.target
      ? drawn[(position + 1)...].first(where: remaining.contains) ?? drawn[..<position].last(where: remaining.contains)
      : self.target
    guard let target, let index = drawn.firstIndex(of: target) else { return nil }
    return Self(target: target, index: index, rows: remaining, anchor: target, kept: remaining.subtracting([target]))
  }

  /// A ⇧-click: the rows from the anchor to `row`, which becomes the cursor, and the rows a ⌘-click kept outside them.
  /// Without a selection, `row` alone.
  static func extending(_ selection: Self?, to row: Row, in drawn: [Row]) -> Self? {
    guard let end = drawn.firstIndex(of: row) else { return selection }
    guard let selection, let start = drawn.firstIndex(of: selection.anchor) else { return Self(row, in: drawn) }
    let range = drawn[min(start, end)...max(start, end)]
    return Self(
      target: row, index: end, rows: selection.kept.union(range), anchor: selection.anchor, kept: selection.kept)
  }

  /// ⇧J and ⇧K: moves the cursor down or up as J and K do, and selects the rows from the anchor to it.
  static func extending(_ move: CursorMove, from selection: Self?, in drawn: [Row]) -> Self? {
    guard let selection, let current = drawn.firstIndex(of: selection.target) else {
      return target(move, from: selection, in: drawn)
    }
    let next = move == .up ? max(current - 1, 0) : min(current + 1, drawn.count - 1)
    return extending(selection, to: drawn[next], in: drawn)
  }

  /// Down and up stop at the ends, and select one row. Without a selection, every move selects the first row, except
  /// Last, which selects the last. A list has no columns, so left and right keep the selection.
  static func target(_ move: CursorMove, from selection: Self?, in rows: [Row]) -> Self? {
    guard !rows.isEmpty else { return nil }
    guard let selection, let current = rows.firstIndex(of: selection.target) else {
      return Self(rows[move == .last ? rows.count - 1 : 0], in: rows)
    }
    let index: Int
    switch move {
    case .left, .right: return selection
    case .down: index = min(current + 1, rows.count - 1)
    case .up: index = max(current - 1, 0)
    case .first: index = 0
    case .last: index = rows.count - 1
    }
    return Self(rows[index], in: rows)
  }
}
