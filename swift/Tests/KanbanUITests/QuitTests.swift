import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// `tasks.lock` held as another writer holds it, so a write the model starts waits inside
/// kanban-core until the test releases it. kanban-core gives up after 3 seconds.
struct HeldTasksLock {
  let url: URL

  init(in directory: URL) throws {
    url = directory.appendingPathComponent("tasks.lock")
    try Data("held by the test".utf8).write(to: url)
  }

  var exists: Bool { FileManager.default.fileExists(atPath: url.path) }

  func release() throws {
    try FileManager.default.removeItem(at: url)
  }
}

@MainActor
private final class Flag {
  var isSet = false
}

/// macOS takes a moment to confirm a request.
@MainActor
private final class SlowSink: NotificationSink {
  private(set) var finished: [[BoardReminder]] = []

  func deliveredIDs() async -> Set<String> { [] }
  func post(_ notification: BoardNotification) {}
  func withdraw(_ ids: Set<String>) {}
  func schedule(_ reminders: [BoardReminder]) async -> NotificationAuthorization {
    try? await Task.sleep(for: .milliseconds(200))
    finished.append(reminders)
    return .on
  }
}

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct QuitTests {
  @Test func quittingWaitsForATaskEditInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = BoardModel(dataDirectory: directory.path, loadNow: false)
    await model.refresh()
    await model.open("KAN-7")
    let lock = try HeldTasksLock(in: directory)

    let archive = Task { await model.archive(on: "KAN-7") }
    #expect(await eventually { model.isSavingDetail })
    try await shutDown(model, whileWritingBehind: lock)

    #expect(try Board(dataDir: directory.path).snapshot().archivedTasks.map(\.id) == ["KAN-7"])
    await archive.value
    #expect(model.detailActionError == nil)
  }

  @Test func quittingWaitsForArchiveAllInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = BoardModel(dataDirectory: directory.path, loadNow: false)
    await model.refresh()
    model.section = .done
    let confirmation = try #require(model.archiveDoneConfirmation)
    let lock = try HeldTasksLock(in: directory)

    let archive = Task { await model.archiveAllDone(confirmed: confirmation) }
    #expect(await eventually { model.archiveDoneConfirmation == nil })
    try await shutDown(model, whileWritingBehind: lock)

    #expect(try Board(dataDir: directory.path).snapshot().archivedTasks.map(\.id) == ["KAN-7"])
    await archive.value
    #expect(model.archiveDoneError == nil)
  }

  @Test func quittingWaitsForADismissalInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = BoardModel(dataDirectory: directory.path, loadNow: false)
    await model.refresh()
    model.unassignedNotice = .failed("An earlier failure")
    let lock = try HeldTasksLock(in: directory)

    let dismissal = model.dismiss(sessions: ["codex:loose"])
    #expect(await eventually { model.unassignedNotice == nil }, "the write clears it as it starts")
    try await shutDown(model, whileWritingBehind: lock)

    #expect(try Board(dataDir: directory.path).snapshot().dismissed.map(\.key) == ["codex:loose"])
    await dismissal.value
    #expect(model.claimingSessions.isEmpty)
  }

  /// The write has finished when quitting looks, and the board that has the snooze was not read yet.
  @Test(arguments: [false, true], [false, true])
  func quittingWaitsUntilMacOSHasTheReminderOfASnoozeInFlight(live: Bool, detailOpen: Bool) async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let sink = SlowSink()
    let model = BoardModel(dataDirectory: directory.path, loadNow: false, notificationSink: sink)
    if live {
      await model.startLive()
      try #require(await eventually { model.phase == .ready })
    } else {
      await model.refresh()
    }
    if detailOpen { await model.open("KAN-2") }
    let lock = try HeldTasksLock(in: directory)

    let snooze = Task.immediate { await model.snooze("KAN-2", .tomorrow) }
    try await shutDown(model, whileWritingBehind: lock)
    #expect(sink.finished.last?.map(\.taskId) == ["KAN-2"])
    await snooze.value
  }

  @Test func quittingWaitsForASnoozeThatMacOSHasNotConfirmed() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let sink = SlowSink()
    let model = BoardModel(dataDirectory: directory.path, loadNow: false, notificationSink: sink)
    await model.refresh()
    await model.snooze("KAN-2", .tomorrow)
    await model.shutdown()
    #expect(sink.finished.last?.map(\.taskId) == ["KAN-2"])
  }

  @Test func quittingStopsWaitingForAWriteAtTheLimit() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let limit = Duration.milliseconds(300)
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      quitWaitLimit: limit)
    await model.refresh()
    await model.open("KAN-7")
    let lock = try HeldTasksLock(in: directory)

    let archive = Task { await model.archive(on: "KAN-7") }
    #expect(await eventually { model.isSavingDetail })
    let quitStarted = ContinuousClock.now
    await model.shutdown()
    #expect(ContinuousClock.now - quitStarted >= limit)
    #expect(model.isSavingDetail)

    try lock.release()
    await archive.value
  }

  @Test func noTaskWriteStartsOnceQuittingBegins() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let tasks = directory.appendingPathComponent("tasks.jsonl")
    let model = BoardModel(dataDirectory: directory.path, loadNow: false)
    await model.refresh()
    await model.open("KAN-7")
    let ledger = try Data(contentsOf: tasks)

    await model.shutdown()
    #expect(await model.createTask(title: "After quit") == .quitting)
    #expect(await model.createTask(fromSession: "codex:loose", title: "After quit") == .quitting)
    #expect(await model.assign(session: "codex:loose", to: "KAN-6") == .quitting)
    await model.dismiss(sessions: ["codex:loose"]).value
    await model.archive(on: "KAN-7")
    #expect(model.detailActionError == nil)
    model.section = .done
    await model.archiveAllDone(confirmed: try #require(model.archiveDoneConfirmation))
    #expect(model.archiveDoneError == nil)
    #expect(model.unassignedNotice == nil)
    #expect(try Data(contentsOf: tasks) == ledger)
  }

  /// A write the caller started is waiting for `lock`. Shutdown must outlast it, and the write must
  /// take and remove the lock before shutdown returns.
  private func shutDown(_ model: BoardModel, whileWritingBehind lock: HeldTasksLock) async throws {
    let stopped = Flag()
    let shutdown = Task {
      await model.shutdown()
      stopped.isSet = true
    }
    try await Task.sleep(for: .milliseconds(300))
    #expect(!stopped.isSet)

    try lock.release()
    await shutdown.value
    #expect(!lock.exists)
  }
}
