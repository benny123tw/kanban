import Foundation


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
  private(set) var revealed: [URL] = []

  func choose() async -> URL? { chosen }

  func reveal(_ folder: URL) { revealed.append(folder) }
}
