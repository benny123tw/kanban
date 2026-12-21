/// The Settings window's sidebar items, in sidebar order.
enum SettingsPane: String, CaseIterable, Sendable {
  case agentsAndTools, general, shortcuts, projects, issues

  var title: String {
    switch self {
    case .agentsAndTools: "Agents & Tools"
    case .general: "General"
    case .shortcuts: "Shortcuts"
    case .projects: "Projects"
    case .issues: "Issues"
    }
  }
}

/// The panes visited in the Settings window, for its back and forward buttons.
struct PaneHistory: Equatable {
  private var visited: [SettingsPane]
  private var position = 0

  init(_ start: SettingsPane) {
    visited = [start]
  }

  var current: SettingsPane { visited[position] }
  var canGoBack: Bool { position > 0 }
  var canGoForward: Bool { position < visited.count - 1 }

  /// Drops the panes ahead of the current one, as a browser does.
  mutating func visit(_ pane: SettingsPane) {
    guard pane != current else { return }
    visited.removeSubrange((position + 1)...)
    visited.append(pane)
    position += 1
  }

  mutating func goBack() {
    if canGoBack { position -= 1 }
  }

  mutating func goForward() {
    if canGoForward { position += 1 }
  }
}
