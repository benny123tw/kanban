import AppKit
import SwiftUI

/// The sessions selected in one of the sidebar's lists. A ⇧-click selects a range within that list only.
struct SessionSelection: Equatable {
  let list: SessionListKind
  let rows: RowSelection<String>

  /// Whether the list draws the selection apart from the open session's fill: several rows, or a row a ⌘-click
  /// selected without opening it.
  func isPicked(open key: String?) -> Bool { rows.isMultiple || rows.target != key }
}

/// What a click on a row of Catch Up or the sidebar's session lists does, by the keys it holds.
enum RowClick {
  case open, toggle, extend

  init(_ flags: NSEvent.ModifierFlags) {
    self =
      if flags.contains(.command) { .toggle } else if flags.contains(.shift) { .extend } else { .open }
  }

  /// A button's action has no event of its own, so it reads the click from the event AppKit is handling.
  @MainActor static var current: RowClick { RowClick(NSApp.currentEvent?.modifierFlags ?? []) }
}

extension DetailTarget {
  var sessionKey: String? {
    if case .session(let key) = self { key } else { nil }
  }
}

extension BoardModel {
  /// Catch Up's rows that a row's context menu acts on: the selection when the row is in it, or else the row alone.
  func catchUpMenuRows(for row: DetailTarget) -> [CatchUpRow] {
    let rows = projection?.catchUpRows ?? []
    guard let selection = selection(on: .catchUp), selection.rows.contains(row) else {
      return rows.filter { $0.id == row }
    }
    return rows.filter { selection.rows.contains($0.id) }
  }

  /// The sessions of `list` that a row's context menu acts on: the selection when the row is in it, or else the row
  /// alone.
  func sessionMenuRows(for key: String, in list: SessionListKind) -> [String] {
    guard let sessionSelection, sessionSelection.list == list, sessionSelection.rows.rows.contains(key) else {
      return [key]
    }
    return sessionSelection.rows.ordered(in: sessionRows(list))
  }

  /// Only a session without a task can be dismissed, and not while another write holds it.
  func canDismiss(_ key: String) -> Bool {
    projection?.session(key)?.place == .unassigned && !claimingSessions.contains(key)
  }

  /// A dismissed session no other write holds.
  func canRestore(_ key: String) -> Bool {
    projection?.session(key)?.place == .dismissed && !claimingSessions.contains(key)
  }

  /// A session without a task that no other write holds, while there is an open task to assign it to.
  func canAssign(_ key: String) -> Bool {
    canDismiss(key) && projection?.assignableTasks.isEmpty == false
  }

  /// Whether Catch Up draws the notice instead of the sidebar: the notice of an action taken there, while the page is
  /// on screen. A failed read replaces the page with Try again, so the sidebar shows the notice then.
  var catchUpShowsNotice: Bool {
    guard noticeOnCatchUp, unassignedNotice != nil, page == .catchUp else { return false }
    if case .failed = phase { return false }
    return true
  }
}

/// The context menu of a Catch Up row. It offers only what every row it acts on allows.
struct CatchUpRowMenu: View {
  let row: DetailTarget
  let model: BoardModel

  var body: some View {
    let rows = model.catchUpMenuRows(for: row)
    let marks = rows.flatMap(\.marks)
    let sessions = rows.compactMap(\.id.sessionKey)
    let allSessions = !rows.isEmpty && sessions.count == rows.count
    if rows.count == 1 {
      Button("Open") { Task { await model.open(row) } }
      Button("Mark as Seen") { Task { await model.markSeen(marks) } }
      if let key = sessions.first, model.canAssign(key) {
        Divider()
        AssignToTaskMenu(sessionKey: key, model: model)
      }
    } else if !rows.isEmpty {
      Button("Mark \(rows.count) as Seen") { Task { await model.markSeen(marks) } }
    }
    if allSessions, sessions.allSatisfy(model.canDismiss) {
      Divider()
      Button(sessions.count == 1 ? "Dismiss Session" : "Dismiss \(sessions.count) Sessions") {
        model.dismiss(sessions: sessions, onCatchUp: true)
      }
    }
  }
}

/// The context menu of a row in the sidebar's Unassigned or Dismissed list.
struct SessionRowMenu: View {
  let key: String
  let list: SessionListKind
  let model: BoardModel

  var body: some View {
    let sessions = model.sessionMenuRows(for: key, in: list)
    if sessions.count == 1 {
      Button("Open") { Task { await model.click(session: key, in: list, .open) } }
      if list == .unassigned, model.canAssign(key) {
        AssignToTaskMenu(sessionKey: key, model: model)
      }
    }
    switch list {
    case .unassigned where sessions.allSatisfy(model.canDismiss):
      if sessions.count == 1 { Divider() }
      Button(sessions.count == 1 ? "Dismiss Session" : "Dismiss \(sessions.count) Sessions") {
        model.dismiss(sessions: sessions)
      }
    case .dismissed where sessions.allSatisfy(model.canRestore):
      Button(sessions.count == 1 ? "Restore Session" : "Restore \(sessions.count) Sessions") {
        model.restore(sessions: sessions)
      }
    default:
      EmptyView()
    }
  }
}

/// A submenu of the open tasks. A new task needs a title, so it stays with the row's Assign button.
private struct AssignToTaskMenu: View {
  let sessionKey: String
  let model: BoardModel

  var body: some View {
    Menu("Assign to Task") {
      ForEach(model.projection?.assignableTasks ?? []) { task in
        Button("\(task.id)  \(task.title)") { model.startAssign(session: sessionKey, to: task.id) }
      }
    }
  }
}

/// The notice of an action taken on Catch Up, at the bottom of the page, where the action was.
struct CatchUpNotice: View {
  let model: BoardModel

  var body: some View {
    if model.catchUpShowsNotice, let notice = model.unassignedNotice {
      UnassignedNoticeRow(notice: notice, model: model)
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .padding(.vertical, 6)
        .frame(maxWidth: Theme.Metric.catchUpNoticeWidth)
        .fixedSize(horizontal: false, vertical: true)
        .background(Theme.card, in: .rect(cornerRadius: Theme.Metric.cardRadius))
        .overlay {
          RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorderStrong)
        }
        .shadow(color: Theme.notificationShadow, radius: 12, y: 4)
        .padding(.bottom, 16)
    }
  }
}
