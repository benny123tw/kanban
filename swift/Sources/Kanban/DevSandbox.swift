import Darwin
import Foundation

enum BuildFlavor: Equatable {
  case release, dev

  static let devBundleIdentifier = "io.github.benny123tw.kanban.dev"

  static func of(bundleIdentifier: String?) -> BuildFlavor {
    bundleIdentifier == devBundleIdentifier ? .dev : .release
  }
}

/// Keeps a development build out of the real board, tools, and agent configs: it writes only under `root`.
///
/// It guards against links and overrides that already exist when Dev checks them. A path swapped between the check
/// and the write is out of scope (docs/release-plan.md, PR 3).
struct DevSandbox {
  /// `kanban-dev` under the resolved Application Support folder, so a link at `kanban-dev` itself is caught.
  let root: URL
  let realDataDirectories: [URL]

  var dataDirectory: URL { root.appendingPathComponent("data", isDirectory: true) }
  var setupHome: URL { root.appendingPathComponent("home", isDirectory: true) }

  static let boardFiles = [
    "events.jsonl", "events.1.jsonl", ".events.archive.tmp", "tasks.jsonl", "tasks.lock", "events.lock", "raw-events.jsonl",
    "seen.json", "seen.json.kanban-tmp",
  ]
  /// Everything setup writes, and what it reads for a warning.
  static let setupFiles = [
    ".claude/settings.json", ".claude/CLAUDE.md", ".claude/rules/kanban.md", ".codex/hooks.json", ".codex/AGENTS.md",
    ".codex/AGENTS.override.md", ".kanban/instructions.json", ".kanban/bin/kan", ".kanban/bin/kanban-hook",
  ]

  static func forThisBuild() -> DevSandbox? {
    BuildFlavor.of(bundleIdentifier: Bundle.main.bundleIdentifier) == .dev ? .standard() : nil
  }

  static func standard(
    home: URL = FileManager.default.homeDirectoryForCurrentUser,
    environment: [String: String] = ProcessInfo.processInfo.environment,
    workingDirectory: String = FileManager.default.currentDirectoryPath
  ) -> DevSandbox {
    let base = URL(fileURLWithPath: workingDirectory, isDirectory: true)
    func absolute(_ path: String) -> URL {
      URL(fileURLWithPath: path, isDirectory: true, relativeTo: base).absoluteURL
    }
    let support = resolve(home.appendingPathComponent("Library/Application Support", isDirectory: true))
    // These follow kanban-core's paths.rs: its macOS default under HOME, which may not be the account home,
    // and a nonempty KANBAN_HOME taken as is, so relative to the working directory.
    var real = [support.appendingPathComponent("kanban", isDirectory: true)]
    real.append(absolute(environment["HOME"] ?? ".").appendingPathComponent("Library/Application Support/kanban"))
    if let kanbanHome = environment["KANBAN_HOME"], !kanbanHome.isEmpty {
      real.append(absolute(kanbanHome))
    }
    return DevSandbox(root: support.appendingPathComponent("kanban-dev", isDirectory: true), realDataDirectories: real)
  }

  /// The board to open: the sandbox's own unless `--data-dir` names one outside every real data directory.
  func dataDirectory(launchArgument: String?) throws -> String {
    guard let launchArgument else {
      try requirePinnedRoot()
      try requireInsideRoot(dataDirectory)
      try requireOutsideRealBoards(dataDirectory, shown: dataDirectory.path)
      try FileManager.default.createDirectory(at: dataDirectory, withIntermediateDirectories: true)
      try checkBoard(dataDirectory)
      return dataDirectory.path
    }
    guard launchArgument.hasPrefix("/") else { return launchArgument }
    let directory = URL(fileURLWithPath: launchArgument, isDirectory: true)
    try requireOutsideRealBoards(directory, shown: launchArgument)
    try checkBoard(directory)
    return launchArgument
  }

