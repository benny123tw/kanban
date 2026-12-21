import KanbanBindings
import SwiftUI

extension EnvironmentValues {
  /// Opens Settings at its Projects pane. The app sets it, because the board window cannot open another window.
  @Entry var editProjects: (@MainActor () -> Void)?
}

extension View {
  public func editsProjects(_ action: @escaping @MainActor () -> Void) -> some View {
    environment(\.editProjects, action)
  }
}

/// The sidebar's Projects section: All projects, the favorites, and More with everything else.
struct ProjectsSection: View {
  let model: BoardModel
  @Environment(\.editProjects) private var editProjects
  @State private var deleting: Project?
  @State private var window = WindowReference()

  var body: some View {
    let index = model.projection?.index
    let scope = model.scope
    let onBoard = model.section != .needsYou
    VStack(spacing: 1) {
      header
      ProjectRow(
        title: "All projects", star: false, count: index.map { _ in model.projection?.openTaskCount ?? 0 },
        selected: onBoard && scope == nil, keyAction: .showAllProjects
      ) {
        model.choose(nil)
      }
      ForEach(Array((index?.sidebarFavorites ?? []).enumerated()), id: \.element.id) { slot, project in
        ProjectRow(
          title: project.name, star: true, count: index?.openCount(in: .project(id: project.id)),
          selected: onBoard && index?.shows(project, for: scope) == true, keyAction: KeyAction.favoriteSlots[slot],
          menu: ProjectRowMenu(project: project, model: model, window: window) { deleting = project }
        ) {
          model.choose(.project(id: project.id))
        }
      }
      more(index, selected: onBoard && index?.moreShows(scope) == true)
    }
    .background(WindowReference.Reader(reference: window))
    .confirmsDeletingProject($deleting) { project in
      Task { model.noteFailure(await model.deleteProject(project.id), changing: project.name) }
    }
  }

  private var header: some View {
    HStack(spacing: 8) {
      Text("Projects").font(.system(size: 12, weight: .medium))
      Spacer()
      Button {
        model.projectSheet = ProjectSheetRequest(purpose: .create(fromSidebar: true))
      } label: {
        Image(systemName: "plus")
          .font(.system(size: 10, weight: .bold))
          .frame(width: Theme.Metric.historyIconWidth)
      }
      .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
      .help("New Project")
      .accessibilityLabel("New Project")
    }
    .foregroundStyle(Theme.inkTertiary)
    .padding(.leading, 8)
    .padding(.trailing, 4)
    .frame(height: Theme.Metric.navRowHeight)
    .accessibilityElement(children: .contain)
    .accessibilityAddTraits(.isHeader)
  }

  private func more(_ index: ProjectIndex?, selected: Bool) -> some View {
    Menu {
      if let index, !index.projects.isEmpty {
        Section("Projects") {
          ForEach(index.projects, id: \.id) { project in
            Button {
              model.choose(.project(id: project.id))
            } label: {
              if project.favorite { Label(project.name, systemImage: "star.fill") } else { Text(project.name) }
            }
            .badge(index.openCount(in: .project(id: project.id)))
          }
        }
      }
      if let index, !index.looseRepositories.isEmpty {
        Section("Not in a project") {
          ForEach(index.looseRepositories, id: \.id) { repository in
            Button(repository.name) { model.choose(.repository(id: repository.id)) }
              .badge(index.openCount(in: .repository(id: repository.id)))
          }
          Menu("New Project From") {
            ForEach(index.looseRepositories, id: \.id) { repository in
              Button("\(repository.name)…") {
                model.projectSheet = ProjectSheetRequest(
                  purpose: .create(fromSidebar: true), name: repository.name, repositories: [repository])
              }
            }
          }
        }
      }
      Divider()
      Button("Edit Projects…") { editProjects?() }
    } label: {
      MoreRowLabel(count: index?.moreCount ?? 0, selected: selected)
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(.plain)
    .accessibilityLabel("More projects")
    .accessibilityAddTraits(selected ? .isSelected : [])
  }
}

/// The Go menu holds the keys of these rows, so the favorite keys also reach the favorites that only More lists.
struct ProjectRow: View {
  let title: String
  let star: Bool
  let count: Int?
  let selected: Bool
  let keyAction: KeyAction
  let menu: ProjectRowMenu?
  let action: () -> Void
  @Environment(Keymap.self) private var keymap
  @State private var hovering: Bool
  @FocusState private var menuFocused: Bool

  /// Tests draw a row with `hovering`, because the CI runner's windows take no pointer.
  init(
    title: String, star: Bool, count: Int?, selected: Bool, keyAction: KeyAction, menu: ProjectRowMenu? = nil,
    hovering: Bool = false, action: @escaping () -> Void
  ) {
    self.title = title
    self.star = star
    self.count = count
    self.selected = selected
    self.keyAction = keyAction
    self.menu = menu
    self.action = action
    _hovering = State(initialValue: hovering)
  }

  var body: some View {
    if let menu {
      row(showsMenu: hovering || menuFocused)
        .overlay(alignment: .trailing) { menuButton(menu, shown: hovering || menuFocused) }
        .contextMenu { menu }
        .onHover { hovering = $0 }
    } else {
      row(showsMenu: false)
        .onHover { hovering = $0 }
    }
  }

