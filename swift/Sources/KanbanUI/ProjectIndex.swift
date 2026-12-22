import Foundation
import KanbanBindings

public struct ProjectIndex: Sendable {
  public let projects: [Project]
  public let repositories: [Repository]
  let branches: [TaskBranch]
  private let members: [BoardScope: Members]
  private let openCounts: [BoardScope: Int]

  private struct Members: Sendable {
    let tasks: Set<String>
    let sessions: Set<String>
  }

  static let empty = ProjectIndex(BoardSnapshot(nowMs: 0, tasks: [], unassigned: [], badEventLines: 0, badTaskLines: 0))

  init(_ snapshot: BoardSnapshot) {
    projects = snapshot.projects
    repositories = snapshot.repositories
    let members = Dictionary(
      snapshot.scopes.map { ($0.scope, Members(tasks: Set($0.taskIds), sessions: Set($0.sessionKeys))) },
      uniquingKeysWith: { first, _ in first })
    self.members = members
    let open = snapshot.tasks.filter { $0.status != .done }.map(\.id)
    openCounts = members.mapValues { members in open.count(where: members.tasks.contains) }
    let names = Dictionary(snapshot.repositories.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
    branches = snapshot.tasks.flatMap { TaskBranch.all(of: $0, repositoryNames: names) }
  }

  func knows(_ scope: BoardScope) -> Bool { members[scope] != nil }

  func showsTask(_ id: String, in scope: BoardScope) -> Bool { members[scope]?.tasks.contains(id) == true }

  func showsSession(_ key: String, in scope: BoardScope) -> Bool { members[scope]?.sessions.contains(key) == true }

  func openCount(in scope: BoardScope) -> Int { openCounts[scope] ?? 0 }

  public var favorites: [Project] { projects.filter(\.favorite) }

  var looseRepositories: [Repository] { repositories.filter { $0.projectId == nil } }

  func project(_ id: String) -> Project? { projects.first { $0.id == id } }

  func repository(_ id: String) -> Repository? { repositories.first { $0.id == id } }

  func repositories(in projectID: String) -> [Repository] { repositories.filter { $0.projectId == projectID } }

  func project(of scope: BoardScope) -> Project? {
    switch scope {
    case .project(let id): project(id)
    case .repository(let id): repository(id)?.projectId.flatMap(project)
    }
  }

  func name(of scope: BoardScope) -> String? {
    switch scope {
    case .project(let id): project(id)?.name
    case .repository(let id): repository(id)?.name
    }
  }

  func tag(for task: TaskView) -> String? {
    let names =
      task.projectIds.isEmpty
      ? repositories.filter { repository in task.sessions.contains { $0.repoId == repository.id } }.map(\.name)
      : projects.filter { task.projectIds.contains($0.id) }.map(\.name)
    return names.isEmpty ? nil : names.joined(separator: ", ")
  }
}

struct TaskBranch: Hashable, Sendable {
  let name: String
  let taskID: String
  let taskTitle: String
  let repositories: [String]

  static func all(of task: TaskView, repositoryNames: [String: String]) -> [TaskBranch] {
    var names = task.bindings.map(\.branch) + task.sessions.compactMap(\.branch)
    var seen = Set<String>()
    names = names.filter { !$0.isEmpty && seen.insert($0).inserted }
    return names.map { name in
      let repositories = task.sessions.filter { $0.branch == name }.compactMap { $0.repoId.flatMap { repositoryNames[$0] } }
      var seenRepositories = Set<String>()
      return TaskBranch(
        name: name, taskID: task.id, taskTitle: task.title,
        repositories: repositories.filter { seenRepositories.insert($0).inserted })
    }
  }
}

extension BoardSnapshot {
  /// Catch Up keeps its entries, because the projection drops an entry whose task or session the snapshot lacks.
  func narrowed(to scope: BoardScope, in index: ProjectIndex) -> BoardSnapshot {
    var narrowed = self
    narrowed.tasks = tasks.filter { index.showsTask($0.id, in: scope) }
    narrowed.archivedTasks = archivedTasks.filter { index.showsTask($0.id, in: scope) }
    narrowed.unassigned = unassigned.filter { index.showsSession($0.key, in: scope) }
    narrowed.dismissed = dismissed.filter { index.showsSession($0.key, in: scope) }
    return narrowed
  }
}

extension ProjectIndex {
  func title(of scope: BoardScope?) -> String {
    guard let scope else { return "All projects" }
    return project(of: scope)?.name ?? name(of: scope) ?? "All projects"
  }

