import KanbanBindings
import Observation

public enum SetupOutcome: Equatable, Sendable { case completed, deferred }

public struct SummaryRow: Equatable, Sendable, Identifiable {
  public enum Mark: Sendable { case ok, todo, skipped }
  public let label: String
  public let note: String
  public let mark: Mark
  public var id: String { label }
}

@MainActor @Observable
public final class SetupModel {
  public private(set) var step: SetupStep = .welcome
  public private(set) var tools: [ToolStatus] = []
  public private(set) var installingTools = false
  public private(set) var shell: LoginShell?
  public private(set) var pathCheck: PathCheck = .notChecked
  public private(set) var agents: [AgentSetup] = []
  public private(set) var selected: Set<HookAgent> = []
  public private(set) var installResults: [AgentSetup]?
  public private(set) var installingHooks = false
  public private(set) var notifications: NotificationAuthorization = .notDetermined
  public private(set) var notificationsAsked = false
  public var showsFragment = false

  private let service: any SetupService
  private let finish: @MainActor (SetupOutcome) -> Void
  private var loading = false
  private var loaded = false
  private var finished = false
  private var requestingNotifications = false
  private var beforeNotifications: SetupStep = .agents
  private var hookResults: [HookAgent: AgentSetup] = [:]
  private var reviewedAgents: Set<HookAgent> = []

  public init(service: any SetupService, finish: @escaping @MainActor (SetupOutcome) -> Void) {
    self.service = service
    self.finish = finish
  }

  public func load() async {
    guard !loaded, !loading, !finished else { return }
    loading = true
    defer { loading = false }

    async let toolStatus = service.toolStatus()
    async let loginShell = service.loginShell()
    async let agentStatus = service.agentStatus()
    async let authorization = service.notificationAuthorization()
    let (tools, shell, agents, notifications) = await (
      toolStatus, loginShell, agentStatus, authorization
    )
    guard !finished else { return }
    self.tools = tools
    self.shell = shell
    self.agents = agents
    self.notifications = notifications
    selected = Set(agents.map(\.agent).filter(isSelectable))
    loaded = true
  }

  public func toggle(_ agent: HookAgent) {
    guard !busy, !finished, isSelectable(agent) else { return }
    if selected.remove(agent) == nil { selected.insert(agent) }
    updateInstallResults()
  }

  public func isSelectable(_ agent: HookAgent) -> Bool {
    switch agents.first(where: { $0.agent == agent })?.availability {
    case .notConnected, .partial: true
    default: false
    }
  }

  public var primaryTitle: String {
    switch step {
    case .welcome: return "Get Started"
    case .tools: return toolsInstalled ? "Continue" : "Install"
    case .agents: return "Continue"
    case .review:
      guard let installResults else { return "Install Hooks" }
      let failures = installResults.filter { $0.error != nil }.map { Self.name(of: $0.agent) }
      return failures.isEmpty
        ? "Continue" : "Continue Without \(failures.joined(separator: " and "))"
    case .notify: return canAskForNotifications ? "Turn On Notifications" : "Continue"
    case .done: return "Open Board"
    }
  }

  public var primaryEnabled: Bool {
    !busy && !finished && (step != .agents || !selected.isEmpty)
  }

  public var skipTitle: String? {
    switch step {
    case .tools where !toolsInstalled: "Skip"
    case .agents: "Skip for Now"
    case .notify where notifications == .notDetermined: "Not Now"
    default: nil
    }
  }

  public var showsBack: Bool { step != .welcome && step != .done }
  public var showsSetUpLater: Bool { step != .done }

  public func primary() async {
    guard primaryEnabled else { return }
    switch step {
    case .welcome:
      await load()
      guard !finished, step == .welcome else { return }
      step = .tools
      await checkInstalledToolsPath()
    case .tools:
      if toolsInstalled {
        step = .agents
      } else {
        installingTools = true
        defer { installingTools = false }
        let statuses = await service.installTools()
        guard !finished else { return }
        tools = statuses
        pathCheck = .checking
        pathCheck = await service.checkPath()
      }
    case .agents:
      step = .review
    case .review:
      if installResults != nil {
        enterNotifications()
      } else {
        await install(
          agents.map(\.agent).filter { selected.contains($0) && !reviewedAgents.contains($0) })
      }
    case .notify:
      if canAskForNotifications {
        requestingNotifications = true
        defer { requestingNotifications = false }
        notifications = await service.requestNotifications()
        notificationsAsked = true
      } else {
        step = .done
      }
    case .done:
      finishOnce(.completed)
    }
  }

