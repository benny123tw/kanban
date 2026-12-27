import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let minute: UInt64 = 60_000
private let hour = 60 * minute

func withPulls(_ task: TaskView, _ pulls: [TaskPull]) -> TaskView {
  var task = task
  task.pulls = pulls
  return task
}

struct PullRequestTests {
  private static let reviewers = [
    PullReviewer(name: "Sam Ortiz", verdict: .waiting), PullReviewer(name: "Lee Park", verdict: .changesRequested),
    PullReviewer(name: "Dana Reyes", verdict: .approved),
  ]

  @Test(
    arguments: [
      (.checksFailed, "2 checks failed"), (.changesRequested, "Changes requested"), (.conflicts, "Conflicts"),
      (.checksRunning, "Checks running"), (.waitingForReview, "Waiting for review"), (.approved, "Approved"),
      (.merged, "Merged"), (.closed, "Closed"),
    ] as [(PullStatus, String)])
  func theTagNamesTheFactThatMostNeedsYouInKanbansWords(status: PullStatus, tag: String) {
    let pull = PullRequest(
      taskPull(statuses: [status, .waitingForReview], checks: pullChecks(failed: ["build", "lint"], passed: 7)))
    #expect(pull.tag == tag)
    #expect(pull.checksFailed == (status == .checksFailed), "only a failed check is red")
    #expect(PullRequest(taskPull(read: false)).tag == nil, "not read yet")
  }

  @Test(
    arguments: [
      (.checksFailed, "2 failed"), (.changesRequested, "Changes"), (.conflicts, "Conflicts"),
      (.checksRunning, "Running"), (.waitingForReview, "Waiting"), (.approved, "Approved"),
      (.merged, "Merged"), (.closed, "Closed"),
    ] as [(PullStatus, String)])
  func aShortTagKeepsTheWords(status: PullStatus, tag: String) {
    let pull = PullRequest(
      taskPull(statuses: [status, .waitingForReview], checks: pullChecks(failed: ["build", "lint"], passed: 7)))
    #expect(pull.shortTag == tag)
    #expect(PullRequest(taskPull(problem: .notFound)).shortTag == "Not found")
    #expect(PullRequest(taskPull(read: false)).shortTag == nil)
  }

  @Test func aReasonOfTheServerIsGivenOnceAndOneOfAPullRequestEachTime() {
    let stale = [
      taskPull(482, readMs: 0, tried: hour, problem: .noToken),
      taskPull(490, readMs: 0, tried: hour, problem: .noToken),
      taskPull(491, readMs: 0, tried: hour, problem: .noAnswer),
      taskPull(492, tried: hour, problem: .notFound),
      taskPull(493, tried: hour, problem: .notFound),
      taskPull(494),
    ].map(PullRequest.init)
    #expect(PullRequest.repeatsReason(stale) == [false, true, false, false, false, false])
    #expect(stale[1].repeatedNote(now: 13 * minute) == "Last read 13 minutes ago.")
    let lost = [taskPull(482, connected: false), taskPull(490, connected: false)].map(PullRequest.init)
    #expect(PullRequest.repeatsReason(lost) == [false, true])
  }

