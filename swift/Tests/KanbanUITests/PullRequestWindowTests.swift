import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

extension PaletteWindowTests {
  private static let pullHour: UInt64 = 3_600_000
  private static let pullNow = IssueBoard.now

  private static let urgent = taskPull(
    482, statuses: [.checksFailed, .changesRequested, .conflicts],
    checks: pullChecks(failed: ["build", "lint"], passed: 7),
    reviewers: [
      PullReviewer(name: "Lee Park", verdict: .changesRequested), PullReviewer(name: "Sam Ortiz", verdict: .waiting),
    ], readMs: pullNow - 60_000, sinceMs: pullNow - 3 * pullHour)

  private static func withPull(_ id: String, _ pulls: [TaskPull], issue: TaskIssue? = nil) -> TaskView {
    withPulls(task(id, .working, updated: pullNow, issue: issue), pulls)
  }

  @Test func voiceOverReadsThePullRequestInTheCardAndCanOpenIt() async throws {
    let f = try await hostIssues([
      Self.withPull("KAN-35", [Self.urgent, taskPull(490, statuses: [.approved])]), Self.withPull("KAN-36", []),
    ])
    defer { f.close() }
    try await withVoiceOver {
      let label =
        "KAN-35, Task KAN-35, Working, pull request #482, 2 checks failed, and 1 more pull request, No sessions, "
        + "updated just now"
      #expect(await eventually(in: f.window) { f.window.speaks(label) })
      #expect(!f.window.speaks("#482"), "the card is one element")
      #expect(f.window.actions(of: label) == ["Open acme/web#482 in Gitea"])
      try f.window.perform("Open acme/web#482 in Gitea", of: label)
      #expect(f.board.opened == ["https://git.acme.test/acme/web/pulls/482"])
      #expect(f.model.openDetail == nil)
    }
  }

  @Test(.enabled("this Mac shows no help in a test", { await Pointer.isAvailable() }))
  func theCardsTagSaysWhoAndWhenAndTheKeyOpensThePullRequest() async throws {
    let f = try await hostIssues([Self.withPull("KAN-35", [Self.urgent])], onScreen: true)
    defer { f.close() }
    let help = Pointer.help(in: f.host)
    let tag = try #require(help.first { $0.text.hasPrefix("build and lint failed") }, "no tag in \(help)")
    #expect(tag.text == "build and lint failed\nFirst seen 3h ago.")
    let key = try #require(help.first { $0.text.hasPrefix("Keep the query string") }, "no key in \(help)")
    #expect(key.frame.maxX <= tag.frame.minX)
    try await Pointer.click(CGPoint(x: key.frame.midX, y: key.frame.midY), in: f.host)
    #expect(f.board.opened == ["https://git.acme.test/acme/web/pulls/482"])
    #expect(f.model.openDetail == nil)
  }

