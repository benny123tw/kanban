import Foundation
import KanbanBindings

enum SettingsRowID: Hashable {
  case updates, appearance, notifications, autoArchive, dataFolder, eventLog
  case shortcut(KeyAction), resetShortcuts
  case healthCheck, replaceTools, agent(HookAgent), setUpAgents, instructions(HookAgent), tool(String), path, logs, toolsVersion
  case newProject, project(String), repository(String), looseRepositories
  case issueServer(ServerSystem), linkedTasks(ServerSystem), suggestIssues, pullsFromBranches
}

struct SettingsSearchEntry: Equatable, Identifiable {
  let id: SettingsRowID
  let pane: SettingsPane
  let label: String
  var keys: String?
  var terms: [String] = []
}

struct SettingsSearchGroup: Equatable, Identifiable {
  let pane: SettingsPane
  let entries: [SettingsSearchEntry]
  var id: SettingsPane { pane }
}

enum SettingsSearch {
  @MainActor static func entries(
    settings: SettingsModel, keymap: Keymap, updateStatus: UpdateStatus?, board: BoardModel? = nil,
    issues: IssueServersModel? = nil
  ) -> [SettingsSearchEntry] {
    let general = [
      SettingsSearchEntry(
        id: .updates, pane: .general,
        label: updateStatus.map { $0.actionTitle.replacing("…", with: "") } ?? "Version",
        terms: ["Software update", "Version"] + (updateStatus?.availableVersion.map { ["Kanban \($0)"] } ?? [])),
      SettingsSearchEntry(
        id: .appearance, pane: .general, label: "Appearance", terms: ["Auto", "Light", "Dark", "Theme"]),
      SettingsSearchEntry(
        id: .notifications, pane: .general, label: "Notify when a session needs you", terms: ["Notifications"]),
      SettingsSearchEntry(
        id: .autoArchive, pane: .general, label: "Archive done tasks",
        terms: ["Automatically", "Finished"]),
      SettingsSearchEntry(id: .dataFolder, pane: .general, label: "Data folder", terms: ["Show in Finder"]),
      SettingsSearchEntry(id: .eventLog, pane: .general, label: "Event log", terms: ["Logs", "Events", "Archives"]),
    ]
    let shortcuts =
      ShortcutSettingsView.groups.flatMap(\.actions).map { action in
        SettingsSearchEntry(id: .shortcut(action), pane: .shortcuts, label: action.title, keys: keymap.display(action))
      }
      + [SettingsSearchEntry(id: .resetShortcuts, pane: .shortcuts, label: "Reset all shortcuts")]
    var agentsAndTools = [
      SettingsSearchEntry(id: .healthCheck, pane: .agentsAndTools, label: "Check Again", terms: ["Health", "Problems"])
    ]
    if settings.offersReplace {
      agentsAndTools.append(SettingsSearchEntry(id: .replaceTools, pane: .agentsAndTools, label: "Replace Tools"))
    }
    let report = settings.report
    agentsAndTools += (report?.agents ?? []).map { agent in
      SettingsSearchEntry(
        id: .agent(agent.agent), pane: .agentsAndTools, label: agent.agent.displayName,
        terms: ["Hooks"])
    }
    agentsAndTools.append(
      SettingsSearchEntry(id: .setUpAgents, pane: .agentsAndTools, label: "Set up agents", terms: ["Hooks"]))
    agentsAndTools += (settings.workflow.status?.agents ?? []).map { agent in
      SettingsSearchEntry(
        id: .instructions(agent.agent), pane: .agentsAndTools,
        label: "Agent workflow for \(agent.agent.displayName)", terms: ["Instructions", agent.status.label])
    }
    if let report {
      agentsAndTools += report.tools.map { tool in
        SettingsSearchEntry(id: .tool(tool.name), pane: .agentsAndTools, label: tool.name)
      }
      agentsAndTools += [
        SettingsSearchEntry(id: .path, pane: .agentsAndTools, label: "PATH"),
        SettingsSearchEntry(id: .logs, pane: .agentsAndTools, label: "Logs"),
      ]
    }
    if settings.tools != nil {
      agentsAndTools.append(SettingsSearchEntry(id: .toolsVersion, pane: .agentsAndTools, label: "Version"))
    }
    return agentsAndTools + general + shortcuts + (board.map(projectEntries) ?? [])
      + (issues.map(issueEntries) ?? [])
  }

  @MainActor private static func projectEntries(_ board: BoardModel) -> [SettingsSearchEntry] {
    let index = board.projection?.index ?? .empty
    let projects = index.projects.map { project in
      SettingsSearchEntry(
        id: .project(project.id), pane: .projects, label: project.name,
        terms: ["Project", "Favorite"] + index.repositories(in: project.id).flatMap { [$0.name, $0.folder] })
    }
    let loose = index.looseRepositories.map { repository in
      SettingsSearchEntry(
        id: .repository(repository.id), pane: .projects, label: repository.name,
        terms: ["Repository", "Not in a project", repository.folder])
    }
    return [SettingsSearchEntry(id: .newProject, pane: .projects, label: "New Project", terms: ["Projects", "Repositories"])]
      + projects + loose
  }

  @MainActor private static func issueEntries(_ issues: IssueServersModel) -> [SettingsSearchEntry] {
    let tasks = [
      SettingsSearchEntry(
        id: .suggestIssues, pane: .issues, label: "Suggest a link from the branch name",
        terms: ["Issues", "Suggestions", "Branches"]),
      SettingsSearchEntry(
        id: .pullsFromBranches, pane: .issues, label: "Show pull requests from the task’s branches",
        terms: ["Pull requests", "PR", "Branches"]),
    ]
    guard let servers = issues.servers else { return tasks }
    return ServerSystem.all.flatMap { system -> [SettingsSearchEntry] in
      let server = SettingsSearchEntry(
        id: .issueServer(system), pane: .issues, label: system.name,
        terms: (system.issueSystem == nil ? ["Server"] : ["Issues", "Server", "Tickets"])
          + (system.pullHost == nil ? [] : ["Pull requests", "PR"])
          + (system == .github ? ["Checks", "github.com"] : [])
          + (servers[system].map { ["Change Token", "Disconnect", $0.address.url] } ?? ["Connect", "Token"])
          + (servers[system]?.trustedCertificate == nil ? [] : ["Trusted certificate", "Stop Trusting"]))
      guard servers[system] != nil, issues.linkedTasks(system) != nil else { return [server] }
      let linked = SettingsSearchEntry(
        id: .linkedTasks(system), pane: .issues, label: "Tasks linked to \(system.name)", terms: ["Linked tasks", "Issues"])
      return [server, linked]
    } + tasks
  }

  static func results(_ query: String, in entries: [SettingsSearchEntry]) -> [SettingsSearchGroup] {
    let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !query.isEmpty else { return [] }
    let found = entries.filter { entry in
      ([entry.label] + [entry.keys].compactMap { $0 } + entry.terms).contains { $0.localizedStandardContains(query) }
    }
    return SettingsPane.allCases.compactMap { pane in
      let entries = found.filter { $0.pane == pane }
      return entries.isEmpty ? nil : SettingsSearchGroup(pane: pane, entries: entries)
    }
  }
}
