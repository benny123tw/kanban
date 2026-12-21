import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

/// The issue that a branch names, until the task has it or the user says that it is another
@MainActor
@Suite(.endsHangs, .opensHolds) struct SuggestedIssueTests {
  private static let suggested = task(
    "KAN-33", .working, suggestion: issueSuggestion("acme/web#52", branch: "52-new-tokens"))

  private func refreshed(_ tasks: [TaskView] = [suggested], servers: [IssueSystem] = [.gitea]) async throws -> IssueBoard
  {
    let board = try IssueBoard(tasks, servers: servers)
    await board.model.refresh()
    return board
  }

  @Test func aBranchThatNamesAnIssueStartsTheRoundsLikeALink() async throws {
    let f = try await refreshed()
    defer { f.directory.remove() }
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.calls == [.refresh(.all)])
    #expect(f.timer.durations == [.seconds(300)])

    f.board.link("KAN-33", nil)
    await f.model.refresh()
    #expect(await eventually { f.timer.cancellations == 1 })
    f.model.appBecameActive()
    #expect(f.service.rounds == 1)
  }

  /// A branch that is new on the board waits for the next round, as a link does.
  @Test func aNewBranchOnlyStartsTheTimer() async throws {
    let f = try await refreshed([task("KAN-33", .working)])
    defer { f.directory.remove() }
    f.board.snapshot = snapshot(tasks: [Self.suggested], issueServers: [issueServer(.gitea)])
    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    #expect(f.service.calls.isEmpty)
  }

  @Test func aBranchOfASystemWithoutAServerStartsNothing() async throws {
    let f = try await refreshed(servers: [.jira])
    defer { f.directory.remove() }
    #expect(f.service.calls.isEmpty)
    #expect(f.timer.durations.isEmpty)
  }

  @Test func theSettingIsThereBeforeTheFirstReadAndAChangeShowsAtOnce() async throws {
    let without = snapshot(tasks: [task("KAN-33", .working)], issueServers: [issueServer(.gitea)])
    let f = try IssueBoard([Self.suggested], servers: [.gitea])
    defer { f.directory.remove() }
    let with = f.board.snapshot
    f.model.setSuggestsIssues(true)
    #expect(f.service.calls == [.suggest(true)])
    for _ in 0..<20 { await Task.yield() }
    #expect(f.model.projection == nil, "the launch reads the board")

    await f.model.refresh()
    #expect(await eventually { f.timer.sleeping == 1 })
    f.board.snapshot = without
    f.model.setSuggestsIssues(false)
    #expect(await eventually { f.model.projection?.task("KAN-33")?.suggestion == nil })
    #expect(await eventually { f.timer.sleeping == 0 })
    #expect(f.service.rounds == 1)

    f.board.snapshot = with
    f.model.setSuggestsIssues(true)
    #expect(await eventually { f.service.rounds == 2 }, "without the wait of five minutes")
    #expect(f.model.projection?.task("KAN-33")?.suggestion != nil)
    #expect(f.service.calls.filter { $0 != .refresh(.all) } == [.suggest(true), .suggest(false), .suggest(true)])
  }

  @Test(arguments: [true, false])
  func anAnswerThatCannotBeSavedIsShownAndSpoken(links: Bool) async throws {
    let other = task("KAN-34", .open, suggestion: issueSuggestion("AUTH-9", branch: "AUTH-9"))
    let f = try await refreshed([Self.suggested, other])
    defer { f.directory.remove() }
    func answer(_ key: String, _ taskID: String) async {
      if links {
        await f.model.linkSuggestedIssue(key, to: taskID)
      } else {
        await f.model.declineSuggestedIssue(key, for: taskID)
      }
    }
    await f.model.open("KAN-33")
    f.service.writeError = .Invalid(message: "tasks.jsonl is locked")
    await answer("acme/web#52", "KAN-33")
    #expect(f.model.detailActionError == "tasks.jsonl is locked")
    #expect(f.model.detail?.task.suggestion != nil)
    await answer("AUTH-9", "KAN-34")
    #expect(f.announced == ["tasks.jsonl is locked", "KAN-34 was not updated: tasks.jsonl is locked"])

    f.service.writeError = nil
    await answer("acme/web#52", "KAN-33")
    #expect(f.model.detailActionError == nil)
    #expect(f.model.detail?.task.suggestion == nil)
    #expect(f.model.detail?.task.issue?.key == (links ? "acme/web#52" : nil))
    #expect(
      f.service.calls.last
        == (links ? .linkSuggested(task: "KAN-33", key: "acme/web#52") : .decline(task: "KAN-33", key: "acme/web#52")))
  }

  private func actions(on board: IssueBoard) -> [String] {
    PaletteResults(query: "", entries: board.model.paletteEntries).rows.map(\.title)
      .filter { $0.contains("acme/web#52") || $0.contains("Issue") }
  }

  @Test func thePaletteOffersBothAnswersForTheSelectedOrOpenTask() async throws {
    let f = try await refreshed([Self.suggested, task("KAN-34", .open)])
    defer { f.directory.remove() }
    let all = ["Link KAN-33 to acme/web#52", "Don’t suggest acme/web#52 for KAN-33", "Link Issue…"]
    #expect(actions(on: f).isEmpty, "no task is under the palette")
    f.model.select("KAN-34")
    #expect(actions(on: f) == ["Link Issue…"])
    f.model.select("KAN-33")
    #expect(actions(on: f) == all)

    await f.model.open("KAN-33")
    #expect(actions(on: f) == all)
    f.model.beginEditing(.intent)
    #expect(actions(on: f).isEmpty, "an edit is open")
    f.model.cancelEditing()

    await f.model.perform(.linkSuggestedIssue("KAN-33", key: "acme/web#52"))
    #expect(f.service.calls.last == .linkSuggested(task: "KAN-33", key: "acme/web#52"))
    #expect(actions(on: f).contains("Unlink acme/web#52 from KAN-33"))
    #expect(!actions(on: f).contains { $0.hasPrefix("Link KAN-33") || $0.hasPrefix("Don’t") })
  }

  @Test func thePaletteSaysNotThisOne() async throws {
    let f = try await refreshed()
    defer { f.directory.remove() }
    f.model.select("KAN-33")
    let entry = f.model.paletteEntries.first { $0.title == "Don’t suggest acme/web#52 for KAN-33" }
    await f.model.perform(try #require(entry).action)
    #expect(f.service.calls.last == .decline(task: "KAN-33", key: "acme/web#52"))
    #expect(actions(on: f) == ["Link Issue…"])
  }

  @Test func theCardSpeaksTheSuggestionOnlyWhereItShows() {
    let card = TaskCard(task: Self.suggested)
    #expect(
      card.accessibilityLabel(now: 0, speakingIssue: true)
        == "KAN-33, Task KAN-33, Working, suggested Gitea issue acme/web#52, No sessions, updated just now")
    #expect(!card.accessibilityLabel(now: 0).contains("acme/web#52"))
  }
}
