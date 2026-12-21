import AppKit
import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// A temporary folder by the path Git and Rust give it, without the links in `/var`.
func canonicalTemporaryDirectory() throws -> URL {
  let url = try TemporaryDirectory().url
  let resolved = try #require(realpath(url.path, nil))
  defer { free(resolved) }
  return URL(fileURLWithPath: String(cString: resolved), isDirectory: true)
}

/// A Git repository with a `src` folder, which no session has run in.
func makeGitRepository(at folder: URL) throws {
  try FileManager.default.createDirectory(at: folder.appendingPathComponent("src"), withIntermediateDirectories: true)
  let git = Process()
  git.executableURL = URL(fileURLWithPath: "/usr/bin/git")
  git.arguments = ["init", "-q", folder.path]
  git.standardOutput = FileHandle.nullDevice
  git.standardError = FileHandle.nullDevice
  try git.run()
  git.waitUntilExit()
  try #require(git.terminationStatus == 0, "git init failed in \(folder.path)")
}

/// dotfiles, web, and api are in no project until a test puts them in one. The board is a real one in a temporary
/// folder.
@MainActor
func modelWithLooseRepositories(
  folders: FolderStandIn, beforeWrite: @escaping @Sendable () -> Void = {}
) async throws -> (BoardModel, URL) {
  let directory = try TemporaryDirectory().url
  try """
    {"ts_ms":1,"op":"create","task":"KAN-1","text":"Dotfiles task","repo_id":"\(Acme.dotfiles)","branch":"main"}
    {"ts_ms":1,"op":"create","task":"KAN-2","text":"Web task","repo_id":"\(Acme.web)","branch":"main"}
    {"ts_ms":1,"op":"create","task":"KAN-3","text":"API task","repo_id":"\(Acme.api)","branch":"main"}
    """.write(to: directory.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
    beforeWrite: beforeWrite, chooseFolder: folders.choose, revealInFinder: folders.reveal, defaults: MemoryDefaults())
  await model.refresh()
  return (model, directory)
}

/// A board whose `addRepository` can fail part of the way through a change.
private final class RefusingBoard: Board, @unchecked Sendable {
  nonisolated(unsafe) var refuses: (_ projectID: String, _ repoID: String) -> Bool = { _, _ in false }

  override func addRepository(projectId: String, repoId: String) throws {
    if refuses(projectId, repoId) { throw BoardError.Io(path: "/disk", message: "the disk is full") }
    try super.addRepository(projectId: projectId, repoId: repoId)
  }
}

/// The New project and Edit project sheet, without its view.
@MainActor
@Suite struct ProjectSheetTests {
  private let folders = FolderStandIn()

  private func makeModel() async throws -> (BoardModel, URL) {
    try await modelWithLooseRepositories(folders: folders)
  }

  private func index(_ model: BoardModel) throws -> ProjectIndex {
    try #require(model.projection?.index)
  }

  private func repository(_ id: String, in model: BoardModel) throws -> Repository {
    try #require(try index(model).repository(id))
  }

  private func names(in id: String, _ model: BoardModel) throws -> [String] {
    try index(model).repositories(in: id).map(\.name)
  }

