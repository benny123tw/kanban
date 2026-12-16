import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
final class FakeSetupService: SetupService {
  var tools = [
    ToolStatus(name: "kan", state: .notInstalled),
    ToolStatus(name: "kanban-hook", state: .notInstalled),
  ]
  var agents = [agent(.claude, .notConnected), agent(.codex, .partial)]
  var authorization: NotificationAuthorization = .notDetermined
  var requestedAuthorization: NotificationAuthorization = .on
  var nextToolStatuses: [ToolStatus]?
  var nextHookResults: [HookAgent: AgentSetup] = [:]
  var pausePathCheck = false
  /// Runs while an install of tools or hooks is under way.
  var duringInstall: (@MainActor () async throws -> Void)?
  private(set) var toolInstalls = 0
  private(set) var pathChecks = 0
  private(set) var hookInstalls: [[HookAgent]] = []
  private(set) var notificationReads = 0
  private(set) var notificationRequests = 0
  private(set) var revealed: [String] = []
  private(set) var settingsOpens = 0
  private var pendingPathCheck: CheckedContinuation<PathCheck, Never>?
  private var pathCheckStarted: CheckedContinuation<Void, Never>?

  static func agent(
    _ agent: HookAgent, _ availability: AgentAvailability, error: String? = nil,
    changed: Bool = false
  ) -> AgentSetup {
    let relativePath = agent == .claude ? ".claude/settings.json" : ".codex/hooks.json"
    return AgentSetup(
      agent: agent, displayPath: "~/\(relativePath)", filePath: "/fixture/\(relativePath)",
      availability: availability, eventsToAdd: [], eventsToFix: [], keptCount: 0,
      backupPath: nil, jsonFragment: nil, error: error, changed: changed)
  }

  /// Runs after a read of the tools has its rows and before it returns them.
  var duringToolRead: (@MainActor () async -> Void)?
  private(set) var finishedToolReads = 0
  func toolStatus() async -> [ToolStatus] {
    let sampled = tools
    await duringToolRead?()
    finishedToolReads += 1
    return sampled
  }

  /// Fails instead of hanging when the read never comes.
  func waitForToolRead(_ count: Int) async {
    for _ in 0..<10_000 where finishedToolReads < count { await Task.yield() }
    #expect(finishedToolReads == count)
    for _ in 0..<10 { await Task.yield() }
  }

  var summary = ToolsSummary(line: "Kanban 0.1.0 (build 1), installed by Kanban.", needsReplace: false)
  func toolsSummary() async -> ToolsSummary { summary }

  private(set) var replaceRequests: [Bool] = []

  func installTools(replace: Bool) async -> [ToolStatus] {
    toolInstalls += 1
    replaceRequests.append(replace)
    await runDuringInstall()
    tools = nextToolStatuses ?? tools.map { ToolStatus(name: $0.name, state: .installed) }
    return tools
  }

  func loginShell() async -> LoginShell { .fish }

  func checkPath() async -> PathCheck {
    pathChecks += 1
    guard pausePathCheck else { return .found }
    return await withCheckedContinuation { continuation in
      pendingPathCheck = continuation
      pathCheckStarted?.resume()
      pathCheckStarted = nil
    }
  }

  func waitForPathCheck() async {
    guard pendingPathCheck == nil else { return }
    await withCheckedContinuation { pathCheckStarted = $0 }
  }

  func resolvePathCheck(_ result: PathCheck) {
    pendingPathCheck?.resume(returning: result)
    pendingPathCheck = nil
  }

  func agentStatus() async -> [AgentSetup] { agents }

  func installHooks(_ agents: [HookAgent]) async -> [AgentSetup] {
    hookInstalls.append(agents)
    await runDuringInstall()
    return agents.map { nextHookResults[$0] ?? Self.agent($0, .connected, changed: true) }
  }

  var workflow = [instructions(.claude, .notAdded), instructions(.codex, .notAdded)]
  /// What an install or a removal returns instead of working.
  var nextInstructionErrors: [HookAgent: String] = [:]
  private(set) var workflowReads = 0
  private(set) var instructionInstalls: [(agent: HookAgent, token: String, timestampMs: UInt64)] = []
  private(set) var instructionRemovals: [(agent: HookAgent, token: String)] = []

