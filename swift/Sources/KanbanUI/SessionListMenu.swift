import SwiftUI

enum SessionListKind: Hashable, Sendable {
  case unassigned, dismissed

  var title: String {
    switch self {
    case .unassigned: "Unassigned"
    case .dismissed: "Dismissed"
    }
  }
}

struct SessionListAction: Equatable {
  let list: SessionListKind
  let sessions: [String]

  var title: String {
    let count = sessions.count
    switch list {
    case .unassigned:
      return count == 0 ? "No Ended Sessions" : "Dismiss \(count) Ended \(count == 1 ? "Session" : "Sessions")"
    case .dismissed:
      switch count {
      case 0: return "Restore All Sessions"
      case 1: return "Restore 1 Session"
      default: return "Restore All \(count) Sessions"
      }
    }
  }
}

extension BoardModel {
  func isExpanded(_ list: SessionListKind, on surface: FilingSurface = .board) -> Bool {
    switch list {
    case .unassigned: unassignedExpanded && projection(for: surface)?.unassigned.isEmpty == false
    case .dismissed: dismissedExpanded
    }
  }

  /// A click on the list's header, and Collapse or Expand in its menu.
  func toggle(_ list: SessionListKind) {
    withAnimation(Theme.Motion.disclosure) {
      switch list {
      case .unassigned:
        unassignedNotice = nil
        unassignedExpanded.toggle()
      case .dismissed:
        dismissedExpanded.toggle()
      }
    }
    resolveSessionSelection()
  }

  /// Leaves out the sessions that other writes hold, which the action would skip.
  func action(for list: SessionListKind, on surface: FilingSurface = .board) -> SessionListAction {
    let listed = projection(for: surface)
    let onScreen =
      switch list {
      case .unassigned: listed?.endedUnassigned ?? []
      case .dismissed: listed?.dismissed.map(\.id) ?? []
      }
    return SessionListAction(list: list, sessions: onScreen.filter { !claimingSessions.contains($0) })
  }

  @discardableResult
  func run(_ action: SessionListAction) -> Task<Void, Never> {
    switch action.list {
    case .unassigned: dismissEnded(sessions: action.sessions)
    case .dismissed: restore(sessions: action.sessions)
    }
  }
}

struct SessionListMenu: View {
  let list: SessionListKind
  let model: BoardModel
  var surface = FilingSurface.board

  var body: some View {
    Menu {
      SessionListMenuItems(list: list, model: model, surface: surface)
    } label: {
      Image(systemName: "ellipsis")
        .font(.system(size: 10, weight: .bold))
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: Theme.Metric.historyIconWidth)
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
    .fixedSize()
    .help("\(list.title) actions")
    .accessibilityLabel("\(list.title) actions")
  }
}

/// The header's menu, which is also its context menu.
struct SessionListMenuItems: View {
  let list: SessionListKind
  let model: BoardModel
  var surface = FilingSurface.board

  var body: some View {
    let action = model.action(for: list, on: surface)
    Button(action.title) { model.run(action) }
      .disabled(action.sessions.isEmpty)
    Divider()
    Button("\(model.isExpanded(list, on: surface) ? "Collapse" : "Expand") \(list.title)") { model.toggle(list) }
  }
}
