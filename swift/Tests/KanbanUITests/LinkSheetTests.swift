import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
@Suite(.endsHangs, .opensHolds) struct LinkSheetTests {
  private let jira = taskIssue("AUTH-123")
  private let gitea = taskIssue("acme/web#45", title: "Print view cuts off the last page", status: "Open")

  @MainActor private struct Fixture {
    let board: IssueBoard
    let pause: RoundTimer
    let sheet: LinkSheetModel
    var service: FakeIssueService { board.service }

    var shown: String? { if case .issue(let issue) = sheet.preview { issue.key } else { nil } }
    var failure: String? { if case .failed(let message, _) = sheet.preview { message } else { nil } }
    var isEmpty: Bool { if case .empty = sheet.preview { true } else { false } }
    var isReading: Bool { if case .reading = sheet.preview { true } else { false } }
  }

  private func fixture(_ issue: TaskIssue? = nil, servers: [ServerSystem] = [.jira, .gitea]) async throws -> Fixture {
    let board = try IssueBoard([task("KAN-36", .working, issue: issue)], servers: servers)
    await board.model.refresh()
    board.service.issues = [
      "AUTH-123": .success(jira), "https://git.acme.test/acme/web/issues/45": .success(gitea),
      "KAN-7": .failure(.Typed(message: "KAN-7 is a task, not an issue.")),
      "AUTH-9": .failure(.Settings(message: "Jira refused the token.")),
    ]
    let pause = RoundTimer()
    return Fixture(
      board: board, pause: pause, sheet: LinkSheetModel(taskID: "KAN-36", board: board.model, sleep: pause.sleep))
  }

  @Test func theTextIsReadOnceItStaysTheSame() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    #expect(!f.sheet.canLink)
    for text in ["A", "AUTH", "AUTH-12", "AUTH-123"] { f.sheet.text = text }
    #expect(await eventually { f.pause.sleeping == 1 })
    #expect(Set(f.pause.durations) == [.milliseconds(400)])
    #expect(f.service.calls.isEmpty)
    #expect(f.isEmpty)
    f.pause.pass()
    #expect(await eventually { f.shown == "AUTH-123" })
    #expect(f.service.calls == [.read("AUTH-123")])
    #expect(f.sheet.canLink)

    #expect(f.board.announced == ["AUTH-123, Login redirect drops the query string, In Progress"])

