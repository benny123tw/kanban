import AppKit
import Darwin
import Foundation
import KanbanBindings
import KanbanUI
import Synchronization

final class LiveSetupService: SetupService {
  private static let toolNames = ["kan", "kanban-hook"]
  private static let agents: [HookAgent] = [.claude, .codex]
  // A replaced guide's installation can still be running when the new guide reads status.
  private static let worker = DispatchQueue(label: "kanban.setup", qos: .userInitiated)
  private static let shellPath: String? = {
    guard let user = getpwuid(getuid()), let shell = user.pointee.pw_shell else { return nil }
    return String(cString: shell)
  }()

  private let home: String
  private let isolatedHome: Bool
  private let sourceDir: String
  private let environment: [String: String]
  private let notifications: SystemNotifications
  private let cachedOverrides = Mutex<ConfigOverrides?>(nil)

  init(notifications: SystemNotifications) {
    let environment = ProcessInfo.processInfo.environment
    let override = environment["KANBAN_SETUP_HOME"]
    home = Self.absolutePath(override) ?? FileManager.default.homeDirectoryForCurrentUser.path
    isolatedHome = override != nil
    sourceDir = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers").path
    self.environment = environment
    self.notifications = notifications
  }

  func toolStatus() async -> [ToolStatus] {
    await runBlocking { [self] in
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
    await runBlocking { [self] in
      do {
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
    await runBlocking { [self] in
      guard let status = runShell("command -v kan", output: FileHandle.nullDevice) else {
        return .failed
      }
      return status == 0 ? .found : .missing
    }
  }

  func agentStatus() async -> [AgentSetup] {
    await runBlocking { [self] in
      let overrides = configOverrides()
      do {
        return try hookStatus(
          home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex
        )
        .map { agentSetup($0, changed: false) }
      } catch {
        return Self.agents.map { failedAgent($0, overrides: overrides, error: error) }
      }
    }
  }

  func installHooks(_ agents: [HookAgent]) async -> [AgentSetup] {
    await runBlocking { [self] in
      let overrides = configOverrides()
      do {
        return try KanbanBindings.installHooks(
          home: home, claudeConfigDir: overrides.claude, codexHome: overrides.codex, agents: agents
        ).map { agentSetup($0.status, changed: $0.changed) }
      } catch {
        return agents.map { failedAgent($0, overrides: overrides, error: error) }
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
    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: absolutePath)])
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

  private func configOverrides() -> ConfigOverrides {
    guard !isolatedHome else { return ConfigOverrides() }
    return cachedOverrides.withLock { cached in
      if let cached { return cached }
      let overrides = probeConfigOverrides()
      cached = overrides
      return overrides
    }
  }

  private func probeConfigOverrides() -> ConfigOverrides {
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(
      "kanban-setup-\(UUID())")
    guard
      FileManager.default.createFile(
        atPath: file.path, contents: nil, attributes: [.posixPermissions: 0o600])
    else { return ConfigOverrides() }
    defer { try? FileManager.default.removeItem(at: file) }
    guard let output = try? FileHandle(forUpdating: file) else { return ConfigOverrides() }
    defer { try? output.close() }

    let command = #"printf '\0%s\0%s\0' "$CLAUDE_CONFIG_DIR" "$CODEX_HOME""#
    guard runShell(command, output: output) == 0 else { return ConfigOverrides() }
    do {
      // Shell startup can print before the NUL-delimited fields.
      let size = try output.seekToEnd()
      try output.seek(toOffset: size > 64 * 1024 ? size - 64 * 1024 : 0)
      let fields = try (output.readToEnd() ?? Data()).split(
        separator: 0, omittingEmptySubsequences: false)
      guard fields.count >= 4 else { return ConfigOverrides() }
      return ConfigOverrides(
        claude: Self.absolutePath(String(bytes: fields[fields.count - 3], encoding: .utf8)),
        codex: Self.absolutePath(String(bytes: fields[fields.count - 2], encoding: .utf8)))
    } catch {
      return ConfigOverrides()
    }
  }

  private func runShell(_ command: String, output: FileHandle) -> Int32? {
    guard let shell = Self.absolutePath(Self.shellPath) else { return nil }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: shell)
    process.arguments = ["-lc", command]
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
    guard exited.wait(timeout: .now() + .seconds(3)) == .success else {
      if process.isRunning { kill(process.processIdentifier, SIGKILL) }
      return nil
    }
    return process.terminationReason == .exit ? process.terminationStatus : nil
  }

  private func agentSetup(_ status: AgentHookStatus, changed: Bool) -> AgentSetup {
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

  private func failedAgent(_ agent: HookAgent, overrides: ConfigOverrides, error: any Error)
    -> AgentSetup
  {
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
    return agentSetup(
      AgentHookStatus(
        agent: agent, filePath: path, state: .invalid, eventsToAdd: [], eventsToFix: [],
        keptCount: 0, backupPath: nil, jsonFragment: nil, error: BoardModel.message(for: error)),
      changed: false)
  }

  private func runBlocking<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
    await withCheckedContinuation { continuation in
      Self.worker.async { continuation.resume(returning: work()) }
    }
  }

  private struct ConfigOverrides {
    var claude: String?
    var codex: String?
  }
}
