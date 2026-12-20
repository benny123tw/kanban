import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// Two projects and a repository in none. Acme web has web and api, Internal tools has tools, and dotfiles is loose.
/// The members of each scope are those kanban-core gives (DESIGN §5.7): KAN-6 was created in Acme web and has no
/// repository yet, so it shows under the project and both its repositories, and KAN-7 has neither, so it shows
/// everywhere.
enum Acme {
  static let web = "/src/acme/web/.git"
  static let api = "/src/acme/api/.git"
  static let tools = "/src/tools/.git"
  static let dotfiles = "/src/dotfiles/.git"
  static let acme = BoardScope.project(id: "acme")
  static let internalTools = BoardScope.project(id: "tools")

  static let projects = [
    Project(id: "acme", name: "Acme web", favorite: true),
    Project(id: "tools", name: "Internal tools", favorite: false),
  ]

  static let repositories = [
    Repository(id: api, name: "api", folder: "/src/acme/api", projectId: "acme"),
    Repository(id: dotfiles, name: "dotfiles", folder: "/src/dotfiles", projectId: nil),
    Repository(id: tools, name: "tools", folder: "/src/tools", projectId: "tools"),
    Repository(id: web, name: "web", folder: "/src/acme/web", projectId: "acme"),
  ]

  static func session(
    _ id: String, in repo: String?, state: SessionState = .idle, branch: String? = nil, ended: Bool = false
  ) -> SessionView {
    var session = KanbanUITests.session(id, state: state, last: 999_000_000, branch: branch, ended: ended)
    session.repoId = repo
    return session
  }

  static func task(_ id: String, _ rollup: TaskRollup, in projects: [String], sessions: [SessionView] = []) -> TaskView {
    var task = KanbanUITests.task(
      id, rollup, updated: 999_000_000, sessions: sessions, done: rollup == .done ? 999_000_000 : nil)
    task.projectIds = projects
    return task
  }

  static var tasks: [TaskView] {
    [
      task(
        "KAN-1", .needsYou, in: ["acme"],
        sessions: [session("n1", in: api, state: .needsInput, branch: "fix/rate-limit")]),
      task("KAN-2", .working, in: ["acme"], sessions: [session("w2", in: web, state: .working, branch: "login")]),
      task("KAN-3", .idle, in: ["tools"], sessions: [session("i3", in: tools)]),
      task("KAN-4", .done, in: ["acme"], sessions: [session("d4", in: web)]),
      task("KAN-5", .done, in: ["tools"], sessions: [session("d5", in: tools)]),
      task("KAN-6", .open, in: ["acme"]),
      task("KAN-7", .open, in: []),
      task("KAN-8", .needsYou, in: [], sessions: [session("n8", in: dotfiles, state: .needsInput)]),
      task("KAN-9", .blocked, in: ["tools"], sessions: [session("b9", in: tools)]),
    ]
  }

  static var archived: [TaskView] {
    var task = task("KAN-10", .done, in: ["acme"], sessions: [session("a10", in: web)])
    task.archivedMs = 1
    return [task]
  }

  static let unassigned = [
    session("u-web", in: web, ended: true), session("u-dot", in: dotfiles, ended: true),
    session("u-none", in: nil, ended: true),
  ]
  static let dismissed = [session("d-web", in: web), session("d-tools", in: tools)]

  static let catchUp = [
    catchUpEntry(.task(id: "KAN-2"), .working), catchUpEntry(.task(id: "KAN-3"), .other),
    catchUpEntry(.session(key: "codex:u-web"), .other), catchUpEntry(.session(key: "codex:u-dot"), .other),
  ]

  static let members: [BoardScope: (tasks: [String], sessions: [String])] = [
    acme: (["KAN-1", "KAN-2", "KAN-4", "KAN-6", "KAN-7", "KAN-10"], ["codex:u-web", "codex:d-web"]),
    internalTools: (["KAN-3", "KAN-5", "KAN-7", "KAN-9"], ["codex:d-tools"]),
    .repository(id: web): (["KAN-2", "KAN-4", "KAN-6", "KAN-7", "KAN-10"], ["codex:u-web", "codex:d-web"]),
    .repository(id: api): (["KAN-1", "KAN-6", "KAN-7"], []),
    .repository(id: tools): (["KAN-3", "KAN-5", "KAN-7", "KAN-9"], ["codex:d-tools"]),
    .repository(id: dotfiles): (["KAN-7", "KAN-8"], ["codex:u-dot"]),
  ]