  /// `change` is the one a real preview offers in `state`, unless it is given.
  static func instructions(
    _ agent: HookAgent, _ state: InstructionsState, change kind: InstructionsChangeKind? = nil,
    message: String? = nil, warnings: [InstructionsWarning] = [], token: String = "preview 1"
  ) -> AgentInstructions {
    let offered: InstructionsChangeKind? =
      switch state {
      case .notAdded: .add
      case .updateAvailable: .update
      default: kind
      }
    let path = agent == .claude ? "~/.claude/rules/kanban.md" : "~/.codex/AGENTS.md"
    let isInstalled = state == .added || state == .updateAvailable
    return AgentInstructions(
      agent: agent, filePath: path, resolvedPath: path, state: state, message: message, warnings: warnings,
      installed: isInstalled ? InstalledInstructions(text: "## Kanban\n", token: token) : nil,
      change: offered.map {
        InstructionsChange(
          kind: $0, text: "## Kanban\n", diff: "", backupPath: nil, token: token, timestampMs: 1_765_000_000_000)
      })
  }

  func agentWorkflow() async -> AgentWorkflow {
    workflowReads += 1
    return AgentWorkflow(
      toolsAreCurrent: tools.allSatisfy { $0.state == .installed }, kanPath: "/Users/you/.kanban/bin/kan",
      agents: workflow)
  }

  func installInstructions(_ agent: HookAgent, _ change: InstructionsChange) async -> InstructionsResult {
    instructionInstalls.append((agent, change.token, change.timestampMs))
    await runDuringInstall()
    return changeInstructions(agent, to: .added)
  }

  func uninstallInstructions(_ agent: HookAgent, _ installed: InstalledInstructions) async -> InstructionsResult {
    instructionRemovals.append((agent, installed.token))
    return changeInstructions(agent, to: .notAdded)
  }

  private func changeInstructions(_ agent: HookAgent, to state: InstructionsState) -> InstructionsResult {
    let error = nextInstructionErrors[agent]
    if error == nil, let index = workflow.firstIndex(where: { $0.agent == agent }) {
      workflow[index] = Self.instructions(agent, state)
    }
    return InstructionsResult(backupPath: nil, error: error)
  }

  private func runDuringInstall() async {
    do { try await duringInstall?() } catch { Issue.record(error) }
  }

  var pauseNotificationRead = false
  private var pendingNotificationRead: CheckedContinuation<Void, Never>?
  private var notificationReadStarted: CheckedContinuation<Void, Never>?

  func notificationAuthorization() async -> NotificationAuthorization {
    notificationReads += 1
    let sampled = authorization
    if pauseNotificationRead {
      await withCheckedContinuation { continuation in
        pendingNotificationRead = continuation
        notificationReadStarted?.resume()
        notificationReadStarted = nil
      }
    }
    return sampled
  }

  func waitForNotificationRead() async {
    guard pendingNotificationRead == nil else { return }
    await withCheckedContinuation { notificationReadStarted = $0 }
  }

  func resumeNotificationRead() {
    pendingNotificationRead?.resume()
    pendingNotificationRead = nil
  }

  func requestNotifications() async -> NotificationAuthorization {
    notificationRequests += 1
    return requestedAuthorization
  }

  var health: HealthCheck = .failed("No report")
  var pauseHealth = false
  private(set) var healthReads: [String] = []
  private var pendingHealth: CheckedContinuation<Void, Never>?
  private var healthStarted: CheckedContinuation<Void, Never>?

  func healthReport(dataDirectory: String) async -> HealthCheck {
    healthReads.append(dataDirectory)
    if pauseHealth {
      await withCheckedContinuation { continuation in
        pendingHealth = continuation
        healthStarted?.resume()
        healthStarted = nil
      }
    }
    return health
  }

  func waitForHealth() async {
    guard pendingHealth == nil else { return }
    await withCheckedContinuation { healthStarted = $0 }
  }

  func resumeHealth() {
    pauseHealth = false
    pendingHealth?.resume()
    pendingHealth = nil
  }

  func openNotificationSettings() { settingsOpens += 1 }
  func reveal(_ absolutePath: String) { revealed.append(absolutePath) }
}