  public func skip() {
    guard !busy, !finished, skipTitle != nil else { return }
    switch step {
    case .tools: step = .agents
    case .agents: enterNotifications()
    case .notify: step = .done
    default: break
    }
  }

  public func back() {
    guard !busy, !finished else { return }
    switch step {
    case .tools: step = .welcome
    case .agents:
      step = .tools
      Task { await checkInstalledToolsPath() }
    case .review:
      if !hookResults.values.contains(where: { $0.error == nil }) {
        reviewedAgents.removeAll()
        installResults = nil
      }
      step = .agents
    case .notify: step = beforeNotifications
    case .welcome, .done: break
    }
  }

  public func setUpLater() {
    finishOnce(.deferred)
  }

  public func retry(_ agent: HookAgent) async {
    guard step == .review, hookResults[agent]?.error != nil else { return }
    await install([agent])
  }

  public func reveal(_ agent: HookAgent) {
    if let record = hookResults[agent] ?? agents.first(where: { $0.agent == agent }) {
      service.reveal(record.filePath)
    }
  }

  public func openNotificationSettings() {
    service.openNotificationSettings()
  }

  public var summary: [SummaryRow] {
    let toolRow = SummaryRow(
      label: "Command-line tools", note: toolsInstalled ? "~/.kanban/bin" : "Skipped",
      mark: toolsInstalled ? .ok : .skipped)
    let notificationRow =
      switch notifications {
      case .on: SummaryRow(label: "Notifications", note: "On", mark: .ok)
      case .off: SummaryRow(label: "Notifications", note: "Off", mark: .skipped)
      case .notDetermined: SummaryRow(label: "Notifications", note: "Not now", mark: .skipped)
      }
    return [toolRow, agentSummary(.claude), agentSummary(.codex), notificationRow]
  }

  private var busy: Bool {
    loading || installingTools || installingHooks || requestingNotifications
  }

  private var toolsInstalled: Bool {
    ["kan", "kanban-hook"].allSatisfy { name in
      tools.contains { $0.name == name && $0.state == .installed }
    }
  }

  private var canAskForNotifications: Bool {
    notifications == .notDetermined && !notificationsAsked
  }

  private func checkInstalledToolsPath() async {
    guard !finished, step == .tools, toolsInstalled, pathCheck != .checking else { return }
    pathCheck = .checking
    pathCheck = await service.checkPath()
  }

  private func enterNotifications() {
    beforeNotifications = step
    step = .notify
  }

  private func install(_ candidates: [HookAgent]) async {
    let picked = candidates.filter { selected.contains($0) && isSelectable($0) }
    guard !busy, !finished, !picked.isEmpty else { return }
    installingHooks = true
    defer { installingHooks = false }
    for result in await service.installHooks(picked) where picked.contains(result.agent) {
      hookResults[result.agent] = result
      reviewedAgents.insert(result.agent)
    }
    updateInstallResults()
  }

  private func updateInstallResults() {
    guard !selected.isEmpty, selected.isSubset(of: reviewedAgents) else {
      installResults = nil
      return
    }
    installResults = agents.compactMap { selected.contains($0.agent) ? hookResults[$0.agent] : nil }
  }

  private func finishOnce(_ outcome: SetupOutcome) {
    guard !finished else { return }
    finished = true
    finish(outcome)
  }

  private static func name(of agent: HookAgent) -> String {
    switch agent {
    case .claude: "Claude Code"
    case .codex: "Codex"
    }
  }

  private func agentSummary(_ agent: HookAgent) -> SummaryRow {
    let label = Self.name(of: agent)
    if let result = hookResults[agent] {
      if result.error != nil {
        return SummaryRow(label: label, note: "Not changed", mark: .skipped)
      }
      if agent == .codex && result.changed {
        return SummaryRow(label: label, note: "Trust the hooks with /hooks", mark: .todo)
      }
    }
    let status = hookResults[agent] ?? agents.first { $0.agent == agent }
    if status?.availability == .connected {
      return SummaryRow(label: label, note: "Connected", mark: .ok)
    }
    return SummaryRow(label: label, note: "Not connected", mark: .skipped)
  }
}
