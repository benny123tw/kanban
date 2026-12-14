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
private final class Flag {
  var isSet = false
}

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct AutoArchiveTests {
  @Test func theScheduleSetsTheDaysThenRunsThePassWhenAppliedAndAgainEachDay() async {
    let days = ManualDays()
    var calls: [String] = []
    let schedule = AutoArchiveSchedule(
      sleep: days.sleep, setDays: { calls.append("days \($0.map(String.init) ?? "off")") }
    ) { calls.append("pass") }

    schedule.apply(.sevenDays)
    #expect(await eventually { days.requested.count == 1 })
    #expect(calls == ["days 7", "pass"])
    #expect(days.requested == [.seconds(86_400)])

    days.elapse()
    #expect(await eventually { days.requested.count == 2 })
    #expect(calls == ["days 7", "pass", "pass"])

    schedule.apply(.oneDay)
    #expect(await eventually { days.requested.count == 3 })
    #expect(calls == ["days 7", "pass", "pass", "days 1", "pass"])

    schedule.apply(.off)
    days.elapse()
    for _ in 0..<20 { await Task.yield() }
    #expect(calls == ["days 7", "pass", "pass", "days 1", "pass", "days off"])
    #expect(days.requested.count == 3)
  }

  @Test func theSettingRunsThePassAtLaunchAndWhenChangedAndOffWritesNothing() async throws {
    let fixture = try DoneTasks()
    defer { fixture.remove() }
    let temporary = try TemporaryDefaults()
    defer { temporary.remove() }
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    let days = ManualDays()
    let schedule = AutoArchiveSchedule(model: model, sleep: days.sleep)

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
    await model.archiveDone()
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
    model.setAutoArchive(days: 7)

    await model.archiveDone()
    await model.open("KAN-1")
    let detail = try #require(model.detail)
    let row = try #require(DetailProjection(detail: detail).activity.first)
    #expect(row.who == "Kanban")
    #expect(row.action == "archived")
  }

  @Test func shutdownWaitsForAPassInFlightAndStartsNoOther() async throws {
    let fixture = try DoneTasks()
    defer { fixture.remove() }
    let lock = fixture.directory.appendingPathComponent("tasks.lock")
    try Data("held by the test".utf8).write(to: lock)
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    model.setAutoArchive(days: 7)

    let pass = Task { await model.archiveDone() }
    try await Task.sleep(for: .milliseconds(300))
    let stopped = Flag()
    let shutdown = Task {
      await model.shutdown()
      stopped.isSet = true
    }
    try await Task.sleep(for: .milliseconds(300))
    #expect(!stopped.isSet)

    try FileManager.default.removeItem(at: lock)
    await shutdown.value
    #expect(try fixture.archived() == ["KAN-1": "auto"])
    #expect(!FileManager.default.fileExists(atPath: lock.path))
    await pass.value

    model.setAutoArchive(days: 1)
    await model.archiveDone()
    #expect(try fixture.archived() == ["KAN-1": "auto"])
  }

  @Test func aPassStartedDuringAnotherPassWaitsForItBeforeWaitingForTheLock() async throws {
    let fixture = try DoneTasks()
    defer { fixture.remove() }
    let lock = fixture.directory.appendingPathComponent("tasks.lock")
    try Data("held by the test".utf8).write(to: lock)
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    model.setAutoArchive(days: 7)

    let first = Task { await model.archiveDone() }
    try await Task.sleep(for: .milliseconds(100))
    model.setAutoArchive(days: 1)
    let second = Task { await model.archiveDone() }
    // kanban-core waits 3 seconds for the lock. The first pass gives up before this, and a second
    // pass that waited alongside it would too.
    try await Task.sleep(for: .seconds(4))
    try FileManager.default.removeItem(at: lock)

    await first.value
    await second.value
    #expect(try fixture.archived() == ["KAN-1": "auto", "KAN-2": "auto"])
  }

  @Test func thePassDoesNotCreateAMissingDataFolder() async throws {
    let fixture = try DoneTasks()
    fixture.remove()
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    model.setAutoArchive(days: 7)

    await model.archiveDone()
    #expect(!FileManager.default.fileExists(atPath: fixture.directory.path))
  }
}
