import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let utc = TimeZone(identifier: "UTC")!
/// 2026-12-04 (a Friday) 10:00:00 UTC.
private let friday: UInt64 = 1_796_378_400_000

private func entry(
  _ kind: TimelineEntryKind, _ ts: UInt64, text: String? = nil, session: String? = nil, agent: String? = nil,
  by: String? = nil
) -> TimelineEntry {
  TimelineEntry(tsMs: ts, kind: kind, text: text, sessionKey: session, agent: agent, by: by)
}

private func detail(
  _ task: TaskView, now: UInt64 = friday, timeline: [TimelineEntry] = [], intent: String? = nil,
  note: LatestNote? = nil, next: NextStep? = nil, branch: String? = nil, worktree: String? = nil,
  recap: Recap? = nil
) -> TaskDetail {
  TaskDetail(
    nowMs: now, task: task,
    resume: ResumeContext(
      taskId: task.id, intent: intent.map { Intent(text: $0, source: .firstPrompt, sessionKey: nil, tsMs: 0) },
      latestNote: note, nextStep: next, branch: branch, worktree: worktree,
      sessions: task.sessions, recap: recap),
    timeline: timeline, handoff: "Continue \(task.id)")
}

@Test func detailShowsNextStepSourceIntentAndSessions() {
  let sessions = [
    session("7f3a2c1e", agent: "claude", state: .working, last: friday - 12_000, resume: "claude --resume 7f3a"),
    session("019a4d2b", state: .idle, last: friday - 360_000),
  ]
  let projection = DetailProjection(
    detail: detail(
      task("KAN-19", .working, updated: friday - 12_000, sessions: sessions),
      intent: "  Add task_timeline  ",
      next: NextStep(
        text: "Cover equal timestamps", source: .sessionTurn, sessionKey: "claude:7f3a2c1e", agent: "claude",
        tsMs: friday - 12_000),
      branch: "feat/core-timeline",
      worktree: FileManager.default.homeDirectoryForCurrentUser.path + "/src/kanban"),
    timeZone: utc)

  #expect(projection.title == "Task KAN-19")
  #expect(projection.status == .working)
  #expect(projection.statusLabel == "Working")
  #expect(projection.nextStep == .init(text: "Cover equal timestamps", source: "from Claude’s last turn, 12s ago"))
  #expect(projection.intent == "Add task_timeline")
  #expect(projection.sessions.map(\.agent) == ["Claude", "Codex"])
  #expect(projection.sessions.map(\.status) == [.working, .waiting])
  #expect(projection.sessions.map(\.state) == ["working", "idle"])
  #expect(projection.sessions.map(\.lastActive) == ["12 seconds ago", "6 minutes ago"])
  #expect(projection.sessions.map(\.resumeCommand) == ["claude --resume 7f3a", nil])
  #expect(projection.branch == "feat/core-timeline")
  #expect(projection.worktree == "~/src/kanban")
  #expect(projection.agents == "Claude and Codex")
  #expect(projection.updated == "12 seconds ago")
}

@Test func missingContextLeavesTheOptionalSectionsEmpty() {
  let projection = DetailProjection(
    detail: detail(
      task("KAN-6", .open, updated: friday - 1_000, created: friday - 3_600_000),
      timeline: [entry(.created, friday - 3_600_000, text: "Task KAN-6", by: "user")]),
    timeZone: utc)

  #expect(projection.statusLabel == "Open")
  #expect(projection.nextStep == nil)
  #expect(projection.intent == nil)
  #expect(projection.sessions.isEmpty)
  #expect(projection.branch == nil)
  #expect(projection.agents == nil)
  #expect(projection.latestNote == nil)
  #expect(projection.recap == nil)
  #expect(projection.activity.map(\.action) == ["created the task"])
  #expect(projection.created == "09:00 by you")
}

