import AppKit
import SwiftUI

struct SessionSelection: Equatable {
  let list: SessionListKind
  let rows: RowSelection<String>

  func isPicked(open key: String?) -> Bool { rows.isMultiple || rows.target != key }
}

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
  func catchUpMenuRows(for row: DetailTarget) -> [CatchUpRow] {
    let rows = scoped?.catchUpRows ?? []
    guard let selection = selection(on: .catchUp), selection.rows.contains(row) else {
      return rows.filter { $0.id == row }
    }
    return rows.filter { selection.rows.contains($0.id) }
  }

  func sessionMenuRows(for key: String, in list: SessionListKind) -> [String] {
    guard let sessionSelection, sessionSelection.list == list, sessionSelection.rows.rows.contains(key) else {
      return [key]
    }
    return sessionSelection.rows.ordered(in: sessionRows(list))
  }

  func canDismiss(_ key: String) -> Bool {
    projection?.session(key)?.place == .unassigned && !claimingSessions.contains(key)
  }

  func canRestore(_ key: String) -> Bool {
    projection?.session(key)?.place == .dismissed && !claimingSessions.contains(key)
  }

  func canAssign(_ key: String) -> Bool {
    canDismiss(key) && projection?.assignableTasks.isEmpty == false
  }

  /// A failed read replaces the page with Try again, so the sidebar shows the notice then.
  var catchUpShowsNotice: Bool {
    guard noticeOnCatchUp, unassignedNotice != nil, page == .catchUp else { return false }
    if case .failed = phase { return false }
    return true
  }
}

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
