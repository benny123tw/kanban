import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

private let day: UInt64 = 86_400_000

private func pullChange(
  _ number: UInt64, _ news: PullNews, on host: PullHost = .gitea, sharesNumber: Bool = false
) -> CatchUpChange {
  let pull = PullChange(number: number, host: host, sharesNumber: sharesNumber, news: news)
  return CatchUpChange(kind: .pull, text: nil, agent: nil, pull: pull)
}

@Test func eachPullRequestChangeSaysWhatHappenedToWhichOne() {
  let wordings: [(PullNews, String)] = [
    (.checksFailed(checks: ["build / unit-tests", "e2e / login"]), "#482: 2 checks failed: build / unit-tests, e2e / login"),
    (.checksFailed(checks: ["e2e / migrate"]), "#482: 1 check failed: e2e / migrate"),
    (.changesRequested(reviewer: "Lee Park"), "Lee Park asked for changes on #482"),
    (.conflicts(targetBranch: "main"), "#482: conflicts with main"),
    (.merged, "#482 was merged"),
    (.closed, "#482 was closed"),
    (.approved(reviewer: "Sam Ortiz"), "Sam Ortiz approved #482"),
    (.checksPassed, "#482: every check passed"),
  ]
  for (news, line) in wordings {
    #expect(CatchUpRow.line(pullChange(482, news), now: wallMs()) == line)
  }
}

@Test func aNumberThatTheTaskHasOnBothHostsIsNamedWithItsHost() {
  #expect(CatchUpRow.line(pullChange(482, .merged, on: .github), now: wallMs()) == "#482 was merged")
  #expect(CatchUpRow.line(pullChange(482, .merged, on: .github, sharesNumber: true), now: wallMs()) == "GitHub #482 was merged")
  let approved = pullChange(482, .approved(reviewer: "Sam Ortiz"), sharesNumber: true)
  #expect(CatchUpRow.line(approved, now: wallMs()) == "Sam Ortiz approved Gitea #482")
}

/// A data folder whose tasks have pull requests added by hand, and the done ones were finished 8 days ago
private struct PullFixture {
  struct Pull {
    var number: UInt64
    var state = "open"
    var failed: [String] = []
    var closedMs: UInt64?
    var read = true
  }

  let directory: URL
  let now = wallMs()
  var tasks: URL { directory.appendingPathComponent("tasks.jsonl") }