@Test func recapNamesTheAgentItCameFromAndItsAge() {
  func recap(_ source: RecapSource, _ key: String, ts: UInt64?) -> DetailProjection.RecapLine? {
    DetailProjection(
      detail: detail(
        task("KAN-8", .idle),
        recap: Recap(text: "Fixed the redirect; tests pass.", source: source, tsMs: ts, sessionKey: key)),
      timeZone: utc
    ).recap
  }

  #expect(
    recap(.claudeRecap, "claude:7f3a", ts: friday - 7_200_000)
      == .init(text: "Fixed the redirect; tests pass.", heading: "Recap · from Claude, 2h ago"))
  #expect(recap(.claudeRecap, "claude:7f3a", ts: friday - 2_000)?.heading == "Recap · from Claude, just now")
  #expect(recap(.claudeRecap, "claude:7f3a", ts: nil)?.heading == "Recap · from Claude")
  let tenDaysAgo = friday - 10 * 86_400_000
  #expect(
    recap(.claudeRecap, "claude:7f3a", ts: tenDaysAgo)?.heading
      == "Recap · from Claude, \(RelativeTime.short(tenDaysAgo, now: friday))")
  #expect(
    recap(.codexThreadTitle, "codex:019a", ts: friday - 3 * 86_400_000)?.heading
      == "Recap · Codex thread title, 3d ago")
  #expect(DetailProjection(task: task("KAN-8", .idle), now: friday).recap == nil)
}

@Test func latestNoteFallbackNamesItsSource() {
  let projection = DetailProjection(
    detail: detail(
      task("KAN-5", .idle),
      note: LatestNote(tsMs: friday - 300_000, text: "check CI", sessionKey: "codex:abc"),
      next: NextStep(text: "check CI", source: .latestNote, sessionKey: "codex:abc", agent: nil, tsMs: friday - 300_000)),
    timeZone: utc)

  #expect(projection.nextStep?.source == "from the latest note, 5m ago")
  #expect(projection.latestNote == "check CI")
  #expect(projection.latestNoteSource == "Codex · 5m")
}

@Test func kanbanIsTheActorOfItsOwnArchive() {
  let timeline = [
    entry(.done, friday - 9 * 86_400_000, by: "user"),
    entry(.archived, friday - 2 * 86_400_000, by: "auto"),
    entry(.unarchived, friday - 86_400_000, by: "user"),
    entry(.archived, friday - 3_600_000, by: "user"),
  ]
  let rows = DetailProjection(detail: detail(task("KAN-30", .done), timeline: timeline), timeZone: utc).activity

  #expect(rows.map(\.who) == ["You", "You", "Kanban", "You"])
  #expect(rows.map(\.action) == ["archived", "unarchived", "archived", "marked it done"])
}

@Test func activityIsNewestFirstWithWhoActionTextAndClockTime() {
  let timeline = [
    entry(.created, friday - 10 * 86_400_000, text: "Timeline", by: "user"),
    entry(.nextStepEdited, friday - 2 * 86_400_000, text: "Timeline", by: "user"),
    entry(.claimed, friday - 3_600_000, session: "codex:019a4d2b", agent: "codex", by: "agent"),
    entry(.sessionStarted, friday - 3_000_000, text: "Timeline review", session: "codex:019a4d2b", agent: "codex"),
    entry(.note, friday - 600_000, text: "Use last_event_ms", session: "codex:019a4d2b", agent: "codex", by: "agent"),
    entry(.blocked, friday - 500_000, text: "Need a label", by: nil),
    entry(.lastActivity, friday - 60_000, text: "Timeline review", session: "codex:019a4d2b", agent: "codex"),
  ]
  let rows = DetailProjection(detail: detail(task("KAN-19", .working), timeline: timeline), timeZone: utc).activity

  #expect(
    rows.map(\.action) == [
      "was last active", "blocked", "added a note", "started", "claimed the task",
      "set the next step", "created the task",
    ])
  #expect(rows.map(\.who) == ["Codex 019a", "You", "Codex", "Codex 019a", "Codex", "You", "You"])
  #expect(rows.map(\.marker) == [.session, .blocked, .note, .session, .op, .op, .op])
  #expect(
    rows.map(\.text) == [
      nil, "Need a label", "Use last_event_ms", "Timeline review", nil, "Timeline", nil,
    ])
  #expect(rows.map(\.time) == ["09:59", "09:51", "09:50", "09:10", "09:00", "Wed", "Nov 24"])
  #expect(Set(rows.map(\.id)).count == rows.count)
}

