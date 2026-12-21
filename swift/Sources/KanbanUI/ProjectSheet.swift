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

/// One write to an existing project. It does nothing when the project already has it.
enum ProjectChange: Equatable, Sendable {
  case rename(String)
  case add(String)
  case remove(String)
}

/// The project that the sheet edits, as it opened and then with each change that Save wrote. Save compares with this and
/// not with the board, so a name or a repository that only someone else changed meanwhile stays.
struct SavedProject: Equatable {
  let id: String
  private(set) var name: String
  private(set) var repositoryIDs: [String]

  init?(_ request: ProjectSheetRequest) {
    guard let id = request.projectID else { return nil }
    self.id = id
    name = request.name
    repositoryIDs = request.repositories.map(\.id)
  }

  /// A row that someone else took out of the project meanwhile is an add, because the sheet still shows it.
  func changes(to draft: ProjectDraft, in index: ProjectIndex) -> [ProjectChange] {
    let listed = draft.repositories.map(\.id)
    let added = draft.repositories.filter { !repositoryIDs.contains($0.id) || index.owner(of: $0) != id }
    return (draft.trimmedName == name ? [] : [.rename(draft.trimmedName)])
      + added.map { .add($0.id) }
      + repositoryIDs.filter { !listed.contains($0) }.map { .remove($0) }
  }

  mutating func apply(_ change: ProjectChange) {
    switch change {
    case .rename(let name): self.name = name
    case .add(let id): if !repositoryIDs.contains(id) { repositoryIDs.append(id) }
    case .remove(let id): repositoryIDs.removeAll { $0 == id }
    }
  }
}

extension ProjectIndex {
  /// A repository the board does not know yet carries the project it had when the sheet found it.
  func owner(of repository: Repository) -> String? {
    self.repository(repository.id).map(\.projectId) ?? repository.projectId
  }

  /// The project that a repository in the sheet leaves when the project `projectID` takes it.
  func movesFrom(_ repository: Repository, into projectID: String?) -> Project? {
    guard let owner = owner(of: repository), owner != projectID else { return nil }
    return project(owner)
  }
}

@MainActor
@Observable
final class ProjectSheetModel {
  private enum Work { case findingRepository, saving }

  let request: ProjectSheetRequest
  @ObservationIgnored private let board: BoardModel
  var draft: ProjectDraft
  /// Nil for a new project.
  private var saved: SavedProject?
  private(set) var error: String?
  private var work: Work?

  init(_ request: ProjectSheetRequest, board: BoardModel) {
    self.request = request
    self.board = board
    draft = ProjectDraft(request)
    saved = SavedProject(request)
  }

  private var index: ProjectIndex { board.projection?.index ?? .empty }

  var isEditing: Bool { saved != nil }

  var pending: Bool { work != nil }

  /// The write finishes even without the sheet, so the sheet stays until it knows how the write went.
  var saving: Bool { work == .saving }

  var canSave: Bool { !draft.trimmedName.isEmpty && !pending }

  var addable: [Repository] { unlisted(index.looseRepositories) }

  /// The project's own repositories that × took off the list, until Save takes them out of the project.
  var takenOff: [Repository] {
    guard let saved else { return [] }
    return unlisted(index.repositories(in: saved.id).filter { saved.repositoryIDs.contains($0.id) })
  }

  private func unlisted(_ repositories: [Repository]) -> [Repository] {
    let listed = Set(draft.repositories.map(\.id))
    return repositories.filter { !listed.contains($0.id) }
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

  func addFolder(chosenOn window: NSWindow?) async {
    guard let folder = await board.chooseFolder(window) else { return }
    work = .findingRepository
    defer { work = nil }
    switch await board.repository(forFolder: folder) {
    case .success(let repository): add(repository)
    case .failure(let failure): error = failure.message
    }
  }

  /// Whether everything was written. What was written before a failure stays written.
  func save() async -> Bool {
    guard canSave else { return false }
    work = .saving
    defer { work = nil }
    if let changes = saved?.changes(to: draft, in: index), let id = saved?.id {
      let (written, failure) = await board.changeProject(id, changes)
      for change in written { saved?.apply(change) }
      error = failure?.message
    } else {
      error = await create()?.message
    }
    return error == nil
  }

  private func create() async -> ProjectsError? {
    let fromSidebar = request.purpose == .create(fromSidebar: true)
    let repositories = draft.repositories.map(\.id)
    switch await board.createProject(named: draft.name, holding: repositories, favorite: fromSidebar) {
    case .success(let id):
      if fromSidebar { board.choose(.project(id: id)) }
      return nil
    case .failure(let failure):
      return failure
    }
  }
}

struct ProjectSheet: View {
  @State private var sheet: ProjectSheetModel
  @State private var window = WindowReference()
  @Environment(\.dismiss) private var dismiss
  @FocusState private var nameFocused: Bool

  static let width: CGFloat = 520
  private static let rowHeight: CGFloat = 42
  /// Leaves room for an error of several lines in the smallest window. The half row shows that the list goes on.
  private static let listMaxHeight = 5.5 * rowHeight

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
        list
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
          .disabled(sheet.saving)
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
    .background(WindowReference.Reader(reference: window))
    .interactiveDismissDisabled(sheet.saving)
    .onAppear { nameFocused = true }
    // The field gives the keyboard up while Save disables it, and the menu can take it for Choose Folder….
    .onChange(of: sheet.pending) { if !sheet.pending { nameFocused = true } }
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
      .disabled(sheet.saving)
      .onSubmit(save)
      .accessibilityLabel("Project name")
  }