  @Test func theDetailShowsEachPullRequestMostUrgentFirst() async throws {
    let approved = taskPull(490, statuses: [.approved], title: "Move the buttons to the new tokens")
    let f = try await hostIssues(
      [Self.withPull("KAN-35", [Self.urgent, approved], issue: taskIssue("AUTH-123"))], open: "KAN-35")
    defer { f.close() }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.speaks("Open acme/web#482 in Gitea") })
      for text in [
        "Keep the query string on the login redirect", "In Gitea", "Open, into main", "Checks", "2 of 9 failed",
        "Review", "Lee Park asked for changes, Sam Ortiz hasn’t reviewed", "Merge", "Conflicts with main", "Checked",
        "1 minute ago", "Actions for acme/web#482", "Open acme/web#490 in Gitea", "Move the buttons to the new tokens",
      ] { #expect(f.window.speaks(text), "\(text)") }
      #expect(f.window.spoken.filter { $0.text == "Pull request" }.count == 2)
      #expect(!f.window.speaks("Add Pull Request…"), "only in the menu while there is one")
      let order = f.window.spoken.map(\.text)
      let first = try #require(order.firstIndex(of: "Open acme/web#482 in Gitea"))
      #expect(order.firstIndex(of: "Open acme/web#490 in Gitea").map { $0 > first } == true)

      #expect(f.window.actions(of: "2 of 9 failed").suffix(2) == ["Open the log of build", "Open the log of lint"])
      try f.window.perform("Open the log of lint", of: "2 of 9 failed")
      #expect(f.board.opened == ["https://ci.acme.test/lint"])
      try f.window.press("Open acme/web#482 in Gitea")
      #expect(f.board.opened.last == "https://git.acme.test/acme/web/pulls/482")
    }
  }

  @Test(arguments: [
    (nil, "Done, Kept on the board while #482 is open."),
    (3, "Done, Kept on the board while #482 is open (last checked 3 days ago)."),
  ] as [(UInt64?, String)])
  func theDetailOfADoneTaskSaysWhichPullRequestKeepsItOnTheBoard(staleDays: UInt64?, line: String) async throws {
    var done = withPulls(task("KAN-35", .done, updated: Self.pullNow, done: Self.pullNow), [Self.urgent])
    let staleReadMs = staleDays.map { Self.pullNow - $0 * 24 * Self.pullHour }
    done.keptByPull = KeptByPull(number: 482, staleReadMs: staleReadMs)
    let f = try await hostIssues([done], open: "KAN-35")
    defer { f.close() }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.speaks("Open acme/web#482 in Gitea") })
      let status = { () -> String? in
        let texts = f.window.spoken.map(\.text)
        return texts.firstIndex(of: "Status").flatMap { texts.indices.contains($0 + 1) ? texts[$0 + 1] : nil }
      }
      #expect(status() == "Done", "with Archive done tasks off, every done task stays")
      f.model.setAutoArchive(days: 7)
      #expect(await eventually(in: f.window) { status() == line })
    }
  }

  @Test func aStaleOrUnreadablePullRequestSaysWhyInTheDetail() async throws {
    let f = try await hostIssues([Self.withPull("KAN-35", [Self.urgent])], open: "KAN-35")
    defer { f.close() }
    func show(_ pull: TaskPull) async {
      f.board.board.setPulls("KAN-35", [pull])
      await f.model.refresh()
    }
    try await withVoiceOver {
      await show(taskPull(readMs: Self.pullNow - 3 * Self.pullHour, tried: Self.pullNow, problem: .noAnswer))
      #expect(
        await eventually(in: f.window) {
          f.window.speaks("git.acme.test didn’t answer. These are the last known values.")
        })
      #expect(f.window.speaks("3 hours ago") && !f.window.speaks("Open Settings…"))

      await show(taskPull(readMs: Self.pullNow, problem: .noPermission))
      #expect(
        await eventually(in: f.window) {
          f.window.speaks(
            "This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.")
        })
      try f.window.press("Open Settings…")
      #expect(f.settings.opened == 1)

      await show(taskPull(checksUnreadable: true, readMs: Self.pullNow, on: .github))
      #expect(
        await eventually(in: f.window) {
          f.window.speaks("This token can’t read check runs. Use a classic token with the repo scope.")
        })

      await show(taskPull(tried: Self.pullNow, problem: .notFound))
      #expect(await eventually(in: f.window) { f.window.speaks("Deleted, or your token can’t see it.") })
      #expect(f.window.speaks("Not found"))

      let old = Self.pullNow - 3 * Self.pullHour
      f.board.board.setPulls(
        "KAN-35",
        [482, 490].map { taskPull($0, readMs: old, tried: Self.pullNow, problem: .noToken) })
      await f.model.refresh()
      #expect(await eventually(in: f.window) { f.window.speaks("Last read 3 hours ago.") })
      let reason = "Kanban couldn’t read the token for git.acme.test from the macOS keychain."
      #expect(f.window.spoken.count { $0.text == reason } == 1, "once for both")
      #expect(f.window.spoken.count { $0.text == "Open Settings…" } == 1)
    }
  }

  @Test func aGitHubPullRequestOpensInGitHubBesideAGiteaOneOfTheSameNumber() async throws {
    let github = taskPull(482, statuses: [.approved], title: "Move the buttons to the new tokens", on: .github)
    var (onGitea, onGitHub) = (Self.urgent, github)
    (onGitea.sharesNumber, onGitHub.sharesNumber) = (true, true)
    let f = try await hostIssues(
      [Self.withPull("KAN-35", [onGitea, onGitHub]), Self.withPull("KAN-36", [github])], servers: [.gitea, .github])
    defer { f.close() }
    try await withVoiceOver {
      let card = { (id: String) in f.window.spoken.first { $0.text.hasPrefix("\(id), Task \(id)") }?.text }
      #expect(await eventually(in: f.window) { card("KAN-36") != nil })
      let label = try #require(card("KAN-36"))
      #expect(label.contains("pull request #482, Approved"))
      #expect(try #require(card("KAN-35")).contains("pull request Gitea #482, 2 checks failed"))
      #expect(f.window.actions(of: label) == ["Open acme/web#482 in GitHub"])
      try f.window.perform("Open acme/web#482 in GitHub", of: label)
      #expect(f.board.opened == ["https://github.com/acme/web/pull/482"])

      await f.model.open("KAN-35")
      #expect(await eventually(in: f.window) { f.window.speaks("Open acme/web#482 in GitHub") })
      #expect(f.window.speaks("Open acme/web#482 in Gitea"))
      #expect(f.window.speaks("In Gitea") && f.window.speaks("In GitHub"))
      #expect(f.window.spoken.filter { $0.text == "Actions for acme/web#482" }.count == 2)
      try f.window.press("Open acme/web#482 in Gitea")
      #expect(f.board.opened.last == "https://git.acme.test/acme/web/pulls/482")
    }
  }

  @Test(arguments: [[ServerSystem.jira, .gitea], [.jira, .github], [.jira]])
  func aTaskWithoutAPullRequestOffersOneOnlyWithAPullRequestHost(servers: [ServerSystem]) async throws {
    let connected = servers.count > 1
    let f = try await hostIssues([Self.withPull("KAN-35", [])], servers: servers, open: "KAN-35")
    defer { f.close() }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.speaks("Not linked to an issue.") })
      #expect(f.window.speaks("No pull request.") == connected)
      guard connected else { return }
      try f.window.press("Add Pull Request…")
      #expect(f.model.addPullSheet?.taskID == "KAN-35")
      f.model.addPullSheet = nil
    }
  }

  @Test func theAddSheetTakesAGitHubAddressAndNamesTheConnectedHosts() async throws {
    let f = try await hostIssues([Self.withPull("KAN-35", [])], servers: [.jira, .github], open: "KAN-35")
    defer { f.close() }
    f.model.requestAddPull(to: "KAN-35")
    #expect(await eventually(in: f.window) { f.window.attachedSheet != nil })
    let sheet = try #require(f.window.attachedSheet)
    let model = try #require(f.model.addPullSheet)
    #expect(model.example == "https://github.com/acme/web/pull/482")
    #expect(model.source == "GitHub")
    try await withVoiceOver {
      #expect(await eventually(in: sheet) { sheet.firstResponder is NSTextView })
      #expect(sheet.spoken.contains { $0.text.hasPrefix("Copy it from GitHub.") })
      let field = try #require(sheet.firstResponder as? NSTextView)
      field.insertText("https://github.com/acme/web/pull/490", replacementRange: NSRange(location: 0, length: 0))
      #expect(await eventually(in: sheet) { sheet.isEnabled("Add") == true })
      try sheet.press("Add")
      #expect(await eventually(in: f.window) { f.window.attachedSheet == nil })
    }
    #expect(f.model.projection?.task("KAN-35")?.pulls.map(\.id) == ["github:acme/web#490"])
    #expect(await eventually(in: f.window) { f.board.service.pullRounds.contains(.pull(taskId: "KAN-35", id: "github:acme/web#490")) })
    f.board.board.snapshot.issueServers = [issueServer(.gitea), issueServer(.github)]
    await f.model.refresh()
    #expect(model.example == "https://git.acme.test/acme/web/pulls/482")
    #expect(model.source == "Gitea or GitHub")
  }

  @Test func theAddSheetWritesTheAddressAndSaysWhyItWasRefused() async throws {
    let f = try await hostIssues([Self.withPull("KAN-35", [])], open: "KAN-35")
    defer { f.close() }
    f.model.requestAddPull(to: "KAN-35")
    #expect(await eventually(in: f.window) { f.window.attachedSheet != nil })
    let sheet = try #require(f.window.attachedSheet)
    func type(_ text: String) throws {
      let field = try #require(sheet.firstResponder as? NSTextView, "no field has the keyboard")
      field.insertText(text, replacementRange: NSRange(location: 0, length: field.string.utf16.count))
    }
    let refused = "That isn’t the address of a pull request on git.acme.test."
    try await withVoiceOver {
      #expect(
        await eventually(in: sheet) { sheet.firstResponder is NSTextView && sheet.speaks("Add a pull request to KAN-35") })
      #expect(sheet.isEnabled("Add") == false)

      f.board.service.pullError = .Invalid(message: refused)
      try type("https://git.acme.test/acme/web/issues/45")
      #expect(await eventually(in: sheet) { sheet.isEnabled("Add") == true })
      try sheet.press("Add")
      #expect(await eventually(in: sheet) { sheet.speaks(refused) })
      #expect(f.window.attachedSheet != nil)

      f.board.service.pullError = nil
      try type("https://git.acme.test/acme/web/pulls/490")
      #expect(await eventually(in: sheet) { !sheet.speaks(refused) })
      try sheet.press("Add")
      #expect(await eventually(in: f.window) { f.window.attachedSheet == nil })
    }
    #expect(f.model.addPullSheet == nil)
    #expect(f.model.projection?.task("KAN-35")?.pulls.map(\.key) == ["acme/web#490"])
    #expect(await eventually(in: f.window) { f.board.service.pullRounds.contains(.pull(taskId: "KAN-35", id: "gitea:acme/web#490")) })
  }
}

@MainActor
private func idealWidth(_ view: some View) -> CGFloat {
  NSHostingView(rootView: view.fixedSize()).fittingSize.width
}

@MainActor
@Test(arguments: [PullStatus.checksFailed, .changesRequested, .checksRunning, .waitingForReview])
func aPullRequestLineFitsTheNarrowestCardWithoutCuttingAWord(status: PullStatus) {
  let checks = pullChecks(failed: ["build", "e2e"], running: 1, passed: 6)
  let pull = PullRequest(taskPull(statuses: [status], checks: checks, tried: 1, problem: .noAnswer))
  let line = CardPullLine(pull: pull, others: 1, now: 60_000) {}
  let room = Theme.Metric.columnMinWidth - 2 * Theme.Metric.cardPaddingH - 5 - idealWidth(StaleGlyph())
  let widths = CardPullLine.Fit.allCases.map { idealWidth(line.content($0)) }
  #expect(zip(widths, widths.dropFirst()).allSatisfy { $0 > $1 }, "each one is narrower than the one before")
  #expect(widths[0] > room, "the whole line doesn't fit")
  #expect(widths[2] <= room, "the short words do")
}
