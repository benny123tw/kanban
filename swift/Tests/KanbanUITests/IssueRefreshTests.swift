import Foundation
import KanbanBindings
import Observation
import Testing

@testable import KanbanUI

/// When the linked issues are read again
@MainActor
@Suite(.endsHangs, .opensHolds) struct IssueRefreshTests {
  private let linked = task("KAN-1", .working, issue: taskIssue("AUTH-123"))

  private func refreshed(_ tasks: [TaskView], servers: [IssueSystem] = [.jira]) async throws -> IssueBoard {
    let board = try IssueBoard(tasks, servers: servers)
    await board.model.refresh()
    return board
  }

  @Test(arguments: [(true, false), (false, true), (false, false)])
  func withoutAServerOrALinkNothingIsReadAndNothingWaits(connected: Bool, hasLink: Bool) async throws {
    let f = try await refreshed(
      [hasLink ? linked : task("KAN-1", .working)], servers: connected ? [.jira] : [])
    defer { f.directory.remove() }
    f.model.appBecameActive()
    await f.model.refreshWithIssues()
    #expect(f.service.calls.isEmpty)
    #expect(f.timer.durations.isEmpty)
  }

  @Test func aServerWithoutLinkedTasksIsNotEnough() async throws {
    let f = try await refreshed([linked], servers: [.gitea])
    defer { f.directory.remove() }
    #expect(f.service.calls.isEmpty)
    #expect(f.timer.durations.isEmpty)
  }

