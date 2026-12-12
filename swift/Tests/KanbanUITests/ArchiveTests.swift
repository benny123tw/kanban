import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
@Test func archivedTasksHaveASeparateListAndTheirDetailsRemainReachable() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  for index in 0..<10 {
    let id = try board.createTask(title: "Done \(index)")
    _ = try board.markDone(taskId: id)
  }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  model.section = .done
  #expect(model.archivedTasksLabel == nil)
  #expect(model.projection?.doneOverflow == 1)

  await model.open("KAN-7")
  let done = DetailProjection(detail: try #require(model.detail))
  #expect(done.isDone)
  #expect(done.statusLabel == "Done")
  #expect(done.archiveButtonTitle == "Archive")

  await model.archive(on: "KAN-7")
  #expect(model.openTaskID == "KAN-7")
  #expect(model.projection?.taskCount == 16)
  #expect(model.projection?.openTaskCount == 6)
  #expect(model.projection?.doneCount == 10)
  #expect(model.projection?.doneOverflow == 0)
  #expect(model.projection?.doneGroups(now: model.nowMs).flatMap(\.cards).contains { $0.id == "KAN-7" } == false)
  #expect(model.projection?.column(of: "KAN-7") == nil)

  await model.goBack()?.value
  #expect(model.page == .done)
  #expect(model.archivedTasksLabel == "1 archived")
  #expect(!model.showsArchivedTasks)
  #expect(model.visibleArchivedCards.isEmpty)
  model.showsArchivedTasks.toggle()
  #expect(model.visibleArchivedCards.map(\.id) == ["KAN-7"])
  model.showsArchivedTasks.toggle()
  #expect(model.visibleArchivedCards.isEmpty)
  model.showsArchivedTasks.toggle()
  await model.open(try #require(model.visibleArchivedCards.first?.id))
  let archived = DetailProjection(detail: try #require(model.detail))
  #expect(archived.isDone)
  #expect(archived.statusLabel == "Archived")
  #expect(archived.archiveButtonTitle == "Unarchive")
  #expect(archived.activity.first?.action == "archived")

  await model.unarchive(on: "KAN-7")
  #expect(model.archivedTasksLabel == nil)
  #expect(model.projection?.doneCount == 11)
  let restored = DetailProjection(detail: try #require(model.detail))
  #expect(restored.archiveButtonTitle == "Archive")
  #expect(restored.activity.first?.action == "unarchived")
}

@MainActor
@Test func archivePaletteActionsRequireAnActionableDetailAndKeepReopen() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  await model.open("KAN-7")

  #expect(model.paletteEntries.first { $0.action == .archive("KAN-7") }?.title == "Archive")
  #expect(!model.paletteEntries.contains { $0.action == .unarchive("KAN-7") })
  model.beginEditing(.intent)
  #expect(!model.paletteEntries.contains { $0.action == .archive("KAN-7") })
  await model.perform(.archive("KAN-7"))
  #expect(model.detail?.task.archivedMs == nil)
  model.cancelEditing()

  await model.perform(.archive("KAN-7"))
  #expect(model.detail?.task.archivedMs != nil)
  #expect(!model.paletteEntries.contains { $0.action == .openTask("KAN-7") })
  #expect(!model.paletteEntries.contains { $0.action == .archive("KAN-7") })
  #expect(model.paletteEntries.first { $0.action == .unarchive("KAN-7") }?.title == "Unarchive")
  #expect(model.paletteEntries.first { $0.action == .reopen("KAN-7") }?.title == "Reopen")
  model.beginEditing(.intent)
  #expect(!model.paletteEntries.contains { $0.action == .unarchive("KAN-7") })
  await model.perform(.unarchive("KAN-7"))
  #expect(model.detail?.task.archivedMs != nil)
  model.cancelEditing()

  await model.perform(.unarchive("KAN-7"))
  #expect(model.paletteEntries.contains { $0.action == .openTask("KAN-7") })
  await model.perform(.archive("KAN-7"))
  await model.perform(.reopen("KAN-7"))
  let reopened = DetailProjection(detail: try #require(model.detail))
  #expect(reopened.statusLabel == "Open")
  #expect(reopened.archiveButtonTitle == nil)
}

@MainActor
@Test func archiveAllConfirmsTheEntireDoneCountAndRejectsAChangedCount() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  for index in 0..<13 {
    let id = try board.createTask(title: "Done \(index)")
    _ = try board.markDone(taskId: id)
  }
  let model = BoardModel(dataDirectory: directory.path, loadNow: false)
  await model.refresh()
  #expect(model.archiveDoneConfirmation == nil)
  model.section = .done
  let confirmation = try #require(model.archiveDoneConfirmation)
  #expect(confirmation.count == 14)
  #expect(confirmation.title == "Archive 14 done tasks?")
  #expect(model.projection?.doneCount == 14)
  #expect(try board.snapshot().archivedTasks.isEmpty)

  _ = try board.reopen(taskId: "KAN-7")
  await model.archiveAllDone(confirmed: confirmation)
  #expect(model.archiveDoneError?.contains("number of done tasks changed") == true)
  #expect(try board.snapshot().archivedTasks.isEmpty)

  let updated = try #require(model.archiveDoneConfirmation)
  #expect(updated.count == 13)
  await model.archiveAllDone(confirmed: updated)
  #expect(model.archivedTasksLabel == "13 archived")
  #expect(model.projection?.doneCount == 0)
  #expect(model.archiveDoneConfirmation == nil)
}
