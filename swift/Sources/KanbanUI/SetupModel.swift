import KanbanBindings
import Observation

public enum SetupOutcome: Equatable, Sendable { case completed, deferred }

/// What the primary button offered when it was drawn.
public struct PrimaryAction: Equatable, Sendable {
  let step: SetupStep
  let title: String
}

public struct SummaryRow: Equatable, Sendable, Identifiable {
  public enum Mark: Sendable { case ok, todo, skipped }
  public let label: String
  public let note: String
  public let mark: Mark
  public var id: String { label }
}

@MainActor @Observable
public final class SetupModel {
  private static let toolNames = ["kan", "kanban-hook"]
  public private(set) var step: SetupStep = .welcome
  public var tools: [ToolStatus] { toolsReading.value ?? [] }
  public private(set) var installingTools = false
  public private(set) var shell: LoginShell?
  public private(set) var pathCheck: PathCheck = .notChecked
  public private(set) var agents: [AgentSetup] = []
  public private(set) var selected: Set<HookAgent> = []
  public private(set) var installResults: [AgentSetup]?
  public private(set) var installingAgents: Set<HookAgent> = []
  public private(set) var notifications: NotificationAuthorization = .notDetermined
  public private(set) var notificationsAsked = false
  public var showsFragment = false
  let workflow: AgentWorkflowModel

  private let service: any SetupService
  private let finish: @MainActor (SetupOutcome) -> Void
  private var toolsReading = LatestReading<[ToolStatus]>()
  private var loading = false
  private var checkingPath = false
  private var loaded = false
  private var finished = false
  private var requestingNotifications = false
  private var beforeWorkflow: SetupStep = .agents
  private var workflowPicks: Set<HookAgent> = []
  private var hookResults: [HookAgent: AgentSetup] = [:]
  /// A failed Replace Tools stays a Replace Tools retry, whatever the rows say.
  private var replaceFailed = false

  public init(service: any SetupService, finish: @escaping @MainActor (SetupOutcome) -> Void) {
    self.service = service
    self.finish = finish
    workflow = AgentWorkflowModel(service: service)
  }

  public func load() async {
    guard !loaded, !loading, !finished else { return }
    loading = true
    defer { loading = false }

    let reading = toolsReading.start()
    async let toolStatus = service.toolStatus()
    async let loginShell = service.loginShell()
    async let agentStatus = service.agentStatus()
    let (tools, shell, agents) = await (toolStatus, loginShell, agentStatus)
    guard !finished else { return }
    toolsReading.show(tools, from: reading)
    self.shell = shell
    self.agents = agents
    selected = Set(agents.map(\.agent).filter(isSelectable))
    loaded = true
  }

  public func toggle(_ agent: HookAgent) {
    guard !isBusy, !finished, isSelectable(agent) else { return }
    if selected.remove(agent) == nil { selected.insert(agent) }
  }

  public func isSelectable(_ agent: HookAgent) -> Bool {
    switch agents.first(where: { $0.agent == agent })?.availability {
    case .notConnected, .partial: true
    default: false
    }
  }

  public var primaryTitle: String {
    switch step {
    case .welcome: return "Continue"
    case .tools: return toolsInstalled ? "Continue" : toolsNeedReplace ? "Replace Tools" : "Install"
    case .agents: return "Continue"
    case .review:
      guard let installResults else { return "Install Hooks" }
      let failures = installResults.filter { $0.error != nil }.map { Self.name(of: $0.agent) }
      return failures.isEmpty
        ? "Continue" : "Continue Without \(failures.joined(separator: " and "))"
    case .workflow:
      guard workflowIsOpen else { return "Continue" }
      let shown = workflowPicked.isEmpty ? workflow.pending : workflowPicked
      return InstructionsChangeKind.actionTitle(for: Set(shown.compactMap(\.change?.kind)))
    case .notify: return canAskForNotifications ? "Turn On Notifications" : "Continue"
    case .done: return "Open Board"
    }
  }

  public var primaryAction: PrimaryAction { PrimaryAction(step: step, title: primaryTitle) }

  public var primaryEnabled: Bool {
    !isBusy && !finished && (step != .agents || !selected.isEmpty || !hasSelectableAgent)
      && (step != .tools || !toolsBlocked) && (step != .workflow || !workflowIsOpen || !workflowPicked.isEmpty)
  }

  public var skipTitle: String? {
    switch step {
    case .tools where !toolsInstalled: "Skip"
    case .agents where hasSelectableAgent: "Skip for Now"
    case .workflow where workflowIsOpen: "Skip"
    case .notify where notifications == .notDetermined: "Not Now"
    default: nil
    }
  }