  private var listBox: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    return shape.fill(Theme.field).overlay(shape.strokeBorder(Theme.cardBorder))
  }

  private var list: some View {
    let repositories = sheet.draft.repositories
    return ScrollViewReader { proxy in
      ScrollView {
        VStack(spacing: 0) {
          ForEach(repositories, id: \.id) { repository in
            row(repository)
              .overlay(alignment: .top) {
                if repository.id != repositories.first?.id { Theme.rowDivider.frame(height: 1) }
              }
          }
        }
      }
      .scrollBounceBehavior(.basedOnSize)
      .onChange(of: repositories.last?.id) { _, last in
        if let last { proxy.scrollTo(last) }
      }
    }
    .frame(height: min(CGFloat(repositories.count) * Self.rowHeight, Self.listMaxHeight))
    .clipShape(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius))
    .background(listBox)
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
    .frame(height: Self.rowHeight)
  }

  private var addMenu: some View {
    Menu {
      AddRepositoryItems(takenOff: sheet.takenOff, loose: sheet.addable, add: sheet.add) {
        Task { await sheet.addFolder(chosenOn: window.window) }
      }
    } label: {
      HStack(spacing: 6) {
        Text("Add Repository")
        Image(systemName: "chevron.down")
          .font(.system(size: 8, weight: .bold))
          .foregroundStyle(Theme.inkTertiary)
          .accessibilityHidden(true)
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
  var takenOff: [Repository] = []
  let loose: [Repository]
  let add: (Repository) -> Void
  let chooseFolder: () -> Void

  var body: some View {
    section("In this project", takenOff)
    section("Not in a project", loose)
    Button("Choose Folder…", action: chooseFolder)
  }

  @ViewBuilder private func section(_ title: String, _ repositories: [Repository]) -> some View {
    if !repositories.isEmpty {
      Section(title) {
        ForEach(repositories, id: \.id) { repository in
          Button(repository.name) { add(repository) }
            .badge(Text(DetailProjection.abbreviatingHome(repository.folder)))
        }
      }
    }
  }
}

/// A folder that Choose Folder… offers, in any Git repository.
@MainActor
enum FolderPanel {
  /// On `window`, or in a window of its own without one.
  static func choose(on window: NSWindow?) async -> URL? {
    let panel = NSOpenPanel()
    panel.canChooseFiles = false
    panel.canChooseDirectories = true
    panel.allowsMultipleSelection = false
    panel.prompt = "Add"
    panel.message = "Choose a folder in a Git repository."
    let response = if let window { await panel.beginSheetModal(for: window) } else { await panel.begin() }
    return response == .OK ? panel.url : nil
  }
}

/// The writes that create a project. Core makes each on its own.
struct ProjectCreation: Sendable {
  struct Move: Sendable {
    let repositoryID: String
    let repositoryName: String
    let from: Project
  }

  /// A write failed, and so did putting `moves` back.
  struct NotPutBack: Error {
    let cause: any Error
    let moves: [Move]
  }

  let name: String
  let favorite: Bool
  let loose: [String]
  let moves: [Move]

  init(named name: String, holding repoIDs: [String], favorite: Bool, in index: ProjectIndex) {
    self.name = name
    self.favorite = favorite
    let found = repoIDs.map { id -> (id: String, move: Move?) in
      guard let repository = index.repository(id), let from = repository.projectId.flatMap(index.project) else {
        return (id, nil)
      }
      return (id, Move(repositoryID: id, repositoryName: repository.name, from: from))
    }
    loose = found.filter { $0.move == nil }.map(\.id)
    moves = found.compactMap(\.move)
  }

  /// A write that fails takes the project out again, so its name stays free for the next try. The moves are last, so
  /// that only a failed move has anything to put back in another project.
  func write(to board: Board) throws -> String {
    let id = try board.createProject(name: name)
    var moved: [Move] = []
    do {
      if favorite { try board.setProjectFavorite(id: id, favorite: true) }
      for repoID in loose { try board.addRepository(projectId: id, repoId: repoID) }
      for move in moves {
        try board.addRepository(projectId: id, repoId: move.repositoryID)
        moved.append(move)
      }
    } catch {
      let left = moved.filter { move in
        (try? board.addRepository(projectId: move.from.id, repoId: move.repositoryID)) == nil
      }
      try? board.deleteProject(id: id)
      throw left.isEmpty ? error : NotPutBack(cause: error, moves: left)
    }
    return id
  }
}

extension BoardModel {
  /// Adds the repository of the folder that a panel on `window` asks for, moving it out of any other project.
  func addRepository(ofFolderChosenOn window: NSWindow?, to projectID: String) async -> ProjectsError? {
    choosingFolder = true
    let folder = await chooseFolder(window)
    choosingFolder = false
    guard let folder else { return nil }
    switch await repository(forFolder: folder) {
    case .success(let repository): return await addRepository(repository.id, to: projectID)
    case .failure(let error): return error
    }
  }
}
