import Foundation
import KanbanBindings
import Observation

@MainActor @Observable
public final class SettingsModel {
  public enum Health: Equatable {
    case checking
    case ready(HealthReport)
    case failed(String)
  }

  public private(set) var health: Health = .checking
  public private(set) var notifications: NotificationAuthorization?
  public private(set) var tools: ToolsSummary?
  public private(set) var checking = false
  public private(set) var replacing = false
  public private(set) var replaceErrors: [String] = []
  public private(set) var requestingNotifications = false
  public let dataDirectory: String

  private let service: any SetupService
  private var generation = 0
  private var notificationChanges = 0

  public init(service: any SetupService, dataDirectory: String) {
    self.service = service
    self.dataDirectory = dataDirectory
  }

  public var report: HealthReport? {
    if case .ready(let report) = health { report } else { nil }
  }

  public var warnings: [HealthFinding] { findings(.warning) }
  public var notes: [HealthFinding] { findings(.info) }

  public var offersReplace: Bool {
    tools?.needsReplace == true
  }

  /// Reads the report and the notification setting; it never asks for notification permission.
  public func refresh() async {
    generation += 1
    let current = generation
    let notificationsBefore = notificationChanges
    checking = true
    async let health = service.healthReport(dataDirectory: dataDirectory)
    async let notifications = service.notificationAuthorization()
    async let tools = service.toolsSummary()
    let (check, authorization, summary) = await (health, notifications, tools)
    guard current == generation else { return }
    self.tools = summary
    switch check {
    case .report(let report): self.health = .ready(report)
    case .failed(let message): self.health = .failed(message)
    }
    // A permission answered or reread while this read was in flight is newer than what it sampled.
    if notificationsBefore == notificationChanges { self.notifications = authorization }
    checking = false
  }

  /// Reads only the notification setting, which System Settings changes without telling Kanban.
  public func rereadNotifications() async {
    let notificationsBefore = notificationChanges
    let authorization = await service.notificationAuthorization()
    guard notificationsBefore == notificationChanges else { return }
    notificationChanges += 1
    notifications = authorization
  }

  public func replaceTools() async {
    guard !replacing else { return }
    replacing = true
    replaceErrors = []
    let results = await service.installTools(replace: true)
    replaceErrors = results.compactMap { tool in
      if case .failed(let message) = tool.state { "\(tool.name): \(message)" } else { nil }
    }
    replacing = false
    await refresh()
  }

  public func turnOnNotifications() async {
    guard notifications == .notDetermined, !requestingNotifications else { return }
    requestingNotifications = true
    let answer = await service.requestNotifications()
    notificationChanges += 1
    notifications = answer
    requestingNotifications = false
  }

  public func openNotificationSettings() {
    service.openNotificationSettings()
  }

  public func revealDataDirectory() {
    service.reveal(dataDirectory)
  }

  private func findings(_ level: HealthLevel) -> [HealthFinding] {
    report?.findings.filter { $0.level == level } ?? []
  }
}