  public var showsBack: Bool { step != .welcome && step != .done }
  public var showsSetUpLater: Bool { step != .done }

  public func primary() async {
    await primary(primaryAction)
  }

  /// Does what the button said, or nothing if it offers something else by now.
  public func primary(_ shown: PrimaryAction) async {
    guard shown == primaryAction, primaryEnabled else { return }
    switch shown.step {
    case .welcome:
      await load()
      guard !finished, self.step == .welcome else { return }
      self.step = .tools
      await checkInstalledToolsPath()
    case .tools:
      if toolsInstalled {
        self.step = .agents
      } else {
        installingTools = true
        let replace = toolsNeedReplace
        let reading = toolsReading.start()
        let statuses = await service.installTools(replace: replace)
        installingTools = false
        loading = true
        defer { loading = false }
        guard !finished else { return }
        toolsReading.show(statuses, from: reading)
        replaceFailed = replace && statuses.contains { if case .failed = $0.state { true } else { false } }
        pathCheck = .checking
        pathCheck = await service.checkPath()
      }
    case .agents:
      if selected.isEmpty {
        await enterWorkflow(from: shown.step).value
      } else {
        self.step = .review
      }
    case .review:
      if installResults != nil {
        await enterWorkflow(from: shown.step).value
      } else {
        await install(agents.map(\.agent))
      }
    case .workflow:
      if workflowIsOpen {
        await workflow.apply(workflowPicked)
        workflowPicks.formIntersection(workflow.failed)
      } else {
        await enterNotifications().value
      }
    case .notify:
      if canAskForNotifications {
        requestingNotifications = true
        defer { requestingNotifications = false }
        notifications = await service.requestNotifications()
        if notifications != .notDetermined { notificationsAsked = true }
      } else {
        self.step = .done
      }
    case .done:
      finishOnce(.completed)
    }
  }

  public func skip() {
    guard !isBusy, !finished, skipTitle != nil else { return }
    switch step {
    case .tools: step = .agents
    case .agents: enterWorkflow(from: .agents)
    case .workflow: enterNotifications()
    case .notify: step = .done
    default: break
    }
  }

  public func back() {
    guard !isBusy, !finished else { return }
    switch step {
    case .tools: step = .welcome
    case .agents:
      step = .tools
      Task {
        await rereadTools()
        await checkInstalledToolsPath()
      }
    case .review:
      installResults = nil
      step = .agents
    case .workflow: step = beforeWorkflow
    case .notify: enterWorkflow(from: beforeWorkflow)
    case .welcome, .done: break
    }
  }

  public func setUpLater() {
    guard !isBusy else { return }
    finishOnce(.deferred)
  }

  public func retry(_ agent: HookAgent) async {
    guard step == .review,
      installResults?.contains(where: { $0.agent == agent && $0.error != nil }) == true
    else { return }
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
    let notificationRow =
      switch notifications {
      case .on: SummaryRow(label: "Notifications", note: "On", mark: .ok)
      case .off: SummaryRow(label: "Notifications", note: "Off", mark: .skipped)
      case .notDetermined: SummaryRow(label: "Notifications", note: "Not now", mark: .skipped)
      }
    return [toolSummary, agentSummary(.claude), agentSummary(.codex), workflowSummary, notificationRow]
  }

  private var hasSelectableAgent: Bool { agents.contains { isSelectable($0.agent) } }

  public var isBusy: Bool {
    loading || installingTools || !installingAgents.isEmpty || workflow.isBusy || requestingNotifications
  }

  private var toolsInstalled: Bool { missingToolNames.isEmpty }

  private var toolsBlocked: Bool {
    !tools.isEmpty && tools.allSatisfy { if case .blocked = $0.state { true } else { false } }
  }

  /// A tool is present but not the app's copy, or only one is installed: both wait for Replace Tools.
  public var toolsNeedReplace: Bool {
    replaceFailed || tools.contains { $0.state == .differs }
      || (tools.contains { $0.state == .installed } && !toolsInstalled)
  }

  private var missingToolNames: [String] {
    Self.toolNames.filter { name in
      !tools.contains { $0.name == name && $0.state == .installed }
    }
  }

  private var toolSummary: SummaryRow {
    let label = "Command-line tools"
    let missing = missingToolNames
    if missing.isEmpty { return SummaryRow(label: label, note: "~/.kanban/bin", mark: .ok) }
    if tools.contains(where: { $0.state == .differs }) {
      return SummaryRow(label: label, note: "Not replaced", mark: .todo)
    }
    if missing.count == Self.toolNames.count {
      return SummaryRow(label: label, note: "Skipped", mark: .skipped)
    }
    return SummaryRow(
      label: label, note: "\(missing.joined(separator: ", ")) not installed", mark: .todo)
  }

