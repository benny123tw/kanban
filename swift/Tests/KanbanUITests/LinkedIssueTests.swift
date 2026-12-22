import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let minute: UInt64 = 60_000
private let hour = 60 * minute

/// What the views say about an issue
struct LinkedIssueTests {
  private func hover(_ issue: TaskIssue, now: UInt64 = 3 * hour) -> String { LinkedIssue(issue).hover(now: now) }

  @Test func aGoodReadShowsTheServersWordsAndNoWarning() {
    let issue = LinkedIssue(taskIssue("AUTH-123", readMs: hour))
    #expect(issue.status == "In Progress")
    #expect(issue.hover(now: 3 * hour) == "Login redirect drops the query string\nDana Reyes")
    #expect(issue.staleHover(now: 3 * hour) == nil)
    #expect(issue.note == nil)
    #expect(issue.checkedMs == hour)
    #expect(issue.spoken(now: 3 * hour) == ["Jira issue AUTH-123", "In Progress"])
    #expect(hover(taskIssue("acme/web#45", assignee: nil)).hasSuffix("\nNo assignee"))
  }

  @Test func valuesThatCouldNotBeRefreshedSayTheirAgeAndWhy() {
    let issue = LinkedIssue(taskIssue("AUTH-123", tried: 3 * hour, problem: .noAnswer))
    #expect(issue.status == "In Progress")
    #expect(issue.staleHover(now: 3 * hour) == "Last read 3h ago. jira.acme.test didn’t answer.")
    #expect(issue.note == "jira.acme.test didn’t answer. These are the last known values.")
    #expect(issue.checkedMs == 0, "the values are from then")
    #expect(
      issue.spoken(now: 3 * hour)
        == ["Jira issue AUTH-123", "In Progress", "Last read 3 hours ago. jira.acme.test didn’t answer."])
  }

  @Test func aGoneIssueIsNotFoundWithoutAWarning() {
    let issue = LinkedIssue(taskIssue("AUTH-123", tried: 2 * hour, problem: .notFound))
    #expect(issue.status == "Not found")
    #expect(issue.staleHover(now: 3 * hour) == nil)
    #expect(issue.note == "Deleted, or your token can’t see it.")
    #expect(issue.checkedMs == 2 * hour, "the server was asked then")
    #expect(!issue.needsSettings)
  }

  @Test(
    arguments: [
      (.tokenRefused, "Jira refused the token.", true),
      (.noPermission, "Jira accepted the token, but it can’t read this issue.", true),
      (.noToken, "Kanban couldn’t read the token for jira.acme.test from the macOS keychain.", true),
      (.certificateChanged, "The certificate of jira.acme.test changed, so Kanban sent it nothing.", true),
      (
        .unavailable,
        "jira.acme.test can’t answer right now. It may be restarting or busy. These are the last known values.", false
      ),
      (
        .untrustedCertificate,
        "Your Mac doesn’t trust the certificate of jira.acme.test, so Kanban sent it nothing. "
          + "These are the last known values.",
        false
      ),
      (
        .unexpectedAnswer,
        "jira.acme.test didn’t answer like a Jira server. It may ask for a sign-in first. "
          + "These are the last known values.",
        false
      ),
    ] as [(IssueProblem, String, Bool)])
  func theDetailSaysWhatIsWrongAndWhetherSettingsHelp(problem: IssueProblem, note: String, needsSettings: Bool) {
    let issue = LinkedIssue(taskIssue("AUTH-123", problem: problem))
    #expect(issue.note == note)
    #expect(issue.needsSettings == needsSettings)
    #expect(issue.staleHover(now: hour) != nil)
  }

  @Test func anIssueThatWasNeverReadHasNoStatus() {
    #expect(LinkedIssue(taskIssue("AUTH-123", status: nil)).status == nil)
    #expect(hover(taskIssue("AUTH-123", status: nil)) == "Not read yet.")
    let failed = LinkedIssue(taskIssue("AUTH-123", status: nil, problem: .noAnswer))
    #expect(failed.staleHover(now: hour) == "Not read yet. jira.acme.test didn’t answer.")
    #expect(failed.note == "jira.acme.test didn’t answer.")
  }

  /// Nothing reads the issue then, so nothing went wrong, whatever the last try says.
  @Test func withoutAServerTheValuesStayAndNothingWarns() {
    let issue = LinkedIssue(taskIssue("AUTH-123", problem: .tokenRefused, connected: false))
    #expect(issue.status == "In Progress")
    #expect(issue.staleHover(now: 3 * hour) == nil)
    #expect(issue.hover(now: 3 * hour).hasSuffix("\nLast read 3h ago. Kanban isn’t connected to Jira."))
    #expect(issue.note == "Kanban isn’t connected to Jira. These are the last known values.")
    #expect(issue.needsSettings)
  }

  @Test(arguments: [
    ("https://jira.acme.test/browse/AUTH-123", true), ("HTTP://git.acme.test:3000/acme/web/issues/45", true),
    ("javascript:alert(1)", false), ("file:///etc/passwd", false), ("ssh://git.acme.test/acme/web", false),
    ("jira.acme.test/browse/AUTH-123", false), ("https:///browse/AUTH-123", false), ("", false),
  ])
  func onlyAWebPageIsAPage(address: String, opens: Bool) {
    var issue = taskIssue("AUTH-123")
    issue.url = address
    #expect((LinkedIssue(issue).page != nil) == opens)
  }

  @Test func aCardSpeaksItsIssueAndAListRowDoesNot() {
    let card = TaskCard(task: task("KAN-35", .working, updated: 0, issue: taskIssue("AUTH-123")))
    #expect(
      card.accessibilityLabel(now: 0, speakingIssue: true)
        == "KAN-35, Task KAN-35, Working, Jira issue AUTH-123, In Progress, No sessions, updated just now")
    #expect(card.accessibilityLabel(now: 0) == "KAN-35, Task KAN-35, Working, No sessions, updated just now")
  }
}