  /// Fails before setup reads or writes anything if a destination, or a link already in one, leads outside the sandbox.
  func checkSetupDestinations() throws {
    try requirePinnedRoot()
    try requireInsideRoot(setupHome)
    try FileManager.default.createDirectory(at: setupHome, withIntermediateDirectories: true)
    for relative in ["", ".kanban", ".kanban/bin", ".claude", ".claude/rules", ".codex"] {
      let directory = relative.isEmpty ? setupHome : setupHome.appendingPathComponent(relative)
      try requireInsideRoot(directory)
      for entry in try entries(of: directory) {
        try requireInsideRoot(directory.appendingPathComponent(entry))
      }
    }
    for relative in Self.setupFiles {
      try requireInsideRoot(setupHome.appendingPathComponent(relative))
    }
  }

  private func checkBoard(_ directory: URL) throws {
    let names = Set(try entries(of: directory)).union(Self.boardFiles)
    for name in names {
      try requireOutsideRealBoards(directory.appendingPathComponent(name), shown: directory.appendingPathComponent(name).path)
    }
  }

  private func requirePinnedRoot() throws {
    guard Self.resolve(root).path == root.path else {
      throw DevSandboxError.outsideSandbox(root.path, root: root.path)
    }
  }

  private func requireInsideRoot(_ url: URL) throws {
    guard Self.contains(root, Self.resolve(url), ignoringCase: false) else {
      throw DevSandboxError.outsideSandbox(url.path, root: root.path)
    }
  }

  private func requireOutsideRealBoards(_ url: URL, shown: String) throws {
    let resolved = Self.resolve(url)
    if let real = realDataDirectories.first(where: { Self.contains(Self.resolve($0), resolved, ignoringCase: true) }) {
      throw DevSandboxError.realDataDirectory(shown, real: real.path)
    }
  }

  /// A path that is not a directory has no entries, and kanban-core reports it; failing to list a directory stops the check.
  private func entries(of directory: URL) throws -> [String] {
    var isDirectory: ObjCBool = false
    guard FileManager.default.fileExists(atPath: directory.path, isDirectory: &isDirectory), isDirectory.boolValue
    else { return [] }
    return try FileManager.default.contentsOfDirectory(atPath: directory.path)
  }

  /// Resolves every symlink in the path, including in the parts that do not exist yet and links to missing targets,
  /// since opening a log with create follows a link whose target does not exist yet.
  static func resolve(_ url: URL, hops: Int = 32) -> URL {
    var existing = url.standardizedFileURL
    var missing: [String] = []
    while true {
      if let real = realpath(existing.path, nil) {
        defer { free(real) }
        var resolved = URL(fileURLWithPath: String(cString: real), isDirectory: true)
        for component in missing.reversed() { resolved.appendPathComponent(component) }
        return resolved
      }
      let parent = existing.deletingLastPathComponent()
      guard parent.path != existing.path else { return url.standardizedFileURL }
      if hops > 0, let target = try? FileManager.default.destinationOfSymbolicLink(atPath: existing.path) {
        var followed = URL(fileURLWithPath: target, isDirectory: true, relativeTo: parent).absoluteURL
        for component in missing.reversed() { followed.appendPathComponent(component) }
        return resolve(followed, hops: hops - 1)
      }
      missing.append(existing.lastPathComponent)
      existing = parent
    }
  }

  /// Compares resolved paths as they are: standardizing would turn an existing /private/var path back into /var.
  /// The real-board check ignores case because the default APFS volume does, and `realpath` cannot fold the case
  /// of a folder that does not exist yet.
  static func contains(_ directory: URL, _ path: URL, ignoringCase: Bool) -> Bool {
    let fold: (String) -> String = ignoringCase ? { $0.lowercased() } : { $0 }
    let parent = directory.pathComponents.map(fold)
    let child = path.pathComponents.map(fold)
    return child.count >= parent.count && Array(child.prefix(parent.count)) == parent
  }
}

enum DevSandboxError: LocalizedError, Equatable {
  case realDataDirectory(String, real: String)
  case outsideSandbox(String, root: String)

  var errorDescription: String? {
    switch self {
    case .realDataDirectory(let path, let real):
      "Kanban Dev does not open the real board. \(path) is in \(real)."
    case .outsideSandbox(let path, let root):
      "Kanban Dev only writes inside \(root). \(path) leads outside it."
    }
  }
}