  @Test func aGitHubPullRequestNamesGitHub() {
    let pull = PullRequest(taskPull(on: .github))
    #expect(pull.id == "github:acme/web#482")
    #expect(pull.page?.absoluteString == "https://github.com/acme/web/pull/482")
    #expect(pull.openTitle == "Open acme/web#482 in GitHub")
    #expect(PullRequest(taskPull(connected: false, on: .github)).notConnected == "Kanban isn’t connected to GitHub.")
    #expect(PullRequest(taskPull(problem: .tokenRefused, on: .github)).reason == "GitHub refused the token.")
    #expect(
      PullRequest(taskPull(problem: .noPermission, on: .github)).reason
        == "This token can’t read some pull requests or their checks. Use a classic token with the repo scope, and authorize it for single sign-on if the organization asks for it."
    )
    let gitea = PullRequest(taskPull(problem: .noPermission))
    #expect(
      gitea.reason == "This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.")
    let both = [taskPull(problem: .tokenRefused), taskPull(problem: .tokenRefused, on: .github)].map(PullRequest.init)
    #expect(PullRequest.repeatsReason(both) == [false, false], "each host refused its own token")
  }

  @Test func oneFailedCheckIsSingular() {
    let pull = PullRequest(taskPull(statuses: [.checksFailed], checks: pullChecks(failed: ["build"], passed: 1)))
    #expect(pull.tag == "1 check failed")
    #expect(pull.checksLine == "1 of 2 failed")
    #expect(pull.failedChecks.map(\.name) == ["build"])
  }

  @Test func theTagsHelpSaysWhoAndWhen() {
    let failed = PullRequest(
      taskPull(
        statuses: [.checksFailed], checks: pullChecks(failed: ["build", "lint"], passed: 7), sinceMs: hour))
    #expect(failed.tagHover(now: 3 * hour) == "build and lint failed\nFirst seen 2h ago.")
    let asked = PullRequest(
      taskPull(statuses: [.changesRequested], checks: pullChecks(passed: 3), reviewers: Self.reviewers))
    #expect(asked.tagHover(now: hour) == "Lee Park asked for changes\nChecks: All 3 passed")
    let waiting = PullRequest(taskPull(statuses: [.waitingForReview], reviewers: Self.reviewers))
    #expect(
      waiting.tagHover(now: hour) == "Lee Park asked for changes\nDana Reyes approved\nSam Ortiz hasn’t reviewed")
  }

  @Test func theDetailSaysTheChecksTheReviewsAndTheMerge() {
    let pull = PullRequest(
      taskPull(
        statuses: [.checksFailed, .changesRequested, .conflicts],
        checks: pullChecks(failed: ["build", "lint"], running: 1, passed: 6), reviewers: Self.reviewers,
        readMs: hour))
    #expect(pull.stateWord == "Open")
    #expect(pull.stateLine == "into main")
    #expect(pull.checksLine == "2 of 9 failed")
    #expect(pull.failedChecks.compactMap(\.url) == ["https://ci.acme.test/build", "https://ci.acme.test/lint"])
    #expect(
      pull.reviewLines.map(\.text) == ["Lee Park asked for changes", "Dana Reyes approved", "Sam Ortiz hasn’t reviewed"])
    #expect(pull.reviewLines.map(\.waiting) == [false, false, true])
    #expect(pull.conflicts == "Conflicts with main")
    #expect(pull.checkedMs == hour)
    #expect(pull.page?.absoluteString == "https://git.acme.test/acme/web/pulls/482")
    #expect(pull.openTitle == "Open acme/web#482 in Gitea")
  }

  @Test(
    arguments: [
      ([], nil), (pullChecks(running: 2, passed: 1), "2 of 3 running"), (pullChecks(passed: 1), "Passed"),
      (pullChecks(passed: 4), "All 4 passed"),
      (pullChecks(passed: 2) + [PullCheck(name: "deploy", state: .skipped, url: nil)], "2 passed, 1 skipped"),
    ] as [([PullCheck], String?)])
  func theChecksLineCountsThem(checks: [PullCheck], line: String?) {
    #expect(PullRequest(taskPull(checks: checks)).checksLine == line)
  }

  @Test func theCardNamesTheHostOnlyOfANumberThatTheTaskHasOnBoth() {
    #expect(PullRequest(taskPull(482, on: .github)).shortKey == "#482")
    let shared = PullRequest(taskPull(482, on: .github, sharesNumber: true))
    #expect(shared.shortKey == "GitHub #482")
    #expect(shared.spoken(now: 0).first == "pull request GitHub #482")
  }

  @Test func checkRunsThatTheTokenCannotReadAreNamedBesideTheStatuses() {
    let statuses = PullRequest(taskPull(checks: pullChecks(passed: 1), checksUnreadable: true, on: .github))
    #expect(statuses.checksLine == "Passed")
    let note = "This token can’t read check runs. Use a classic token with the repo scope."
    #expect(statuses.checksNote == note)
    #expect(statuses.tagHover(now: 0).hasSuffix("Checks: Passed\n\(note)"))
    let none = PullRequest(taskPull(checksUnreadable: true, on: .github))
    #expect(none.checksLine == nil && none.checksNote == note)
    #expect(PullRequest(taskPull(on: .github)).checksNote == nil)
  }

  @Test func valuesThatCouldNotBeRefreshedSayTheirAgeAndWhy() {
    let pull = PullRequest(
      taskPull(statuses: [.changesRequested], readMs: hour, tried: 3 * hour, problem: .noAnswer))
    #expect(pull.tag == "Changes requested")
    #expect(pull.staleHover(now: 3 * hour) == "Last read 2h ago. git.acme.test didn’t answer.")
    #expect(pull.note == "git.acme.test didn’t answer. These are the last known values.")
    #expect(!pull.needsSettings)
    #expect(pull.checkedMs == hour, "the values are from then")
  }

  @Test func aTokenThatCannotReadPullRequestsSendsYouToSettings() {
    let pull = PullRequest(taskPull(readMs: hour, problem: .noPermission))
    #expect(
      pull.note == "This token can’t read pull requests. Give a new token repository: Read as well as issue: Read.")
    #expect(pull.needsSettings)
    #expect(pull.tag == "Waiting for review", "the values stay")
  }

  @Test func aGonePullRequestIsNotFoundWithoutAWarning() {
    let pull = PullRequest(taskPull(tried: 2 * hour, problem: .notFound))
    #expect(pull.tag == "Not found")
    #expect(pull.staleHover(now: 3 * hour) == nil)
    #expect(pull.note == "Deleted, or your token can’t see it.")
    #expect(pull.checkedMs == 2 * hour)
  }

  @Test func withoutGiteaTheValuesStayAndNothingWarns() {
    let pull = PullRequest(taskPull(readMs: hour, problem: .noAnswer, connected: false))
    #expect(pull.staleHover(now: 3 * hour) == nil)
    #expect(pull.note == "Kanban isn’t connected to Gitea. These are the last known values.")
    #expect(pull.needsSettings)
    #expect(pull.hover(now: 3 * hour).hasSuffix("Last read 2h ago. Kanban isn’t connected to Gitea."))
  }

  @Test func aPullRequestThatWasNeverReadHasNoTag() {
    let pull = PullRequest(taskPull(read: false, addedByHand: true))
    #expect(pull.tag == nil)
    #expect(pull.hover(now: hour) == "Not read yet.")
    #expect(pull.checksLine == nil && pull.reviewLines.isEmpty)
  }

  @Test func theCardShowsTheMostUrgentAndCountsTheOthers() {
    let three = withPulls(
      task("KAN-35", .working),
      [
        taskPull(482, statuses: [.checksFailed], checks: pullChecks(failed: ["build", "lint"])),
        taskPull(490, statuses: [.approved]), taskPull(491, statuses: [.merged], state: .merged),
      ])
    let card = TaskCard(task: three)
    #expect(card.pull?.shortKey == "#482")
    #expect(card.otherPulls == 2)
    #expect(
      card.accessibilityLabel(now: hour, speakingIssue: true)
        == "KAN-35, Task KAN-35, Working, pull request #482, 2 checks failed, and 2 more pull requests, No sessions, "
        + "updated 1 hour ago")
    #expect(TaskCard(task: task("KAN-36", .working)).pull == nil)
  }

  @Test func theCardRedrawsWhenTheAgeOfItsPullRequestChangesWhatItSays() {
    let now = 8 * 24 * hour
    let read = now - 20 * minute
    let card = TaskCard(
      task: withPulls(task("KAN-35", .working), [taskPull(readMs: read, sinceMs: read, problem: .noAnswer)]))
    let times = SnoozeTimes()
    #expect(card.showsSame(as: card, now: now, otherNow: now + 1_000, times: times))
    #expect(!card.showsSame(as: card, now: now, otherNow: now + minute, times: times))
  }
}
