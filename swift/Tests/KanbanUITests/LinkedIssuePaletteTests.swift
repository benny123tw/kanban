import KanbanBindings
import Testing

@testable import KanbanUI

@MainActor
struct LinkedIssuePaletteTests {
  private static let login = task(
    "KAN-35", .working, updated: 3, issue: taskIssue("AUTH-123", title: "Login redirect drops the query string"))
  private static let print = task(
    "KAN-36", .open, updated: 2, issue: taskIssue("acme/web#45", title: "Print view cuts off the last page"))
  private static let done = task("KAN-29", .done, issue: taskIssue("API-80", title: "Upgrade the driver"))

  private func board(_ tasks: [TaskView] = [login, print, done, task("KAN-123", .open)]) async throws -> IssueBoard {
    let board = try IssueBoard(tasks)
    await board.model.refresh()
    return board
  }

  private func tasks(_ query: String, on board: IssueBoard) -> [String] {
    PaletteResults(query: query, entries: board.model.paletteEntries).rows.compactMap(\.taskID)
  }

  @Test(arguments: [
    ("auth-123", ["KAN-35"]), ("AUTH", ["KAN-35"]), ("acme/web#45", ["KAN-36"]), ("web#4", ["KAN-36"]),
    ("45", ["KAN-36"]), ("query str", ["KAN-35"]), ("cuts off", ["KAN-36"]), ("api-80", ["KAN-29"]),
    ("upgrade the", ["KAN-29"]), ("123", ["KAN-123", "KAN-35"]),
  ])
  func aTaskIsFoundByItsIssuesKeyAndTitle(query: String, found: [String]) async throws {
    let f = try await board()
    defer { f.directory.remove() }
    #expect(tasks(query, on: f) == found)
  }

  @Test func theWholeKeyIsTheBestMatch() async throws {
    let f = try await board([task("KAN-1", .open, updated: 9, issue: taskIssue("AUTH-1234")), Self.login])
    defer { f.directory.remove() }
    let results = PaletteResults(query: "auth-123", entries: f.model.paletteEntries)
    #expect(results.selection(nil)?.taskID == "KAN-35")
    #expect(results.rows.compactMap(\.taskID) == ["KAN-35", "KAN-1"])
  }

  @Test func theWholeKeyComesBeforeATitleThatStartsWithIt() async throws {
    var notes = task("KAN-1", .working, updated: 9)
    notes.title = "AUTH-123 notes"
    var login = Self.login
    login.title = "AUTH-123 login redirect"
    let f = try await board([notes, login])
    defer { f.directory.remove() }
    let results = PaletteResults(query: "auth-123", entries: f.model.paletteEntries)
    #expect(results.rows.compactMap(\.taskID) == ["KAN-35", "KAN-1"])
    #expect(results.selection(nil)?.taskID == "KAN-35")
  }

  @Test func theRowSpeaksTheKeyAndTheStatus() async throws {
    let f = try await board()
    defer { f.directory.remove() }
    let row = try #require(f.model.paletteEntries.first { $0.taskID == "KAN-35" })
    #expect(row.accessibilityLabel == "Task KAN-35, KAN-35, Working, Jira issue AUTH-123, In Progress")
    #expect(row.issue?.status == "In Progress")
  }

  private func actions(on board: IssueBoard) -> [String] {
    let titles = PaletteResults(query: "", entries: board.model.paletteEntries).rows
      .filter { $0.section == .actions }.map(\.title)
    return titles.filter { $0.contains("Issue") || $0.contains("AUTH") }
  }

  @Test(.endsHangs) func theSelectedOrOpenTaskOffersItsIssuesActions() async throws {
    let f = try await board()
    defer { f.directory.remove() }
    let model = f.model
    #expect(actions(on: f).isEmpty, "no task is under the palette")
    model.select("KAN-123")
    #expect(actions(on: f) == ["Link Issue…"])
    model.select("KAN-35")
    let all = ["Open AUTH-123 in Jira", "Unlink AUTH-123 from KAN-35", "Link Issue…"]
    #expect(actions(on: f) == all)

    await model.open("KAN-35")
    #expect(actions(on: f) == all)
    model.beginEditing(.intent)
    #expect(actions(on: f) == ["Open AUTH-123 in Jira"], "an edit is open")
    model.cancelEditing()

    await model.perform(.openIssue(LinkedIssue(taskIssue("AUTH-123"))))
    #expect(f.opened == ["https://jira.acme.test/browse/AUTH-123"])
    await model.perform(.linkIssue("KAN-35"))
    #expect(model.linkSheet?.taskID == "KAN-35")
    model.linkSheet = nil
    await model.perform(.unlinkIssue("KAN-35"))
    #expect(f.service.calls.last == .unlink("KAN-35"))
    #expect(actions(on: f) == ["Link Issue…"])
  }