  /// `projects: false` is a snapshot taken while projects.json could not be read.
  static func snapshot(projects: Bool = true, without removed: String? = nil) -> BoardSnapshot {
    var board = KanbanUITests.snapshot(
      tasks: tasks, archived: archived, unassigned: unassigned, dismissed: dismissed, catchUp: catchUp)
    guard projects else {
      board.repositories = repositories.map { Repository(id: $0.id, name: $0.name, folder: $0.folder, projectId: nil) }
      board.scopes = repositories.map { ScopeMembers(scope: .repository(id: $0.id), taskIds: [], sessionKeys: []) }
      return board
    }
    board.projects = self.projects.filter { $0.id != removed }
    board.repositories = repositories.map { repository in
      repository.projectId == removed
        ? Repository(id: repository.id, name: repository.name, folder: repository.folder, projectId: nil)
        : repository
    }
    board.scopes = members.compactMap { scope, members in
      if case .project(let id) = scope, id == removed { return nil }
      return ScopeMembers(scope: scope, taskIds: members.tasks, sessionKeys: members.sessions)
    }
    return board
  }

  @MainActor
  static func model(
    defaults: UserDefaults = MemoryDefaults(), directory: URL? = nil,
    board: PaletteWindowTests.Snapshots = PaletteWindowTests.Snapshots(snapshot())
  ) async throws -> (BoardModel, URL) {
    let directory = try directory ?? TemporaryDirectory().url
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in board.snapshot },
      readDetail: taskReads { _, taskID in
        guard let task = (tasks + archived).first(where: { $0.id == taskID }) else {
          throw BoardError.NotFound(message: "task \(taskID)")
        }
        return TaskDetail(
          nowMs: 1, task: task,
          resume: ResumeContext(
            intent: nil, latestNote: nil, nextStep: nil, branch: nil, worktree: nil, sessions: []),
          timeline: [], handoff: "Continue \(task.id)")
      }, defaults: defaults)
    await model.refresh()
    return (model, directory)
  }
}

@MainActor
@Suite struct ProjectScopeTests {
  @Test func aProjectNarrowsTheBoardTheStatusListsAndTheSidebarsLists() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    #expect(model.scoped?.taskCount == 9)

    model.choose(Acme.acme)
    let scoped = try #require(model.scoped)
    #expect(scoped.attention.map(\.id) == ["KAN-1"])
    #expect(scoped.cards(in: .working).map(\.id) == ["KAN-2"])
    #expect(Set(scoped.cards(in: .waiting).map(\.id)) == ["KAN-6", "KAN-7"])
    #expect(scoped.doneTasks.map(\.id) == ["KAN-4"])
    #expect(scoped.doneCount == 1)
    #expect(scoped.archivedCount == 1)
    #expect(scoped.openTaskCount == 4)
    #expect(scoped.unassigned.map(\.id) == ["codex:u-web"])
    #expect(scoped.dismissed.map(\.id) == ["codex:d-web"])
    #expect(scoped.catchUpRows.count == 2)
    #expect(Set(scoped.catchUpMarks.map(\.source)) == [.task(id: "KAN-2"), .session(key: "codex:u-web")])

    model.section = .catchUp
    let markAll = model.paletteEntries.first { $0.id == "command:markAllSeen" }
    #expect(markAll?.action == .markAllSeen(scoped.catchUpMarks))
    model.section = .done
    #expect(model.archiveDoneConfirmation?.count == 1)
    #expect(model.archiveDoneConfirmation?.taskIDs == ["KAN-4"])
    #expect(model.action(for: .unassigned).sessions == ["codex:u-web"])
    #expect(model.action(for: .unassigned, on: .popover).sessions == ["codex:u-web", "codex:u-dot", "codex:u-none"])