@MainActor
func settle(_ model: SetupModel) async {
  while model.isBusy { await Task.yield() }
}

/// Skips the agents, then the agent workflow.
@MainActor
func skipAgents(_ model: SetupModel) async {
  model.skip()
  await settle(model)
  #expect(model.step == .workflow)
  model.skip()
  await settle(model)
}

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct SetupModelTests {
  private func toolsSkipped(_ model: SetupModel) async {
    await model.primary()
    model.skip()
  }

  @Test func footerAndSummaryFollowTheFullSetup() async {
    let service = FakeSetupService()
    var outcomes: [SetupOutcome] = []
    let model = SetupModel(service: service) { outcomes.append($0) }
    await model.load()

    #expect(model.step == .welcome)
    #expect(model.primaryTitle == "Continue")
    #expect(model.primaryEnabled)
    #expect(model.skipTitle == nil)
    #expect(!model.showsBack)
    #expect(model.showsSetUpLater)

    await model.primary()
    #expect(model.step == .tools)
    #expect(model.primaryTitle == "Install")
    #expect(model.skipTitle == "Skip")
    #expect(model.showsBack && model.showsSetUpLater)
    #expect(model.shell == .fish)
    #expect(model.pathCheck == .notChecked)

    service.pausePathCheck = true
    let install = Task { await model.primary() }
    await service.waitForPathCheck()
    #expect(model.tools.map(\.state) == [.installed, .installed])
    #expect(model.pathCheck == .checking)
    #expect(!model.primaryEnabled)
    service.resolvePathCheck(.found)
    await install.value
    #expect(service.toolInstalls == 1)
    #expect(service.pathChecks == 1)
    #expect(model.pathCheck == .found)
    #expect(model.primaryTitle == "Continue")
    #expect(model.skipTitle == nil)

    await model.primary()
    #expect(model.step == .agents)
    #expect(model.primaryTitle == "Continue")
    #expect(model.skipTitle == "Skip for Now")
    #expect(model.showsBack && model.showsSetUpLater)
    #expect(model.agents.map(\.agent) == [.claude, .codex])
    #expect(model.selected == [.claude, .codex])

    await model.primary()
    #expect(model.step == .review)
    #expect(model.primaryTitle == "Install Hooks")
    #expect(model.skipTitle == nil)
    #expect(model.showsBack && model.showsSetUpLater)
    #expect(model.installResults == nil)
    await model.primary()
    #expect(model.installResults?.map(\.agent) == [.claude, .codex])
    #expect(model.primaryTitle == "Continue")

    await model.primary()
    #expect(model.step == .workflow)
    #expect(model.primaryTitle == "Add Instructions")
    #expect(!model.primaryEnabled)
    #expect(model.skipTitle == "Skip")
    #expect(model.showsBack && model.showsSetUpLater)
    model.toggleWorkflow(.claude)
    model.toggleWorkflow(.codex)
    await model.primary()
    #expect(model.primaryTitle == "Continue")
    #expect(model.skipTitle == nil)

    await model.primary()
    #expect(model.step == .notify)
    #expect(model.primaryTitle == "Turn On Notifications")
    #expect(model.skipTitle == "Not Now")
    #expect(model.showsBack && model.showsSetUpLater)
    #expect(!model.notificationsAsked)
    await model.primary()
    #expect(model.step == .notify)
    #expect(model.notifications == .on)
    #expect(model.notificationsAsked)
    #expect(service.notificationRequests == 1)
    #expect(model.primaryTitle == "Continue")
    #expect(model.skipTitle == nil)

    await model.primary()
    #expect(model.step == .done)
    #expect(model.primaryTitle == "Open Board")
    #expect(model.skipTitle == nil)
    #expect(!model.showsBack && !model.showsSetUpLater)
    #expect(
      model.summary == [
        SummaryRow(label: "Command-line tools", note: "~/.kanban/bin", mark: .ok),
        SummaryRow(label: "Claude Code", note: "Connected", mark: .ok),
        SummaryRow(label: "Codex", note: "Trust the hooks with /hooks", mark: .todo),
        SummaryRow(label: "Agent workflow", note: "Added for Claude Code and Codex", mark: .ok),
        SummaryRow(label: "Notifications", note: "On", mark: .ok),
      ])
    await model.primary()
    #expect(outcomes == [.completed])
  }

  @Test func enteringToolsChecksPathWhenBothAreInstalled() async {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()

    #expect(model.step == .tools)
    #expect(model.primaryTitle == "Continue")
    #expect(model.pathCheck == .found)
    #expect(service.pathChecks == 1)
    #expect(service.toolInstalls == 0)
  }

  @Test func checkingThePathAgainKeepsTheLastGoodResultUntilTheNewOneArrives() async {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()
    #expect(model.step == .agents && model.pathCheck == .found)

    service.pausePathCheck = true
    model.back()
    await service.waitForPathCheck()
    #expect(model.pathCheck == .found)
    service.resolvePathCheck(.missing)
    while model.pathCheck == .found { await Task.yield() }
    #expect(model.pathCheck == .missing)
    #expect(service.pathChecks == 2)
  }

  @Test(arguments: [
    [ToolState.differs, .installed], [.installed, .notInstalled], [.differs, .differs],
  ])
  func toolsThatAreNotTheAppsWaitForReplaceTools(_ states: [ToolState]) async {
    let service = FakeSetupService()
    service.tools = zip(["kan", "kanban-hook"], states).map { ToolStatus(name: $0, state: $1) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()

    #expect(model.toolsNeedReplace)
    #expect(model.primaryTitle == "Replace Tools")
    #expect(model.skipTitle == "Skip")
    #expect(service.toolInstalls == 0)

    await model.primary()
    #expect(service.toolInstalls == 1)
    #expect(service.replaceRequests == [true])
    #expect(!model.toolsNeedReplace)
    #expect(model.primaryTitle == "Continue")
  }

  @Test func toolsThatCannotBeInstalledOfferNeitherAction() async {
    let service = FakeSetupService()
    service.tools = ["kan", "kanban-hook"].map { ToolStatus(name: $0, state: .blocked("Not in this build")) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()

    #expect(!model.primaryEnabled)
    #expect(model.skipTitle == "Skip")
  }

  @Test func aFailedReplaceStaysAReplace() async {
    let service = FakeSetupService()
    service.tools = ["kan", "kanban-hook"].map { ToolStatus(name: $0, state: .differs) }
    service.nextToolStatuses = ["kan", "kanban-hook"].map { ToolStatus(name: $0, state: .failed("disk full")) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()

    #expect(model.primaryTitle == "Replace Tools")
    #expect(service.replaceRequests == [true])
  }

  @Test(arguments: [AgentAvailability.notFound, .invalid, .connected])
  func unavailableAgentsAreNeverSelectedOrInstalled(_ availability: AgentAvailability) async {
    let service = FakeSetupService()
    service.agents[1] = FakeSetupService.agent(.codex, availability)
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)

    #expect(model.agents.map(\.agent) == [.claude, .codex])
    #expect(model.selected == [.claude])
    #expect(!model.isSelectable(.codex))
    model.toggle(.codex)
    model.toggle(.claude)
    #expect(model.selected.isEmpty)
    #expect(!model.primaryEnabled)
    await model.primary()
    await model.retry(.codex)
    #expect(model.step == .agents)
    #expect(service.hookInstalls.isEmpty)

    model.toggle(.claude)
    await model.primary()
    await model.primary()
    #expect(service.hookInstalls == [[.claude]])
    #expect(model.installResults?.map(\.agent) == [.claude])
  }

  @Test func queuedAgentsActivationsOnlyAdvanceToReview() async {
    let service = FakeSetupService()
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)

    let shown = model.primaryAction
    let first = Task { await model.primary(shown) }
    let second = Task { await model.primary(shown) }
    await first.value
    await second.value

    #expect(model.step == .review)
    #expect(service.hookInstalls.isEmpty)
  }

  @Test func backAfterInstallingClaudeOnlyOffersCodexForTheNextInstall() async throws {
    let service = FakeSetupService()
    let claudeResult = FakeSetupService.agent(.claude, .partial, changed: true)
    service.nextHookResults[.claude] = claudeResult
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    model.toggle(.codex)
    await model.primary()
    model.back()
    #expect(model.step == .agents)
    #expect(model.selected == [.claude])
    #expect(model.installResults == nil)
    await model.primary()
    await model.primary()
    #expect(model.installResults == [claudeResult])
    model.back()
    #expect(model.step == .agents)
    let claude = try #require(model.agents.first { $0.agent == .claude })
    #expect(claude.availability == .connected)
    #expect(
      claude.filePath == claudeResult.filePath && claude.displayPath == claudeResult.displayPath)
    #expect(!model.isSelectable(.claude))
    #expect(model.isSelectable(.codex))
    model.toggle(.claude)
    #expect(model.selected.isEmpty)

    model.toggle(.codex)
    await model.primary()
    #expect(model.step == .review)
    #expect(model.primaryTitle == "Install Hooks")
    #expect(model.installResults == nil)
    #expect(model.agents.filter { model.selected.contains($0.agent) }.map(\.agent) == [.codex])
    await model.primary()
    #expect(service.hookInstalls == [[.claude], [.codex]])
    #expect(model.installResults?.map(\.agent) == [.codex])

    await model.primary()
    model.skip()
    await settle(model)
    model.skip()
    #expect(model.step == .done)
    #expect(model.summary[1] == SummaryRow(label: "Claude Code", note: "Connected", mark: .ok))
    #expect(
      model.summary[2]
        == SummaryRow(label: "Codex", note: "Trust the hooks with /hooks", mark: .todo))
  }

  @Test func skippingEveryStepChangesNothing() async {
    let service = FakeSetupService()
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    #expect(model.step == .agents)
    #expect(service.toolInstalls == 0 && service.pathChecks == 0)

    await skipAgents(model)
    #expect(model.step == .notify)
    model.back()
    await settle(model)
    #expect(model.step == .workflow)
    model.back()
    #expect(model.step == .agents)
    await skipAgents(model)
    model.skip()
    #expect(model.step == .done)
    #expect(service.hookInstalls.isEmpty)
    #expect(service.instructionInstalls.isEmpty && service.instructionRemovals.isEmpty)
    #expect(service.notificationRequests == 0)
    #expect(
      model.summary == [
        SummaryRow(label: "Command-line tools", note: "Skipped", mark: .skipped),
        SummaryRow(label: "Claude Code", note: "Not connected", mark: .skipped),
        SummaryRow(label: "Codex", note: "Not connected", mark: .skipped),
        SummaryRow(label: "Agent workflow", note: "Not added", mark: .skipped),
        SummaryRow(label: "Notifications", note: "Not now", mark: .skipped),
      ])
  }

  @Test func doneShowsTheToolMissingAfterAPartialInstall() async {
    let service = FakeSetupService()
    service.nextToolStatuses = [
      ToolStatus(name: "kan", state: .installed),
      ToolStatus(name: "kanban-hook", state: .failed("Not in this build")),
    ]
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()
    model.skip()
    await skipAgents(model)
    model.skip()

    #expect(model.step == .done)
    #expect(
      model.summary.first
        == SummaryRow(label: "Command-line tools", note: "kanban-hook not installed", mark: .todo))
  }

  @Test(arguments: SetupStep.allCases)
  func setUpLaterFinishesOnce(_ step: SetupStep) async {
    let service = FakeSetupService()
    var outcomes: [SetupOutcome] = []
    let model = SetupModel(service: service) { outcomes.append($0) }
    if step.rawValue >= SetupStep.tools.rawValue { await model.primary() }
    if step.rawValue >= SetupStep.agents.rawValue { model.skip() }
    if step == .review { await model.primary() }
    if step == .workflow {
      model.skip()
      await settle(model)
    }
    if step == .notify || step == .done { await skipAgents(model) }
    if step == .done { model.skip() }
    #expect(model.step == step)

    model.setUpLater()
    model.setUpLater()
    #expect(outcomes == [.deferred])
  }

  @Test(arguments: [true, false])
  func hookFailureCanBeRetriedOrSkipped(_ retry: Bool) async throws {
    let service = FakeSetupService()
    let failure = FakeSetupService.agent(.codex, .invalid, error: "Invalid JSON")
    service.nextHookResults[.codex] = failure
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    await model.primary()
    await model.primary()
    #expect(service.hookInstalls == [[.claude, .codex]])
    #expect(model.primaryTitle == "Continue Without Codex")
    #expect(model.installResults?.last == failure)

    model.reveal(.codex)
    #expect(service.revealed == [failure.filePath])
    if retry {
      let claude = try #require(model.installResults?.first)
      service.nextHookResults.removeValue(forKey: .codex)
      var installing: Set<HookAgent> = []
      service.duringInstall = { installing = model.installingAgents }
      await model.retry(.claude)
      await model.retry(.codex)
      #expect(installing == [.codex] && model.installingAgents.isEmpty)
      #expect(service.hookInstalls == [[.claude, .codex], [.codex]])
      #expect(model.installResults?.first == claude)
      #expect(model.installResults?.last?.error == nil)
      #expect(model.primaryTitle == "Continue")
    }

    await model.primary()
    #expect(model.step == .workflow)
    model.skip()
    await settle(model)
    #expect(model.step == .notify)
    model.skip()
    #expect(model.step == .done)
    #expect(
      model.summary[2]
        == SummaryRow(
          label: "Codex", note: retry ? "Trust the hooks with /hooks" : "Not changed",
          mark: retry ? .todo : .skipped))
  }

  @Test(arguments: [NotificationAuthorization.on, .off])
  func decidedNotificationStatusContinuesWithoutRequesting(
    _ authorization: NotificationAuthorization
  ) async {
    let service = FakeSetupService()
    service.authorization = authorization
    service.agents[1] = FakeSetupService.agent(.codex, .connected)
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    await skipAgents(model)

    #expect(model.notifications == authorization)
    #expect(model.primaryTitle == "Continue")
    #expect(model.skipTitle == nil)
    if authorization == .off {
      model.openNotificationSettings()
      #expect(service.settingsOpens == 1)
    }
    await model.primary()
    #expect(model.step == .done)
    #expect(!model.notificationsAsked)
    #expect(service.notificationRequests == 0)
    #expect(model.summary[2] == SummaryRow(label: "Codex", note: "Connected", mark: .ok))
    #expect(
      model.summary.last
        == SummaryRow(
          label: "Notifications", note: authorization == .on ? "On" : "Off",
          mark: authorization == .on ? .ok : .skipped))
  }

  @Test func undecidedNotificationRequestKeepsTheOptionToAskAgain() async {
    let service = FakeSetupService()
    service.requestedAuthorization = .notDetermined
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    await skipAgents(model)

    await model.primary()
    #expect(service.notificationRequests == 1)
    #expect(model.notifications == .notDetermined)
    #expect(!model.notificationsAsked)
    #expect(model.primaryTitle == "Turn On Notifications")

    service.requestedAuthorization = .off
    await model.primary()
    #expect(service.notificationRequests == 2)
    #expect(model.notifications == .off)
    #expect(model.notificationsAsked)
    #expect(model.primaryTitle == "Continue")
  }

  @Test func notificationStatusRefreshesOnlyOnEnteringTheStep() async {
    let service = FakeSetupService()
    let model = SetupModel(service: service) { _ in }
    await toolsSkipped(model)
    #expect(service.notificationReads == 0)

    service.authorization = .off
    await skipAgents(model)
    #expect(model.notifications == .off)
    #expect(service.notificationReads == 1)

    model.openNotificationSettings()
    service.authorization = .on
    #expect(model.notifications == .off)
    #expect(service.notificationReads == 1)

    model.back()
    await settle(model)
    model.skip()
    await settle(model)
    #expect(model.notifications == .on)
    #expect(service.notificationReads == 2)
    await model.primary()
    #expect(model.step == .done)
    #expect(service.notificationReads == 2)
  }

  @Test func continueGoesToTheAgentWorkflowWhenEveryAgentIsAlreadyConnected() async {
    let service = FakeSetupService()
    service.agents = [
      FakeSetupService.agent(.claude, .connected), FakeSetupService.agent(.codex, .notFound),
    ]
    let model = SetupModel(service: service) { _ in }
    await model.load()
    await model.primary()
    model.skip()
    #expect(model.step == .agents)
    #expect(model.primaryEnabled)
    #expect(model.skipTitle == nil)

    await model.primary()
    #expect(model.step == .workflow)
    #expect(service.hookInstalls.isEmpty)
    model.back()
    #expect(model.step == .agents)
  }
}
