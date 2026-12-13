import Foundation
import Testing

/// A suite named by an absolute path keeps its plist at that path, so removing the directory leaves
/// nothing behind. A named suite would leave an empty plist in ~/Library/Preferences even after
/// `removePersistentDomain(forName:)`.
struct TemporaryDefaults {
  let suite: String
  let defaults: UserDefaults
  private let directory: URL

  init() throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent("KanbanUITests-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    suite = directory.appendingPathComponent("defaults").path
    defaults = try #require(UserDefaults(suiteName: suite))
  }

  func reopened() throws -> UserDefaults { try #require(UserDefaults(suiteName: suite)) }

  func remove() {
    defaults.removePersistentDomain(forName: suite)
    try? FileManager.default.removeItem(at: directory)
  }
}
