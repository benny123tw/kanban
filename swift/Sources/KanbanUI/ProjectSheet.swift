import AppKit
import KanbanBindings
import SwiftUI

struct ProjectSheetRequest: Identifiable {
  enum Purpose: Equatable {
    /// A project created from the sidebar gets a star and shows on the board. Settings shows the star to set instead.
    case create(fromSidebar: Bool)
    case edit(projectID: String)
  }

  let id = UUID()
  let purpose: Purpose
  var name = ""
  var repositories: [Repository] = []

  static func edit(_ project: Project, in index: ProjectIndex) -> Self {
    Self(purpose: .edit(projectID: project.id), name: project.name, repositories: index.repositories(in: project.id))
  }

  var projectID: String? {
    if case .edit(let id) = purpose { id } else { nil }
  }
}

struct ProjectDraft: Equatable {
  var name: String
  private(set) var repositories: [Repository]

  init(_ request: ProjectSheetRequest) {
    name = request.name
    repositories = request.repositories
  }

  var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

  mutating func add(_ repository: Repository) {
    guard !repositories.contains(where: { $0.id == repository.id }) else { return }
    repositories.append(repository)
  }

  mutating func remove(_ id: String) {
    repositories.removeAll { $0.id == id }
  }
}

/// What Save writes to an existing project: the sheet's changes since it opened, so a change that someone else made
/// meanwhile stays.
struct ProjectChanges: Equatable {
  /// Nil keeps the name.
  let name: String?
  let added: [String]
  let removed: [String]
}

extension ProjectChanges {
  init(from request: ProjectSheetRequest, to draft: ProjectDraft) {
    let before = request.repositories.map(\.id)
    let after = draft.repositories.map(\.id)
    name = draft.trimmedName == request.name ? nil : draft.trimmedName
    added = after.filter { !before.contains($0) }
    removed = before.filter { !after.contains($0) }
  }
}

extension ProjectIndex {
  /// The project that a repository in the sheet leaves when the project `projectID` takes it. A repository the board
  /// does not know yet carries the project it had when the sheet found it.
  func movesFrom(_ repository: Repository, into projectID: String?) -> Project? {
    let owner = self.repository(repository.id).map(\.projectId) ?? repository.projectId
    guard let owner, owner != projectID else { return nil }
    return project(owner)
  }
}

@MainActor
@Observable
final class ProjectSheetModel {
  let request: ProjectSheetRequest
  @ObservationIgnored private let board: BoardModel
  var draft: ProjectDraft
  private(set) var error: String?
  /// While Git looks for a folder's repository or Save writes.
  private(set) var pending = false

  init(_ request: ProjectSheetRequest, board: BoardModel) {
    self.request = request
    self.board = board
    draft = ProjectDraft(request)
  }

  private var index: ProjectIndex { board.projection?.index ?? .empty }

  var isEditing: Bool { request.projectID != nil }

  var canSave: Bool { !draft.trimmedName.isEmpty && !pending }

  var addable: [Repository] {
    let listed = Set(draft.repositories.map(\.id))
    return index.looseRepositories.filter { !listed.contains($0.id) }
  }

  func movesFrom(_ repository: Repository) -> Project? {
    index.movesFrom(repository, into: request.projectID)
  }

  func add(_ repository: Repository) {
    draft.add(repository)
    error = nil
  }

  func remove(_ id: String) {
    draft.remove(id)
    error = nil
  }

  func addFolder() async {
    guard let folder = await board.chooseFolder() else { return }
    pending = true
    defer { pending = false }
    switch await board.repository(forFolder: folder) {
    case .success(let repository): add(repository)
    case .failure(let failure): error = failure.message
    }
  }

  /// Whether everything was written. What was written before a failure stays written.
  func save() async -> Bool {
    guard canSave else { return false }
    pending = true
    defer { pending = false }
    error = await board.saveProject(draft, for: request)?.message
    return error == nil
  }
}

struct ProjectSheet: View {
  @State private var sheet: ProjectSheetModel
  @Environment(\.dismiss) private var dismiss
  @FocusState private var nameFocused: Bool

  static let width: CGFloat = 520

  init(_ sheet: ProjectSheetModel) {
    _sheet = State(initialValue: sheet)
  }

