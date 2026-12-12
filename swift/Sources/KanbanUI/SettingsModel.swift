import AppKit
import Foundation
import KanbanBindings
import Observation

public enum AppAppearance: String, CaseIterable {
  case system, light, dark

  public var appearanceName: NSAppearance.Name? {
    switch self {
    case .system: nil
    case .light: .aqua
    case .dark: .darkAqua
    }
  }
}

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
  public var appearance: AppAppearance {
    didSet {
      defaults.set(appearance.rawValue, forKey: Self.appearanceKey)
      applyAppearance(appearance)
    }
  }

  static let appearanceKey = "appearance"
  private let service: any SetupService
  private let defaults: UserDefaults
  private let applyAppearance: @MainActor (AppAppearance) -> Void
  private var generation = 0
  // System Settings can change between two reads, so the read that started last decides what is shown.
  private var notificationReadsStarted = 0
  private var notificationsShownFrom = 0

  public init(
    service: any SetupService, dataDirectory: String, defaults: UserDefaults = .standard,
    applyAppearance: @escaping @MainActor (AppAppearance) -> Void = { _ in }
  ) {
    self.service = service
    self.dataDirectory = dataDirectory
    self.defaults = defaults
    self.applyAppearance = applyAppearance
    appearance = defaults.string(forKey: Self.appearanceKey).flatMap(AppAppearance.init(rawValue:)) ?? .system
    applyAppearance(appearance)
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
    let notificationRead = startNotificationRead()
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
    show(authorization, from: notificationRead)
    checking = false
  }

  /// Reads only the notification setting, which System Settings changes without telling Kanban.
  public func rereadNotifications() async {
    let read = startNotificationRead()
    show(await service.notificationAuthorization(), from: read)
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
    show(answer, from: startNotificationRead())
    requestingNotifications = false
  }

  public func openNotificationSettings() {
    service.openNotificationSettings()
  }

  public func revealDataDirectory() {
    service.reveal(dataDirectory)
  }

  private func startNotificationRead() -> Int {
    notificationReadsStarted += 1
    return notificationReadsStarted
  }

  private func show(_ authorization: NotificationAuthorization, from read: Int) {
    guard read > notificationsShownFrom else { return }
    notificationsShownFrom = read
    notifications = authorization
  }

  private func findings(_ level: HealthLevel) -> [HealthFinding] {
    report?.findings.filter { $0.level == level } ?? []
  }
}
