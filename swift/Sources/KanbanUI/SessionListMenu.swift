import SwiftUI

enum SessionListKind {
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
      return count == 1 ? "Restore 1 Session" : "Restore All \(count) Sessions"
    }
  }
}

extension BoardModel {
  func isExpanded(_ list: SessionListKind) -> Bool {
    switch list {
    case .unassigned: unassignedExpanded && projection?.unassigned.isEmpty == false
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
  }

  func action(for list: SessionListKind) -> SessionListAction {
    switch list {
    case .unassigned: SessionListAction(list: list, sessions: projection?.endedUnassigned ?? [])
    case .dismissed: SessionListAction(list: list, sessions: projection?.dismissed.map(\.id) ?? [])
    }
  }

  /// Other writes can hold every session the action names until they finish.
  func canRun(_ action: SessionListAction) -> Bool {
    !action.sessions.isEmpty && !claimingSessions.isSuperset(of: action.sessions)
  }

  @discardableResult
  func run(_ action: SessionListAction) -> Task<Void, Never> {
    switch action.list {
    case .unassigned: dismissEnded(sessions: action.sessions)
    case .dismissed: restoreAll(sessions: action.sessions)
    }
  }
}

struct SessionListMenu: View {
  let list: SessionListKind
  let model: BoardModel

  var body: some View {
    Menu {
      SessionListMenuItems(list: list, model: model)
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

  var body: some View {
    let action = model.action(for: list)
    Button(action.title) { model.run(action) }
      .disabled(!model.canRun(action))
    Divider()
    Button("\(model.isExpanded(list) ? "Collapse" : "Expand") \(list.title)") { model.toggle(list) }
  }
}