  init(request: ProjectSheetRequest, model: BoardModel) {
    self.init(ProjectSheetModel(request, board: model))
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(sheet.isEditing ? "Edit project" : "New project")
        .font(Theme.Font.heading)
        .padding(.bottom, 6)
      fieldLabel("Name")
      nameField
      fieldLabel("Repositories").padding(.top, 6)
      if sheet.draft.repositories.isEmpty {
        VStack(spacing: 10) {
          Text("Add the repositories this project groups.")
            .font(Theme.Font.emptyBody)
            .foregroundStyle(Theme.inkTertiary)
          addMenu
        }
        .frame(maxWidth: .infinity)
        .frame(height: 132)
        .background(listBox)
      } else {
        VStack(spacing: 0) {
          ForEach(Array(sheet.draft.repositories.enumerated()), id: \.element.id) { position, repository in
            if position > 0 { Theme.rowDivider.frame(height: 1) }
            row(repository)
          }
        }
        .background(listBox)
        addMenu
      }
      if sheet.request.purpose == .create(fromSidebar: true), sheet.draft.repositories.isEmpty {
        Text("You can add repositories later from the project's menu in the sidebar.")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
      }
      if let error = sheet.error {
        Text(error)
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.blockedText)
          .fixedSize(horizontal: false, vertical: true)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .keyboardShortcut(.cancelAction)
        Button(sheet.isEditing ? "Save" : "Create", action: save)
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(!sheet.canSave)
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: Self.width)
    .background(Theme.card)
    .onAppear { nameFocused = true }
  }

  private func fieldLabel(_ text: String) -> some View {
    Text(text)
      .font(.system(size: 12, weight: .medium))
      .foregroundStyle(Theme.inkSecondary)
      .accessibilityHidden(true)
  }

  private var nameField: some View {
    @Bindable var sheet = sheet
    return TextField("Project name", text: $sheet.draft.name)
      .textFieldStyle(.plain)
      .font(Theme.Font.title)
      .padding(.horizontal, 10)
      .frame(height: 32)
      .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
      .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
      .focused($nameFocused)
      .reportsUndo(while: nameFocused)
      .disabled(sheet.pending)
      .onSubmit(save)
      .accessibilityLabel("Project name")
  }

  private var listBox: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    return shape.fill(Theme.field).overlay(shape.strokeBorder(Theme.cardBorder))
  }

  private func row(_ repository: Repository) -> some View {
    HStack(spacing: 10) {
      HStack(spacing: 10) {
        Image(systemName: "folder")
          .font(.system(size: 12))
          .foregroundStyle(Theme.inkSecondary)
        Text(repository.name)
          .font(Theme.Font.title)
          .foregroundStyle(Theme.ink)
          .lineLimit(1)
          .layoutPriority(1)
        Text(DetailProjection.abbreviatingHome(repository.folder))
          .font(Theme.Font.mono)
          .foregroundStyle(Theme.inkTertiary)
          .lineLimit(1)
          .truncationMode(.middle)
          .help(repository.folder)
        Spacer(minLength: 8)
        if let from = sheet.movesFrom(repository) {
          Text("Moves from \(from.name)")
            .font(Theme.Font.small)
            .foregroundStyle(Theme.needsYou)
            .lineLimit(1)
            .layoutPriority(1)
        }
      }
      .accessibilityElement(children: .combine)
      Button {
        sheet.remove(repository.id)
      } label: {
        Image(systemName: "xmark")
          .font(.system(size: 9, weight: .bold))
          .foregroundStyle(Theme.inkTertiary)
          .frame(width: Theme.Metric.historyIconWidth)
      }
      .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 22))
      .disabled(sheet.pending)
      .help("Remove \(repository.name)")
      .accessibilityLabel("Remove \(repository.name)")
    }
    .padding(.leading, 12)
    .padding(.trailing, 8)
    .frame(height: 42)
  }

  private var addMenu: some View {
    Menu {
      AddRepositoryItems(repositories: sheet.addable, add: sheet.add) {
        Task { await sheet.addFolder() }
      }
    } label: {
      HStack(spacing: 6) {
        Text("Add Repository")
        Image(systemName: "chevron.down")
          .font(.system(size: 8, weight: .bold))
          .foregroundStyle(Theme.inkTertiary)
      }
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(KanbanButtonStyle(kind: .secondary))
    .fixedSize()
    .disabled(sheet.pending)
  }

  private func save() {
    Task { if await sheet.save() { dismiss() } }
  }
}

struct AddRepositoryItems: View {
  let repositories: [Repository]
  let add: (Repository) -> Void
  let chooseFolder: () -> Void

  var body: some View {
    if !repositories.isEmpty {
      Section("Not in a project") {
        ForEach(repositories, id: \.id) { repository in
          Button(repository.name) { add(repository) }
            .badge(Text(DetailProjection.abbreviatingHome(repository.folder)))
        }
      }
    }
    Button("Choose Folder…", action: chooseFolder)
  }
}

/// A folder that Choose Folder… offers, in any Git repository.
@MainActor
enum FolderPanel {
  static func choose() async -> URL? {
    let panel = NSOpenPanel()
    panel.canChooseFiles = false
    panel.canChooseDirectories = true
    panel.allowsMultipleSelection = false
    panel.prompt = "Add"
    panel.message = "Choose a folder in a Git repository."
    let response =
      if let window = NSApp.keyWindow { await panel.beginSheetModal(for: window) } else { await panel.begin() }
    return response == .OK ? panel.url : nil
  }
}

extension BoardModel {
  /// Creates a project with the sheet's repositories, or writes what the Edit sheet changed. A project created from
  /// the sidebar shows on the board.
  func saveProject(_ draft: ProjectDraft, for request: ProjectSheetRequest) async -> ProjectsError? {
    switch request.purpose {
    case .create(let fromSidebar):
      switch await createProject(
        named: draft.name, holding: draft.repositories.map(\.id), favorite: fromSidebar)
      {
      case .success(let id):
        if fromSidebar { choose(.project(id: id)) }
        return nil
      case .failure(let error):
        return error
      }
    case .edit(let id):
      return await changeProject(id, ProjectChanges(from: request, to: draft))
    }
  }

  /// Adds the repository of a folder from Choose Folder…, moving it out of any other project.
  func addRepository(inFolder folder: URL, to projectID: String) async -> ProjectsError? {
    switch await repository(forFolder: folder) {
    case .success(let repository): await addRepository(repository.id, to: projectID)
    case .failure(let error): error
    }
  }
}