  private func editing(_ id: String, _ model: BoardModel) throws -> ProjectSheetModel {
    ProjectSheetModel(.edit(try #require(try index(model).project(id)), in: try index(model)), board: model)
  }

  @Test(arguments: [true, false])
  func aNewProjectNeedsANameAndFromTheSidebarGetsTheStarAndTheBoard(fromSidebar: Bool) async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let sheet = ProjectSheetModel(ProjectSheetRequest(purpose: .create(fromSidebar: fromSidebar)), board: model)
    #expect(!sheet.canSave)
    #expect(!(await sheet.save()))
    sheet.draft.name = "  Docs "
    #expect(sheet.canSave)

    #expect(await sheet.save())
    let project = try #require(try index(model).projects.first)
    #expect(project.name == "Docs")
    #expect(project.favorite == fromSidebar)
    #expect(try index(model).repositories(in: project.id).isEmpty)
    #expect(model.scope == (fromSidebar ? .project(id: project.id) : nil))
  }

  @Test func aNewProjectTakesItsRepositoriesAndOneMovesFromAnotherProject() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tools = try await model.createProject(named: "Tools", holding: [Acme.web]).get()
    let sheet = ProjectSheetModel(ProjectSheetRequest(purpose: .create(fromSidebar: true)), board: model)
    #expect(sheet.addable.map(\.name) == ["api", "dotfiles"])

    sheet.draft.name = "Acme web"
    sheet.add(try repository(Acme.api, in: model))
    sheet.add(try repository(Acme.web, in: model))
    sheet.add(try repository(Acme.api, in: model))
    #expect(sheet.draft.repositories.map(\.name) == ["api", "web"])
    #expect(sheet.addable.map(\.name) == ["dotfiles"])
    #expect(sheet.movesFrom(try repository(Acme.api, in: model)) == nil)
    #expect(sheet.movesFrom(try repository(Acme.web, in: model))?.name == "Tools")

    #expect(await sheet.save())
    let acme = try #require(try index(model).projects.first { $0.name == "Acme web" })
    #expect(try index(model).repositories(in: acme.id).map(\.name) == ["api", "web"])
    #expect(try index(model).repositories(in: tools).isEmpty)
    #expect(acme.favorite)
    #expect(model.scope == .project(id: acme.id))
  }

  /// Save writes what the sheet changed, so a repository that someone else added meanwhile stays.
  @Test func editRenamesAddsAndRemovesOnlyWhatTheSheetChanged() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme", holding: [Acme.web, Acme.api]).get()
    let project = try #require(try index(model).project(id))
    let sheet = ProjectSheetModel(.edit(project, in: try index(model)), board: model)
    #expect(sheet.isEditing)
    #expect(sheet.draft.name == "Acme")
    #expect(sheet.draft.repositories.map(\.name) == ["api", "web"])
    #expect(sheet.movesFrom(try repository(Acme.web, in: model)) == nil, "a repository of the project stays put")

    sheet.draft.name = "Acme web"
    sheet.remove(Acme.api)
    sheet.add(try repository(Acme.dotfiles, in: model))
    try Board(dataDir: directory.path).addRepository(projectId: id, repoId: "/src/other/.git")

