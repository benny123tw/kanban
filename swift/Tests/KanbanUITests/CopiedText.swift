import AppKit

/// A sandboxed test run cannot always reach the pasteboard service.
@MainActor
final class CopiedText {
  private(set) var latest: String?

  func copy(_ text: String) { latest = text }
}

@MainActor
final class FolderStandIn {
  var chosen: URL?
  var staysOpen = false
  private(set) weak var window: NSWindow?
  private(set) var revealed: [URL] = []

  func choose(on window: NSWindow?) async -> URL? {
    self.window = window
    while staysOpen, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(5)) }
    return chosen
  }

  func reveal(_ folder: URL) { revealed.append(folder) }
}
