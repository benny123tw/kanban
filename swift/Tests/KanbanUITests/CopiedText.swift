import AppKit

/// Stands in for the pasteboard, whose service a sandboxed test run cannot always reach.
@MainActor
final class CopiedText {
  private(set) var latest: String?

  func copy(_ text: String) { latest = text }
}

/// Stands in for the folder panel and Finder, which a test must not open.
@MainActor
final class FolderStandIn {
  /// What the next Choose Folder… picks. Nil cancels.
  var chosen: URL?
  /// Keeps the panel open until a test closes it.
  var staysOpen = false
  /// The window that the panel was last asked for.
  private(set) weak var window: NSWindow?
  private(set) var revealed: [URL] = []

  func choose(on window: NSWindow?) async -> URL? {
    self.window = window
    while staysOpen, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(5)) }
    return chosen
  }

  func reveal(_ folder: URL) { revealed.append(folder) }
}
