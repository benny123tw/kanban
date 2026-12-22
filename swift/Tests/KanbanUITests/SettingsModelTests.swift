import AppKit
import KanbanBindings
import Testing

@testable import KanbanUI

func tool(_ name: String, matches: Bool? = true, present: Bool = true) -> ToolHealth {
  ToolHealth(
    name: name, path: "/fixture/.kanban/bin/\(name)", present: present, executable: present,
    matchesApp: matches)
}

private func agent(_ agent: HookAgent, _ state: HookState, lastEventMs: UInt64? = nil) -> AgentHealth {
  let path = agent == .claude ? "/fixture/.claude/settings.json" : "/fixture/.codex/hooks.json"
  return AgentHealth(agent: agent, configPath: path, hookState: state, lastEventMs: lastEventMs)
}

func report(
  tools: [ToolHealth] = [tool("kan"), tool("kanban-hook")],
  agents: [AgentHealth] = [agent(.claude, .connected, lastEventMs: 1_000), agent(.codex, .notFound)],
  findings: [HealthFinding] = []
) -> HealthReport {
  HealthReport(
    dataDir: "/fixture/data", dataDirExists: true,
    logFiles: [LogFileSize(name: "events.jsonl", bytes: 2048), LogFileSize(name: "events.1.jsonl", bytes: nil)],
    badEventLines: 0, badTaskLines: 0,
    agents: agents,
    tools: tools,
    path: PathHealth(source: "your login shell (fish)", kan: "/fixture/.kanban/bin/kan"),
    findings: findings)
}

private let differs = HealthFinding(level: .warning, code: "tool_differs_from_app", message: "kan differs")
private let repair = HealthFinding(level: .warning, code: "hooks_need_repair", message: "Codex hooks need repair")
private let note = HealthFinding(level: .info, code: "codex_trust_unknown", message: "Codex trust")

@MainActor
@Suite(.endsHangs)
struct SettingsModelTests {
  @Test func appearanceDefaultsToSystemAndAppliesSavedSelectionsImmediately() throws {
    let defaults = MemoryDefaults()

    let service = FakeSetupService()
    var applied: [AppAppearance] = []
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults) {
      applied.append($0)
    }
    #expect(settings.appearance == .system)
    #expect(applied == [.system])

    for appearance in [AppAppearance.light, .dark, .system] {
      settings.appearance = appearance
      #expect(applied.last == appearance)
      #expect(defaults.string(forKey: SettingsModel.appearanceKey) == appearance.rawValue)

      let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
      #expect(reopened.appearance == appearance)
    }
    #expect(applied == [.system, .light, .dark, .system])

