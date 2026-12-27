import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
@Suite(.endsHangs, .opensHolds) struct PullRoundTests {
  private let linked = task("KAN-1", .working, issue: taskIssue("acme/web#45"))
  private static let address = "https://git.acme.test/acme/web/pulls/490"

  private func board(
    _ tasks: [TaskView], servers: [ServerSystem] = [.gitea], readsPulls: Bool = true
  ) async throws -> IssueBoard {
    let board = try IssueBoard(tasks, servers: servers)
    board.board.snapshot.readsPulls = readsPulls
    await board.model.refresh()
    return board
  }

  @Test func aRoundReadsThePullRequestsAfterTheIssuesAndNotBeside() async throws {
    let f = try IssueBoard([linked], servers: [.gitea])
    defer { f.directory.remove() }
    let issues = Hold()
    f.service.refreshes = issues
    await f.model.refresh()
    #expect(await eventually { issues.arrivals == 1 })
    #expect(f.service.pullRounds.isEmpty)
    issues.open()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all)])
    #expect(f.service.pullRounds == [.all])
  }

  @Test func pullRequestsAloneStartTheRoundsOfAGiteaServer() async throws {
    let f = try await board([task("KAN-1", .working)])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.pullRounds == [.all])
    #expect(f.timer.durations == [.seconds(300)])
  }

  @Test func pullRequestsStartTheRoundsOfGitHubWithoutGitea() async throws {
    let f = try await board([task("KAN-1", .working)], servers: [.jira, .github])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.pullRounds == [.all])
  }

  @Test(arguments: [([ServerSystem.jira], true), ([.gitea], false), ([.github], false)])
  func withoutGiteaOrAnythingToReadNothingRuns(servers: [ServerSystem], readsPulls: Bool) async throws {
    let f = try await board([task("KAN-1", .working)], servers: servers, readsPulls: readsPulls)
    defer { f.directory.remove() }
    f.model.appBecameActive()
    await f.model.refreshWithIssues()
    #expect(f.service.calls.isEmpty && f.service.pullRounds.isEmpty)
    #expect(f.timer.durations.isEmpty)
  }

  @Test func findingPullRequestsToReadStartsARoundAtOnce() async throws {
    let f = try await board([task("KAN-1", .working)], readsPulls: false)
    defer { f.directory.remove() }
    #expect(f.service.pullRounds.isEmpty)
    f.board.snapshot.readsPulls = true
    await f.model.refresh()
    #expect(await eventually { f.service.pullRounds == [.all] && f.timer.sleeping == 1 })
  }

  @Test func turningOnThePullRequestsOfBranchesStartsARoundAtOnce() async throws {
    let f = try await board([withPulls(task("KAN-1", .working), [taskPull(addedByHand: true)])])
    defer { f.directory.remove() }
    #expect(await eventually { f.service.pullRounds == [.all] && f.timer.sleeping == 1 })
    let servers = IssueServersModel(connections: FakeIssueConnections(), board: f.model) { _ in }
    await servers.setPullsFromBranches(false)
    #expect(f.service.pullRounds == [.all], "off reads less")
    await servers.setPullsFromBranches(true)
    #expect(await eventually { f.service.pullRounds == [.all, .all] && f.timer.sleeping == 1 })
  }

  @Test func aRetryReadsThePullRequestsAgainOnlyIfTheyHadNoAnswer() async throws {
    let f = try IssueBoard([linked], servers: [.gitea])
    defer { f.directory.remove() }
    f.service.pullsUnanswered = true
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.timer.durations == [IssueRefreshSchedule.retryDelay], "the issues answered")
    f.service.pullsUnanswered = false
    f.timer.pass()
    #expect(await eventually { f.service.pullRounds.count == 2 && f.timer.sleeping == 1 })
    #expect(f.service.pullRounds == [.all, .unanswered])
    #expect(f.service.calls == [.refresh(.all), .refresh(.unanswered)])
  }

  @Test func refreshIssueReadsNoPullRequestAndRefreshPullRequestOnlyItsOwn() async throws {
    let f = try await board([withPulls(linked, [taskPull()])])
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    await f.model.open("KAN-1")
    await f.model.refreshIssue(of: "KAN-1")
    #expect(f.service.pullRounds == [.all])
    await f.model.refreshPull("gitea:acme/web#482", of: "KAN-1")
    #expect(f.service.pullRounds == [.all, .pull(taskId: "KAN-1", id: "gitea:acme/web#482")])
    #expect(f.model.detailActionError == nil)
  }

  @Test func aReadOfOnePullRequestWaitsForTheRoundThatRuns() async throws {
    let f = try IssueBoard([withPulls(task("KAN-1", .working), [taskPull()])], servers: [.gitea])
    defer { f.directory.remove() }
    let reads = Hold()
    f.service.pullRefreshes = reads
    f.board.snapshot.readsPulls = true
    await f.model.refresh()
    #expect(await eventually { reads.arrivals == 1 })
    let one = Task { await f.model.refreshPull("gitea:acme/web#482", of: "KAN-1") }
    let id = BoardModel.PullID(taskID: "KAN-1", id: "gitea:acme/web#482")
    #expect(await eventually { f.model.refreshingPulls.contains(id) })
    try await Task.sleep(for: .milliseconds(200))
    #expect(f.service.pullRounds == [.all], "it waits")
    reads.release()
    #expect(await eventually { reads.arrivals == 2 })
    #expect(f.service.pullRounds == [.all, .pull(taskId: "KAN-1", id: "gitea:acme/web#482")])
    reads.open()
    await one.value
  }

  @Test func aFailedRefreshOfOnePullRequestSaysWhy() async throws {
    let f = try await board([withPulls(task("KAN-1", .working), [taskPull()])], readsPulls: false)
    defer { f.directory.remove() }
    await f.model.open("KAN-1")
    f.service.refreshError = .Unavailable(message: "The disk is full.")
    await f.model.refreshPull("gitea:acme/web#482", of: "KAN-1")
    #expect(f.model.detailActionError == "The disk is full.")
    #expect(f.announced.last == "The disk is full.")
  }

  @Test func anAddedPullRequestIsWrittenAndReadAtOnce() async throws {
    let f = try await board([task("KAN-1", .working)], readsPulls: false)
    defer { f.directory.remove() }
    #expect(await f.model.addPull(Self.address, to: "KAN-1") == nil)
    #expect(f.service.calls == [.addPull(task: "KAN-1", address: Self.address)])
    #expect(f.model.projection?.task("KAN-1")?.pulls.map(\.key) == ["acme/web#490"])
    #expect(await eventually { f.service.pullRounds == [.pull(taskId: "KAN-1", id: "gitea:acme/web#490")] })
  }

  @Test func anAddedGitHubPullRequestIsReadByItsOwnID() async throws {
    let f = try await board([task("KAN-1", .working)], servers: [.gitea, .github], readsPulls: false)
    defer { f.directory.remove() }
    let address = "https://github.com/acme/web/pull/490"
    #expect(await f.model.addPull(address, to: "KAN-1") == nil)
    #expect(f.service.calls == [.addPull(task: "KAN-1", address: address)])
    let pulls = f.model.projection?.task("KAN-1")?.pulls
    #expect(pulls?.map(\.id) == ["github:acme/web#490"])
    #expect(pulls?.map(\.key) == ["acme/web#490"])
    #expect(await eventually { f.service.pullRounds == [.pull(taskId: "KAN-1", id: "github:acme/web#490")] })
  }

  @Test func anAddressThatNamesNoPullRequestIsRefused() async throws {
    let f = try await board([task("KAN-1", .working)], readsPulls: false)
    defer { f.directory.remove() }
    let message = "That isn’t the address of a pull request on git.acme.test."
    f.service.pullError = .Invalid(message: message)
    #expect(await f.model.addPull("https://git.acme.test/acme/web/issues/45", to: "KAN-1") == message)
    #expect(f.service.pullRounds.isEmpty)
  }

  @Test func notAboutThisTaskWritesTheDecline() async throws {
    let f = try await board([withPulls(task("KAN-1", .working), [taskPull()])], readsPulls: false)
    defer { f.directory.remove() }
    await f.model.declinePull("gitea:acme/web#482", of: "KAN-1")
    #expect(f.service.calls.contains(.declinePull(task: "KAN-1", id: "gitea:acme/web#482")))
  }
}