    #expect(await sheet.save())
    #expect(try index(model).project(id)?.name == "Acme web")
    #expect(try index(model).repositories(in: id).map(\.name) == ["dotfiles", "other", "web"])
    #expect(try index(model).repository(Acme.api)?.projectId == nil)
  }

  @Test func aSaveWithNothingChangedWritesNothing() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme", holding: [Acme.web, Acme.api]).get()
    let request = ProjectSheetRequest.edit(try #require(try index(model).project(id)), in: try index(model))
    var draft = ProjectDraft(request)
    draft.name = " Acme "
    draft.remove(Acme.web)
    draft.add(try repository(Acme.web, in: model))
    #expect(try #require(SavedProject(request)).changes(to: draft, in: try index(model)) == [])
  }

  /// After a Save that failed part of the way, the sheet compares with what that Save wrote.
  @Test func takingBackWhatAFailedSaveWroteIsSavedToo() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme", holding: [Acme.web, Acme.api]).get()
    let sheet = try editing(id, model)
    sheet.draft.name = "Beta"
    sheet.remove(Acme.api)
    sheet.add(try repository(Acme.dotfiles, in: model))
    sheet.add(Repository(id: "", name: "broken", folder: "/nowhere", projectId: nil))
    #expect(!(await sheet.save()))
    #expect(try index(model).project(id)?.name == "Beta")
    #expect(try names(in: id, model) == ["api", "dotfiles", "web"], "the removal comes after the add that failed")

    sheet.draft.name = "Acme"
    sheet.remove("")
    sheet.remove(Acme.dotfiles)
    sheet.add(try repository(Acme.api, in: model))
    #expect(await sheet.save())
    #expect(try index(model).project(id)?.name == "Acme")
    #expect(try names(in: id, model) == ["api", "web"])
  }

  /// Another window or `kan` takes both repositories out of the project while the sheet shows them.
  @Test func aRowThatLeftTheProjectMeanwhileComesBackAsItsNoteSays() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme", holding: [Acme.web, Acme.api]).get()
    let tools = try await model.createProject(named: "Tools").get()
    let sheet = try editing(id, model)
    let elsewhere = try Board(dataDir: directory.path)
    try elsewhere.addRepository(projectId: tools, repoId: Acme.web)
    try elsewhere.removeRepository(projectId: id, repoId: Acme.api)
    await model.refresh()
    #expect(sheet.movesFrom(try repository(Acme.web, in: model))?.name == "Tools")
    #expect(sheet.movesFrom(try repository(Acme.api, in: model)) == nil)

    #expect(await sheet.save())
    #expect(try names(in: id, model) == ["api", "web"])
    #expect(try names(in: tools, model).isEmpty)
  }

  @Test func aRepositoryTakenOffTheListIsOfferedAgainUntilItIsSaved() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme", holding: [Acme.web, Acme.api]).get()
    let sheet = try editing(id, model)
    #expect(sheet.takenOff.isEmpty)
    #expect(sheet.addable.map(\.name) == ["dotfiles"])

    sheet.remove(Acme.api)
    #expect(sheet.takenOff.map(\.name) == ["api"])
    #expect(sheet.addable.map(\.name) == ["dotfiles"])
    sheet.add(try #require(sheet.takenOff.first))
    #expect(sheet.takenOff.isEmpty)

    sheet.remove(Acme.api)
    #expect(await sheet.save())
    #expect(sheet.takenOff.isEmpty)
    #expect(sheet.addable.map(\.name) == ["api", "dotfiles"])
  }

  /// The empty repository ID is one that core refuses.
  @Test func aCreateThatFailsLeavesOtherProjectsAlone() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tools = try await model.createProject(named: "Tools", holding: [Acme.web]).get()
    #expect(await model.createProject(named: "New", holding: [Acme.web, Acme.api, ""]).failure != nil)
    #expect(try index(model).projects.map(\.name) == ["Tools"])
    #expect(try names(in: tools, model) == ["web"])
    #expect(try repository(Acme.api, in: model).projectId == nil)
  }

  @Test func aCreateWhoseSecondMoveFailsPutsTheFirstBack() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tools = try await model.createProject(named: "Tools", holding: [Acme.web, Acme.api]).get()
    let creation = ProjectCreation(
      named: "New", holding: [Acme.web, Acme.api, Acme.dotfiles], favorite: true, in: try index(model))
    let board = try RefusingBoard(dataDir: directory.path)
    board.refuses = { project, repository in project != tools && repository == Acme.api }

    let error = #expect(throws: BoardError.self) { try creation.write(to: board) }
    await model.refresh()
    #expect(try index(model).projects.map(\.name) == ["Tools"])
    #expect(try names(in: tools, model) == ["api", "web"])
    #expect(try repository(Acme.dotfiles, in: model).projectId == nil)
    #expect(error.map(BoardModel.projectsError) == ProjectsError("the disk is full (/disk)"))
  }

  /// Tools could not take web back here, so Create must fail before it moves web.
  @Test func aCreateTakesNothingFromAnotherProjectBeforeItsOtherWrites() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tools = try await model.createProject(named: "Tools", holding: [Acme.web]).get()
    let creation = ProjectCreation(
      named: "New", holding: [Acme.web, Acme.api], favorite: true, in: try index(model))
    let board = try RefusingBoard(dataDir: directory.path)
    board.refuses = { project, repository in project == tools || repository == Acme.api }

    #expect(throws: BoardError.self) { try creation.write(to: board) }
    await model.refresh()
    #expect(try index(model).projects.map(\.name) == ["Tools"])
    #expect(try names(in: tools, model) == ["web"])
  }

  @Test func aCreateThatCannotPutARepositoryBackSaysWhich() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tools = try await model.createProject(named: "Tools", holding: [Acme.web, Acme.api]).get()
    let creation = ProjectCreation(
      named: "New", holding: [Acme.web, Acme.api], favorite: false, in: try index(model))
    let board = try RefusingBoard(dataDir: directory.path)
    board.refuses = { project, repository in project == tools || repository == Acme.api }

    let error = #expect(throws: ProjectCreation.NotPutBack.self) { try creation.write(to: board) }
    #expect(
      error.map(BoardModel.projectsError)
        == ProjectsError("the disk is full (/disk). web could not be put back in Tools."))
  }

  /// Each change is written on its own, in order. The sheet stays open with what it shows, and saving again writes
  /// only what is left.
  @Test func aSaveThatFailsKeepsWhatWasWrittenAndSavingAgainFinishes() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    _ = try await model.createProject(named: "Docs").get()
    let id = try await model.createProject(named: "Acme", holding: [Acme.web]).get()
    let project = try #require(try index(model).project(id))
    let sheet = ProjectSheetModel(.edit(project, in: try index(model)), board: model)

    sheet.draft.name = "docs"
    sheet.add(try repository(Acme.dotfiles, in: model))
    #expect(!(await sheet.save()))
    #expect(sheet.error?.contains("already exists") == true)
    #expect(try index(model).project(id)?.name == "Acme", "the rename failed first, so nothing was written")
    #expect(try index(model).repositories(in: id).map(\.name) == ["web"])

    sheet.draft.name = "Acme web"
    sheet.add(Repository(id: "", name: "broken", folder: "/nowhere", projectId: nil))
    #expect(!(await sheet.save()))
    #expect(sheet.error != nil)
    #expect(try index(model).project(id)?.name == "Acme web")
    #expect(try index(model).repositories(in: id).map(\.name) == ["dotfiles", "web"])

    sheet.remove("")
    #expect(sheet.error == nil)
    #expect(await sheet.save())
    #expect(try index(model).repositories(in: id).map(\.name) == ["dotfiles", "web"])
  }

  @Test func chooseFolderAddsAnyFolderInGitAndSaysWhyForOneOutside() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let root = try canonicalTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: root) }
    let site = root.appendingPathComponent("site")
    try makeGitRepository(at: site)
    let notes = root.appendingPathComponent("notes")
    try FileManager.default.createDirectory(at: notes, withIntermediateDirectories: true)
    let sheet = ProjectSheetModel(ProjectSheetRequest(purpose: .create(fromSidebar: true)), board: model)
    sheet.draft.name = "Site"

    folders.chosen = nil
    await sheet.addFolder(chosenOn: nil)
    #expect(sheet.draft.repositories.isEmpty)

    folders.chosen = notes
    await sheet.addFolder(chosenOn: nil)
    #expect(sheet.error == "\(DetailProjection.abbreviatingHome(notes.path)) is not in a Git repository.")
    #expect(sheet.draft.repositories.isEmpty)

    for folder in [site.appendingPathComponent("src"), site] {
      folders.chosen = folder
      await sheet.addFolder(chosenOn: nil)
    }
    #expect(sheet.error == nil)
    let found = try #require(sheet.draft.repositories.first)
    #expect(sheet.draft.repositories.count == 1)
    #expect(found.id == site.appendingPathComponent(".git").path)
    #expect((found.name, found.folder) == ("site", site.path))

    #expect(await sheet.save())
    let project = try #require(try index(model).projects.first)
    #expect(try index(model).repositories(in: project.id).map(\.id) == [found.id])
  }
}