    defaults.set("unknown", forKey: SettingsModel.appearanceKey)
    let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
    #expect(reopened.appearance == .system)
  }

  @Test func autoArchiveDefaultsToSevenDaysAndAppliesSavedSelections() throws {
    let defaults = MemoryDefaults()
    let service = FakeSetupService()
    var applied: [AutoArchive] = []
    let settings = SettingsModel(
      service: service, dataDirectory: "/fixture/data", defaults: defaults, applyAutoArchive: { applied.append($0) })
    #expect(settings.autoArchive == .sevenDays)
    #expect(settings.autoArchive.days == 7)
    #expect(applied == [.sevenDays])

    for setting in [AutoArchive.off, .oneDay, .thirtyDays] {
      settings.autoArchive = setting
      #expect(applied.last == setting)
      let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
      #expect(reopened.autoArchive == setting)
    }
    #expect(AutoArchive.off.days == nil)

    defaults.set(3, forKey: SettingsModel.autoArchiveKey)
    #expect(SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults).autoArchive == .sevenDays)
  }

  @Test func suggestionsAreOnUntilTheUserTurnsThemOff() throws {
    let defaults = MemoryDefaults()
    let board = try IssueBoard([])
    defer { board.directory.remove() }
    func open() -> SettingsModel {
      SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: defaults, board: board.model)
    }
    let settings = open()
    #expect(settings.suggestsIssues)
    settings.suggestsIssues = false
    #expect(!open().suggestsIssues)
    settings.suggestsIssues = true
    #expect(open().suggestsIssues)
    #expect(board.service.calls == [true, false, false, true, true].map(FakeIssueService.Call.suggest))
  }

  @Test func appearanceMapsToAppKit() {
    #expect(AppAppearance.system.appearanceName == nil)
    #expect(AppAppearance.light.appearanceName == .aqua)
    #expect(AppAppearance.dark.appearanceName == .darkAqua)
  }

  @Test func refreshReadsTheReportAndNotificationsWithoutAskingForPermission() async {
    let service = FakeSetupService()
    service.health = .report(report(findings: [differs, note]))
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")

    #expect(settings.health == .checking)
    await settings.refresh()

    #expect(service.healthReads == ["/fixture/data"])
    #expect(service.notificationReads == 1)
    #expect(service.notificationRequests == 0)
    #expect(settings.notifications == .notDetermined)
    #expect(settings.warnings == [differs])
    #expect(settings.notes == [note])
    #expect(!settings.checking)
    #expect(settings.checkedAt != nil)
  }

  @Test func theSidebarSummarizesTheLastCheck() async {
    let service = FakeSetupService()
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    func expectStatus(_ line: String, alert: Bool, title: String, sourceLocation: SourceLocation = #_sourceLocation) {
      #expect(settings.status.sidebarLine == line, sourceLocation: sourceLocation)
      #expect(settings.status.isAlert == alert, sourceLocation: sourceLocation)
      #expect(settings.status.title == title, sourceLocation: sourceLocation)
    }
    expectStatus("Checking…", alert: false, title: "Checking hooks, tools, and logs…")

    service.health = .report(report())
    await settings.refresh()
    expectStatus("1 agent connected", alert: false, title: "Everything is connected")

    service.health = .report(report(agents: [agent(.claude, .connected), agent(.codex, .connected)]))
    await settings.refresh()
    expectStatus("2 agents connected", alert: false, title: "Everything is connected")

    service.health = .report(report(agents: [agent(.claude, .notFound), agent(.codex, .notFound)], findings: [note]))
    await settings.refresh()
    expectStatus("No agents connected", alert: false, title: "No agents are connected")

    service.health = .report(report(findings: [repair, note]))
    await settings.refresh()
    expectStatus("1 problem", alert: true, title: "Codex hooks need repair")

    service.health = .report(report(findings: [repair, differs, note]))
    await settings.refresh()
    expectStatus("2 problems", alert: true, title: "Codex hooks need repair")

    service.summary = ToolsSummary(line: "Differ from this app.", needsReplace: true)
    await settings.refresh()
    expectStatus("Tools need an update", alert: true, title: "The installed tools don’t match this app")

    service.health = .failed("data directory must be a valid absolute path")
    await settings.refresh()
    expectStatus("Check failed", alert: true, title: "The health check could not run")
  }

  @Test func settingsReopensOnThePaneLastShown() throws {
    let defaults = MemoryDefaults()
    let service = FakeSetupService()
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
    #expect(settings.history.current == .general)

    settings.history.visit(.shortcuts)
    settings.history.visit(.agentsAndTools)
    settings.history.goBack()
    let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
    #expect(reopened.history.current == .shortcuts)
    #expect(!reopened.history.canGoBack)
    #expect(!reopened.history.canGoForward)

    defaults.set("unknown", forKey: SettingsModel.paneKey)
    let unknown = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
    #expect(unknown.history.current == .general)
  }

  @Test func aCheckReadsTheEventLogSizeWithItsArchives() async throws {
    let directory = try TemporaryDirectory()
    defer { directory.remove() }
    try directory.write("events.jsonl", bytes: 1_000)
    try directory.write(archiveName(1), bytes: 4_000)
    let service = FakeSetupService()
    service.health = .report(report())
    let settings = SettingsModel(service: service, dataDirectory: directory.url.path)
    #expect(settings.eventLogBytes == nil)

    await settings.refresh()
    #expect(settings.eventLogBytes == 5_000)

    try directory.write("events.1.jsonl", bytes: 2_000)
    await settings.refresh()
    #expect(settings.eventLogBytes == 7_000)

    let healthReads = service.healthReads.count
    try directory.write("events.jsonl", bytes: 3_000)
    await settings.rereadEventLog()
    #expect(settings.eventLogBytes == 9_000)
    #expect(service.healthReads.count == healthReads)
  }

  @Test func aFailedCheckShowsItsMessage() async {
    let service = FakeSetupService()
    service.health = .failed("data directory must be a valid absolute path")
    let settings = SettingsModel(service: service, dataDirectory: "")

    await settings.refresh()

    #expect(settings.health == .failed("data directory must be a valid absolute path"))
    #expect(settings.report == nil)
    #expect(!settings.offersReplace)
  }

  @Test(arguments: [false, true])
  func replaceIsOfferedOnlyWhenTheToolsWaitForIt(needsReplace: Bool) async {
    let service = FakeSetupService()
    service.health = .report(report(tools: [tool("kan", present: false), tool("kanban-hook")]))
    service.summary = ToolsSummary(line: "", needsReplace: needsReplace)
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")

    await settings.refresh()

    #expect(settings.offersReplace == needsReplace)
    #expect(service.toolInstalls == 0)
  }

  @Test func replacingCopiesTheToolsAndChecksAgain() async {
    let service = FakeSetupService()
    service.health = .report(report(tools: [tool("kan", matches: false), tool("kanban-hook")]))
    service.summary = ToolsSummary(line: "", needsReplace: true)
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()
    #expect(settings.offersReplace)

    service.health = .report(report())
    service.summary = ToolsSummary(line: "", needsReplace: false)
    service.nextToolStatuses = [
      ToolStatus(name: "kan", state: .installed),
      ToolStatus(name: "kanban-hook", state: .failed("Not in this build")),
    ]
    await settings.replaceTools()

    #expect(service.toolInstalls == 1)
    #expect(service.replaceRequests == [true])
    #expect(service.healthReads.count == 2)
    #expect(settings.replaceErrors == ["kanban-hook: Not in this build"])
    #expect(!settings.offersReplace)

    service.nextToolStatuses = nil
    await settings.replaceTools()
    #expect(settings.replaceErrors.isEmpty)
    #expect(!settings.replacing)
  }

  @Test func notificationsAreRequestedOnlyWhenNeverAsked() async {
    let service = FakeSetupService()
    service.health = .report(report())
    service.authorization = .off
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()

    await settings.turnOnNotifications()
    #expect(service.notificationRequests == 0)

    service.authorization = .notDetermined
    await settings.refresh()
    await settings.turnOnNotifications()
    #expect(service.notificationRequests == 1)
    #expect(settings.notifications == .on)

    settings.openNotificationSettings()
    settings.revealDataDirectory()
    #expect(service.settingsOpens == 1)
    #expect(service.revealed == ["/fixture/data"])
  }

  @Test func rowsDescribeAgentsToolsAndPath() {
    let now: UInt64 = 121_000
    let health = report()
    #expect(AgentsToolsSettingsView.agentLine(health.agents[0], now: now) == "Connected · last event 2m ago")
    #expect(AgentsToolsSettingsView.agentLine(health.agents[1], now: now) == "Not set up on this Mac")
    #expect(AgentsToolsSettingsView.toolLine(tool("kan", matches: false)) == "Differs from this app")
    #expect(AgentsToolsSettingsView.toolLine(tool("kan", present: false)) == "Missing")
    let installed = health.tools[0].path
    #expect(
      AgentsToolsSettingsView.pathLine(health.path, installed: installed) == "kan is on PATH in your login shell (fish)")
    #expect(
      AgentsToolsSettingsView.pathLine(
        PathHealth(source: "your login shell (fish)", kan: "/opt/old/.kanban/bin/kan"),
        installed: installed) == "/opt/old/.kanban/bin/kan runs as kan in your login shell (fish)")
    #expect(
      AgentsToolsSettingsView.pathLine(
        PathHealth(source: "your login shell (zsh)", kan: nil), installed: installed)
        == "kan isn’t on PATH in your login shell (zsh)")
    #expect(AgentsToolsSettingsView.pathLine(nil, installed: installed) == "Couldn’t read your login shell’s PATH")
    #expect(AgentsToolsSettingsView.logLine(health.logFiles) == "events.jsonl 2 KB · events.1.jsonl none")
  }

  @Test func eachStateOfTheInstructionsHasItsOwnWords() {
    let shadowed = InstructionsWarning(notLoaded: true, message: "AGENTS.override.md is not empty")
    let duplicate = InstructionsWarning(notLoaded: false, message: "CLAUDE.md also has `kan claim`")
    let cases: [(AgentInstructions, String, problem: Bool)] = [
      (FakeSetupService.instructions(.codex, .notFound), "Not set up on this Mac", false),
      (FakeSetupService.instructions(.codex, .notAdded), "Not added", false),
      (FakeSetupService.instructions(.codex, .notAdded, warnings: [shadowed]), "Not added", false),
      (FakeSetupService.instructions(.codex, .added), "Added", false),
      (FakeSetupService.instructions(.codex, .added, warnings: [duplicate]), "Added", false),
      (FakeSetupService.instructions(.codex, .added, warnings: [shadowed]), "Not loaded", true),
      (FakeSetupService.instructions(.codex, .updateAvailable), "Update available", false),
      (FakeSetupService.instructions(.codex, .updateAvailable, warnings: [shadowed]), "Not loaded", true),
      (FakeSetupService.instructions(.codex, .edited), "Edited by you", false),
      (FakeSetupService.instructions(.codex, .conflict), "Needs review", true),
      (FakeSetupService.instructions(.codex, .conflict, change: .adopt), "Added by you", false),
      (FakeSetupService.instructions(.codex, .invalid), "Can’t read", true),
    ]
    for (agent, label, problem) in cases {
      #expect(agent.status.label == label)
      #expect(agent.status.isProblem == problem, "\(label)")
    }
  }

  @Test func instructionsAreReadWithEachCheckAndNeverChangeItsResult() async {
    let service = FakeSetupService()
    service.health = .report(report())
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()
    let line = settings.status.sidebarLine
    #expect(settings.workflow.status?.agents.map(\.status) == [.notAdded, .notAdded])

    service.workflow[0] = FakeSetupService.instructions(.claude, .invalid, message: "not UTF-8")
    service.workflow[1] = FakeSetupService.instructions(.codex, .updateAvailable)
    await settings.refresh()
    #expect(settings.workflow.status?.agents.map(\.status) == [.unreadable, .updateAvailable])
    #expect(settings.status.sidebarLine == line && !settings.status.isAlert)
    #expect(service.instructionInstalls.isEmpty && service.instructionRemovals.isEmpty)
  }

  @Test(arguments: [InstructionsChangeKind.add, .update, .adopt])
  func aRowAppliesItsChangeAndCanBeRemovedAgain(_ kind: InstructionsChangeKind) async throws {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    let state: InstructionsState = kind == .add ? .notAdded : kind == .update ? .updateAvailable : .conflict
    service.workflow[1] = FakeSetupService.instructions(.codex, state, change: .adopt, token: "shown")
    let workflow = SettingsModel(service: service, dataDirectory: "/fixture/data").workflow
    await workflow.read()
    let shown = try #require(workflow.changeable.last)
    #expect(shown.change?.kind == kind)

    await workflow.apply([shown])
    #expect(service.instructionInstalls.map(\.agent) == [.codex] && service.instructionInstalls.map(\.token) == ["shown"])
    #expect(workflow.outcomes == [.codex: .installed(kind, backup: nil)])
    #expect(workflow.status?.agents.map(\.status) == [.notAdded, .added])

    await workflow.remove(try #require(workflow.status?.agents.last))
    #expect(service.instructionRemovals.map(\.agent) == [.codex])
    #expect(workflow.outcomes == [.codex: .removed(backup: nil)])
    #expect(workflow.status?.agents.map(\.status) == [.notAdded, .notAdded])
  }

  @Test func aFailedRemovalKeepsTheTextAndSaysWhy() async {
    let service = FakeSetupService()
    service.workflow[0] = FakeSetupService.instructions(.claude, .added)
    service.nextInstructionErrors[.claude] = "permission denied"
    let workflow = SettingsModel(service: service, dataDirectory: "/fixture/data").workflow
    await workflow.remove(service.workflow[0])
    #expect(workflow.outcomes == [.claude: .failed("permission denied", backup: nil, removing: true)])
    #expect(workflow.status?.agents.first?.status == .added)
    workflow.forgetOutcome(of: .claude)
    #expect(workflow.outcomes.isEmpty)
  }

  /// The sheet can show another profile by the time the user answers the dialog.
  @Test func aRemovalStaysWithTheTextThatTheUserConfirmed() async throws {
    let service = FakeSetupService()
    service.workflow[1] = FakeSetupService.instructions(.codex, .added, token: "confirmed")
    let workflow = SettingsModel(service: service, dataDirectory: "/fixture/data").workflow
    await workflow.read()
    let confirmed = try #require(workflow.status?.agents.last)

    service.workflow[1] = FakeSetupService.instructions(.codex, .added, token: "another profile")
    await workflow.read()
    service.nextInstructionErrors[.codex] = "changed since the preview"
    await workflow.remove(confirmed)
    #expect(service.instructionRemovals.map(\.token) == ["confirmed"])
    #expect(workflow.outcomes == [.codex: .failed("changed since the preview", backup: nil, removing: true)])
    #expect(workflow.status?.agents.last?.installed?.token == "another profile")

    await workflow.remove(FakeSetupService.instructions(.claude, .edited))
    #expect(service.instructionRemovals.count == 1)
  }

  @Test func theSheetSaysWhatHappenedAndWhatRemovingDoes() {
    #expect(InstructionsSheet.result(.installed(.add, backup: nil)) == "Added.")
    #expect(InstructionsSheet.result(.installed(.update, backup: "~/b")) == "Updated. The backup is ~/b.")
    #expect(InstructionsSheet.result(.installed(.adopt, backup: nil)) == "Adopted.")
    #expect(InstructionsSheet.result(.removed(backup: "~/b")) == "Removed. The backup is ~/b.")
    #expect(InstructionsSheet.result(.failed("no", backup: nil)) == nil)

    let claude = InstructionsSheet.removal(of: FakeSetupService.instructions(.claude, .added))
    #expect(claude.contains("deletes ~/.claude/rules/kanban.md") && claude.contains("no backup"))
    let codex = InstructionsSheet.removal(of: FakeSetupService.instructions(.codex, .added))
    #expect(codex.contains("its block from ~/.codex/AGENTS.md") && codex.contains("saves a backup"))
  }

  @Test func rereadingNotificationsFollowsSystemSettingsWithoutACheck() async {
    let service = FakeSetupService()
    service.health = .report(report())
    service.authorization = .off
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()
    #expect(settings.notifications == .off)
    let healthReads = service.healthReads.count

    service.authorization = .on
    await settings.rereadNotifications()

    #expect(settings.notifications == .on)
    #expect(service.healthReads.count == healthReads)
    #expect(!settings.checking)
  }

  @Test func aRefreshDoesNotUndoANewerReread() async {
    let service = FakeSetupService()
    service.health = .report(report())
    service.authorization = .off
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()

    service.pauseHealth = true
    let reads = service.notificationReads
    let refresh = Task { await settings.refresh() }
    await service.waitForHealth()
    #expect(await eventually { service.notificationReads > reads })
    service.authorization = .on
    await settings.rereadNotifications()
    #expect(settings.notifications == .on)
    service.resumeHealth()
    await refresh.value

    #expect(settings.notifications == .on)
    #expect(!settings.checking)
  }

  @Test func anOlderRereadDoesNotUndoANewerRefresh() async {
    let service = FakeSetupService()
    service.health = .report(report())
    service.authorization = .off
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()

    service.pauseNotificationRead = true
    let reread = Task { await settings.rereadNotifications() }
    await service.waitForNotificationRead()
    service.pauseNotificationRead = false
    service.authorization = .on
    await settings.refresh()
    #expect(settings.notifications == .on)
    service.resumeNotificationRead()
    await reread.value

    #expect(settings.notifications == .on)
  }

  @Test func aPermissionAnsweredDuringARefreshIsNotOverwritten() async {
    let service = FakeSetupService()
    service.health = .report(report())
    let settings = SettingsModel(service: service, dataDirectory: "/fixture/data")
    await settings.refresh()
    #expect(settings.notifications == .notDetermined)

    service.pauseHealth = true
    let refresh = Task { await settings.refresh() }
    await service.waitForHealth()
    await settings.turnOnNotifications()
    #expect(settings.notifications == .on)
    service.resumeHealth()
    await refresh.value

    #expect(settings.notifications == .on)
    #expect(!settings.checking)
  }
}