@Test func activityRowsKeepTheirIDsWhenEarlierEventsJoinTheTimeline() {
  let note = entry(.note, friday - 600_000, text: "Later note", by: "user")
  let twin = entry(.note, friday - 600_000, text: "Same time", by: "user")
  let before = DetailProjection(
    detail: detail(task("KAN-21", .working), timeline: [entry(.created, friday - 86_400_000, by: "user"), note, twin]),
    timeZone: utc
  ).activity
  let after = DetailProjection(
    detail: detail(
      task("KAN-21", .working),
      timeline: [
        entry(.created, friday - 86_400_000, by: "user"),
        entry(.sessionStarted, friday - 3_600_000, text: "Older session", session: "codex:019a4d2b", agent: "codex"),
        entry(.note, friday - 600_000, text: "Another session, same time", session: "codex:019a4d2b", agent: "codex"),
        note, twin,
      ]),
    timeZone: utc
  ).activity

  #expect(before.prefix(2).map(\.id) == after.prefix(2).map(\.id), "Earlier events and other sessions at the same time do not shift them")
  #expect(before[0].id != before[1].id, "Events at the same time stay apart")
}

@Test func sessionStateRowsShowTheStateAndWhatTheSessionWaitedOn() {
  let session = (key: "claude:7f3a90", agent: "claude")
  let timeline = [
    entry(.sessionWorking, friday - 300_000, session: session.key, agent: session.agent),
    entry(.sessionNeedsInput, friday - 240_000, text: "PermissionRequest: Bash", session: session.key, agent: session.agent),
    entry(.sessionIdle, friday - 120_000, session: session.key, agent: session.agent),
  ]
  let rows = DetailProjection(detail: detail(task("KAN-20", .working), timeline: timeline), timeZone: utc).activity

  #expect(rows.map(\.action) == ["went idle", "needed your input", "started working"])
  #expect(rows.map(\.who) == ["Claude 7f3a", "Claude 7f3a", "Claude 7f3a"])
  #expect(rows.map(\.marker) == [.idle, .needsYou, .working])
  #expect(rows.map(\.text) == [nil, "PermissionRequest: Bash", nil])
  #expect(rows.map(\.time) == ["09:58", "09:56", "09:55"])
}

@Test func editRowsSayWhatYouSetOrClearedAndTheNextStepSaysItWasEdited() {
  let timeline = [
    entry(.intentEdited, friday - 300_000, text: "Ship the resume panel", by: "user"),
    entry(.nextStepEdited, friday - 240_000, text: "Review the copy", by: "user"),
    entry(.intentEdited, friday - 120_000, by: "user"),
  ]
  let next = NextStep(text: "Review the copy", source: .edited, sessionKey: nil, agent: nil, tsMs: friday - 240_000)
  let projection = DetailProjection(
    detail: detail(task("KAN-21", .idle), timeline: timeline, next: next), timeZone: utc)

  #expect(projection.nextStep == .init(text: "Review the copy", source: "edited 4m ago"))
  #expect(projection.activity.map(\.action) == ["cleared the intent", "set the next step", "set the intent"])
  #expect(projection.activity.map(\.who) == ["You", "You", "You"])
  #expect(projection.activity.map(\.marker) == [.op, .op, .op])
  #expect(projection.activity.map(\.text) == [nil, "Review the copy", "Ship the resume panel"])
}

@Test func absoluteTimeUsesClockWeekdayThenDate() {
  #expect(AbsoluteTime.short(friday - 60_000, now: friday, timeZone: utc) == "09:59")
  #expect(AbsoluteTime.short(friday - 86_400_000, now: friday, timeZone: utc) == "Thu")
  #expect(AbsoluteTime.short(friday - 10 * 86_400_000, now: friday, timeZone: utc) == "Nov 24")
  #expect(AbsoluteTime.withTime(friday - 86_400_000, now: friday, timeZone: utc) == "Thu 10:00")
}

/// Returns a canned detail per task, and can hold one task's read until released.
private final class DetailReader: @unchecked Sendable {
  private let lock = NSLock()
  private var held: String?
  private let gate = DispatchSemaphore(value: 0)
  private let heldReadStarted = DispatchSemaphore(value: 0)
  private var failing: Set<String> = []
  private var beforeRead: ((String) throws -> Void)?
  private var recorded: [String] = []

  var reads: [String] { lock.withLock { recorded } }

  /// Runs once, inside the next read, before it reads the logs.
  func onNextRead(_ body: @escaping (String) throws -> Void) {
    lock.withLock { beforeRead = body }
  }