    model.choose(nil)
    #expect(model.scoped?.taskCount == 9)
    #expect(model.archiveDoneConfirmation?.taskIDs == nil)
  }

  @Test func aRepositoryInNoProjectShowsItsOwnTasksAndSessions() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    model.choose(.repository(id: Acme.dotfiles))
    let scoped = try #require(model.scoped)
    #expect(scoped.attention.map(\.id) == ["KAN-8"])
    #expect(scoped.unassigned.map(\.id) == ["codex:u-dot"])
    #expect(scoped.dismissed.isEmpty)
    #expect(model.newTaskProject == nil)
  }

  @Test func needsYouTheMenuBarAndThePopoverShowEveryProject() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    model.choose(Acme.internalTools)
    #expect(model.projection?.counts.attention == 3)
    #expect(Set(model.projection(for: ListPage.needsYou)?.attention.map(\.id) ?? []) == ["KAN-1", "KAN-8", "KAN-9"])
    #expect(model.projection(for: FilingSurface.popover)?.unassigned.count == 3)
    #expect(model.scoped?.attention.map(\.id) == ["KAN-9"])

    model.section = .needsYou
    #expect(model.scope == Acme.internalTools)
    await model.open("KAN-1")
    #expect(model.openTaskID == "KAN-1")
    #expect(model.scope == Acme.internalTools)
    model.closeDetail()
    #expect(model.page == .needsYou)
  }

  @Test func needsYouRowsNameTheProjectOrElseTheRepository() async throws {
    var unplaced = task("KAN-11", .needsYou, updated: 1)
    unplaced.projectIds = []
    var board = Acme.snapshot()
    board.tasks.append(unplaced)
    let projection = BoardProjection(snapshot: board)
    let tags = Dictionary(uniqueKeysWithValues: projection.attention.map { ($0.id, $0.tag) })
    #expect(tags["KAN-1"] == "Acme web")
    #expect(tags["KAN-8"] == "dotfiles")
    #expect(tags["KAN-9"] == "Internal tools")
    #expect(tags["KAN-11"] == .some(nil))
    let label = try #require(projection.attention.first { $0.id == "KAN-1" })
      .accessibilityLabel(now: 1, times: SnoozeTimes(), tagged: true)
    #expect(label.contains("Acme web"))
  }

  @Test func choosingAProjectFromNeedsYouShowsTheBoard() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    model.section = .needsYou
    model.choose(Acme.acme)
    #expect(model.page == .board)
    model.section = .working
    model.choose(Acme.internalTools)
    #expect(model.page == .working)
  }

  @Test func aProjectWithSeveralRepositoriesOffersOneOfThem() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    let index = try #require(model.projection?.index)
    #expect(index.repositoryChoice(for: Acme.acme)?.id == "acme")
    #expect(index.repositoryChoice(for: .repository(id: Acme.api))?.id == "acme")
    #expect(index.repositoryChoice(for: Acme.internalTools) == nil)
    #expect(index.repositoryChoice(for: .repository(id: Acme.dotfiles)) == nil)
    #expect(index.repositoryChoice(for: nil) == nil)
    #expect(index.openCount(in: .repository(id: Acme.web)) == 3)
    #expect(index.openCount(in: .repository(id: Acme.api)) == 3)

    model.choose(.repository(id: Acme.api))
    #expect(model.scoped?.attention.map(\.id) == ["KAN-1"])
    #expect(model.scoped?.cards(in: .working).isEmpty == true)
    #expect(index.title(of: model.scope) == "Acme web")
    #expect(index.subtitle(of: model.scope, openTasks: model.scoped?.openTaskCount ?? 0) == "2 repositories · 3 open tasks")
    #expect(model.newTaskProject?.id == "acme")
    #expect(index.title(of: .repository(id: Acme.dotfiles)) == "dotfiles")
    #expect(index.subtitle(of: .repository(id: Acme.dotfiles), openTasks: 2) == "Repository, not in a project · 2 open tasks")
    #expect(index.title(of: nil) == "All projects")
    #expect(index.subtitle(of: nil, openTasks: 1) == "1 open task")
  }

  @Test func cardsNameTheirRepositoryWhereTheBoardHoldsSeveral() async throws {
    let index = ProjectIndex(Acme.snapshot())
    #expect(index.cardRepositories(for: nil)[Acme.web] == "web")
    #expect(index.cardRepositories(for: Acme.acme)[Acme.api] == "api")
    #expect(index.cardRepositories(for: Acme.internalTools).isEmpty)
    #expect(index.cardRepositories(for: .repository(id: Acme.web)).isEmpty)
  }

  @Test func theChoiceStaysWhileProjectsCannotBeReadAndGoesWithTheProject() async throws {
    let defaults = MemoryDefaults()
    let board = PaletteWindowTests.Snapshots(Acme.snapshot())
    let (model, directory) = try await Acme.model(defaults: defaults, board: board)
    defer { try? FileManager.default.removeItem(at: directory) }
    model.choose(Acme.acme)

    let (relaunched, _) = try await Acme.model(defaults: defaults, directory: directory, board: board)
    #expect(relaunched.chosenScope == Acme.acme)
    #expect(relaunched.scope == Acme.acme)
    let other = try TemporaryDirectory()
    defer { other.remove() }
    let (elsewhere, _) = try await Acme.model(defaults: defaults, directory: other.url, board: board)
    #expect(elsewhere.scope == nil)

    board.snapshot = Acme.snapshot(projects: false)
    await model.refresh()
    #expect(model.scope == nil)
    #expect(model.scoped?.taskCount == 9)
    #expect(model.chosenScope == Acme.acme)
    board.snapshot = Acme.snapshot()
    await model.refresh()
    #expect(model.scope == Acme.acme)

    board.snapshot = Acme.snapshot(without: "acme")
    await model.refresh()
    #expect(model.scope == nil)
    #expect(model.chosenScope == nil)
    let (afterwards, _) = try await Acme.model(defaults: defaults, directory: directory, board: board)
    #expect(afterwards.chosenScope == nil)
  }

  @Test func theRememberedScopeIgnoresAnythingItCannotRead() {
    #expect(BoardScope(stored: "project:acme") == Acme.acme)
    #expect(BoardScope(stored: "repository:/src/a:b/.git") == .repository(id: "/src/a:b/.git"))
    #expect(BoardScope(stored: "project:") == nil)
    #expect(BoardScope(stored: "folder:x") == nil)
    #expect(BoardScope(stored: "") == nil)
  }

  @Test func thePaletteFindsProjectsRepositoriesAndBranches() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    let results = PaletteResults(query: "api", entries: model.paletteEntries)
    #expect(results.sections.map(\.kind) == [.scopes, .branches])
    let scopes = try #require(results.sections.first).entries
    #expect(scopes.map(\.title) == ["api", "Acme web"])
    #expect(scopes.map { $0.detail(for: "api") } == ["Repository in Acme web", "Project · has api"])
    let branch = try #require(results.sections.last?.entries.first)
    #expect(branch.title == "fix/rate-limit")
    #expect(branch.detail(for: "api") == "KAN-1 Task KAN-1 · api")
    #expect(branch.action == .openTask("KAN-1"))

    let dotfiles = PaletteResults(query: "/src/dot", entries: model.paletteEntries).rows.first
    #expect(dotfiles?.detail(for: "/src/dot") == "Repository, not in a project · /src/dotfiles")
    #expect(PaletteResults(query: "", entries: model.paletteEntries).sections.map(\.kind) == [.tasks, .actions])

    let favorite = PaletteResults(query: "Internal", entries: model.paletteEntries).rows
      .first { $0.section == .actions }
    #expect(favorite?.title == "Add Internal tools to Favorites")

    await model.perform(scopes[0].action)
    #expect(model.scope == .repository(id: Acme.api))
    await model.perform(.showScope(nil))
    #expect(model.scope == nil)
  }

  /// Every repository's folder starts with the same components, so a folder matches only a query with a slash.
  @Test func aFolderMatchesOnlyAQueryWithASlash() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    func scopes(_ query: String) -> [String] {
      PaletteResults(query: query, entries: model.paletteEntries).sections.first { $0.kind == .scopes }?.entries
        .map(\.title) ?? []
    }
    #expect(scopes("src").isEmpty)
    #expect(scopes("acme") == ["Acme web"])
    #expect(scopes("acme/api") == ["api", "Acme web"])
    #expect(scopes("src/").count == 6)
  }

  /// A repository under the home folder shows as `~/…`, and a pasted absolute path still finds it.
  @Test func aFolderUnderTheHomeFolderMatchesBothForms() async throws {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    var board = Acme.snapshot()
    board.repositories = board.repositories.map {
      Repository(id: $0.id, name: $0.name, folder: home + $0.folder, projectId: $0.projectId)
    }
    let (model, directory) = try await Acme.model(board: PaletteWindowTests.Snapshots(board))
    defer { try? FileManager.default.removeItem(at: directory) }
    func scopes(_ query: String) -> [String] {
      PaletteResults(query: query, entries: model.paletteEntries).sections.first { $0.kind == .scopes }?.entries
        .map(\.title) ?? []
    }
    #expect(scopes("~/src/acme/api") == ["api", "Acme web"])
    #expect(scopes(home + "/src/acme/api") == ["api", "Acme web"])
    let api = PaletteResults(query: home + "/src/acme/api", entries: model.paletteEntries).rows.first
    #expect(api?.detail(for: home + "/src/acme/api") == "Repository in Acme web · ~/src/acme/api")
  }

  /// Return runs the best match, a task on a tie, so an exact repository or branch name beats a task that only has its
  /// letters in order.
  @Test func returnRunsTheBestMatchAndATaskOnATie() {
    let pipeline = PaletteEntry.task("KAN-20", title: "Update pipeline docs", status: .waiting, resumeCommand: nil)
    let alerts = PaletteEntry.task("KAN-21", title: "Fix CI/CD rate-limit alerts", status: .waiting, resumeCommand: nil)
    let api = PaletteEntry(
      id: "scope:repository:api", title: "api", kind: .scope(detail: "Repository in Acme web"),
      action: .showScope(.repository(id: Acme.api)), searchOnly: true)
    let branch = PaletteEntry(
      id: "branch:KAN-1:fix/rate-limit", title: "fix/rate-limit", kind: .branch(detail: "KAN-1 Task KAN-1"),
      action: .openTask("KAN-1"), searchOnly: true)
    let entries = [pipeline, alerts, api, branch]
    #expect(PaletteResults(query: "api", entries: entries).selection(nil)?.id == api.id)
    #expect(PaletteResults(query: "fix/rate-limit", entries: entries).selection(nil)?.id == branch.id)
    let apiDocs = PaletteEntry.task("KAN-22", title: "API docs", status: .waiting, resumeCommand: nil)
    #expect(PaletteResults(query: "api", entries: entries + [apiDocs]).selection(nil)?.id == apiDocs.id)
    #expect(PaletteResults(query: "", entries: [api, pipeline]).selection(nil)?.id == pipeline.id)
  }

  /// The branch issue-12 comes first in the list, and Return still opens KAN-12.
  @Test func returnOpensTheMatchingTaskBeforeABranchOrAProject() async throws {
    var board = Acme.snapshot()
    board.tasks.append(Acme.task("KAN-12", .idle, in: []))
    let index = try #require(board.tasks.firstIndex { $0.id == "KAN-3" })
    board.tasks[index].sessions = [Acme.session("i3", in: Acme.tools, branch: "issue-12")]
    let (model, directory) = try await Acme.model(board: PaletteWindowTests.Snapshots(board))
    defer { try? FileManager.default.removeItem(at: directory) }

    let twelve = PaletteResults(query: "12", entries: model.paletteEntries)
    #expect(twelve.rows.first?.title == "issue-12")
    #expect(twelve.selection(nil)?.taskID == "KAN-12")
    let task = try #require(twelve.rows.firstIndex { $0.taskID == "KAN-12" })
    #expect(twelve.id(movingFrom: nil, by: -1) == twelve.rows[task - 1].id, "Up from KAN-12 reaches the branch")
    #expect(PaletteResults(query: "acme/api", entries: model.paletteEntries).selection(nil)?.title == "api")
  }

  /// The popover lists every project's sessions, so one can open while the board shows another project.
  @Test func aSessionFromAnotherProjectWalksAndLeavesEveryProjectsList() async throws {
    let directory = try TemporaryDirectory().url
    try ["u-web", "u-dot", "u-none"].map { id in
      #"{"ts_ms":\#(wallMs()),"agent":"codex","session_id":"\#(id)","event":"SessionStart","cwd":"/tmp"}"# + "\n"
    }.joined().write(to: directory.appendingPathComponent("events.jsonl"), atomically: true, encoding: .utf8)
    let board = PaletteWindowTests.Snapshots(Acme.snapshot())
    let (model, _) = try await Acme.model(directory: directory, board: board)
    defer { try? FileManager.default.removeItem(at: directory) }
    model.choose(Acme.acme)
    #expect(model.scoped?.unassigned.map(\.id) == ["codex:u-web"])

    await model.open(.session("codex:u-dot"))
    await model.openNeighbor(1)
    #expect(model.page == .session("codex:u-none"))
    await model.openNeighbor(-1)
    #expect(model.page == .session("codex:u-dot"))

    var dismissed = Acme.snapshot()
    let session = try #require(dismissed.unassigned.first { $0.key == "codex:u-dot" })
    dismissed.unassigned.removeAll { $0.key == session.key }
    dismissed.dismissed.append(session)
    board.snapshot = dismissed
    await model.dismiss(sessions: ["codex:u-dot"]).value
    #expect(model.unassignedNotice == .dismissed(["codex:u-dot"]))
    #expect(model.page == .session("codex:u-none"), "the session below it in the popover's list takes its place")
    #expect(model.scope == Acme.acme)
  }

  /// A detail opened outside the chosen project walks every project's list until it closes, also once a step lands
  /// inside the project, so the step back returns.
  @Test func aStepBackReturnsToADetailFromAnotherProject() async throws {
    let directory = try TemporaryDirectory().url
    try ["u-web", "u-dot", "u-none"].map { id in
      #"{"ts_ms":\#(wallMs()),"agent":"codex","session_id":"\#(id)","event":"SessionStart","cwd":"/tmp"}"# + "\n"
    }.joined().write(to: directory.appendingPathComponent("events.jsonl"), atomically: true, encoding: .utf8)
    let (model, _) = try await Acme.model(directory: directory, board: PaletteWindowTests.Snapshots(Acme.snapshot()))
    defer { try? FileManager.default.removeItem(at: directory) }
    model.choose(Acme.acme)

    await model.open(.session("codex:u-dot"))
    await model.openNeighbor(-1)
    #expect(model.page == .session("codex:u-web"))
    await model.openNeighbor(1)
    #expect(model.page == .session("codex:u-dot"))

    await model.open(.task("KAN-8"))
    let column = try #require(model.projection?.column(of: "KAN-8"))
    let cards = try #require(model.projection?.navigableCards(in: column).map(\.id))
    let step = cards.firstIndex(of: "KAN-1")! < cards.firstIndex(of: "KAN-8")! ? -1 : 1
    await model.openNeighbor(step)
    #expect(model.page == .task("KAN-1"))
    await model.openNeighbor(-step)
    #expect(model.page == .task("KAN-8"))

    model.closeDetail()
    await model.open(.task("KAN-1"))
    await model.openNeighbor(step == -1 ? 1 : -1)
    #expect(model.page == .task("KAN-1"), "a task opened inside the project walks the project's column")
  }

  /// Three favorites have rows. More holds the rest and stands for a choice without a row.
  @Test func moreHoldsTheFavoritesPastThreeAndStandsForAChoiceWithoutARow() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    let index = try #require(model.projection?.index)
    #expect(index.sidebarFavorites.map(\.id) == ["acme"])
    #expect(index.moreCount == 2)
    #expect(!index.moreShows(nil))
    #expect(!index.moreShows(Acme.acme))
    #expect(!index.moreShows(.repository(id: Acme.api)))
    #expect(index.moreShows(Acme.internalTools))
    #expect(index.moreShows(.repository(id: Acme.tools)))
    #expect(index.moreShows(.repository(id: Acme.dotfiles)))

    var many = Acme.snapshot()
    many.projects = (1...7).map { Project(id: "p\($0)", name: "Project \($0)", favorite: true) }
    many.scopes += many.projects.map { ScopeMembers(scope: .project(id: $0.id), taskIds: [], sessionKeys: []) }
    let crowded = ProjectIndex(many)
    #expect(crowded.sidebarFavorites.map(\.id) == ["p1", "p2", "p3"])
    #expect(crowded.moreCount == 4 + crowded.looseRepositories.count)
    #expect(crowded.moreShows(.project(id: "p4")))
    #expect(!crowded.moreShows(.project(id: "p3")))
  }

  /// ⌃Tab walks All projects, then the favorites, and wraps. A choice outside them steps in at either end.
  @Test func controlTabWalksAllProjectsAndTheFavorites() {
    var board = Acme.snapshot()
    board.projects = [
      Project(id: "acme", name: "Acme web", favorite: true), Project(id: "tools", name: "Internal tools", favorite: false),
      Project(id: "docs", name: "Docs", favorite: true),
    ]
    board.scopes.append(ScopeMembers(scope: .project(id: "docs"), taskIds: [], sessionKeys: []))
    let index = ProjectIndex(board)
    let docs = BoardScope.project(id: "docs")
    #expect(index.choice(after: nil, step: 1) == Acme.acme)
    #expect(index.choice(after: Acme.acme, step: 1) == docs)
    #expect(index.choice(after: docs, step: 1) == nil)
    #expect(index.choice(after: nil, step: -1) == docs)
    #expect(index.choice(after: Acme.acme, step: -1) == nil)
    #expect(index.choice(after: .repository(id: Acme.api), step: 1) == docs)
    for outside in [Acme.internalTools, .repository(id: Acme.tools), .repository(id: Acme.dotfiles)] {
      #expect(index.choice(after: outside, step: 1) == Acme.acme)
      #expect(index.choice(after: outside, step: -1) == docs)
    }
    board.projects = board.projects.map { Project(id: $0.id, name: $0.name, favorite: false) }
    #expect(ProjectIndex(board).choice(after: Acme.internalTools, step: 1) == nil)
    #expect(ProjectIndex(board).choice(after: nil, step: -1) == nil)
  }

  /// A number key chooses as the favorite's sidebar row does, also from Needs you.
  @Test func aNumberKeyShowsItsFavoriteAndAnEmptySlotDoesNothing() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    model.section = .needsYou
    #expect(!model.chooseFavorite(at: 1))
    #expect(model.scope == nil)
    #expect(model.section == .needsYou)
    #expect(model.chooseFavorite(at: 0))
    #expect(model.scope == Acme.acme)
    #expect(model.section == .board)

    model.paletteOpen = true
    model.chooseByKey(nil)
    #expect(model.scope == nil)
    #expect(!model.paletteOpen)
  }

  @Test func anEmptyProjectSaysSoInsteadOfTheFirstRunBlock() async throws {
    let index = ProjectIndex(Acme.snapshot())
    #expect(index.emptyBoard(of: nil) == nil)
    #expect(index.emptyBoard(of: Acme.acme)?.title == "No tasks in Acme web yet")
    #expect(index.emptyBoard(of: .repository(id: Acme.dotfiles))?.title == "No tasks in dotfiles yet")
  }

  @Test func newTaskWaitsForTheProjectSheet() async throws {
    let (model, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    model.projectNameRequest = ProjectNameRequest(purpose: .create(holding: nil))
    #expect(model.sheetOpen)
    model.requestNewTask()
    await model.perform(.newTask)
    #expect(!model.newTaskRequested)
    model.projectNameRequest = nil
    #expect(!model.pagesCovered)
    model.requestNewTask()
    #expect(model.newTaskRequested)
  }
}