  func subtitle(of scope: BoardScope?, openTasks: Int) -> String {
    let tasks = "\(openTasks) open \(openTasks == 1 ? "task" : "tasks")"
    guard let scope else { return tasks }
    guard let project = project(of: scope) else { return "Repository, not in a project · \(tasks)" }
    let count = repositories(in: project.id).count
    return "\(count) \(count == 1 ? "repository" : "repositories") · \(tasks)"
  }

  func repositoryChoice(for scope: BoardScope?) -> Project? {
    guard let project = scope.flatMap(project(of:)), repositories(in: project.id).count > 1 else { return nil }
    return project
  }

  func cardRepositories(for scope: BoardScope?) -> [String: String] {
    switch scope {
    case .repository: return [:]
    case .project(let id) where repositories(in: id).count < 2: return [:]
    case .project, nil:
      return Dictionary(repositories.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
    }
  }

  func shows(_ project: Project, for scope: BoardScope?) -> Bool {
    scope.flatMap(self.project(of:))?.id == project.id
  }

  func emptyBoard(of scope: BoardScope?) -> EmptyScope? {
    guard let scope, let name = name(of: scope) else { return nil }
    switch scope {
    case .project:
      return EmptyScope(
        title: "No tasks in \(name) yet",
        body: "New Task creates a task in this project. Tasks whose sessions run in its repositories show up here too.")
    case .repository:
      return EmptyScope(
        title: "No tasks in \(name) yet", body: "Tasks whose sessions run in this repository show up here.")
    }
  }

  func choice(after scope: BoardScope?, step: Int) -> BoardScope? {
    let choices: [BoardScope?] = [nil] + favorites.map { .project(id: $0.id) }
    let position: Int? =
      if let scope { favorites.firstIndex { shows($0, for: scope) }.map { $0 + 1 } } else { 0 }
    guard let position else { return step > 0 ? choices[min(1, choices.count - 1)] : choices.last ?? nil }
    return choices[((position + step) % choices.count + choices.count) % choices.count]
  }

  static let sidebarFavoriteLimit = 3

  var sidebarFavorites: [Project] { Array(favorites.prefix(Self.sidebarFavoriteLimit)) }

  var moreCount: Int { projects.count - sidebarFavorites.count + looseRepositories.count }

  func moreShows(_ scope: BoardScope?) -> Bool {
    guard let scope else { return false }
    return !sidebarFavorites.contains { shows($0, for: scope) }
  }
}

struct EmptyScope: Equatable {
  let title: String
  let body: String
}

struct ScopeMemory {
  static let defaultsKey = "boardScopes"
  let defaults: UserDefaults
  let dataDirectory: String

  func read() -> BoardScope? {
    (defaults.dictionary(forKey: Self.defaultsKey)?[dataDirectory] as? String).flatMap(BoardScope.init(stored:))
  }

  func write(_ scope: BoardScope?) {
    var stored = defaults.dictionary(forKey: Self.defaultsKey) ?? [:]
    stored[dataDirectory] = scope?.stored
    if stored.isEmpty {
      defaults.removeObject(forKey: Self.defaultsKey)
    } else {
      defaults.set(stored, forKey: Self.defaultsKey)
    }
  }
}

extension BoardScope {
  init?(stored: String) {
    let parts = stored.split(separator: ":", maxSplits: 1).map(String.init)
    guard parts.count == 2, !parts[1].isEmpty else { return nil }
    switch parts[0] {
    case "project": self = .project(id: parts[1])
    case "repository": self = .repository(id: parts[1])
    default: return nil
    }
  }

  var stored: String {
    switch self {
    case .project(let id): "project:\(id)"
    case .repository(let id): "repository:\(id)"
    }
  }
}