  private func row(showsMenu: Bool) -> some View {
    Button(action: action) {
      SidebarRowLabel(
        title: title, count: showsMenu ? nil : count, selected: selected, hovering: hovering,
        keyAction: showsMenu ? nil : keyAction
      ) {
        Text(star ? "★" : "")
          .font(.system(size: 11))
          .foregroundStyle(Theme.inkBody)
          .frame(width: 10)
          .accessibilityHidden(true)
      }
    }
    .buttonStyle(.plain)
    .accessibilityLabel(star ? "\(title), favorite" : title)
    .accessibilityValue(count.map { "\($0) open \($0 == 1 ? "task" : "tasks")" } ?? "")
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help(keymap.help(title, for: keyAction))
  }

  private func menuButton(_ menu: ProjectRowMenu, shown: Bool) -> some View {
    Menu {
      menu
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
    .focused($menuFocused)
    .opacity(shown ? 1 : 0)
    .padding(.trailing, 4)
    .help("\(title) actions")
    .accessibilityLabel("\(title) menu")
  }
}

struct ProjectRowMenu: View {
  let project: Project
  let model: BoardModel
  let window: WindowReference
  let delete: () -> Void

  var body: some View {
    let index = model.projection?.index ?? .empty
    let repositories = index.repositories(in: project.id)
    Button("Edit Project…") { model.projectSheet = .edit(project, in: index) }
    Menu("Add Repository") {
      AddRepositoryItems(loose: index.looseRepositories) { repository in
        change { await model.addRepository(repository.id, to: project.id) }
      } chooseFolder: {
        change { await model.addRepository(ofFolderChosenOn: window.window, to: project.id) }
      }
    }
    switch repositories.count {
    case 0:
      Button("Reveal in Finder") {}.disabled(true)
    case 1:
      Button("Reveal in Finder") { reveal(repositories[0]) }
    default:
      Menu("Reveal in Finder") {
        ForEach(repositories, id: \.id) { repository in
          Button(repository.name) { reveal(repository) }
            .badge(Text(DetailProjection.abbreviatingHome(repository.folder)))
        }
      }
    }
    Divider()
    Button("Remove from Sidebar") { change { await model.setFavorite(false, project: project.id) } }
    Divider()
    Button("Delete Project…", role: .destructive, action: delete)
  }

  private func reveal(_ repository: Repository) {
    model.revealInFinder(URL(fileURLWithPath: repository.folder, isDirectory: true))
  }

  private func change(_ write: @escaping @MainActor () async -> ProjectsError?) {
    Task { model.noteFailure(await write(), changing: project.name) }
  }
}

extension View {
  func confirmsDeletingProject(_ project: Binding<Project?>, delete: @escaping (Project) -> Void) -> some View {
    alert(
      project.wrappedValue.map { "Delete “\($0.name)”?" } ?? "",
      isPresented: Binding(get: { project.wrappedValue != nil }, set: { if !$0 { project.wrappedValue = nil } }),
      presenting: project.wrappedValue
    ) { project in
      Button("Cancel", role: .cancel) {}
      Button("Delete", role: .destructive) { delete(project) }
    } message: { _ in
      Text("Its tasks and repositories stay.")
    }
  }
}

private struct MoreRowLabel: View {
  let count: Int
  let selected: Bool
  @State private var hovering = false

  var body: some View {
    SidebarRowLabel(
      title: "More", count: count, titleColor: selected ? nil : Theme.inkTertiary, selected: selected,
      hovering: hovering
    ) {
      Image(systemName: "ellipsis")
        .font(.system(size: 9, weight: .bold))
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: 10)
        .accessibilityHidden(true)
    }
    .onHover { hovering = $0 }
  }
}

struct RepositoryMenu: View {
  let model: BoardModel
  let project: Project

  var body: some View {
    let index = model.projection?.index
    let repositories = index?.repositories(in: project.id) ?? []
    let chosen: Repository? =
      if case .repository(let id) = model.scope { repositories.first { $0.id == id } } else { nil }
    Menu {
      Toggle("All repositories", isOn: choice(nil, chosen: chosen))
      Divider()
      ForEach(repositories, id: \.id) { repository in
        Toggle(repository.name, isOn: choice(repository, chosen: chosen))
          .badge(index?.openCount(in: .repository(id: repository.id)) ?? 0)
      }
    } label: {
      HStack(spacing: 6) {
        Text(chosen?.name ?? "All repositories")
        Image(systemName: "chevron.down")
          .font(.system(size: 8, weight: .bold))
          .foregroundStyle(Theme.inkTertiary)
      }
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
    .fixedSize()
    .help("Show one repository of \(project.name)")
    .accessibilityLabel("Repository")
    .accessibilityValue(chosen?.name ?? "All repositories")
  }

  private func choice(_ repository: Repository?, chosen: Repository?) -> Binding<Bool> {
    Binding {
      repository?.id == chosen?.id
    } set: { on in
      guard on else { return }
      model.choose(repository.map { .repository(id: $0.id) } ?? .project(id: project.id))
    }
  }
}
