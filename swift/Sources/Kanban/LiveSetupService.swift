import AppKit
import Darwin
import Foundation
import KanbanBindings
import KanbanUI
import Synchronization

final class LiveSetupService: SetupService {
  private static let toolNames = ["kan", "kanban-hook"]
  private static let agents: [HookAgent] = [.claude, .codex]
  private static let invalidHomeMessage = "KANBAN_SETUP_HOME must be an absolute path"
  private static let configMarker = "KANBAN-SETUP"
  private static let worker = DispatchQueue(label: "kanban.setup", qos: .userInitiated)
  private static let shellPath: String? = {
    guard let user = getpwuid(getuid()), let shell = user.pointee.pw_shell else { return nil }
    return String(cString: shell)
  }()

  private let home: String?
  private let isolatedHome: Bool
  private let sandbox: DevSandbox?
  private let sourceDir: String
  private let environment: [String: String]
  private let notifications: SystemNotifications
  private let cachedOverrides = Mutex<ConfigOverrides?>(nil)

  init(
    notifications: SystemNotifications,
    environment: [String: String] = ProcessInfo.processInfo.environment,
    sandbox: DevSandbox? = nil
  ) {
    self.sandbox = sandbox
    if let sandbox {
      isolatedHome = true
      home = sandbox.setupHome.path
    } else if let override = environment["KANBAN_SETUP_HOME"] {
      isolatedHome = true
      home = Self.absolutePath(override).map {
        URL(fileURLWithPath: $0, isDirectory: true).standardizedFileURL
          .resolvingSymlinksInPath().path
      }
    } else {
      isolatedHome = false
      home = FileManager.default.homeDirectoryForCurrentUser.path
    }
    sourceDir = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers").path
    self.environment = environment
    self.notifications = notifications
  }