/// Project changes go through a real board in a temporary folder.
@MainActor
@Suite struct ProjectChangeTests {
  private func makeModel(defaults: UserDefaults = MemoryDefaults()) async throws -> (BoardModel, URL) {
    let directory = try TemporaryDirectory().url
    try """
      {"ts_ms":1,"op":"create","task":"KAN-1","text":"Dotfiles task","repo_id":"\(Acme.dotfiles)","branch":"main"}
      {"ts_ms":1,"op":"create","task":"KAN-2","text":"Web task","repo_id":"\(Acme.web)","branch":"main"}
      """.write(to: directory.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
    let model = BoardModel(dataDirectory: directory.path, loadNow: false, defaults: defaults)
    await model.refresh()
    return (model, directory)
  }

  @Test func settingsCreatesStarsRenamesFillsAndDeletesAProject() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    #expect(model.projection?.index.looseRepositories.map(\.name) == ["dotfiles", "web"])

    let id = try await model.createProject(named: " Acme web ").get()
    #expect(model.projection?.index.projects.map(\.name) == ["Acme web"])
    #expect(model.projection?.index.favorites.isEmpty == true)
    #expect(await model.createProject(named: "acme WEB").failure?.message.contains("already exists") == true)
    #expect(await model.createProject(named: "  ").failure == ProjectsError("Enter a name."))

    #expect(await model.setFavorite(true, project: id) == nil)
    #expect(model.projection?.index.favorites.map(\.id) == [id])
    #expect(await model.renameProject(id, to: "Acme") == nil)
    #expect(model.projection?.index.project(id)?.name == "Acme")

    #expect(await model.addRepository(Acme.web, to: id) == nil)
    #expect(model.projection?.index.repositories(in: id).map(\.name) == ["web"])
    #expect(model.projection?.index.looseRepositories.map(\.name) == ["dotfiles"])
    #expect(model.projection?.task("KAN-2")?.projectIds == [id])
    #expect(await model.removeRepository(Acme.web, from: id) == nil)
    #expect(model.projection?.index.repositories(in: id).isEmpty == true)

    model.choose(.project(id: id))
    #expect(await model.deleteProject(id) == nil)
    #expect(model.projection?.index.projects.isEmpty == true)
    #expect(model.projection?.taskCount == 2)
    #expect(model.chosenScope == nil)
    #expect(await model.renameProject(id, to: "Gone") == ProjectsError("That project no longer exists."))
  }