  init(_ tasks: [(id: String, done: Bool, pulls: [Pull])], gitea: Bool = true) throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    var ops: [String] = []
    var copies: [String] = []
    for (id, done, pulls) in tasks {
      ops.append(#"{"ts_ms":1,"op":"create","task":"\#(id)","text":"Fix the login redirect","by":"user"}"#)
      for pull in pulls {
        ops.append(#"{"ts_ms":2,"op":"add_pull","task":"\#(id)","pull":"gitea:acme/web#\#(pull.number)","by":"user"}"#)
        if pull.read { copies.append(copy(pull)) }
      }
      if done { ops.append(#"{"ts_ms":\#(now - 8 * day),"op":"done","task":"\#(id)","by":"user"}"#) }
    }
    try (ops.joined(separator: "\n") + "\n").write(to: self.tasks, atomically: true, encoding: .utf8)
    try #"{"version":1,"pulls":{\#(copies.joined(separator: ","))}}"#
      .write(to: directory.appendingPathComponent("pulls.json"), atomically: true, encoding: .utf8)
    try #"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{}}"#
      .write(to: directory.appendingPathComponent("seen.json"), atomically: true, encoding: .utf8)
    if gitea {
      try #"{"version":1,"gitea":{"id":"749b980e0239249fb0125df5d61a1157","address":"https://git.acme.test"}}"#
        .write(to: directory.appendingPathComponent("issue-servers.json"), atomically: true, encoding: .utf8)
    }
  }

  /// Read twice, an hour and a minute ago, so the failures are news of the second read.
  private func copy(_ pull: Pull) -> String {
    let first = now - 3_600_000
    let read = now - 60_000
    let checks = pull.failed.enumerated().map { index, name in
      #"{"name":"\#(name)","state":"failed","url":null,"id":\#(index + 1),"seen_ms":\#(read)}"#
    }
    let since = pull.state == "open" ? (pull.failed.isEmpty ? "waiting_for_review" : "checks_failed") : pull.state
    let values = """
      {"key":"gitea:acme/web#\(pull.number)","title":"Keep the query string on the login redirect",\
      "url":"https://git.acme.test/acme/web/pulls/\(pull.number)","state":"\(pull.state)",\
      "source_branch":"fix/login-redirect","target_branch":"main","head_sha":"a1",\
      "checks":[\(checks.joined(separator: ","))],"reviewers":[],\
      "closed_ms":\(pull.closedMs.map(String.init) ?? "null"),"read_ms":\(read)}
      """
    return """
      "gitea:acme/web#\(pull.number)":{"values":\(values),"since":{"\(since)":\(read)},\
      "first_read_ms":\(first),"last_try":{"ts_ms":\(read),"problem":null}}
      """
  }

  func archived() throws -> [String: String?] {
    var archived: [String: String?] = [:]
    for line in try String(contentsOf: tasks, encoding: .utf8).split(separator: "\n") {
      let op = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
      if op["op"] as? String == "archive", let task = op["task"] as? String {
        archived[task] = op["by"] as? String
      }
    }
    return archived
  }

  func remove() { try? FileManager.default.removeItem(at: directory) }
}

@MainActor
@Suite(.endsHangs)
struct PullCatchUpModelTests {
  @Test func aFailedCheckOnADoneTaskNeedsYouUntilYouOpenTheTask() async throws {
    let fixture = try PullFixture([
      ("KAN-35", true, [.init(number: 482, failed: ["build / unit-tests", "e2e / login"])]),
      ("KAN-31", true, [.init(number: 476, state: "merged", closedMs: wallMs() - 120_000)]),
      ("KAN-36", false, [.init(number: 490, failed: ["lint"])]),
    ])
    defer { fixture.remove() }
    let model = BoardModel(dataDirectory: fixture.directory.path, loadNow: false)
    await model.refresh()
    model.setPagePresentationActive(true)

    let projection = try #require(model.projection)
    let lines = Dictionary(uniqueKeysWithValues: projection.catchUpRows.map { ($0.id, $0.lines) })
    #expect(
      lines == [
        .task("KAN-35"): ["#482: 2 checks failed: build / unit-tests, e2e / login"],
        .task("KAN-31"): ["#476 was merged"],
        .task("KAN-36"): ["#490: 1 check failed: lint"],
      ])
    #expect(projection.catchUp.map(\.id) == [.needsYou, .finished])
    #expect(projection.catchUp.first?.rows.map(\.status) == [.needsYou, .needsYou])
    #expect(projection.attention.isEmpty, "the Needs you list stays about agents")

    await model.open("KAN-35")
    #expect(await eventually { model.projection?.catchUpRows.map(\.id).contains(.task("KAN-35")) == false })
    await model.shutdown()
  }
}

/// The board itself, so that a connected Gitea starts no round
@Test(arguments: [true, false])
func aDoneTaskStaysWhileAPullRequestIsOpenAndCanStillBeArchivedByHand(gitea: Bool) throws {
  let fixture = try PullFixture(
    [
      ("KAN-1", true, [.init(number: 482, failed: ["build / unit-tests"])]),
      ("KAN-2", true, [.init(number: 483, read: false)]),
      ("KAN-3", true, [.init(number: 476, state: "merged", closedMs: wallMs() - 2 * day)]),
      ("KAN-4", true, [.init(number: 477, state: "closed", closedMs: wallMs() - 9 * day)]),
      ("KAN-5", true, []),
    ], gitea: gitea)
  defer { fixture.remove() }
  let board = try Board(dataDir: fixture.directory.path)
  board.setAutoArchiveDays(days: 7)

  _ = try board.autoArchiveDone()
  let auto: [String: String?] = gitea ? ["KAN-4": "auto", "KAN-5": "auto"] : ["KAN-1": "auto", "KAN-2": "auto", "KAN-3": "auto", "KAN-4": "auto", "KAN-5": "auto"]
  #expect(try fixture.archived() == auto, "without Gitea no pull request holds a task")
  guard gitea else { return }

  _ = try board.archive(taskId: "KAN-1")
  #expect(try fixture.archived() == ["KAN-1": "user", "KAN-4": "auto", "KAN-5": "auto"])
}