  @Test(.endsHangs) func theSelectedOrOpenTaskOffersItsPullRequestActions() async throws {
    let pulls = [taskPull(482, statuses: [.checksFailed]), taskPull(490, statuses: [.approved])]
    let f = try await board([withPulls(task("KAN-40", .working), pulls), task("KAN-123", .open)])
    defer { f.directory.remove() }
    let model = f.model
    func actions() -> [String] {
      let rows = PaletteResults(query: "", entries: model.paletteEntries).rows.filter { $0.section == .actions }
      return rows.map(\.title).filter { $0.contains("Pull") || $0.contains("acme/web") }
    }
    #expect(actions().isEmpty, "no task is under the palette")
    model.select("KAN-123")
    #expect(actions() == ["Add Pull Request…"])
    model.select("KAN-40")
    let all = ["Open acme/web#482 in Gitea", "Open acme/web#490 in Gitea", "Add Pull Request…"]
    #expect(actions() == all)
    await model.open("KAN-40")
    #expect(actions() == all)
    model.beginEditing(.intent)
    #expect(actions() == Array(all.dropLast()), "an edit is open")
    model.cancelEditing()

    let pull = PullRequest(pulls[0])
    await model.perform(.openPull(pull))
    #expect(f.opened == [pull.page?.absoluteString])
    await model.perform(.addPull("KAN-40"))
    #expect(model.addPullSheet?.taskID == "KAN-40")
  }

  @Test func aGitHubPullRequestOpensInGitHubFromThePalette() async throws {
    let f = try IssueBoard([withPulls(task("KAN-40", .working), [taskPull(on: .github)])], servers: [.github])
    defer { f.directory.remove() }
    await f.model.refresh()
    f.model.select("KAN-40")
    let titles = PaletteResults(query: "", entries: f.model.paletteEntries).rows.filter { $0.section == .actions }
      .map(\.title).filter { $0.contains("Pull") || $0.contains("acme/web") }
    #expect(titles == ["Open acme/web#482 in GitHub", "Add Pull Request…"])
  }

  @Test func withoutGiteaNoPullRequestCanBeAdded() async throws {
    let f = try IssueBoard([task("KAN-123", .open)], servers: [.jira])
    defer { f.directory.remove() }
    await f.model.refresh()
    f.model.select("KAN-123")
    let titles = PaletteResults(query: "", entries: f.model.paletteEntries).rows.map(\.title)
    #expect(!titles.contains("Add Pull Request…"))
  }

  @Test func aTaskThatIsOnlySelectedCanBeUnlinkedAndSaysWhyItWasNot() async throws {
    let f = try await board()
    defer { f.directory.remove() }
    f.model.select("KAN-35")
    f.service.writeError = .Invalid(message: "tasks.jsonl is locked")
    await f.model.perform(.unlinkIssue("KAN-35"))
    #expect(f.model.unassignedNotice == .failed("KAN-35 was not updated: tasks.jsonl is locked"))
    f.service.writeError = nil
    await f.model.perform(.unlinkIssue("KAN-35"))
    #expect(f.model.projection?.task("KAN-35")?.issue == nil)
  }

  @Test func anAddressThatIsNoWebPageOpensAndCopiesNothing() async throws {
    var issue = taskIssue("AUTH-123")
    issue.url = "file:///etc/passwd"
    let f = try await board([task("KAN-1", .open, issue: issue)])
    defer { f.directory.remove() }
    f.model.select("KAN-1")
    #expect(actions(on: f) == ["Unlink AUTH-123 from KAN-1", "Link Issue…"])
    f.model.openIssue(LinkedIssue(issue))
    f.model.copyLink(to: LinkedIssue(issue))
    #expect(f.opened.isEmpty)
    #expect(f.copied.latest == nil)
    f.model.copyLink(to: LinkedIssue(taskIssue("AUTH-123")))
    #expect(f.copied.latest == "https://jira.acme.test/browse/AUTH-123")
  }
}
