import Darwin
import Foundation

enum BuildFlavor: Equatable {
  case release, dev

  static let devBundleIdentifier = "io.github.benny123tw.kanban.dev"

  static func of(bundleIdentifier: String?) -> BuildFlavor {
    bundleIdentifier == devBundleIdentifier ? .dev : .release
  }
}

/// Keeps a development build out of the real board, tools, and agent configs: it reads and writes only under `root`.
struct DevSandbox {
  let root: URL
  let realDataDirectories: [URL]

  var dataDirectory: URL { root.appendingPathComponent("data", isDirectory: true) }
  var setupHome: URL { root.appendingPathComponent("home", isDirectory: true) }

  static func standard(
    home: URL = FileManager.default.homeDirectoryForCurrentUser,
    environment: [String: String] = ProcessInfo.processInfo.environment
  ) -> DevSandbox {
    let support = home.appendingPathComponent("Library/Application Support", isDirectory: true)
    // The first entry must match kanban-core's macOS default in paths.rs.
    var real = [support.appendingPathComponent("kanban", isDirectory: true)]
    if let kanbanHome = environment["KANBAN_HOME"], kanbanHome.hasPrefix("/") {
      real.append(URL(fileURLWithPath: kanbanHome, isDirectory: true))
    }
    return DevSandbox(
      root: support.appendingPathComponent("kanban-dev", isDirectory: true), realDataDirectories: real)
  }

  /// The board to open: the sandbox's own unless `--data-dir` names one outside every real data directory.
  func dataDirectory(launchArgument: String?) throws -> String {
    guard let launchArgument else {
      try FileManager.default.createDirectory(at: dataDirectory, withIntermediateDirectories: true)
      return dataDirectory.path
    }
    guard launchArgument.hasPrefix("/") else { return launchArgument }
    let resolved = Self.resolve(URL(fileURLWithPath: launchArgument, isDirectory: true))
    if let real = realDataDirectories.first(where: { Self.contains(Self.resolve($0), resolved) }) {
      throw DevSandboxError.realDataDirectory(launchArgument, real: real.path)
    }
    return launchArgument
  }

  /// Fails before setup writes anything if a destination, or a link already in one, leads outside the sandbox.
  func checkSetupDestinations() throws {
    let fileManager = FileManager.default
    try fileManager.createDirectory(at: setupHome, withIntermediateDirectories: true)
    let resolvedRoot = Self.resolve(root)
    for relative in ["", ".kanban", ".kanban/bin", ".claude", ".codex"] {
      let directory = relative.isEmpty ? setupHome : setupHome.appendingPathComponent(relative)
      try requireInside(resolvedRoot, directory)
      let entries = (try? fileManager.contentsOfDirectory(atPath: directory.path)) ?? []
      for entry in entries {
        try requireInside(resolvedRoot, directory.appendingPathComponent(entry))
      }
    }
  }

  private func requireInside(_ resolvedRoot: URL, _ url: URL) throws {
    guard Self.contains(resolvedRoot, Self.resolve(url)) else {
      throw DevSandboxError.outsideSandbox(url.path, root: root.path)
    }
  }

  /// Resolves every symlink in the path, including in the parts that do not exist yet.
  static func resolve(_ url: URL) -> URL {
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
      missing.append(existing.lastPathComponent)
      existing = parent
    }
  }

  /// Compares resolved paths as they are: standardizing would turn an existing /private/var path back into /var.
  static func contains(_ directory: URL, _ path: URL) -> Bool {
    let parent = directory.pathComponents
    let child = path.pathComponents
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
