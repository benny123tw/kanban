import AppKit
import KanbanBindings
import SwiftUI

public struct SettingsView: View {
  @Bindable var settings: SettingsModel
  /// Projects lists the board's projects and repositories. Without a board it is left out.
  let board: BoardModel?
  /// Without it, Issues is left out.
  let issues: IssueServersModel?
  let setUpAgents: @MainActor () -> Void
  let setUpBusy: Bool
  let updateStatus: UpdateStatus?
  @Environment(Keymap.self) private var keymap
  @State private var query = ""
  @State private var scrollTarget: SettingsRowID?
  @State private var onScreen = false
  @Environment(\.colorScheme) private var colorScheme
  @State private var historyShown = true

  public init(
    settings: SettingsModel,
    board: BoardModel? = nil,
    issues: IssueServersModel? = nil,
    setUpBusy: Bool,
    updateStatus: UpdateStatus? = nil,
    setUpAgents: @escaping @MainActor () -> Void
  ) {
    self.settings = settings
    self.board = board
    self.issues = issues
    self.setUpBusy = setUpBusy
    self.updateStatus = updateStatus
    self.setUpAgents = setUpAgents
  }

  public var body: some View {
    NavigationSplitView(columnVisibility: .constant(.all)) {
      // The width must be the sidebar's outermost modifier. Under `.toolbar(removing:)` the split
      // view never sees it and falls back to a 140 pt sidebar.
      SettingsSidebar(
        status: settings.status, panes: panes, selection: sidebarSelection, query: $query)
        .toolbar(removing: .sidebarToggle)
        .navigationSplitViewColumnWidth(Theme.Metric.settingsSidebarWidth)
    } detail: {
      detail
        .navigationTitle(searching ? "Search" : shownPane.title)
        .toolbar { if historyShown { historyButtons } }
        // On macOS 26 the toolbar's glass behind Back and Forward keeps the colors it was built
        // with while the window is key, so the Appearance setting leaves it light in a dark window.
        // The item has to leave the toolbar for one turn of the run loop: a new item id in the same
        // place keeps the old glass.
        .onChange(of: colorScheme) {
          historyShown = false
          DispatchQueue.main.async { historyShown = true }
        }
    }
    .frame(minWidth: Theme.Metric.settingsMinimum.width, minHeight: Theme.Metric.settingsMinimum.height)
    .task { await settings.refresh() }
    // For the search, which can run before the Issues pane was ever open.
    .task { await issues?.read() }
    .background(WindowVisibilityReader { onScreen = $0 })
    // SwiftUI keeps a closed window's views alive, so `.task` above runs once and this reads again
    // each time the window comes back on screen.
    .task(id: onScreen) {
      guard onScreen else { return }
      await settings.rereadEventLog()
      while !Task.isCancelled {
        await settings.rereadNotifications()
        try? await Task.sleep(for: .seconds(2))
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
      Task { await settings.refresh() }
    }
  }

  private var searching: Bool { !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

  private var panes: [SettingsPane] {
    SettingsPane.allCases.filter { pane in
      switch pane {
      case .projects: board != nil
      case .issues: issues != nil
      case .agentsAndTools, .general, .shortcuts: true
      }
    }
  }

  private var shownPane: SettingsPane {
    let current = settings.history.current
    return panes.contains(current) ? current : .general
  }

  private var sidebarSelection: Binding<SettingsPane?> {
    Binding {
      searching ? nil : shownPane
    } set: { pane in
      guard let pane else { return }
      query = ""
      settings.history.visit(pane)
    }
  }

  @ViewBuilder private var detail: some View {
    if searching {
      SettingsSearchResults(
        query: query,
        groups: SettingsSearch.results(
          query,
          in: SettingsSearch.entries(
            settings: settings, keymap: keymap, updateStatus: updateStatus, board: board, issues: issues))
      ) { entry in
        query = ""
        settings.history.visit(entry.pane)
        scrollTarget = entry.id
      }
    } else {
      switch shownPane {
      case .agentsAndTools:
        AgentsToolsSettingsView(settings: settings, setUpBusy: setUpBusy, setUpAgents: setUpAgents)
          .scrollsToSearchResult($scrollTarget)
      case .general:
        GeneralSettingsView(settings: settings, updateStatus: updateStatus)
          .scrollsToSearchResult($scrollTarget)
      case .shortcuts:
        ShortcutSettingsView()
          .scrollsToSearchResult($scrollTarget)
      case .projects:
        if let board {
          ProjectsSettingsView(board: board)
            .scrollsToSearchResult($scrollTarget)
        }
      case .issues:
        if let issues {
          IssuesSettingsView(settings: settings, issues: issues, onScreen: onScreen)
            .scrollsToSearchResult($scrollTarget)
        }
      }
    }
  }

  @ToolbarContentBuilder private var historyButtons: some ToolbarContent {
    ToolbarItem(placement: .navigation) {
      ControlGroup {
        Button("Back", systemImage: "chevron.backward") {
          query = ""
          settings.history.goBack()
        }
        .disabled(!settings.history.canGoBack)
        Button("Forward", systemImage: "chevron.forward") {
          query = ""
          settings.history.goForward()
        }
        .disabled(!settings.history.canGoForward)
      }
      .controlGroupStyle(.navigation)
    }
  }
}

private struct SettingsSidebar: View {
  let status: HealthStatus
  let panes: [SettingsPane]
  @Binding var selection: SettingsPane?
  @Binding var query: String
  @FocusState private var listFocused: Bool
  @FocusState private var searchFocused: Bool
  @State private var closed = false

  var body: some View {
    List(selection: $selection) {
      Section {
        HStack(spacing: 10) {
          AppIcon(size: 30, alert: status.isAlert)
          VStack(alignment: .leading, spacing: 1) {
            Text(SettingsPane.agentsAndTools.title).fontWeight(.medium)
            Text(status.sidebarLine)
              .font(.subheadline)
              .foregroundStyle(status.isAlert ? AnyShapeStyle(Theme.needsYou) : AnyShapeStyle(.secondary))
          }
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
        .tag(SettingsPane.agentsAndTools)
      }
      Section {
        paneRow(.general, symbol: "gearshape")
        paneRow(.shortcuts, symbol: "command")
        if panes.contains(.projects) {
          paneRow(.projects, symbol: "square.grid.2x2", tile: .indigo)
        }
        if panes.contains(.issues) {
          paneRow(.issues, symbol: "ticket", tile: .green)
        }
      }
    }
    .listStyle(.sidebar)
    .focused($listFocused)
    // The search field comes first in the sidebar, so AppKit gives it the keyboard whenever Settings opens. SwiftUI
    // keeps a closed window's views, so `onAppear` runs only on the first open.
    .onAppear { listFocused = true }
    .background(
      WindowVisibilityReader { visible in
        guard visible, closed else { return }
        closed = false
        listFocused = true
      } onClose: {
        closed = true
      })
    .safeAreaInset(edge: .top, spacing: 0) {
      SettingsSearchField(text: $query) {
        selection = SettingsPane.allCases.first
        listFocused = true
      }
      .controlSize(.large)
      .focused($searchFocused)
      .reportsUndo(while: searchFocused)
      // Where macOS places the search field of a sidebar.
      .padding(EdgeInsets(top: 1, leading: 10, bottom: 9, trailing: 10))
    }
  }

  private func paneRow(_ pane: SettingsPane, symbol: String, tile: Color = Color(nsColor: .systemGray)) -> some View {
    Label {
      Text(pane.title)
    } icon: {
      Image(systemName: symbol)
        .font(.system(size: 11, weight: .semibold))
        .foregroundStyle(.white)
        .frame(width: 20, height: 20)
        .background(tile.gradient, in: RoundedRectangle(cornerRadius: 5))
    }
    .tag(pane)
  }
}

/// Stands in for `searchable`, whose field breaks undo and redo (DESIGN §9.1).
private struct SettingsSearchField: NSViewRepresentable {
  @Binding var text: String
  let moveDown: () -> Void

  func makeNSView(context: Context) -> NSSearchField {
    let field = NSSearchField()
    field.placeholderString = "Search Settings"
    field.font = .preferredFont(forTextStyle: .body)
    field.isAutomaticTextCompletionEnabled = true
    // An NSSearchField's cell doesn't scroll by default, so a long query would run past the field's edge.
    field.cell?.isScrollable = true
    field.delegate = context.coordinator
    field.target = context.coordinator
    field.action = #selector(Coordinator.search(_:))
    return field
  }

  func updateNSView(_ field: NSSearchField, context: Context) {
    context.coordinator.parent = self
    if field.stringValue != text { field.stringValue = text }
  }

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  @MainActor
  final class Coordinator: NSObject, NSSearchFieldDelegate {
    var parent: SettingsSearchField

    init(_ parent: SettingsSearchField) { self.parent = parent }

    func controlTextDidChange(_ notification: Notification) {
      guard let field = notification.object as? NSSearchField else { return }
      parent.text = field.stringValue
    }

    // The clear button empties a field that doesn't hold the keyboard without a text change, and sends only this.
    @objc func search(_ field: NSSearchField) {
      parent.text = field.stringValue
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
      switch selector {
      case #selector(NSResponder.moveDown(_:)):
        parent.moveDown()
        return true
      // With nothing to clear, the field passes Esc on to the window, which plays the alert sound.
      case #selector(NSResponder.cancelOperation(_:)):
        return textView.string.isEmpty
      default:
        return false
      }
    }
  }
}

private struct SettingsSearchResults: View {
  let query: String
  let groups: [SettingsSearchGroup]
  let open: (SettingsSearchEntry) -> Void

  var body: some View {
    if groups.isEmpty {
      Text("No settings match “\(query.trimmingCharacters(in: .whitespacesAndNewlines))”.")
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    } else {
      Form {
        ForEach(groups) { group in
          Section {
            ForEach(group.entries) { entry in
              Button {
                open(entry)
              } label: {
                HStack(spacing: 6) {
                  Text(entry.label).frame(maxWidth: .infinity, alignment: .leading)
                  if let keys = entry.keys { Keycap(text: keys) }
                  Image(systemName: "chevron.forward")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .accessibilityLabel(entry.keys.map { "\(entry.label), \($0)" } ?? entry.label)
              .accessibilityHint("Opens \(group.pane.title).")
            }
          } header: {
            SettingsHeading(group.pane.title)
          }
        }
      }
      .formStyle(.grouped)
    }
  }
}

struct SettingsHeading: View {
  let title: String

  init(_ title: String) { self.title = title }

  var body: some View {
    Text(title).accessibilityAddTraits(.isHeader)
  }
}

/// Kanban's own icon, which differs for Kanban Dev.
struct AppIcon: View {
  let size: CGFloat
  var alert = false

  var body: some View {
    Image(nsImage: NSApplication.shared.applicationIconImage)
      .resizable()
      .frame(width: size, height: size)
      .overlay(alignment: .bottomTrailing) {
        if alert {
          Circle()
            .fill(Theme.needsYou)
            .frame(width: size / 3, height: size / 3)
            .padding(2)
            .background(.background, in: Circle())
            .offset(x: 2, y: 2)
        }
      }
      .accessibilityHidden(true)
  }
}

extension View {
  /// Scrolls to the row that a search result opened, once the pane shows it.
  func scrollsToSearchResult(_ target: Binding<SettingsRowID?>) -> some View {
    ScrollViewReader { proxy in
      onChange(of: target.wrappedValue, initial: true) { _, row in
        guard let row else { return }
        // The pane lays out its rows after it appears, so the scroll waits a turn of the main queue.
        DispatchQueue.main.async {
          proxy.scrollTo(row, anchor: .center)
          target.wrappedValue = nil
        }
      }
    }
  }
}