  @Test func theIssuesAreReadAtLaunchAndEveryFiveMinutes() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all)])
    #expect(f.timer.durations == [.seconds(300)])
    f.timer.pass()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })
  }

  @Test func onlyOneRoundRunsAtATime() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    let answers = Hold()
    f.service.refreshes = answers
    await f.model.refresh()
    #expect(await eventually { answers.arrivals == 1 })
    f.model.appBecameActive()
    await f.model.refreshWithIssues()
    await f.model.refresh()
    #expect(f.service.rounds == 1)
    #expect(f.timer.durations.isEmpty, "the next one counts from the end of this one")
    answers.open()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.rounds == 1)
  }

  @Test func aReturnToTheAppReadsAgainUnlessTheLastRoundJustEnded() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    f.pass(.seconds(29))
    f.model.appBecameActive()
    await f.model.refresh()
    #expect(f.service.rounds == 1)
    f.pass(.seconds(1))
    f.model.appBecameActive()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })
    #expect(f.timer.cancellations == 1, "the five minutes start again")
  }

  /// Done tasks wait for the five minutes, a launch, or Refresh.
  @Test func aReturnReadsTheIssuesOfOpenTasks() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    f.pass(.seconds(30))
    f.model.appBecameActive()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })
    f.timer.pass()
    #expect(await eventually { f.service.rounds == 3 && f.timer.sleeping == 1 })
    await f.model.refreshWithIssues()
    #expect(await eventually { f.service.rounds == 4 })
    #expect(f.service.calls == [.refresh(.all), .refresh(.openTasks), .refresh(.all), .refresh(.all)])
  }

  @Test func aRefreshDuringTheRoundOfAReturnReadsEveryIssueAfterIt() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    let answers = Hold()
    f.service.refreshes = answers
    f.pass(.seconds(30))
    f.model.appBecameActive()
    #expect(await eventually { answers.arrivals == 1 })
    await f.model.refreshWithIssues()
    f.model.appBecameActive()
    answers.open()
    #expect(await eventually { f.service.rounds == 3 && f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all), .refresh(.openTasks), .refresh(.all)])
  }

  @Test func aRefreshDuringARetryIsNotLostToAReturn() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    f.service.unanswered = true
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    let answers = Hold()
    f.service.refreshes = answers
    f.timer.pass()
    #expect(await eventually { answers.arrivals == 1 })
    await f.model.refreshWithIssues()
    f.model.appBecameActive()
    f.service.unanswered = false
    answers.open()
    #expect(await eventually { f.service.rounds == 3 && f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all), .refresh(.unanswered), .refresh(.all)])
  }

  /// Right after the Mac wakes, or after a login, the network may not be up yet.
  @Test func aRoundWithoutAnAnswerIsTriedOnceMoreSoon() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    f.service.unanswered = true
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.timer.durations == [IssueRefreshSchedule.retryDelay])
    #expect(IssueRefreshSchedule.retryDelay < IssueRefreshSchedule.returnGap)
    f.timer.pass()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all), .refresh(.unanswered)])
    #expect(f.timer.durations.last == .seconds(300), "once only")
  }

  @Test func aRoundWithoutAnAnswerDoesNotCountForAReturn() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    f.service.unanswered = true
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    f.pass(.seconds(5))
    f.model.appBecameActive()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })
    #expect(f.timer.cancellations == 1, "the return takes the place of the retry")
    #expect(f.timer.durations.last == IssueRefreshSchedule.retryDelay)

    f.service.unanswered = false
    f.timer.pass()
    #expect(await eventually { f.service.rounds == 3 && f.timer.sleeping == 1 })
    f.pass(.seconds(29))
    f.model.appBecameActive()
    await f.model.refresh()
    #expect(f.service.calls == [.refresh(.all), .refresh(.openTasks), .refresh(.unanswered)])
  }

  /// A write reads the board again too, and starts no request.
  @Test func theUsersRefreshReadsTheIssuesAndOthersDoNot() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    await f.model.refresh()
    #expect(f.service.rounds == 1)
    await f.model.perform(.refresh)
    #expect(await eventually { f.service.rounds == 2 })
  }

  @Test func theBoardsRefreshDoesNotWaitForTheServers() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    let answers = Hold()
    f.service.refreshes = answers
    f.board.snapshot = snapshot(tasks: [linked, task("KAN-2", .open)], issueServers: [issueServer(.jira)])
    await f.model.refreshWithIssues()
    #expect(f.model.projection?.taskCount == 2)
    #expect(await eventually { answers.arrivals == 1 })
  }

  @Test func aNewServerIsReadAtOnceAlsoAfterARoundThatDidNotAskIt() async throws {
    let other = task("KAN-2", .open, issue: taskIssue("acme/web#45"))
    let f = try IssueBoard([linked, other], servers: [.jira])
    defer { f.directory.remove() }
    let answers = Hold()
    f.service.refreshes = answers
    await f.model.refresh()
    #expect(await eventually { answers.arrivals == 1 })
    f.board.snapshot.issueServers = [issueServer(.jira), issueServer(.gitea)]
    await f.model.refresh()
    answers.open()
    #expect(await eventually { f.service.rounds == 2 && f.timer.sleeping == 1 })

    f.board.snapshot.issueServers = [issueServer(.jira, id: "new token"), issueServer(.gitea)]
    await f.model.refresh()
    #expect(await eventually { f.service.rounds == 3 && f.timer.sleeping == 1 })
  }

  /// Linking has just read the issue.
  @Test func theFirstLinkOnlyStartsTheTimerAndTheLastUnlinkEndsIt() async throws {
    let f = try await refreshed([task("KAN-1", .working)])
    defer { f.directory.remove() }
    #expect(f.timer.durations.isEmpty)
    f.board.link("KAN-1", taskIssue("AUTH-123"))
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.calls.isEmpty)
    f.board.link("KAN-1", nil)
    await f.model.refresh()
    #expect(await eventually { f.timer.cancellations == 1 })
    f.model.appBecameActive()
    #expect(f.service.calls.isEmpty)
  }

  @Test func quittingEndsTheRoundsAndWaitsForTheSaveOfOne() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    let (answers, save) = (Hold(), Hold())
    (f.service.refreshes, f.service.stops) = (answers, save)
    await f.model.refresh()
    #expect(await eventually { answers.arrivals == 1 })
    let ended = Flag()
    let quit = Task {
      await f.model.shutdown()
      ended.isSet = true
    }
    #expect(await eventually { save.arrivals == 1 })
    await Task.yield()
    #expect(!ended.isSet, "a save can still be running")
    save.open()
    await quit.value
    answers.open()
    f.model.appBecameActive()
    await f.model.refreshIssue(of: "KAN-1")
    #expect(f.service.calls == [.refresh(.all), .stop])
    #expect(f.timer.durations.isEmpty)
  }

  @Test func aRoundThatEndsAfterTheStopStartsNoTimer() async {
    let timer = RoundTimer()
    let answered = Flag()
    var (rounds, ends) = (0, 0)
    let schedule = IssueRefreshSchedule(sleep: timer.sleep) {
      ends += 1
      return .now
    }
    schedule.round = { _ in
      rounds += 1
      while !answered.isSet { await Task.yield() }
      return false
    }
    schedule.boardChanged(servers: [issueServer(.jira)], linkedTasks: [.jira: 1])
    #expect(await eventually { rounds == 1 })
    schedule.stop()
    answered.isSet = true
    #expect(await eventually { ends == 1 })
    schedule.start()
    schedule.boardChanged(servers: [issueServer(.jira, id: "new token")], linkedTasks: [.jira: 1])
    for _ in 0..<20 { await Task.yield() }
    #expect(rounds == 1)
    #expect(timer.durations.isEmpty)
  }

  @Test func aRoundShowsItsTimesInTheOpenDetail() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    await f.model.open("KAN-1")
    #expect(f.model.detail?.task.issue?.values?.readMs == 0)
    let board = f.board
    f.service.onRefresh = { _ in board.link("KAN-1", taskIssue("AUTH-123", readMs: 5)) }
    f.timer.pass()
    #expect(await eventually { f.model.detail?.task.issue?.values?.readMs == 5 })
  }

  @Test func refreshIssueReadsOneIssueAlsoDuringARound() async throws {
    let f = try IssueBoard([linked])
    defer { f.directory.remove() }
    let answers = Hold()
    f.service.refreshes = answers
    await f.model.refresh()
    #expect(await eventually { answers.arrivals == 1 })
    await f.model.open("KAN-1")

    let first = Task { await f.model.refreshIssue(of: "KAN-1") }
    #expect(await eventually { answers.arrivals == 2 })
    #expect(f.model.refreshingIssues == ["KAN-1"])
    await f.model.refreshIssue(of: "KAN-1")
    #expect(f.service.calls == [.refresh(.all), .refresh(.task(id: "KAN-1"))])
    f.service.refreshError = .Invalid(message: "The copy could not be saved.")
    answers.open()
    await first.value
    #expect(f.model.refreshingIssues.isEmpty)
    #expect(f.model.detailActionError == "The copy could not be saved.")
    #expect(f.announced == ["The copy could not be saved."])
  }

  @Test func refreshIssueTellsVoiceOverWhyThereIsNothingNew() async throws {
    let f = try await refreshed([linked])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    await f.model.open("KAN-1")
    let board = f.board
    f.service.onRefresh = { _ in board.link("KAN-1", taskIssue("AUTH-123", tried: 5, problem: .noAnswer)) }
    await f.model.refreshIssue(of: "KAN-1")
    #expect(f.announced == ["jira.acme.test didn’t answer. These are the last known values."])
    f.service.onRefresh = { _ in board.link("KAN-1", taskIssue("AUTH-123", readMs: 6)) }
    await f.model.refreshIssue(of: "KAN-1")
    #expect(f.announced.count == 1, "the detail has no problem to speak of")
  }

  /// The core reads a missing folder as one without linked issues.
  @Test func aDataFolderThatIsGoneIsNamed() async throws {
    let f = try await refreshed([linked])
    #expect(await eventually { f.timer.sleeping == 1 })
    await f.model.open("KAN-1")
    f.directory.remove()
    await f.model.refreshIssue(of: "KAN-1")
    let message = "data directory does not exist: \(f.directory.url.path)"
    #expect(f.model.detailActionError == message)
    #expect(f.announced == [message])
    #expect(f.service.calls == [.refresh(.all)])
  }

  @Test func anUnlinkThatFailsIsSpoken() async throws {
    let f = try await refreshed([linked, task("KAN-2", .open, issue: taskIssue("AUTH-9"))])
    defer { f.directory.remove() }
    await f.model.open("KAN-1")
    f.service.writeError = .Invalid(message: "tasks.jsonl is locked")
    await f.model.unlinkIssue(of: "KAN-1")
    await f.model.unlinkIssue(of: "KAN-2")
    #expect(f.announced == ["tasks.jsonl is locked", "KAN-2 was not updated: tasks.jsonl is locked"])
  }

  /// A round that finds nothing new publishes no revision, so the detail has to read the times again.
  @Test func aRoundReadsTheOpenDetailOfTheLiveBoardAgain() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let servers = #"{"version":1,"jira":{"id":"jira-1","address":"https://jira.acme.test"}}"#
    try Data(servers.utf8).write(to: directory.appendingPathComponent("issue-servers.json"))
    let log = try FileHandle(forWritingTo: directory.appendingPathComponent("tasks.jsonl"))
    try log.seekToEnd()
    let link = #"{"ts_ms":2,"op":"link","task":"KAN-6","by":"user","issue":"jira:AUTH-123"}"#
    try log.write(contentsOf: Data((link + "\n").utf8))
    try log.close()

    let (service, reads, answers) = (FakeIssueService(), CallCount(), Hold())
    service.refreshes = answers
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      readLiveDetail: { board, target, revision in
        reads.add()
        return try board.detail(of: target, at: revision)
      }, issueService: service, defaults: MemoryDefaults())
    await model.startLive()
    #expect(await eventually { answers.arrivals == 1 }, "the launch reads the issues")
    await model.open("KAN-6")
    #expect(await eventually { model.detail?.task.issue?.key == "AUTH-123" })
    let read = reads.count
    answers.open()
    #expect(await eventually { reads.count == read + 1 })
    await model.refreshIssue(of: "KAN-6")
    #expect(reads.count == read + 2)
    #expect(service.calls == [.refresh(.all), .refresh(.task(id: "KAN-6"))])
    await model.shutdown()
  }

  /// Every reader of the projection draws again when it is set, so a round without news must not set it.
  @Test func aRoundWithoutNewsLeavesTheLiveBoardAlone() async throws {
    let directory = try LiveFixture.makeDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let service = FakeIssueService()
    let model = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      issueService: service, defaults: MemoryDefaults())
    await model.startLive()
    #expect(await eventually { model.projection != nil })

    let log = try FileHandle(forWritingTo: directory.appendingPathComponent("tasks.jsonl"))
    try log.seekToEnd()
    let link = #"{"ts_ms":2,"op":"link","task":"KAN-6","by":"user","issue":"jira:AUTH-123"}"#
    try log.write(contentsOf: Data((link + "\n").utf8))
    try log.close()
    #expect(await eventually { model.projection?.task("KAN-6")?.issue?.key == "AUTH-123" }, "kan link shows by itself")

    let drawn = Flag()
    withObservationTracking {
      _ = model.projection
    } onChange: {
      MainActor.assumeIsolated { drawn.isSet = true }
    }
    await model.refreshIssue(of: "KAN-6")
    await model.refreshWithIssues()
    #expect(!drawn.isSet)
    await model.shutdown()
  }
}
