import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// `tasks.lock` held as another writer holds it, so a write the model starts waits inside
/// kanban-core until the test releases it. kanban-core gives up after 3 seconds.
private struct HeldTasksLock {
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
