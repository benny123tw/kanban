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

struct ProjectNameRequest: Identifiable {
  enum Purpose: Equatable {
    case create(holding: String?)
    case rename(String)
  }

  let id = UUID()
  let purpose: Purpose
  var name = ""
}

/// The sidebar's Projects section: All projects, the favorites, and More with everything else.
struct ProjectsSection: View {
  let model: BoardModel
  @Environment(\.editProjects) private var editProjects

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
          selected: onBoard && index?.shows(project, for: scope) == true, keyAction: KeyAction.favoriteSlots[slot]
        ) {
          model.choose(.project(id: project.id))
        }
      }
      more(index, selected: onBoard && index?.moreShows(scope) == true)
    }
  }

  private var header: some View {
    HStack(spacing: 8) {
      Text("Projects").font(.system(size: 12, weight: .medium))
      Spacer()
      Button {
        model.projectNameRequest = ProjectNameRequest(purpose: .create(holding: nil))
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
                model.projectNameRequest = ProjectNameRequest(
                  purpose: .create(holding: repository.id), name: repository.name)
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
private struct ProjectRow: View {
  let title: String
  let star: Bool
  let count: Int?
  let selected: Bool
  let keyAction: KeyAction
  let action: () -> Void
  @Environment(Keymap.self) private var keymap
  @State private var hovering = false

  var body: some View {
    Button(action: action) {
      SidebarRowLabel(title: title, count: count, selected: selected, hovering: hovering, keyAction: keyAction) {
        Text(star ? "★" : "")
          .font(.system(size: 11))
          .foregroundStyle(Theme.inkBody)
          .frame(width: 10)
          .accessibilityHidden(true)
      }
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .accessibilityLabel(star ? "\(title), favorite" : title)
    .accessibilityValue(count.map { "\($0) open \($0 == 1 ? "task" : "tasks")" } ?? "")
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help(keymap.help(title, for: keyAction))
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

struct ProjectNameSheet: View {
  let request: ProjectNameRequest
  /// Returns why the name was refused, or nil once the change is made.
  let submit: (String) async -> String?
  @Environment(\.dismiss) private var dismiss
  @State private var name: String
  @State private var error: String?
  @State private var pending = false
  @FocusState private var focused: Bool

  init(request: ProjectNameRequest, submit: @escaping (String) async -> String?) {
    self.request = request
    self.submit = submit
    _name = State(initialValue: request.name)
  }

  private var renaming: Bool {
    if case .rename = request.purpose { true } else { false }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text(renaming ? "Rename project" : "New project").font(Theme.Font.heading)
      TextField("Project name", text: $name)
        .textFieldStyle(.plain)
        .font(Theme.Font.title)
        .padding(.horizontal, 10)
        .frame(height: 32)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
        .focused($focused)
        .reportsUndo(while: focused)
        .disabled(pending)
        .onSubmit(save)
        .accessibilityLabel("Project name")
      if let error {
        Text(error).font(Theme.Font.meta).foregroundStyle(Theme.blockedText)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .keyboardShortcut(.cancelAction)
        Button(renaming ? "Rename" : "Create", action: save)
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || pending)
      }
    }
    .padding(20)
    .frame(width: 420)
    .background(Theme.card)
    .onAppear { focused = true }
  }

  private func save() {
    guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !pending else { return }
    pending = true
    Task {
      error = await submit(name)
      pending = false
      if error == nil { dismiss() }
    }
  }
}

extension BoardModel {
  /// Creates the sidebar's new project with a star, so it has a row there, and shows it on the board.
  func submitProjectName(_ name: String, for request: ProjectNameRequest) async -> String? {
    switch request.purpose {
    case .create(let repoID):
      switch await createProject(named: name, holding: repoID, favorite: true) {
      case .success(let id):
        choose(.project(id: id))
        return nil
      case .failure(let error):
        return error.message
      }
    case .rename(let id):
      return await renameProject(id, to: name)?.message
    }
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