  /// Blocks until the held read has started, or gives up after `seconds`.
  func waitForHeldRead(seconds: Double = 5) -> Bool {
    heldReadStarted.wait(timeout: .now() + seconds) == .success
  }

  func hold(_ taskID: String) {
    lock.withLock { held = taskID }
  }

  func release() { gate.signal() }

  func fail(_ taskID: String) {
    lock.withLock { _ = failing.insert(taskID) }
  }

  func read(_ board: Board, _ taskID: String) throws -> TaskDetail {
    let (shouldHold, shouldFail, hook) = lock.withLock {
      recorded.append(taskID)
      defer {
        if held == taskID { held = nil }
        beforeRead = nil
      }
      return (held == taskID, failing.contains(taskID), beforeRead)
    }
    try hook?(taskID)
    if shouldHold {
      heldReadStarted.signal()
      _ = gate.wait(timeout: .now() + 10)
    }
    if shouldFail { throw BoardError.NotFound(message: "task \(taskID)") }
    guard let task = try board.snapshot().tasks.first(where: { $0.id == taskID }) else {
      throw BoardError.NotFound(message: "task \(taskID)")
    }
    return detail(task)
  }
}

@MainActor
private func makeModel(_ reader: DetailReader) async throws -> (BoardModel, URL) {
  let directory = try LiveFixture.makeDirectory()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
    readDetail: taskReads(reader.read))
  await model.refresh()
  return (model, directory)
}

@MainActor
@Test func openLoadsTheDetailAndCloseReturnsToTheSelectedCard() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open("KAN-5")
  #expect(model.openTaskID == "KAN-5")
  #expect(model.selectedTaskID == "KAN-5")
  #expect(model.detail?.task.id == "KAN-5")

  await model.refresh()
  #expect(reader.reads == ["KAN-5", "KAN-5"])

  model.closeDetail()
  #expect(model.openTaskID == nil)
  #expect(model.detail == nil)
  #expect(model.selectedTaskID == "KAN-5")
}

@MainActor
@Test func neighborsStayInTheOpenTasksColumn() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  let waiting = try #require(model.projection?.cards(in: .waiting).map(\.id))
  #expect(waiting.count == 3)

  await model.open(waiting[0])
  await model.openNeighbor(-1)
  #expect(model.openTaskID == waiting[0])
  await model.openNeighbor(1)
  #expect(model.openTaskID == waiting[1])
  await model.openNeighbor(1)
  await model.openNeighbor(1)
  #expect(model.openTaskID == waiting[2])
  #expect(model.detail?.task.id == waiting[2])
}

@MainActor
@Test func aSlowDetailForAnEarlierTaskIsDiscarded() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }

  reader.hold("KAN-1")
  let slow = Task { await model.open("KAN-1") }
  try #require(await runBlocking { reader.waitForHeldRead() }, "the slow read never started")
  await model.open("KAN-3")
  reader.release()
  await slow.value

  #expect(model.openTaskID == "KAN-3")
  #expect(model.detail?.task.id == "KAN-3")
}

@MainActor
@Test func theHandoffWaitsForEachVisitsReadButNotForAnEdit() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  defer { reader.release() }

  reader.hold("KAN-5")
  let opening = Task { await model.open("KAN-5") }
  try #require(await runBlocking { reader.waitForHeldRead() }, "the detail read never started")
  #expect(model.page == .task("KAN-5"))
  #expect(model.handoff == nil, "the snapshot on screen has no handoff")
  reader.release()
  await opening.value
  #expect(model.handoff == "Continue KAN-5")

  model.beginEditing(.nextStep)
  #expect(model.draft != nil)
  #expect(model.handoff == "Continue KAN-5", "copying does not touch the draft")
  model.cancelEditing()

  await model.goBack()?.value
  #expect(model.handoff == nil, "no detail is open")
  reader.hold("KAN-5")
  let returning = model.goForward()
  try #require(await runBlocking { reader.waitForHeldRead() }, "the detail read never started")
  #expect(model.detail?.task.id == "KAN-5", "the detail saved in history is on screen")
  #expect(model.handoff == nil, "this visit has not read the task yet")
  reader.release()
  await returning?.value
  #expect(model.handoff == "Continue KAN-5")
}