  private var workflowSummary: SummaryRow {
    let label = "Agent workflow"
    let installed = workflow.status?.agents.filter(\.isInstalled) ?? []
    let unread = installed.filter { $0.status == .notLoaded }
    if !unread.isEmpty {
      return SummaryRow(label: label, note: "Not loaded by \(Self.names(of: unread))", mark: .todo)
    }
    if installed.isEmpty { return SummaryRow(label: label, note: "Not added", mark: .skipped) }
    return SummaryRow(label: label, note: "Added for \(Self.names(of: installed))", mark: .ok)
  }

  private static func names(of agents: [AgentInstructions]) -> String {
    agents.map(\.agent.displayName).joined(separator: " and ")
  }

  private var canAskForNotifications: Bool {
    notifications == .notDetermined && !notificationsAsked
  }

  /// The workflow step sends the user back here when it finds that the tools changed.
  private func rereadTools() async {
    let reading = toolsReading.start()
    let rows = await service.toolStatus()
    guard toolsReading.show(rows, from: reading) else { return }
    replaceFailed = false
    if !toolsInstalled { pathCheck = .notChecked }
  }

  private func checkInstalledToolsPath() async {
    guard !finished, step == .tools, toolsInstalled, !checkingPath else { return }
    checkingPath = true
    defer { checkingPath = false }
    // A check that already passed keeps its result until a new one says otherwise.
    if pathCheck != .found { pathCheck = .checking }
    let result = await service.checkPath()
    pathCheck = toolsInstalled ? result : .notChecked
  }

  /// The agents that the user picked, as their cards show them. An agent that can no longer change drops out.
  var workflowPicked: [AgentInstructions] {
    workflow.changeable.filter { workflowPicks.contains($0.agent) }
  }

  /// While an agent has something to pick, its checkbox says whether it is picked. Its label says what is installed.
  func workflowIsChecked(_ agent: AgentInstructions) -> Bool {
    guard agent.change != nil else { return agent.isInstalled }
    return workflowPicked.contains { $0.agent == agent.agent }
  }

  func toggleWorkflow(_ agent: HookAgent) {
    guard step == .workflow, !isBusy, !finished, workflow.changeable.contains(where: { $0.agent == agent })
    else { return }
    if workflowPicks.remove(agent) == nil { workflowPicks.insert(agent) }
  }

  func checkWorkflowAgain() async {
    guard step == .workflow, !isBusy, !finished else { return }
    await readWorkflow().value
  }

  /// False once the step has nothing left to decide, so that Continue replaces the action and Skip.
  private var workflowIsOpen: Bool {
    guard let status = workflow.status else { return true }
    if !workflowPicked.isEmpty { return true }
    let alreadyAdded = workflow.waitsForTools && status.agents.contains(where: \.isInstalled)
    return !workflow.pending.isEmpty && workflow.installed.isEmpty && !alreadyAdded
  }

  @discardableResult
  private func enterWorkflow(from previous: SetupStep) -> Task<Void, Never> {
    beforeWorkflow = previous
    workflowPicks = []
    step = .workflow
    return readWorkflow()
  }

  private func readWorkflow() -> Task<Void, Never> {
    loading = true
    return Task {
      defer { loading = false }
      workflow.forgetFailures()
      await workflow.read()
    }
  }

  @discardableResult
  private func enterNotifications() -> Task<Void, Never> {
    loading = true
    step = .notify
    return Task {
      defer { loading = false }
      notifications = await service.notificationAuthorization()
    }
  }

  private func install(_ candidates: [HookAgent]) async {
    let picked = candidates.filter { selected.contains($0) && isSelectable($0) }
    guard !isBusy, !finished, !picked.isEmpty else { return }
    installingAgents = Set(picked)
    defer { installingAgents = [] }
    let results = await service.installHooks(picked).filter { picked.contains($0.agent) }
    for result in results {
      hookResults[result.agent] = result
      if result.error == nil, let index = agents.firstIndex(where: { $0.agent == result.agent }) {
        agents[index] = result.connectedAfterInstall
        selected.remove(result.agent)
      }
    }

    if let installResults {
      self.installResults = installResults.map { previous in
        results.first { $0.agent == previous.agent } ?? previous
      }
    } else {
      installResults = results
    }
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
    let status = agents.first { $0.agent == agent }
    if status?.availability == .connected {
      return SummaryRow(label: label, note: "Connected", mark: .ok)
    }
    return SummaryRow(label: label, note: "Not connected", mark: .skipped)
  }
}