  func toolStatus() async -> [ToolStatus] {
    guard let home else { return Self.toolNames.map { ToolStatus(name: $0, state: .notInstalled) } }
    return await runBlocking { [sandbox] in
      do {
        try sandbox?.checkSetupDestinations()
      } catch {
        return Self.toolNames.map { ToolStatus(name: $0, state: .failed(error.localizedDescription)) }
      }
      let bin = URL(fileURLWithPath: home, isDirectory: true).appendingPathComponent(".kanban/bin")
      return Self.toolNames.map { name in
        let path = bin.appendingPathComponent(name).path
        var isDirectory: ObjCBool = false
        let installed =
          FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory)
          && !isDirectory.boolValue && FileManager.default.isExecutableFile(atPath: path)
        return ToolStatus(name: name, state: installed ? .installed : .notInstalled)
      }
    }
  }

  func installTools() async -> [ToolStatus] {
    guard let home else {
      return Self.toolNames.map { ToolStatus(name: $0, state: .failed(Self.invalidHomeMessage)) }
    }
    return await runBlocking { [self] in
      do {
        try sandbox?.checkSetupDestinations()
        return try KanbanBindings.installTools(sourceDir: sourceDir, home: home).map { result in
          let name = (result.filePath as NSString).lastPathComponent
          let state: ToolState =
            switch result.state {
            case .installed, .same: .installed
            case .missingSource: .failed("Not in this build")
            case nil: .failed(result.error ?? "Could not install \(name)")
            }
          return ToolStatus(name: name, state: state)
        }
      } catch {
        let message = BoardModel.message(for: error)
        return Self.toolNames.map { ToolStatus(name: $0, state: .failed(message)) }
      }
    }
  }

  func loginShell() async -> LoginShell {
    await runBlocking { Self.loginShell(from: Self.shellPath ?? "") }
  }

  func checkPath() async -> PathCheck {
    guard let home else { return .failed }
    if sandbox != nil {
      return Self.searchPath(environment["PATH"] ?? "", for: "kan") ? .found : .missing
    }
    return await runBlocking { [self] in
      guard let status = runShell("command -v kan", home: home, output: FileHandle.nullDevice)
      else {
        return .failed
      }
      return status == 0 ? .found : .missing
    }
  }

  func agentStatus() async -> [AgentSetup] {
    guard let home else { return Self.agents.map(Self.invalidHomeAgent) }
    return await runBlocking { [self] in
      let overrides = configOverrides(home: home)
      do {
        try sandbox?.checkSetupDestinations()
        return try hookStatus(
          home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex
        )
        .map { Self.agentSetup($0, home: home, changed: false) }
      } catch {
        let message = BoardModel.message(for: error)
        return Self.agents.map {
          Self.failedAgent($0, home: home, overrides: overrides, message: message)
        }
      }
    }
  }

  func installHooks(_ agents: [HookAgent]) async -> [AgentSetup] {
    guard let home else { return agents.map(Self.invalidHomeAgent) }
    return await runBlocking { [self] in
      let overrides = configOverrides(home: home)
      do {
        try sandbox?.checkSetupDestinations()
        return try KanbanBindings.installHooks(
          home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex, agents: agents
        ).map { Self.agentSetup($0.status, home: home, changed: $0.changed) }
      } catch {
        let message = BoardModel.message(for: error)
        return agents.map {
          Self.failedAgent($0, home: home, overrides: overrides, message: message)
        }
      }
    }
  }

  func healthReport(dataDirectory: String) async -> HealthCheck {
    guard let home else { return .failed(Self.invalidHomeMessage) }
    return await runBlocking { [self] in
      do {
        try sandbox?.checkSetupDestinations()
      } catch {
        return .failed(error.localizedDescription)
      }
      // Settings shows Checking… meanwhile, and a login shell started right after launch can take longer than 3 s.
      let probed = probeVariables(["CLAUDE_CONFIG_DIR", "CODEX_HOME", "PATH"], home: home, timeout: .seconds(10))
      let overrides: ConfigOverrides
      if isolatedHome {
        overrides = ConfigOverrides()
      } else if let probed {
        overrides = ConfigOverrides(claude: Self.absolutePath(probed[0]), codex: Self.absolutePath(probed[1]))
        cachedOverrides.withLock { $0 = overrides }
      } else {
        overrides = configOverrides(home: home)
      }
      let shell = Self.loginShell(from: Self.shellPath ?? "")
      let shellName = if case .other(let name) = shell { name } else { "\(shell)" }
      let appTools =
        FileManager.default.isExecutableFile(atPath: (sourceDir as NSString).appendingPathComponent("kan"))
        ? sourceDir : nil
      do {
        let report = try KanbanBindings.healthReport(
          home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex,
          dataDir: dataDirectory, appTools: appTools,
          path: probed?[2],
          pathSource: "your login shell (\(shellName))")
        return .report(Self.displayReport(report, home: home))
      } catch {
        return .failed(BoardModel.message(for: error))
      }
    }
  }

  func notificationAuthorization() async -> NotificationAuthorization {
    await notifications.authorization()
  }

  func requestNotifications() async -> NotificationAuthorization {
    await notifications.requestAuthorization()
  }

  @MainActor func openNotificationSettings() {
    if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension")
    {
      NSWorkspace.shared.open(url)
    }
  }

  @MainActor func reveal(_ absolutePath: String) {
    guard home != nil else { return }
    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: absolutePath)])
  }

  /// Shortens the setup home to `~` in what Settings shows; the home may be an isolated test home.
  static func displayReport(_ report: HealthReport, home: String) -> HealthReport {
    let prefix = home.hasSuffix("/") ? home : home + "/"
    // Only a path that starts at the home counts, not one that merely contains it.
    let startOfPath = try? NSRegularExpression(
      pattern: "(^|(?<=[\\s(]))" + NSRegularExpression.escapedPattern(for: prefix))
    var report = report
    report.findings = report.findings.map { finding in
      let message = finding.message
      let shown =
        startOfPath?.stringByReplacingMatches(
          in: message, range: NSRange(message.startIndex..., in: message), withTemplate: "~/") ?? message
      return HealthFinding(level: finding.level, code: finding.code, message: shown)
    }
    report.agents = report.agents.map {
      var agent = $0
      agent.configPath = displayPath($0.configPath, home: home)
      return agent
    }
    report.tools = report.tools.map {
      var tool = $0
      tool.path = displayPath($0.path, home: home)
      return tool
    }
    report.path = report.path.map {
      var path = $0
      path.kan = $0.kan.map { displayPath($0, home: home) }
      return path
    }
    return report
  }

  /// Kanban Dev checks the PATH it was launched with, since it never starts a login shell.
  static func searchPath(_ path: String, for name: String) -> Bool {
    path.split(separator: ":").contains { directory in
      directory.hasPrefix("/")
        && FileManager.default.isExecutableFile(atPath: (String(directory) as NSString).appendingPathComponent(name))
    }
  }

  static func loginShell(from path: String) -> LoginShell {
    switch (path as NSString).lastPathComponent {
    case "zsh": .zsh
    case "bash": .bash
    case "fish": .fish
    case let name: .other(name)
    }
  }

  static func displayPath(_ path: String, home: String) -> String {
    let prefix = home.hasSuffix("/") ? home : home + "/"
    guard path.hasPrefix(prefix) else { return path }
    return "~/" + path.dropFirst(prefix.count)
  }

  static func absolutePath(_ path: String?) -> String? {
    guard let path, path.hasPrefix("/"), !path.utf8.contains(0) else { return nil }
    return path
  }

  static func probeArguments(for shell: LoginShell, command: String) -> [String] {
    [shell == .zsh ? "-lic" : "-lc", command]
  }

  private func configOverrides(home: String) -> ConfigOverrides {
    guard !isolatedHome else { return ConfigOverrides() }
    return cachedOverrides.withLock { cached in
      if let cached { return cached }
      guard let overrides = probeConfigOverrides(home: home) else { return ConfigOverrides() }
      cached = overrides
      return overrides
    }
  }

  private func probeConfigOverrides(home: String) -> ConfigOverrides? {
    probeVariables(["CLAUDE_CONFIG_DIR", "CODEX_HOME"], home: home).map {
      ConfigOverrides(claude: Self.absolutePath($0[0]), codex: Self.absolutePath($0[1]))
    }
  }

  /// The values of `names` in the login shell, which can differ from the app's launchd environment.
  private func probeVariables(
    _ names: [String], home: String, timeout: DispatchTimeInterval = .seconds(3)
  ) -> [String]? {
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(
      "kanban-setup-\(UUID())")
    guard
      FileManager.default.createFile(
        atPath: file.path, contents: nil, attributes: [.posixPermissions: 0o600])
    else { return nil }
    defer { try? FileManager.default.removeItem(at: file) }
    guard let output = try? FileHandle(forUpdating: file) else { return nil }
    defer { try? output.close() }

    let formats = String(repeating: "%s\\0", count: names.count)
    let values = names.map { "\"$\($0)\"" }.joined(separator: " ")
    let command = "printf '\\0\(Self.configMarker)\\0\(formats)' \(values)"
    guard runShell(command, home: home, output: output, timeout: timeout) == 0 else { return nil }
    do {
      let size = try output.seekToEnd()
      try output.seek(toOffset: size > 64 * 1024 ? size - 64 * 1024 : 0)
      guard let data = try output.readToEnd() else { return nil }
      return Self.parseProbe(data, count: names.count)
    } catch {
      return nil
    }
  }

  static func parseConfigOverrides(_ output: Data) -> ConfigOverrides? {
    parseProbe(output, count: 2).map {
      ConfigOverrides(claude: absolutePath($0[0]), codex: absolutePath($0[1]))
    }
  }

  static func parseProbe(_ output: Data, count: Int) -> [String]? {
    let marker = Data("\0\(configMarker)\0".utf8)
    guard let frame = output.range(of: marker, options: .backwards) else { return nil }
    let fields = output[frame.upperBound...].split(separator: 0, omittingEmptySubsequences: false)
    guard fields.count == count + 1, fields[count].isEmpty else { return nil }
    let values = fields.prefix(count).compactMap { String(bytes: $0, encoding: .utf8) }
    return values.count == count ? values : nil
  }

  private func runShell(
    _ command: String, home: String, output: FileHandle, timeout: DispatchTimeInterval = .seconds(3)
  ) -> Int32? {
    // A login shell runs the user's real startup files whatever HOME says (ZDOTDIR, absolute paths), so Dev never starts one.
    guard sandbox == nil, let shell = Self.absolutePath(Self.shellPath) else { return nil }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: shell)
    process.arguments = Self.probeArguments(for: Self.loginShell(from: shell), command: command)
    process.environment = environment.merging(["HOME": home]) { _, setupHome in setupHome }
    process.standardInput = FileHandle.nullDevice
    process.standardOutput = output
    process.standardError = FileHandle.nullDevice

    let exited = DispatchSemaphore(value: 0)
    process.terminationHandler = { _ in exited.signal() }
    do {
      try process.run()
    } catch {
      return nil
    }
    guard exited.wait(timeout: .now() + timeout) == .success else {
      if process.isRunning { kill(process.processIdentifier, SIGKILL) }
      _ = exited.wait(timeout: .now() + .seconds(1))
      return nil
    }
    return process.terminationReason == .exit ? process.terminationStatus : nil
  }

  private static func agentSetup(_ status: AgentHookStatus, home: String, changed: Bool)
    -> AgentSetup
  {
    let availability: AgentAvailability =
      switch status.state {
      case .notFound: .notFound
      case .notConnected: .notConnected
      case .partial: .partial
      case .connected: .connected
      case .invalid: .invalid
      }
    return AgentSetup(
      agent: status.agent, displayPath: Self.displayPath(status.filePath, home: home),
      filePath: status.filePath, availability: availability, eventsToAdd: status.eventsToAdd,
      eventsToFix: status.eventsToFix, keptCount: Int(clamping: status.keptCount),
      backupPath: status.backupPath.map { Self.displayPath($0, home: home) },
      jsonFragment: status.jsonFragment, error: status.error, changed: changed)
  }

  private static func failedAgent(
    _ agent: HookAgent, home: String, overrides: ConfigOverrides, message: String
  ) -> AgentSetup {
    let directory: String
    let file: String
    switch agent {
    case .claude:
      directory = overrides.claude ?? (home as NSString).appendingPathComponent(".claude")
      file = "settings.json"
    case .codex:
      directory = overrides.codex ?? (home as NSString).appendingPathComponent(".codex")
      file = "hooks.json"
    }
    let path = (directory as NSString).appendingPathComponent(file)
    return invalidAgent(
      agent, path: path, displayPath: displayPath(path, home: home), message: message)
  }

  private static func invalidHomeAgent(_ agent: HookAgent) -> AgentSetup {
    invalidAgent(agent, path: "", displayPath: "", message: invalidHomeMessage)
  }

  private static func invalidAgent(
    _ agent: HookAgent, path: String, displayPath: String, message: String
  ) -> AgentSetup {
    AgentSetup(
      agent: agent, displayPath: displayPath, filePath: path, availability: .invalid,
      eventsToAdd: [],
      eventsToFix: [], keptCount: 0, backupPath: nil, jsonFragment: nil, error: message,
      changed: false)
  }

  private func runBlocking<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
    await withCheckedContinuation { continuation in
      Self.worker.async { continuation.resume(returning: work()) }
    }
  }

  struct ConfigOverrides: Equatable {
    var claude: String?
    var codex: String?
  }
}