@MainActor
@Test func historyWithoutCachedDetailPreviewsAndRestoresTheSnapshot() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  defer { reader.release() }
  model.setPagePresentationActive(true)

  reader.hold("KAN-5")
  let opening = Task { await model.open("KAN-5") }
  try #require(await runBlocking { reader.waitForHeldRead() }, "the detail read never started")
  let task = try #require(model.projection?.task("KAN-5"))
  #expect(model.detailPage(for: "KAN-5") == .partial(task))
  #expect(model.pageTurn == nil)

  model.goBack(animated: false)
  #expect(model.pageTurn == nil)
  let target = try #require(model.forwardHistory.last)
  #expect(target.detail == nil)
  #expect(model.detailPage(for: "KAN-5", revealing: target) == .partial(task))
  reader.release()
  await opening.value

  let load = model.goForward()
  #expect(model.detailPage(for: "KAN-5") == .partial(task))
  #expect(!model.canActOnDetail)
  let forward = try #require(model.pageTurn)
  #expect(forward.arrival == .arriving(.forward))
  await load?.value
  let detail = try #require(model.detail)
  #expect(model.detailPage(for: "KAN-5") == .loaded(detail))

  model.finishPageTurn(forward.id)
  model.goBack()
  #expect(model.pageTurn?.arrival == .arriving(.back))
  let cached = try #require(model.forwardHistory.last)
  #expect(model.detailPage(for: "KAN-5", revealing: cached) == .loaded(detail))
}

@MainActor
@Test func anUnknownTaskShowsTheError() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }

  await model.open("KAN-99")
  #expect(model.detail == nil)
  #expect(model.detailError == "task KAN-99")
  #expect(model.detailPage(for: "KAN-99") == .failed("task KAN-99"))
}

@Test func taskDetailThroughRustCarriesTheClaudeRecap() throws {
  let fixture = try RecapFixture(recap: "Fixed the redirect.")
  defer { try? FileManager.default.removeItem(at: fixture.root) }

  let detail = try Board(dataDir: fixture.data.path).taskDetail(taskId: "KAN-1")

  #expect(
    detail.resume.recap
      == Recap(text: "Fixed the redirect.", source: .claudeRecap, tsMs: friday - 7_200_000, sessionKey: "claude:s1"))
  #expect(DetailProjection(detail: detail).recap?.text == "Fixed the redirect.")
}

@MainActor
@Test func theAppEnvironmentCanKeepRecapsOutOfTheDetail() async throws {
  let fixture = try RecapFixture(recap: "Fixed the redirect.")
  defer { try? FileManager.default.removeItem(at: fixture.root) }

  for (environment, recap) in [([:], "Fixed the redirect."), (["KANBAN_NO_TEXT": "1"], nil)] as [([String: String], String?)] {
    let model = BoardModel(dataDirectory: fixture.data.path, loadNow: false, environment: environment)
    await model.refresh()
    await model.open("KAN-1")
    #expect(model.detail?.task.id == "KAN-1")
    #expect(model.detail?.resume.recap?.text == recap, "\(environment)")
  }
}

@Test func taskDetailThroughRustMatchesTheBoardAndCopiesTheRustResumeCommand() throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  let board = try Board(dataDir: directory.path)
  let snapshotTask = try #require(try board.snapshot().tasks.first { $0.id == "KAN-5" })

  let detail = try board.taskDetail(taskId: "kan-5")

  #expect(detail.task.id == "KAN-5")
  #expect(detail.task.title == snapshotTask.title)
  #expect(detail.resume.nextStep?.text == "write docs")
  #expect(detail.resume.nextStep?.source == .sessionTurn)
  #expect(detail.resume.intent?.text == "Draft docs")
  #expect(detail.timeline.map(\.kind) == [.created, .claimed, .sessionStarted, .sessionWorking, .sessionIdle])
  let projection = DetailProjection(detail: detail)
  #expect(projection.sessions.first?.resumeCommand == detail.task.sessions.first?.resumeCommand)
  #expect(projection.sessions.first?.resumeCommand != nil)
  #expect(throws: BoardError.self) { try board.taskDetail(taskId: "KAN-99") }
}