    f.sheet.text = " AUTH-123 "
    #expect(f.shown == "AUTH-123", "spaces change nothing")
    #expect(await f.sheet.submit())
    #expect(f.service.calls.last == .link(task: "KAN-36", issue: "AUTH-123"))
    #expect(f.board.model.projection?.task("KAN-36")?.issue?.key == "AUTH-123")
  }

  @Test func aLateResultNeverTakesThePlaceOfANewerOne() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    let servers = Hold()
    f.service.reads = servers
    f.sheet.text = "AUTH-123"
    let first = Task { await f.sheet.submit() }
    #expect(await eventually { servers.arrivals == 1 })
    #expect(f.isReading)

    f.sheet.text = "https://git.acme.test/acme/web/issues/45"
    #expect(f.isEmpty && !f.sheet.canLink)
    f.service.reads = nil
    _ = await f.sheet.submit()
    #expect(f.shown == "acme/web#45")
    servers.open()
    _ = await first.value
    #expect(f.service.readAnswers == 2)
    #expect(f.shown == "acme/web#45")
    #expect(f.board.announced == ["acme/web#45, Print view cuts off the last page, Open"])
  }

  @Test func aResultAfterTheSheetClosedIsDropped() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    let servers = Hold()
    f.service.reads = servers
    f.sheet.text = "AUTH-123"
    let reading = Task { await f.sheet.submit() }
    #expect(await eventually { servers.arrivals == 1 })
    f.sheet.close()
    servers.open()
    _ = await reading.value
    #expect(f.shown == nil && !f.sheet.canLink && f.board.announced.isEmpty)
    #expect(await f.sheet.submit() == false)
    f.sheet.text = "AUTH-9"
    #expect(f.pause.sleeping == 0, "a closed sheet waits for nothing")
    #expect(f.service.calls == [.read("AUTH-123")])
  }

  @Test func closingTheSheetEndsThePause() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    f.sheet.text = "AUTH-123"
    #expect(await eventually { f.pause.sleeping == 1 })
    f.sheet.close()
    #expect(await eventually { f.pause.cancellations == 1 })
    #expect(f.service.calls.isEmpty)
  }

  @Test func aFailureShowsTheCoresTextAndReturnReadsAgain() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    f.sheet.text = "KAN-7"
    #expect(await f.sheet.submit() == false)
    #expect(f.failure == "KAN-7 is a task, not an issue.")
    guard case .failed(_, needsSettings: false) = f.sheet.preview else { throw ExpectationFailed() }

    f.sheet.text = "AUTH-9"
    #expect(await f.sheet.submit() == false)
    guard case .failed("Jira refused the token.", needsSettings: true) = f.sheet.preview else {
      throw ExpectationFailed()
    }
    #expect(f.board.announced == ["KAN-7 is a task, not an issue.", "Jira refused the token."])
    f.service.issues["AUTH-9"] = .success(jira)
    #expect(await f.sheet.submit() == false, "Return shows the issue before it links it")
    #expect(f.shown == "AUTH-123")
    #expect(await f.sheet.submit())
  }

  @Test func withoutAServerNothingIsReadUntilOneIsConnected() async throws {
    let f = try await fixture(servers: [])
    defer { f.board.directory.remove() }
    #expect(!f.sheet.hasServer)
    f.sheet.text = "AUTH-123"
    #expect(await f.sheet.submit() == false)
    #expect(f.service.calls.isEmpty)

    f.board.board.snapshot.issueServers = [issueServer(.jira)]
    await f.board.model.refresh()
    #expect(f.sheet.hasServer)
    f.sheet.serversChanged()
    #expect(await eventually { f.pause.sleeping == 1 })
    f.pause.pass()
    #expect(await eventually { f.shown == "AUTH-123" })
  }

  @Test func gitHubAloneIsNoServerForIssuesAndItsChangesKeepThePreview() async throws {
    let f = try await fixture(servers: [.github])
    defer { f.board.directory.remove() }
    #expect(!f.sheet.hasServer, "GitHub has no issues")
    f.sheet.text = "AUTH-123"
    #expect(await f.sheet.submit() == false)
    #expect(f.service.calls.isEmpty)

    f.board.board.snapshot.issueServers = [issueServer(.jira), issueServer(.github)]
    await f.board.model.refresh()
    f.sheet.serversChanged()
    #expect(await eventually { f.pause.sleeping == 1 })
    f.pause.pass()
    #expect(await eventually { f.shown == "AUTH-123" })
    f.board.board.snapshot.issueServers = [issueServer(.jira), issueServer(.github, id: "new token")]
    await f.board.model.refresh()
    #expect(f.shown == "AUTH-123", "a new GitHub token changes nothing for issues")
  }

  @Test func aDataFolderThatIsGoneIsNamed() async throws {
    let f = try await fixture()
    f.board.directory.remove()
    f.sheet.text = "AUTH-123"
    #expect(await f.sheet.submit() == false)
    let message = "data directory does not exist: \(f.board.directory.url.path)"
    guard case .failed(message, needsSettings: false) = f.sheet.preview else { throw ExpectationFailed() }
    #expect(f.board.announced == [message])
    #expect(f.service.calls.isEmpty)
  }

  @Test func aLinkThatCouldNotBeSavedKeepsTheSheet() async throws {
    let f = try await fixture(gitea)
    defer { f.board.directory.remove() }
    #expect(f.sheet.linkNote == "The link replaces acme/web#45.")
    f.sheet.text = "AUTH-123"
    _ = await f.sheet.submit()
    f.service.writeError = .Invalid(message: "tasks.jsonl is locked")
    #expect(await f.sheet.submit() == false)
    #expect(f.sheet.linkError == "tasks.jsonl is locked")
    #expect(f.board.announced.last == "tasks.jsonl is locked")
    #expect(f.sheet.canLink)
    f.service.writeError = nil
    #expect(await f.sheet.submit())
  }

  @Test(arguments: [[], [ServerSystem.gitea]])
  func anIssueOfAServerThatWentIsDropped(servers: [ServerSystem]) async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    f.sheet.text = "AUTH-123"
    _ = await f.sheet.submit()
    #expect(f.sheet.canLink)
    f.board.board.snapshot.issueServers = servers.map { issueServer($0) }
    await f.board.model.refresh()
    #expect(f.isEmpty && !f.sheet.canLink)
    #expect(await f.sheet.submit() == false)
    #expect(!f.service.calls.contains { if case .link = $0 { true } else { false } })
  }

  @Test func anAnswerFromServersThatChangedMeanwhileIsNotShown() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    let servers = Hold()
    f.service.reads = servers
    f.sheet.text = "AUTH-123"
    let reading = Task { await f.sheet.submit() }
    #expect(await eventually { servers.arrivals == 1 })
    f.board.board.snapshot.issueServers = [issueServer(.jira, id: "new token"), issueServer(.gitea)]
    await f.board.model.refresh()
    servers.open()
    _ = await reading.value
    #expect(f.isEmpty && !f.sheet.canLink)
  }

  @Test func aNewTokenReadsTheTextAgain() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    f.sheet.text = "AUTH-9"
    _ = await f.sheet.submit()
    #expect(f.failure == "Jira refused the token.")
    let ids = f.sheet.servers
    f.board.board.snapshot.issueServers = [issueServer(.jira, id: "new token"), issueServer(.gitea)]
    await f.board.model.refresh()
    #expect(f.sheet.servers != ids)
    #expect(f.isEmpty, "the old answer is gone at once")
    f.service.issues["AUTH-9"] = .success(jira)
    f.sheet.serversChanged()
    #expect(await eventually { f.pause.sleeping == 1 })
    f.pause.pass()
    #expect(await eventually { f.shown == "AUTH-123" })
    #expect(f.sheet.canLink)
  }

  @Test func theIssueThatIsAlreadyLinkedOffersNoLink() async throws {
    let f = try await fixture(taskIssue("auth-123"))
    defer { f.board.directory.remove() }
    #expect(f.sheet.linkNote == "The link replaces auth-123.")
    f.sheet.text = "AUTH-123"
    #expect(await f.sheet.submit() == false)
    #expect(f.shown == "AUTH-123")
    #expect(f.sheet.linkNote == "KAN-36 is already linked to AUTH-123.")
    #expect(!f.sheet.canLink)
    #expect(await f.sheet.submit() == false)
    #expect(!f.service.calls.contains { if case .link = $0 { true } else { false } })
    #expect(
      f.board.announced == ["AUTH-123, Login redirect drops the query string, In Progress. KAN-36 is already linked to it."])

    f.sheet.text = "https://git.acme.test/acme/web/issues/45"
    _ = await f.sheet.submit()
    #expect(f.sheet.linkNote == "The link replaces auth-123.")
    #expect(f.sheet.canLink)
  }

  @Test func aSheetThatTheWindowNoLongerShowsIsClosed() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    let model = f.board.model
    model.requestLink(of: "KAN-36")
    let first = try #require(model.linkSheet)
    first.text = "AUTH-123"
    _ = await first.submit()
    #expect(first.canLink)
    model.linkSheet = nil
    #expect(!first.canLink)
    #expect(await first.submit() == false)

    model.requestLink(of: "KAN-36")
    let second = try #require(model.linkSheet)
    let servers = Hold()
    f.service.reads = servers
    second.text = "AUTH-123"
    let reading = Task { await second.submit() }
    #expect(await eventually { servers.arrivals == 1 })
    model.linkSheet = LinkSheetModel(taskID: "KAN-36", board: model)
    servers.open()
    _ = await reading.value
    #expect(!second.canLink)
    #expect(f.service.calls.filter { if case .link = $0 { true } else { false } }.isEmpty)
  }

  @Test func theWindowShowsOneSheet() async throws {
    let f = try await fixture()
    defer { f.board.directory.remove() }
    let model = f.board.model
    model.requestLink(of: "KAN-36")
    let sheet = try #require(model.linkSheet)
    #expect(model.sheetOpen && model.pagesCovered)
    model.requestNewTask()
    #expect(!model.newTaskRequested)
    model.linkSheet = nil
    #expect(!sheet.canLink)
    model.newTaskRequested = true
    model.requestLink(of: "KAN-36")
    #expect(model.linkSheet == nil)
  }

  private struct ExpectationFailed: Error {}
}
