import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// Stands in for the schedule's daily sleep, so a test decides when a day has passed.
@MainActor
private final class ManualDays {
  private(set) var requested: [Duration] = []
  private var waiting: [CheckedContinuation<Void, Never>] = []

  var sleep: @Sendable (Duration) async throws -> Void {
    { [self] duration in
      await wait(duration)
      try Task.checkCancellation()
    }
  }

  func elapse() {
    let sleepers = waiting
    waiting = []
    for sleeper in sleepers { sleeper.resume() }
  }

  private func wait(_ duration: Duration) async {
    requested.append(duration)
    await withCheckedContinuation { waiting.append($0) }
  }
}

private struct DoneTasks {
  let directory: URL
  var tasks: URL { directory.appendingPathComponent("tasks.jsonl") }

  init() throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let day: UInt64 = 86_400_000
    let now = wallMs()
    try """
      {"ts_ms":1,"op":"create","task":"KAN-1","text":"Finished 8 days ago"}
      {"ts_ms":\(now - 8 * day),"op":"done","task":"KAN-1"}
      {"ts_ms":1,"op":"create","task":"KAN-2","text":"Finished 6 days ago"}
      {"ts_ms":\(now - 6 * day),"op":"done","task":"KAN-2"}

      """.write(to: tasks, atomically: true, encoding: .utf8)
  }

  func archived() throws -> [String: String?] {
    let lines = try String(contentsOf: tasks, encoding: .utf8).split(separator: "\n")
    var archived: [String: String?] = [:]
    for line in lines {
      let op = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
      if op["op"] as? String == "archive", let task = op["task"] as? String {
        archived[task] = op["by"] as? String
      }
    }
    return archived
  }

  func remove() { try? FileManager.default.removeItem(at: directory) }
}

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct AutoArchiveTests {
  @Test func theScheduleRunsThePassWhenAppliedAndAgainEachDay() async {
    let days = ManualDays()
    var passes: [UInt32] = []
    let schedule = AutoArchiveSchedule(sleep: days.sleep) { passes.append($0) }

    schedule.apply(.sevenDays)
    #expect(await eventually { days.requested.count == 1 })
    #expect(passes == [7])
    #expect(days.requested == [.seconds(86_400)])

    days.elapse()
    #expect(await eventually { days.requested.count == 2 })
    #expect(passes == [7, 7])

    schedule.apply(.oneDay)
    #expect(await eventually { days.requested.count == 3 })
    #expect(passes == [7, 7, 1])

    schedule.apply(.off)
    days.elapse()
    for _ in 0..<20 { await Task.yield() }
    #expect(passes == [7, 7, 1])
    #expect(days.requested.count == 3)
  }

  @Test func theSettingRunsThePassAtLaunchAndWhenChangedAndOffWritesNothing() async throws {
    let fixture = try DoneTasks()
    defer { fixture.remove() }
    let temporary = try TemporaryDefaults()
    defer { temporary.remove() }
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    let days = ManualDays()
    let schedule = AutoArchiveSchedule(sleep: days.sleep) { await model.archiveDone(olderThanDays: $0) }

    let settings = SettingsModel(
      service: FakeSetupService(), dataDirectory: fixture.directory.path, defaults: temporary.defaults,
      applyAutoArchive: { schedule.apply($0) })
    #expect(settings.autoArchive == .sevenDays)
    #expect(await eventually { days.requested.count == 1 })
    #expect(try fixture.archived() == ["KAN-1": "auto"])
    #expect(model.projection?.archivedCount == 1)

    settings.autoArchive = .off
    let log = try Data(contentsOf: fixture.tasks)
    days.elapse()
    for _ in 0..<20 { await Task.yield() }
    #expect(try Data(contentsOf: fixture.tasks) == log)

    settings.autoArchive = .oneDay
    #expect(await eventually { days.requested.count == 2 })
    #expect(try fixture.archived() == ["KAN-1": "auto", "KAN-2": "auto"])

    schedule.apply(.off)
    days.elapse()
  }

  @Test func theActivityNamesKanbanForItsOwnArchive() async throws {
    let fixture = try DoneTasks()
    defer { fixture.remove() }
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)

    await model.archiveDone(olderThanDays: 7)
    await model.open("KAN-1")
    let detail = try #require(model.detail)
    let row = try #require(DetailProjection(detail: detail).activity.first)
    #expect(row.who == "Kanban")
    #expect(row.action == "archived")
  }

  @Test func thePassDoesNotCreateAMissingDataFolder() async throws {
    let fixture = try DoneTasks()
    fixture.remove()
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)

    await model.archiveDone(olderThanDays: 7)
    #expect(!FileManager.default.fileExists(atPath: fixture.directory.path))
  }
}
