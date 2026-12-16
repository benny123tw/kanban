import KanbanBindings

public enum SetupStep: Int, CaseIterable, Sendable {
  case welcome, tools, agents, review, workflow, notify, done
}

public enum ToolState: Equatable, Sendable {
  case notInstalled, installed
  /// Present but not this app's copy; it waits for Replace Tools.
  case differs
  case failed(String)
  /// Neither Install nor Replace Tools can work, for the reason given: the app lacks a tool, or the folder is a link.
  case blocked(String)
}

/// What Settings says about the installed pair and whether it waits for Replace Tools.
public struct ToolsSummary: Equatable, Sendable {
  public let line: String
  public let needsReplace: Bool

  package init(line: String, needsReplace: Bool) {
    self.line = line
    self.needsReplace = needsReplace
  }
}

public struct ToolStatus: Equatable, Sendable, Identifiable {
  public let name: String
  public let state: ToolState
  public var id: String { name }

  package init(name: String, state: ToolState) {
    self.name = name
    self.state = state
  }
}

public enum LoginShell: Equatable, Sendable {
  case zsh, bash, fish
  case other(String)

  public var pathLine: String {
    self == .fish ? "fish_add_path ~/.kanban/bin" : #"export PATH="$HOME/.kanban/bin:$PATH""#
  }

  public var startupFile: String {
    switch self {
    case .fish: "~/.config/fish/config.fish"
    case .zsh: "~/.zshrc"
    case .bash: "~/.bash_profile"
    case .other: "your shell’s startup file"
    }
  }
}

public enum PathCheck: Equatable, Sendable {
  case notChecked, checking, found, missing, failed
}

public enum AgentAvailability: Equatable, Sendable {
  case notFound, notConnected, partial, connected, invalid
}

public struct AgentSetup: Equatable, Sendable, Identifiable {
  public let agent: HookAgent
  public let displayPath: String
  public let filePath: String
  public let availability: AgentAvailability
  public let eventsToAdd: [String]
  public let eventsToFix: [String]
  public let keptCount: Int
  public let backupPath: String?
  public let jsonFragment: String?
  public let error: String?
  public let changed: Bool
  public var id: HookAgent { agent }

  var connectedAfterInstall: Self {
    Self(
      agent: agent, displayPath: displayPath, filePath: filePath, availability: .connected,
      eventsToAdd: eventsToAdd, eventsToFix: eventsToFix, keptCount: keptCount,
      backupPath: backupPath, jsonFragment: jsonFragment, error: error, changed: changed)
  }

  package init(
    agent: HookAgent, displayPath: String, filePath: String, availability: AgentAvailability,
    eventsToAdd: [String], eventsToFix: [String], keptCount: Int, backupPath: String?,
    jsonFragment: String?, error: String?, changed: Bool
  ) {
    self.agent = agent
    self.displayPath = displayPath
    self.filePath = filePath
    self.availability = availability
    self.eventsToAdd = eventsToAdd
    self.eventsToFix = eventsToFix
    self.keptCount = keptCount
    self.backupPath = backupPath
    self.jsonFragment = jsonFragment
    self.error = error
    self.changed = changed
  }
}

public enum NotificationAuthorization: Equatable, Sendable {
  case notDetermined, on, off
}

public enum HealthCheck: Equatable, Sendable {
  case report(HealthReport)
  case failed(String)
}

public protocol SetupService: Sendable {
  func toolStatus() async -> [ToolStatus]
  func toolsSummary() async -> ToolsSummary
  /// Installs both tools and records the pair. Without `replace` it changes nothing once a tool is there.
  func installTools(replace: Bool) async -> [ToolStatus]
  func loginShell() async -> LoginShell
  func checkPath() async -> PathCheck
  func agentStatus() async -> [AgentSetup]
  func installHooks(_ agents: [HookAgent]) async -> [AgentSetup]
  /// Each agent's instructions and the change that Kanban could make. Writes nothing.
  func agentWorkflow() async -> AgentWorkflow
  /// Applies `change` exactly as `agentWorkflow` returned it. If it no longer holds, or the installed tools are not
  /// this app's, this writes nothing and returns an error.
  func installInstructions(_ agent: HookAgent, _ change: InstructionsChange) async -> InstructionsResult
  /// Removes `installed` exactly as `agentWorkflow` returned it, or writes nothing and returns an error.
  func uninstallInstructions(_ agent: HookAgent, _ installed: InstalledInstructions) async -> InstructionsResult
  func notificationAuthorization() async -> NotificationAuthorization
  func requestNotifications() async -> NotificationAuthorization
  /// The core health report for `dataDirectory`, with the login shell's PATH.
  func healthReport(dataDirectory: String) async -> HealthCheck
  @MainActor func openNotificationSettings()
  @MainActor func reveal(_ absolutePath: String)
}