@MainActor
@Test func aRefreshRequestedWhileTheDetailLoadsReadsTheBoardAgain() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("KAN-5")

  reader.hold("KAN-5")
  let first = Task { await model.refresh() }
  try #require(await runBlocking { reader.waitForHeldRead() }, "the detail read never started")
  let written = try Board(dataDir: directory.path).createTask(title: "Written during the detail read")
  let second = Task { await model.refresh() }
  try await Task.sleep(for: .milliseconds(20))
  reader.release()
  await first.value
  await second.value

  let ids = BoardColumn.allCases.flatMap { model.projection?.cards(in: $0) ?? [] }.map(\.id)
  #expect(ids.contains(written))
  #expect(model.detail?.task.id == "KAN-5")
}

@MainActor
@Test func creatingATaskFromAnOpenDetailShowsTheBoardWithTheNewCard() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("KAN-5")

  guard case .created(let id) = await model.createTask(title: "From the detail") else {
    Issue.record("create failed")
    return
  }
  #expect(model.openTaskID == nil)
  #expect(model.detail == nil)
  #expect(model.selectedTaskID == id)
}

@MainActor
@Test func aFailedDetailRefreshReplacesTheOlderDetail() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("KAN-5")
  #expect(model.detail?.task.id == "KAN-5")

  reader.fail("KAN-5")
  await model.refresh()
  #expect(model.detail == nil)
  #expect(model.detailError == "task KAN-5")
  #expect(model.openTaskID == "KAN-5")
}

