import AppKit
import Foundation
import KanbanBindings
import Observation

public enum AppAppearance: String, CaseIterable {
  case system, light, dark

  var title: String {
    switch self {
    case .system: "Auto"
    case .light: "Light"
    case .dark: "Dark"
    }
  }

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
  private(set) var checkedAt: Date?
  /// The event log's size on disk, archives included. Nil until read, or when the data folder can't be listed.
  private(set) var eventLogBytes: UInt64?
  public let dataDirectory: String
  public var appearance: AppAppearance {
    didSet {
      defaults.set(appearance.rawValue, forKey: Self.appearanceKey)
      applyAppearance(appearance)
    }
  }

  var history: PaneHistory {
    didSet { defaults.set(history.current.rawValue, forKey: Self.paneKey) }
  }

  static let appearanceKey = "appearance"
  static let paneKey = "settingsPane"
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
    history = PaneHistory(defaults.string(forKey: Self.paneKey).flatMap(SettingsPane.init(rawValue:)) ?? .general)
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

  var status: HealthStatus {
    switch health {
    case .checking: .checking
    case .failed(let message): .failed(message)
    case .ready(let report):
      if offersReplace {
        .toolsDiffer
      } else if !warnings.isEmpty {
        .problems(warnings)
      } else {
        .healthy(connectedAgents: report.agents.count { $0.hookState == .connected })
      }
    }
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
    async let eventLog = EventLog.bytes(in: dataDirectory)
    let (check, authorization, summary, eventLogBytes) = await (health, notifications, tools, eventLog)
    guard current == generation else { return }
    self.tools = summary
    self.eventLogBytes = eventLogBytes
    checkedAt = Date()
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

/// What Agents & Tools says about the last health check, in the sidebar and atop its pane.
enum HealthStatus: Equatable {
  case checking
  case failed(String)
  /// The installed tools wait for Replace Tools.
  case toolsDiffer
  /// The report's warnings, never empty.
  case problems([HealthFinding])
  case healthy(connectedAgents: Int)

  var sidebarLine: String {
    switch self {
    case .checking: "Checking…"
    case .failed: "Check failed"
    case .toolsDiffer: "Tools need an update"
    case .problems(let warnings): warnings.count == 1 ? "1 problem" : "\(warnings.count) problems"
    case .healthy(let connected):
      switch connected {
      case 0: "No agents connected"
      case 1: "1 agent connected"
      default: "\(connected) agents connected"
      }
    }
  }

  var isAlert: Bool {
    switch self {
    case .failed, .toolsDiffer, .problems: true
    case .checking, .healthy: false
    }
  }

  var title: String {
    switch self {
    case .checking: "Checking hooks, tools, and logs…"
    case .failed: "The health check could not run"
    case .toolsDiffer: "The installed tools don’t match this app"
    case .problems(let warnings): warnings[0].message
    case .healthy(let connected): connected == 0 ? "No agents are connected" : "Everything is connected"
    }
  }
}

enum EventLog {
  /// The current and rotated logs and the archives that compaction writes. The names follow
  /// kanban-core's `paths::EVENTS_FILE`, `paths::EVENTS_ROTATED_FILE`, and `archive::PREFIX`.
  static func contains(_ fileName: String) -> Bool {
    fileName == "events.jsonl" || fileName == "events.1.jsonl"
      || (fileName.hasPrefix("events.archive-") && fileName.hasSuffix(".jsonl"))
  }

  /// Nil when the folder can't be listed.
  static func bytes(in directory: String) async -> UInt64? {
    await runBlocking {
      let keys: Set<URLResourceKey> = [.isRegularFileKey, .fileSizeKey]
      guard
        let files = try? FileManager.default.contentsOfDirectory(
          at: URL(fileURLWithPath: directory, isDirectory: true), includingPropertiesForKeys: Array(keys))
      else { return nil }
      return files.filter { contains($0.lastPathComponent) }.reduce(0) { total, file in
        guard let values = try? file.resourceValues(forKeys: keys), values.isRegularFile == true else { return total }
        return total + UInt64(values.fileSize ?? 0)
      }
    }
  }
}
