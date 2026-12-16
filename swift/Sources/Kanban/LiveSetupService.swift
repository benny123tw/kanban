import AppKit
import Darwin
import Foundation
import KanbanBindings
import KanbanUI
import Synchronization

enum ToolsLaunch: Sendable {
  case updated(ToolsLaunchUpdate)
  case failure(String)
}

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
  /// The profile behind the hook paths that the guide shows. Other readings replace `cachedOverrides` meanwhile.
  private let shownHookOverrides = Mutex<ConfigOverrides?>(nil)
  private let overridesProbe: (@Sendable () -> ConfigOverrides?)?
  private let bundle: BundleVersion?
  /// Every tool read and write waits for this, so nothing sees the pair while launch replaces it.
  private let launchUpdate: Task<ToolsLaunch?, Never>

  init(
    notifications: SystemNotifications,
    environment: [String: String] = ProcessInfo.processInfo.environment,
    sandbox: DevSandbox? = nil,
    sourceDir: String = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers").path,
    overridesProbe: (@Sendable () -> ConfigOverrides?)? = nil
  ) {
    self.sandbox = sandbox
    self.sourceDir = sourceDir
    self.overridesProbe = overridesProbe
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
    self.environment = environment
    self.notifications = notifications
    let bundle = Self.bundleVersion(Bundle.main.infoDictionary ?? [:])
    self.bundle = bundle
    launchUpdate = Task { [home, sourceDir, sandbox] in
      guard let home else { return nil }
      return await Self.runBlocking {
        do {
          try sandbox?.checkSetupDestinations()
          return .updated(
            try KanbanBindings.updateToolsAtLaunch(sourceDir: sourceDir, home: home, bundle: bundle))
        } catch {
          return .failure(BoardModel.message(for: error))
        }
      }
    }
  }

  static func bundleVersion(_ info: [String: Any]) -> BundleVersion? {
    guard let version = info["CFBundleShortVersionString"] as? String,
      let build = (info["CFBundleVersion"] as? String).flatMap(UInt64.init)
    else { return nil }
    return BundleVersion(version: version, build: build)
  }

  func toolStatus() async -> [ToolStatus] {
    guard let home else { return Self.toolNames.map { ToolStatus(name: $0, state: .notInstalled) } }
    _ = await launchUpdate.value
    return await runBlocking { [self] in
      do {
        try sandbox?.checkSetupDestinations()
        let assessment = try assessTools(sourceDir: sourceDir, home: home, bundle: bundle)
        return assessment.files.map { file in
          let state: ToolState =
            switch assessment.state {
            case .noSource: .blocked("Not in this build")
            case .linkedFolder: .blocked(Self.linkedFolderMessage)
            case .interrupted: .differs
            default: !file.present ? .notInstalled : file.matchesApp ? .installed : .differs
            }
          return ToolStatus(name: file.name, state: state)
        }
      } catch {
        let message = BoardModel.message(for: error)
        return Self.toolNames.map { ToolStatus(name: $0, state: .failed(message)) }
      }
    }
  }

  func toolsSummary() async -> ToolsSummary {
    guard let home else { return ToolsSummary(line: Self.invalidHomeMessage, needsReplace: false) }
    let launch = await launchUpdate.value
    return await runBlocking { [self] in
      do {
        try sandbox?.checkSetupDestinations()
        let assessment = try assessTools(sourceDir: sourceDir, home: home, bundle: bundle)
        return Self.summary(assessment, launch: launch)
      } catch {
        return ToolsSummary(line: BoardModel.message(for: error), needsReplace: false)
      }
    }
  }

  static func summary(_ assessment: ToolsAssessment, launch: ToolsLaunch?)
    -> ToolsSummary
  {
    let recorded = assessment.record.map { Self.describe($0.installed) }
    var line: String
    switch assessment.state {
    case .current:
      if let record = assessment.record, assessment.recordMatches {
        line = "\(Self.describe(record.installed)), installed by Kanban."
        if let from = record.updatedFrom {
          line = "\(Self.describe(record.installed)), updated automatically from \(Self.describe(from))."
        }
      } else {
        line =
          "Match this app, but Kanban has no record of installing them, so a newer Kanban will ask before replacing them."
      }
    case .missing:
      line = "Not installed. Kanban › Set Up Agents… installs them."
    case .upgradable:
      line = "From \(recorded ?? "an older Kanban"). This app is newer but could not replace them."
    case .notRecorded:
      line = "Differ from this app, and Kanban has no record of installing them. They stay until you choose Replace Tools."
    case .changed:
      line = "Differ from the copies Kanban installed. They stay until you choose Replace Tools."
    case .notAFile:
      line = "One is a link or not a regular file. It stays until you choose Replace Tools."
    case .notNewer:
      line = "From \(recorded ?? "another Kanban"). This app is not newer, so they stay until you choose Replace Tools."
    case .noSource:
      line = "This app has no copy of kan or kanban-hook to compare with."
    case .linkedFolder:
      line = Self.linkedFolderMessage
    case .interrupted:
      line = "A replacement did not finish. Replace Tools finishes it."
    }
    switch launch {
    case .failure(let message): line += " At launch: \(message)"
    case .updated(let update) where update.recovered == .abandoned && assessment.state != .current:
      line += " An interrupted replacement could not be finished."
    default: break
    }
    let needsReplace =
      switch assessment.state {
      case .notRecorded, .changed, .notAFile, .notNewer, .upgradable, .interrupted: true
      case .current, .missing, .noSource, .linkedFolder: false
      }
    return ToolsSummary(line: line, needsReplace: needsReplace)
  }

  /// The name macOS shows under Files & Folders, which differs for Kanban Dev.
  static var appName: String {
    let info = Bundle.main.infoDictionary
    return info?["CFBundleDisplayName"] as? String ?? info?["CFBundleName"] as? String ?? "Kanban"
  }

  static let otherToolsMessage =
    "~/.kanban/bin no longer has this app’s kan and kanban-hook, so nothing was written."

  static let linkedFolderMessage =
    "~/.kanban or ~/.kanban/bin is a link, so Kanban does not install or update the tools through it."

  static func describe(_ bundle: BundleVersion) -> String {
    "Kanban \(bundle.version) (build \(bundle.build))"
  }

  func installTools(replace: Bool) async -> [ToolStatus] {
    guard let home else {
      return Self.toolNames.map { ToolStatus(name: $0, state: .failed(Self.invalidHomeMessage)) }
    }
    _ = await launchUpdate.value
    let failures: [ToolStatus]? = await runBlocking { [self] in
      do {
        try sandbox?.checkSetupDestinations()
        let results = try KanbanBindings.installTools(
          sourceDir: sourceDir, home: home, bundle: bundle, replace: replace)
        guard results.contains(where: { $0.error != nil || $0.state == .missingSource }) else { return nil }
        return results.map { result in
          let name = (result.filePath as NSString).lastPathComponent
          if let error = result.error { return ToolStatus(name: name, state: .failed(error)) }
          if result.state == .missingSource { return ToolStatus(name: name, state: .failed("Not in this build")) }
          return ToolStatus(name: name, state: .installed)
        }
      } catch {
        let message = BoardModel.message(for: error)
        return Self.toolNames.map { ToolStatus(name: $0, state: .failed(message)) }
      }
    }
    // Read the pair again: an Install that found a tool already there changed nothing.
    if let failures { return failures }
    return await toolStatus()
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
      shownHookOverrides.withLock { $0 = overrides }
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
      let overrides = shownHookOverrides.withLock { $0 } ?? configOverrides(home: home)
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

  func agentWorkflow() async -> AgentWorkflow {
    guard let home else {
      return AgentWorkflow(
        toolsAreCurrent: false, kanPath: "",
        agents: Self.agents.map { Self.unreadableInstructions($0, path: "", message: Self.invalidHomeMessage) })
    }
    _ = await launchUpdate.value
    return await runBlocking { [self] in
      let overrides = configOverrides(home: home)
      let kanPath = (home as NSString).appendingPathComponent(".kanban/bin/kan")
      do {
        try sandbox?.checkSetupDestinations()
        let agents = try instructionsStatus(home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex)
        let tools = try? assessTools(sourceDir: sourceDir, home: home, bundle: bundle)
        return AgentWorkflow(
          toolsAreCurrent: tools?.state == .current, kanPath: kanPath,
          agents: agents.map { Self.displayInstructions($0, home: home) })
      } catch {
        let message = BoardModel.message(for: error)
        let agents = Self.agents.map { agent in
          let directory = Self.configDirectory(agent, home: home, overrides: overrides)
          let path = (directory as NSString)
            .appendingPathComponent(agent == .claude ? "rules/kanban.md" : "AGENTS.md")
          return Self.unreadableInstructions(agent, path: Self.displayPath(path, home: home), message: message)
        }
        return AgentWorkflow(toolsAreCurrent: false, kanPath: kanPath, agents: agents)
      }
    }
  }

  func installInstructions(_ agent: HookAgent, _ change: InstructionsChange) async -> InstructionsResult {
    _ = await launchUpdate.value
    return await changeInstructions { [self] home, overrides in
      guard try assessTools(sourceDir: sourceDir, home: home, bundle: bundle).state == .current else {
        return InstructionsResult(backupPath: nil, error: Self.otherToolsMessage)
      }
      return try KanbanBindings.installInstructions(
        home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex, agent: agent, token: change.token,
        timestampMs: change.timestampMs)
    }
  }

  func uninstallInstructions(_ agent: HookAgent, _ installed: InstalledInstructions) async -> InstructionsResult {
    await changeInstructions { home, overrides in
      try KanbanBindings.uninstallInstructions(
        home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex, agent: agent, token: installed.token)
    }
  }

  private func changeInstructions(
    _ change: @escaping @Sendable (String, ConfigOverrides) throws -> InstructionsResult
  ) async -> InstructionsResult {
    guard let home else { return InstructionsResult(backupPath: nil, error: Self.invalidHomeMessage) }
    return await runBlocking { [self] in
      let overrides = currentConfigOverrides(home: home)
      do {
        try sandbox?.checkSetupDestinations()
        let result = try change(home, overrides)
        return InstructionsResult(
          backupPath: result.backupPath.map { Self.displayPath($0, home: home) },
          error: result.error.map { Self.shorteningHome(in: $0, home: home) })
      } catch {
        return InstructionsResult(backupPath: nil, error: BoardModel.message(for: error))
      }
    }
  }

  func healthReport(dataDirectory: String) async -> HealthCheck {
    guard let home else { return .failed(Self.invalidHomeMessage) }
    _ = await launchUpdate.value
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
          pathSource: "your login shell (\(shellName))",
          appName: Self.appName)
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
    var report = report
    report.findings = report.findings.map { finding in
      HealthFinding(
        level: finding.level, code: finding.code, message: shorteningHome(in: finding.message, home: home))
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

  /// `displayReport` for the instructions. The text and the diff stay exact.
  static func displayInstructions(_ agent: AgentInstructions, home: String) -> AgentInstructions {
    var agent = agent
    agent.filePath = displayPath(agent.filePath, home: home)
    agent.resolvedPath = agent.resolvedPath.map { displayPath($0, home: home) }
    agent.message = agent.message.map { shorteningHome(in: $0, home: home) }
    agent.warnings = agent.warnings.map {
      InstructionsWarning(notLoaded: $0.notLoaded, message: shorteningHome(in: $0.message, home: home))
    }
    if let backup = agent.change?.backupPath { agent.change?.backupPath = displayPath(backup, home: home) }
    return agent
  }

  private static func shorteningHome(in message: String, home: String) -> String {
    let prefix = home.hasSuffix("/") ? home : home + "/"
    // Only a path that starts at the home counts, not one that merely contains it.
    let startOfPath = try? NSRegularExpression(
      pattern: "(^|(?<=[\\s(]))" + NSRegularExpression.escapedPattern(for: prefix))
    return startOfPath?.stringByReplacingMatches(
      in: message, range: NSRange(message.startIndex..., in: message), withTemplate: "~/") ?? message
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
    cachedOverrides.withLock { cached in
      if let cached { return cached }
      guard let overrides = probeConfigOverrides(home: home) else { return ConfigOverrides() }
      cached = overrides
      return overrides
    }
  }

  /// What the login shell says now, or the profile that the app showed when the shell does not answer.
  private func currentConfigOverrides(home: String) -> ConfigOverrides {
    guard let overrides = probeConfigOverrides(home: home, timeout: .seconds(10)) else {
      return cachedOverrides.withLock { $0 } ?? ConfigOverrides()
    }
    cachedOverrides.withLock { $0 = overrides }
    return overrides
  }

  private func probeConfigOverrides(home: String, timeout: DispatchTimeInterval = .seconds(3)) -> ConfigOverrides? {
    if let overridesProbe { return overridesProbe() }
    if isolatedHome { return ConfigOverrides() }
    return probeVariables(["CLAUDE_CONFIG_DIR", "CODEX_HOME"], home: home, timeout: timeout).map {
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
    let path = (configDirectory(agent, home: home, overrides: overrides) as NSString)
      .appendingPathComponent(agent == .claude ? "settings.json" : "hooks.json")
    return invalidAgent(
      agent, path: path, displayPath: displayPath(path, home: home), message: message)
  }

  private static func configDirectory(_ agent: HookAgent, home: String, overrides: ConfigOverrides) -> String {
    switch agent {
    case .claude: overrides.claude ?? (home as NSString).appendingPathComponent(".claude")
    case .codex: overrides.codex ?? (home as NSString).appendingPathComponent(".codex")
    }
  }

  private static func unreadableInstructions(_ agent: HookAgent, path: String, message: String) -> AgentInstructions {
    AgentInstructions(
      agent: agent, filePath: path, resolvedPath: nil, state: .invalid, message: message, warnings: [],
      installed: nil, change: nil)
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
    await Self.runBlocking(work)
  }

  private static func runBlocking<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
    await withCheckedContinuation { continuation in
      Self.worker.async { continuation.resume(returning: work()) }
    }
  }

  struct ConfigOverrides: Equatable {
    var claude: String?
    var codex: String?
  }
}