@MainActor
@Test func aTaskThatChangesColumnBetweenTheTwoReadsIsNavigatedInItsNewColumn() async throws {
  let reader = DetailReader()
  let (model, directory) = try await makeModel(reader)
  defer { try? FileManager.default.removeItem(at: directory) }
  await model.open("KAN-5")
  #expect(model.projection?.cards(in: .waiting).contains { $0.id == "KAN-5" } == true)

  // KAN-5 is blocked after the board read but before the detail read.
  let log = directory.appendingPathComponent("tasks.jsonl")
  reader.onNextRead { _ in
    let now = UInt64(Date().timeIntervalSince1970 * 1_000)
    let handle = try FileHandle(forWritingTo: log)
    defer { try? handle.close() }
    try handle.seekToEnd()
    try handle.write(contentsOf: Data(#"\#n{"ts_ms":\#(now),"op":"block","task":"KAN-5","text":"Need a label"}"#.utf8))
  }
  await model.refresh()

  #expect(model.detail?.task.status == .blocked)
  #expect(model.projection?.cards(in: .blocked).contains { $0.id == "KAN-5" } == true)
  let blocked = try #require(model.projection?.cards(in: .blocked).map(\.id))
  let index = try #require(blocked.firstIndex(of: "KAN-5"))
  await model.openNeighbor(index == 0 ? 1 : -1)
  #expect(blocked.contains(try #require(model.openTaskID)))
}

@MainActor
@Test func jAndKWaitWhileTheBoardDisagreesWithTheDetail() async throws {
  let directory = try LiveFixture.makeDirectory()
  defer { try? FileManager.default.removeItem(at: directory) }
  // Freeze the board before the block to simulate a refresh that cannot catch up.
  let frozen = try Board(dataDir: directory.path).snapshot()
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { _ in frozen })
  await model.refresh()
  let waiting = try #require(model.projection?.cards(in: .waiting).map(\.id))
  let index = try #require(waiting.firstIndex(of: "KAN-5"))
  #expect(waiting.indices.contains(index + 1) || waiting.indices.contains(index - 1))

  let log = directory.appendingPathComponent("tasks.jsonl")
  let handle = try FileHandle(forWritingTo: log)
  try handle.seekToEnd()
  let now = UInt64(Date().timeIntervalSince1970 * 1_000)
  try handle.write(contentsOf: Data(#"\#n{"ts_ms":\#(now),"op":"block","task":"KAN-5","text":"Need a label"}"#.utf8))
  try handle.close()

  await model.open("KAN-5")
  #expect(model.detail?.task.status == .blocked)
  await model.openNeighbor(waiting.indices.contains(index + 1) ? 1 : -1)
  #expect(model.openTaskID == "KAN-5")
}

/// Serves an older snapshot until told to catch up, and can pause the next read.
private final class SnapshotGate: @unchecked Sendable {
  private let lock = NSLock()
  private let frozen: BoardSnapshot
  private var stale = true
  private var holdNext = false
  private let started = DispatchSemaphore(value: 0)
  private let gate = DispatchSemaphore(value: 0)

  init(frozen: BoardSnapshot) { self.frozen = frozen }

  func holdNextRead() { lock.withLock { holdNext = true } }

  func waitForHeldRead() -> Bool { started.wait(timeout: .now() + 5) == .success }

  /// Lets the held read finish with the live logs.
  func catchUpAndRelease() {
    lock.withLock { stale = false }
    gate.signal()
  }

  func read(_ board: Board) throws -> BoardSnapshot {
    let hold = lock.withLock {
      defer { holdNext = false }
      return holdNext
    }
    if hold {
      started.signal()
      _ = gate.wait(timeout: .now() + 10)
    }
    return try lock.withLock { stale } ? frozen : board.snapshot()
  }
}

/// KAN-5 blocked after the board read, so the detail shows Blocked while the board still shows
/// it in Waiting, where J would open KAN-6.
@MainActor
private func makeDisagreeingModel() async throws -> (BoardModel, SnapshotGate, URL) {
  let directory = try LiveFixture.makeDirectory()
  let gate = SnapshotGate(frozen: try Board(dataDir: directory.path).snapshot())
  let model = BoardModel(
    dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: gate.read)
  await model.refresh()
  let handle = try FileHandle(forWritingTo: directory.appendingPathComponent("tasks.jsonl"))
  try handle.seekToEnd()
  let now = UInt64(Date().timeIntervalSince1970 * 1_000)
  try handle.write(contentsOf: Data(#"\#n{"ts_ms":\#(now),"op":"block","task":"KAN-5","text":"Need a label"}"#.utf8))
  try handle.close()
  await model.open("KAN-5")
  #expect(model.detail?.task.status == .blocked)
  let waiting = model.projection?.cards(in: .waiting).map(\.id) ?? []
  #expect(waiting.firstIndex(of: "KAN-6") == waiting.firstIndex(of: "KAN-5").map { $0 + 1 })
  return (model, gate, directory)
}

@MainActor
@Test func aWaitingKeyMovesInTheNewColumnOnceTheBoardCatchesUp() async throws {
  let (model, gate, directory) = try await makeDisagreeingModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  gate.holdNextRead()
  let key = Task { await model.openNeighbor(1) }
  try #require(await runBlocking { gate.waitForHeldRead() }, "the board read never started")
  gate.catchUpAndRelease()
  await key.value

  #expect(model.projection?.cards(in: .blocked).map(\.id) == ["KAN-5", "KAN-2"])
  #expect(model.openTaskID == "KAN-2")
}

@MainActor
@Test func aWaitingKeyIsDroppedWhenTheUserLeavesAndComesBack() async throws {
  let (model, gate, directory) = try await makeDisagreeingModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  gate.holdNextRead()
  let key = Task { await model.openNeighbor(1) }
  try #require(await runBlocking { gate.waitForHeldRead() }, "the board read never started")
  model.section = .needsYou
  model.section = .board
  gate.catchUpAndRelease()
  await key.value

  #expect(model.openTaskID == nil, "leaving closed the detail, and the key opened nothing")
  #expect(model.section == .board)
}

@MainActor
@Test func aWaitingKeyDoesNotPullTheUserBackFromNeedsYou() async throws {
  let (model, gate, directory) = try await makeDisagreeingModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  gate.holdNextRead()
  let key = Task { await model.openNeighbor(1) }
  try #require(await runBlocking { gate.waitForHeldRead() }, "the board read never started")
  model.section = .needsYou
  gate.catchUpAndRelease()
  await key.value

  #expect(model.section == .needsYou)
  #expect(model.openTaskID == nil, "the key did not reopen a detail behind Needs you")
  await model.goBack()?.value
  #expect(model.page == .task("KAN-5"))
}

@MainActor
@Test func aWaitingKeyDoesNotReplaceTheDetailUnderThePalette() async throws {
  let (model, gate, directory) = try await makeDisagreeingModel()
  defer { try? FileManager.default.removeItem(at: directory) }

  gate.holdNextRead()
  let key = Task { await model.openNeighbor(1) }
  try #require(await runBlocking { gate.waitForHeldRead() }, "the board read never started")
  model.paletteOpen = true
  let navigation = model.navigation
  gate.catchUpAndRelease()
  await key.value

  #expect(model.openTaskID == "KAN-5")
  #expect(model.navigation == navigation, "a page change would close the palette")
}