  @Test func theSidebarsNewProjectHoldsTheRepositoryHasAStarAndShowsOnTheBoard() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let request = ProjectNameRequest(purpose: .create(holding: Acme.dotfiles), name: "dotfiles")
    #expect(await model.submitProjectName("Dotfiles", for: request) == nil)
    let project = try #require(model.projection?.index.projects.first)
    #expect(project.favorite)
    #expect(model.projection?.index.repositories(in: project.id).map(\.name) == ["dotfiles"])
    #expect(model.scope == .project(id: project.id))
    #expect(model.scoped?.taskCount == 1)
  }

  /// Each change is a write of its own, so a later one that fails takes the project out again.
  @Test func aProjectWhoseRepositoryCannotBeAddedIsNotLeftBehind() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    #expect(await model.createProject(named: "Acme web", holding: "", favorite: true).failure != nil)
    #expect(model.projection?.index.projects.isEmpty == true)
    let id = try await model.createProject(named: "Acme web", holding: Acme.web, favorite: true).get()
    #expect(model.projection?.index.favorites.map(\.id) == [id])
  }

  @Test func aFavoriteThePaletteCannotChangeSaysWhy() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme web").get()
    try Board(dataDir: directory.path).deleteProject(id: id)
    await model.perform(.setFavorite(projectID: id, true))
    #expect(model.unassignedNotice == .failed("Acme web was not updated: That project no longer exists."))
    #expect(model.projection?.index.projects.isEmpty == true)
  }

  @Test func newTaskGoesToTheProjectTheBoardShows() async throws {
    let (model, directory) = try await makeModel()
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await model.createProject(named: "Acme web").get()
    #expect(await model.addRepository(Acme.web, to: id) == nil)

    model.choose(.project(id: id))
    #expect(await model.createTask(title: "In the project") == .created(taskID: "KAN-3"))
    #expect(model.projection?.task("KAN-3")?.projectIds == [id])
    #expect(model.scoped?.task("KAN-3") != nil)

    model.choose(.repository(id: Acme.web))
    #expect(await model.createTask(title: "In its repository") == .created(taskID: "KAN-4"))
    #expect(model.projection?.task("KAN-4")?.projectIds == [id])

    model.choose(.repository(id: Acme.dotfiles))
    #expect(await model.createTask(title: "Loose") == .created(taskID: "KAN-5"))
    #expect(model.projection?.task("KAN-5")?.projectIds.isEmpty == true)

    model.choose(.project(id: id))
    try Board(dataDir: directory.path).deleteProject(id: id)
    #expect(await model.createTask(title: "Too late") == .failed("That project no longer exists."))
    #expect(model.scope == nil)
  }
}
