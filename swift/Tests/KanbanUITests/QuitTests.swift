import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

extension BoardModel {
  /// A pull-mode model whose writes wait at `hold`. Holding `tasks.lock` instead would leave the test 3 seconds, after
  /// which kanban-core gives up.
  convenience init(
    in directory: URL, holdingWritesAt hold: Hold, notificationSink: (any NotificationSink)? = nil,
    quitWaitLimit: Duration = .seconds(3_600)
  ) {
    self.init(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      beforeWrite: hold.wait, notificationSink: notificationSink, quitWaitLimit: quitWaitLimit)
  }
}

@MainActor
private final class Flag {
  var isSet = false
}

/// macOS takes a moment to confirm a request, and can confirm a later one first.
@MainActor
private final class SlowSink: NotificationSink {
  private var requests: [[BoardReminder]] = []
  private var confirmed: Set<Int> = []

  /// The tasks in the latest request, which replaces the ones before it, or nil until macOS has confirmed it.
  var remindedTasks: [String]? {
    guard let latest = requests.last, confirmed.contains(requests.count - 1) else { return nil }
    return latest.map(\.taskId)
  }

  func deliveredIDs() async -> Set<String> { [] }
  func post(_ notification: BoardNotification) {}
  func withdraw(_ ids: Set<String>) {}
  func schedule(_ reminders: [BoardReminder]) async -> NotificationAuthorization {
    let request = requests.count
    requests.append(reminders)
    try? await Task.sleep(for: .milliseconds(200))
    confirmed.insert(request)
    return .on
  }
}

@MainActor
@Suite(.endsHangs, .opensHolds)
struct QuitTests {
  @Test func quittingWaitsForATaskEditInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let hold = Hold()
    let model = BoardModel(in: directory, holdingWritesAt: hold)
    await model.refresh()
    await model.open("KAN-7")

    let archive = Task { await model.archive(on: "KAN-7") }
    try await shutDown(model, in: directory, whileAWriteWaitsAt: hold)

    #expect(try Board(dataDir: directory.path).snapshot().archivedTasks.map(\.id) == ["KAN-7"])
    await archive.value
    #expect(model.detailActionError == nil)
  }

  @Test func quittingWaitsForArchiveAllInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let hold = Hold()
    let model = BoardModel(in: directory, holdingWritesAt: hold)
    await model.refresh()
    model.section = .done
    let confirmation = try #require(model.archiveDoneConfirmation)

    let archive = Task { await model.archiveAllDone(confirmed: confirmation) }
    #expect(await eventually { model.archiveDoneConfirmation == nil })
    try await shutDown(model, in: directory, whileAWriteWaitsAt: hold)

    #expect(try Board(dataDir: directory.path).snapshot().archivedTasks.map(\.id) == ["KAN-7"])
    await archive.value
    #expect(model.archiveDoneError == nil)
  }

  @Test func quittingWaitsForADismissalInFlightAndLeavesNoLock() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let hold = Hold()
    let model = BoardModel(in: directory, holdingWritesAt: hold)
    await model.refresh()
    model.unassignedNotice = .failed("An earlier failure")

    let dismissal = model.dismiss(sessions: ["codex:loose"])
    #expect(await eventually { model.unassignedNotice == nil }, "the write clears it as it starts")
    try await shutDown(model, in: directory, whileAWriteWaitsAt: hold)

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
    let hold = Hold()
    let model = BoardModel(in: directory, holdingWritesAt: hold, notificationSink: sink)
    if live {
      await model.startLive()
      try #require(await eventually { model.phase == .ready })
    } else {
      await model.refresh()
    }
    if detailOpen { await model.open("KAN-2") }

    let snooze = Task.immediate { await model.snooze("KAN-2", .tomorrow) }
    try await shutDown(model, in: directory, whileAWriteWaitsAt: hold)
    #expect(sink.remindedTasks == ["KAN-2"])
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
    #expect(sink.remindedTasks == ["KAN-2"])
  }

  @Test func quittingStopsWaitingForAWriteAtTheLimit() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let limit = Duration.milliseconds(300)
    let hold = Hold()
    let model = BoardModel(in: directory, holdingWritesAt: hold, quitWaitLimit: limit)
    await model.refresh()
    await model.open("KAN-7")

    let archive = Task { await model.archive(on: "KAN-7") }
    #expect(await eventually { hold.arrivals == 1 })
    let quitStarted = ContinuousClock.now
    await model.shutdown()
    #expect(ContinuousClock.now - quitStarted >= limit)
    #expect(model.isSavingDetail)

    hold.open()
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

  /// Shutdown must outlast the write that the caller started, which takes and removes `tasks.lock` before it ends.
  private func shutDown(_ model: BoardModel, in directory: URL, whileAWriteWaitsAt hold: Hold) async throws {
    #expect(await eventually { hold.arrivals == 1 })
    let stopped = Flag()
    let shutdown = Task {
      await model.shutdown()
      stopped.isSet = true
    }
    try await Task.sleep(for: .milliseconds(300))
    #expect(!stopped.isSet)

    hold.open()
    await shutdown.value
    #expect(!FileManager.default.fileExists(atPath: directory.appendingPathComponent("tasks.lock").path))
  }
}
