enum ListPage: CaseIterable, Hashable, Sendable {
  case needsYou, working, waiting, done, catchUp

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
  /// Done's day groups split the newest-first done tasks without reordering them, so a refresh does not build a card
  /// for every done and archived task.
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

typealias ListSelection = RowSelection<DetailTarget>

struct RowSelection<Row: Hashable & Sendable>: Equatable, Sendable {
  let target: Row
  let index: Int
  let rows: Set<Row>
  private let anchor: Row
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

  var single: Self { Self(target: target, index: index, rows: [target], anchor: target, kept: []) }

  func ordered(in drawn: [Row]) -> [Row] { drawn.filter(rows.contains) }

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

  /// A list without a cursor uses this rather than `resolved(in:)`, so a row the user didn't pick never becomes
  /// selected.
  func keeping(_ drawn: [Row]) -> Self? {
    rows.contains(where: drawn.contains) ? resolved(in: drawn) : nil
  }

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

  static func extending(_ selection: Self?, to row: Row, in drawn: [Row]) -> Self? {
    guard let end = drawn.firstIndex(of: row) else { return selection }
    guard let selection, let start = drawn.firstIndex(of: selection.anchor) else { return Self(row, in: drawn) }
    let range = drawn[min(start, end)...max(start, end)]
    return Self(
      target: row, index: end, rows: selection.kept.union(range), anchor: selection.anchor, kept: selection.kept)
  }

  static func extending(_ move: CursorMove, from selection: Self?, in drawn: [Row]) -> Self? {
    guard let selection, let current = drawn.firstIndex(of: selection.target) else {
      return target(move, from: selection, in: drawn)
    }
    let next = move == .up ? max(current - 1, 0) : min(current + 1, drawn.count - 1)
    return extending(selection, to: drawn[next], in: drawn)
  }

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
