import Foundation
import Testing

@testable import KanbanUI

/// Settings that stay in memory. `UserDefaults` hands its writes to a system service, so a test that used a real suite
/// would depend on that service. Every typed read goes through `object(forKey:)`, which keeps Foundation's conversions.
final class MemoryDefaults: UserDefaults, @unchecked Sendable {
  private var values: [String: Any] = [:]

  init() { super.init(suiteName: nil)! }

  required init?(coder: NSCoder) { nil }

  override func object(forKey key: String) -> Any? { values[key] }
  override func set(_ value: Any?, forKey key: String) { values[key] = value }
  override func removeObject(forKey key: String) { values[key] = nil }
}

/// A suite named by an absolute path keeps its plist at that path, so removing the directory leaves
/// nothing behind. A named suite would leave an empty plist in ~/Library/Preferences even after
/// `removePersistentDomain(forName:)`.
private struct TemporarySuite {
  let defaults: UserDefaults
  private let name: String
  private let directory: URL

  init() throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent("KanbanUITests-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    name = directory.appendingPathComponent("defaults").path
    defaults = try #require(UserDefaults(suiteName: name))
  }

  func reopened() throws -> UserDefaults { try #require(UserDefaults(suiteName: name)) }

  func remove() {
    defaults.removePersistentDomain(forName: name)
    try? FileManager.default.removeItem(at: directory)
  }
}

/// The one test of the storage that the app uses. Every other test keeps its settings in `MemoryDefaults`.
@MainActor
@Test(.endsHangs) func theNextLaunchReadsWhatThisOneStored() async throws {
  let suite = try TemporarySuite()
  defer { suite.remove() }
  func gate(_ defaults: UserDefaults) -> SetupGate {
    SetupGate(defaults: defaults) { SetupModel(service: FakeSetupService(), finish: $0) }
  }
  func settings(_ defaults: UserDefaults) -> SettingsModel {
    SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: defaults)
  }
  let nextLaunch = try suite.reopened()

  let first = gate(suite.defaults)
  first.launch()
  try #require(first.intro).skip()
  #expect(
    await eventually {
      let second = gate(nextLaunch)
      second.launch()
      return second.isShowing && second.intro == nil
    })
  try #require(first.guide).setUpLater()
  #expect(
    await eventually {
      let second = gate(nextLaunch)
      second.launch()
      return !second.isShowing
    })

  let controlE = KeyChord("e", .control)
  #expect(Keymap(defaults: suite.defaults).bind(controlE, to: .boardCursorDown) == nil)
  #expect(await eventually { Keymap(defaults: nextLaunch).chord(for: .boardCursorDown) == controlE })

  let changed = settings(suite.defaults)
  changed.appearance = .dark
  changed.autoArchive = .off
  changed.history.visit(.shortcuts)
  #expect(
    await eventually {
      let reopened = settings(nextLaunch)
      return reopened.appearance == .dark && reopened.autoArchive == .off && reopened.history.current == .shortcuts
    })

  let data = try TemporaryDirectory()
  defer { data.remove() }
  BoardModel(dataDirectory: data.url.path, loadNow: false, defaults: suite.defaults).choose(Acme.acme)
  #expect(
    await eventually {
      BoardModel(dataDirectory: data.url.path, loadNow: false, defaults: nextLaunch).chosenScope == Acme.acme
    })
}
