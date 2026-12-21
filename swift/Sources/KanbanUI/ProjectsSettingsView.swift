import KanbanBindings
import SwiftUI

/// Settings › Projects: each project with its repositories, then the repositories in no project.
struct ProjectsSettingsView: View {
  let board: BoardModel
  @State private var sheet: ProjectSheetRequest?
  @State private var deleting: Project?
  @State private var error: String?

  var body: some View {
    let index = board.projection?.index ?? .empty
    Form {
      if let error {
        Section {
          Text(error).foregroundStyle(Theme.blockedText)
        }
      }
      ForEach(index.projects, id: \.id) { project in
        Section {
          header(project, repositories: index.repositories(in: project.id).count)
          ForEach(index.repositories(in: project.id), id: \.id) { repository in
            RepositoryRow(repository: repository) {
              Button("Remove") { run { await board.removeRepository(repository.id, from: project.id) } }
                .buttonStyle(.link)
            }
          }
          if !index.looseRepositories.isEmpty {
            LinkMenu("Add Repository…") {
              ForEach(index.looseRepositories, id: \.id) { repository in
                Button(repository.name) { run { await board.addRepository(repository.id, to: project.id) } }
              }
            }
          }
        }
        .id(SettingsRowID.project(project.id))
      }
      Section {
        if !index.looseRepositories.isEmpty {
          Text("Not in a project").fontWeight(.medium).foregroundStyle(.secondary)
            .accessibilityAddTraits(.isHeader)
            .id(SettingsRowID.looseRepositories)
          ForEach(index.looseRepositories, id: \.id) { repository in
            RepositoryRow(repository: repository) {
              LinkMenu("Add to Project…") {
                ForEach(index.projects, id: \.id) { project in
                  Button(project.name) { run { await board.addRepository(repository.id, to: project.id) } }
                }
              }
              .disabled(index.projects.isEmpty)
            }
          }
        }
      } footer: {
        Text(
          "Repositories appear here once a session has run in them. Edit Project… also adds one from any folder in Git. A repository belongs to one project at most. The star puts a project in the sidebar; ··· edits or deletes it. Deleting a project keeps its tasks and repositories."
        )
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .formStyle(.grouped)
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Button("New Project") { sheet = ProjectSheetRequest(purpose: .create(fromSidebar: false)) }
          .id(SettingsRowID.newProject)
      }
    }
    .sheet(item: $sheet) { request in
      ProjectSheet(request: request, model: board)
    }
    .confirmsDeletingProject($deleting) { project in run { await board.deleteProject(project.id) } }
  }

  private func header(_ project: Project, repositories: Int) -> some View {
    HStack(spacing: 10) {
      Button {
        run { await board.setFavorite(!project.favorite, project: project.id) }
      } label: {
        Image(systemName: project.favorite ? "star.fill" : "star")
          .foregroundStyle(project.favorite ? AnyShapeStyle(Color.yellow) : AnyShapeStyle(.tertiary))
      }
      .buttonStyle(.plain)
      .help(project.favorite ? "Remove from the sidebar" : "Show in the sidebar")
      .accessibilityLabel(project.favorite ? "Remove \(project.name) from Favorites" : "Add \(project.name) to Favorites")
      Text(project.name).fontWeight(.semibold)
      Spacer()
      Text("\(repositories) \(repositories == 1 ? "repository" : "repositories")")
        .font(.callout)
        .foregroundStyle(.secondary)
      Menu {
        Button("Edit Project…") { sheet = .edit(project, in: board.projection?.index ?? .empty) }
        Button("Delete…") { deleting = project }
      } label: {
        Image(systemName: "ellipsis")
      }
      .menuStyle(.button)
      .buttonStyle(.borderless)
      .menuIndicator(.hidden)
      .fixedSize()
      .accessibilityLabel("\(project.name) actions")
    }
  }

  private func run(_ change: @escaping @MainActor () async -> ProjectsError?) {
    Task { error = await change()?.message }
  }
}

private struct RepositoryRow<Action: View>: View {
  let repository: Repository
  @ViewBuilder let action: Action

  var body: some View {
    HStack(spacing: 10) {
      Text(repository.name)
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
      Text(DetailProjection.abbreviatingHome(repository.folder))
        .font(.system(.callout, design: .monospaced))
        .foregroundStyle(.secondary)
        .lineLimit(1)
        .truncationMode(.middle)
        .help(repository.folder)
      action
    }
    .id(SettingsRowID.repository(repository.id))
  }
}

private struct LinkMenu<Content: View>: View {
  let title: String
  @ViewBuilder let content: Content

  init(_ title: String, @ViewBuilder content: () -> Content) {
    self.title = title
    self.content = content()
  }

  var body: some View {
    Menu {
      content
    } label: {
      Text(title).foregroundStyle(.link)
    }
    .menuStyle(.borderlessButton)
    .menuIndicator(.hidden)
    .fixedSize()
  }
}
