import AppKit
import KanbanBindings
import Testing

@testable import KanbanUI

private func tool(_ name: String, matches: Bool? = true, present: Bool = true) -> ToolHealth {
  ToolHealth(
    name: name, path: "/fixture/.kanban/bin/\(name)", present: present, executable: present,
    matchesApp: matches)
}

private func report(
  tools: [ToolHealth] = [tool("kan"), tool("kanban-hook")], findings: [HealthFinding] = []
) -> HealthReport {
  HealthReport(
    dataDir: "/fixture/data", dataDirExists: true,
    logFiles: [LogFileSize(name: "events.jsonl", bytes: 2048), LogFileSize(name: "events.1.jsonl", bytes: nil)],
    badEventLines: 0, badTaskLines: 0,
    agents: [
      AgentHealth(agent: .claude, configPath: "/fixture/.claude/settings.json", hookState: .connected, lastEventMs: 1_000),
      AgentHealth(agent: .codex, configPath: "/fixture/.codex/hooks.json", hookState: .notFound, lastEventMs: nil),
    ],
    tools: tools,
    path: PathHealth(source: "your login shell (fish)", binOnPath: true, kan: "/fixture/.kanban/bin/kan"),
    findings: findings)
}

private let differs = HealthFinding(level: .warning, code: "tool_differs_from_app", message: "kan differs")
private let note = HealthFinding(level: .info, code: "codex_trust_unknown", message: "Codex trust")

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct SettingsModelTests {
  @Test func appearanceDefaultsToSystemAndAppliesSavedSelectionsImmediately() throws {
    let suite = "kanban-settings-tests.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }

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

      let reopenedDefaults = try #require(UserDefaults(suiteName: suite))
      let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: reopenedDefaults)
      #expect(reopened.appearance == appearance)
    }
    #expect(applied == [.system, .light, .dark, .system])

    defaults.set("unknown", forKey: SettingsModel.appearanceKey)
    let reopened = SettingsModel(service: service, dataDirectory: "/fixture/data", defaults: defaults)
    #expect(reopened.appearance == .system)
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
    #expect(SettingsView.agentLine(health.agents[0], now: now) == "Connected · last event 2m ago")
    #expect(SettingsView.agentLine(health.agents[1], now: now) == "Not set up on this Mac")
    #expect(SettingsView.toolLine(tool("kan", matches: false)) == "Differs from this app")
    #expect(SettingsView.toolLine(tool("kan", present: false)) == "Missing")
    let installed = health.tools[0].path
    #expect(SettingsView.pathLine(health.path, installed: installed) == "kan is on PATH in your login shell (fish)")
    #expect(
      SettingsView.pathLine(
        PathHealth(source: "your login shell (fish)", binOnPath: true, kan: "/opt/old/.kanban/bin/kan"),
        installed: installed) == "/opt/old/.kanban/bin/kan runs as kan in your login shell (fish)")
    #expect(
      SettingsView.pathLine(PathHealth(source: "your login shell (zsh)", binOnPath: false, kan: nil), installed: installed)
        == "kan isn’t on PATH in your login shell (zsh)")
    #expect(SettingsView.pathLine(nil, installed: installed) == "Couldn’t read your login shell’s PATH")
    #expect(SettingsView.logLine(health.logFiles) == "events.jsonl 2 KB · events.1.jsonl none")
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
    while service.notificationReads == reads { await Task.yield() }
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
