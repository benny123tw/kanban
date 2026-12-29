import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

private let home = FileManager.default.homeDirectoryForCurrentUser.path

private func folder(_ name: String) -> String { "\(home)/src/acme/\(name)" }

/// Today at that time here, so a time reads as the clock alone
private func today(_ hour: Int, _ minute: Int) -> UInt64 {
  Calendar.current.date(bySettingHour: hour, minute: minute, second: 0, of: Date())!.ms
}

private func turn(_ key: String, task: String?, at ms: UInt64 = 0) -> WarningSession {
  WarningSession(key: key, agent: String(key.prefix { $0 != ":" }), taskId: task, turnStartedMs: ms)
}

private func shared(
  _ mine: [WarningSession], others: [WarningSession] = [], since: UInt64 = 0, in name: String = "web"
) -> TaskWarning {
  .sharedWorktree(worktree: folder(name), sessions: mine, others: others, sinceMs: since)
}

private func branchChanged(_ key: String = "codex:b", to: String? = "main", since: UInt64 = 0) -> TaskWarning {
  .branchChanged(
    worktree: folder("web-2"), sessionKey: key, agent: String(key.prefix { $0 != ":" }),
    from: "fix/AUTH-123-redirect", to: to, sinceMs: since, changedMs: since)
}

private func changed(_ count: Int) -> [ChangedFile] {
  let kinds: [FileChange] = [.changed, .changed, .new, .deleted]
  return (0..<count).map { ChangedFile(change: kinds[$0 % kinds.count], path: "src/audit/file\($0).rs") }
}

private func uncommitted(files: [ChangedFile]?, recorded: UInt32 = 3, since: UInt64 = 0) -> TaskWarning {
  .uncommitted(worktree: folder("api"), branch: "feat/audit-paging", files: files, recorded: recorded, sinceMs: since)
}

private func warned(_ id: String, _ warnings: [TaskWarning], sessions: [SessionView] = []) -> TaskView {
  var task = task(id, .working, sessions: sessions)
  task.warnings = warnings
  return task
}

private let claude = turn("claude:a", task: "KAN-35", at: 1)
private let codex36 = turn("codex:x", task: "KAN-36", at: 2)

@Test(arguments: [
  (shared([claude, turn("codex:b", task: "KAN-35")]), "Claude and Codex both working in web", nil),
  (shared([claude], others: [codex36]), "KAN-36 is also working in web", "KAN-36"),
  (shared([claude], others: [turn("claude:z", task: nil)]), "An unassigned Claude session is also working in web", nil),
  (shared([claude], others: [turn("claude:z", task: nil), codex36]), "KAN-36 is also working in web", "KAN-36"),
  (shared([claude, turn("claude:b", task: "KAN-35")]), "Two Claude sessions working in web", nil),
  (
    shared([claude, turn("claude:b", task: "KAN-35"), turn("codex:c", task: "KAN-35")]), "3 sessions working in web",
    nil
  ),
  (branchChanged(), "Codex’s folder is now on main", nil),
  (branchChanged(to: nil), "Codex’s folder is now on a detached HEAD", nil),
  (uncommitted(files: changed(3)), "3 uncommitted files in api", nil),
  (uncommitted(files: nil, recorded: 1), "1 uncommitted file in api", nil),
] as [(TaskWarning, String, String?)])
func eachWarningReadsOnTheCardInTheWordsOfTheMockup(warning: TaskWarning, line: String, opens: String?) {
  let card = TaskCard(task: warned("KAN-35", [warning]))
  #expect(card.warning?.cardText == line)
  #expect(card.warning?.otherTask == opens)
  #expect(card.otherWarnings == 0)
}

@Test func theCardShowsTheNewestWarningAndCountsTheOthers() {
  let card = TaskCard(task: warned("KAN-35", [shared([claude], others: [codex36]), branchChanged(), branchChanged()]))
  #expect(card.warning?.cardText == "KAN-36 is also working in web")
  #expect(card.otherWarnings == 2)
  let label = card.accessibilityLabel(now: 0, speakingIssue: true)
  #expect(label.contains("Working, warning: KAN-36 is also working in web, and 2 more warnings, "))
  #expect(TaskCard(task: warned("KAN-35", [])).warning == nil)
  #expect(!TaskCard(task: warned("KAN-35", [branchChanged()])).accessibilityLabel(now: 0).contains("warning"))
}

@Test func theCardsTooltipSaysWhatItMeansAndWhenItClears() {
  let now = today(14, 45)
  let both = shared([claude, turn("codex:b", task: "KAN-35")], since: today(14, 20))
  #expect(
    both.cardHelp(now: now)
      == "Both turns are open in ~/src/acme/web, so they may change the same files.\n"
      + "Since 14:20 · clears when one finishes its turn")
  let three = shared([claude], others: [codex36, turn("claude:z", task: nil)], since: today(14, 20))
  #expect(three.cardHelp(now: now).hasPrefix("3 turns are open in ~/src/acme/web"))
  #expect(three.cardHelp(now: now).hasSuffix("clears when all but one finish their turns"))
  #expect(
    branchChanged(since: today(14, 40)).cardHelp(now: now)
      == "The branch in ~/src/acme/web-2 changed from fix/AUTH-123-redirect to main during Codex’s turn.\n"
      + "At 14:40 · Kanban can’t tell who switched it")
  #expect(
    uncommitted(files: changed(3), since: today(13, 10)).cardHelp(now: now)
      == "~/src/acme/api still has 3 uncommitted files on feat/audit-paging.\n"
      + "Since 13:10 · clears when the folder is clean")
  #expect(
    uncommitted(files: nil, since: today(13, 10)).cardHelp(now: now).hasPrefix(
      "~/src/acme/api had 3 uncommitted files on feat/audit-paging when the task was marked done. The folder "
        + "didn’t answer, so Kanban couldn’t check them again.\n"))
}

@Test func aCardDrawsAgainWhenTheDayOfItsWarningsTimeChanges() {
  let card = TaskCard(task: warned("KAN-35", [branchChanged(since: today(14, 40))]))
  let day: UInt64 = 86_400_000
  #expect(card.showsSame(as: card, now: today(14, 45), otherNow: today(15, 45), times: SnoozeTimes()))
  #expect(!card.showsSame(as: card, now: today(14, 45), otherNow: today(14, 45) + day, times: SnoozeTimes()))
}

private func sessionView(_ key: String, in name: String, started: UInt64) -> SessionView {
  let parts = key.split(separator: ":").map(String.init)
  var view = session(parts[1], agent: parts[0], state: .working, task: "KAN-35")
  view.worktree = folder(name)
  view.startedMs = started
  return view
}

private func projection(_ warnings: [TaskWarning], sessions: [SessionView], worktree: String? = folder("web"))
  -> DetailProjection
{
  let task = warned("KAN-35", warnings, sessions: sessions)
  return DetailProjection(detail: detail(task, now: today(14, 45), worktree: worktree, sessions: sessions))
}

@Test func theDetailListsEveryWarningWithItsWordsAndTagsTheSessions() {
  let sessions = [sessionView("claude:a", in: "web", started: 1), sessionView("claude:c", in: "web-2", started: 2)]
  let detail = projection(
    [shared([claude], others: [codex36], since: today(14, 20)), branchChanged("claude:c", since: today(14, 40))],
    sessions: sessions)

  #expect(
    detail.warnings.map(\.title.plain) == [
      "Codex on KAN-36 is also working in ~/src/acme/web", "The branch in ~/src/acme/web-2 changed to main",
    ])
  #expect(
    detail.warnings.map(\.body.plain) == [
      "Both turns have been open since 14:20, so they may change the same files. This clears when one of them "
        + "finishes its turn.",
      "It was fix/AUTH-123-redirect until 14:40, during Claude’s second session. Kanban can’t tell who switched "
        + "it.",
    ])
  #expect(detail.warnings[0].title.parts.last == .code("~/src/acme/web"))
  #expect(detail.warnings[1].title.parts.filter { if case .code = $0 { true } else { false } }.count == 2)
  #expect(detail.warnings.map(\.openTask) == ["KAN-36", nil])
  #expect(detail.sessions.map(\.tags) == [["Shares the folder with KAN-36"], ["Folder now on main"]])
  #expect(
    detail.worktrees == [
      .init(path: "~/src/acme/web", notes: ["also KAN-36, Codex working"]),
      .init(path: "~/src/acme/web-2", notes: ["now on main"]),
    ])
}

@Test func onlyASessionOfAnotherTaskGetsAnOpenButton() {
  let sessions = [sessionView("claude:a", in: "web", started: 1)]
  let unassigned = projection([shared([claude], others: [turn("codex:z", task: nil)])], sessions: sessions)
  #expect(unassigned.warnings.map(\.title.plain) == ["An unassigned Codex session is also working in ~/src/acme/web"])
  #expect(unassigned.warnings.map(\.openTask) == [nil])
  #expect(unassigned.sessions.map(\.tags) == [["Shares the folder with an unassigned Codex session"]])
  #expect(unassigned.worktrees.map(\.notes) == [["also an unassigned Codex session"]])

  let own = [sessionView("claude:a", in: "web", started: 1), sessionView("codex:b", in: "web", started: 2)]
  let together = projection([shared([claude, turn("codex:b", task: "KAN-35")], since: today(14, 20))], sessions: own)
  #expect(together.warnings.map(\.title.plain) == ["Claude and Codex are both working in ~/src/acme/web"])
  #expect(together.warnings.map(\.openTask) == [nil])
  #expect(together.sessions.map(\.tags) == [["Shares the folder with Codex"], ["Shares the folder with Claude"]])
  #expect(together.worktrees.map(\.notes) == [["Claude and Codex both working"]])
}

@Test func aSessionNamedInABranchChangeIsTheOnlyOneOfItsAgentOrCountedByStart() {
  let one = [sessionView("codex:b", in: "web-2", started: 5)]
  #expect(DetailProjection.sessionName("codex:b", agent: "codex", among: one) == "Codex’s session")
  let three = [
    sessionView("claude:c", in: "web", started: 9), sessionView("claude:a", in: "web", started: 1),
    sessionView("claude:b", in: "web", started: 4), sessionView("codex:x", in: "web", started: 2),
  ]
  #expect(DetailProjection.sessionName("claude:c", agent: "claude", among: three) == "Claude’s third session")
}

@Test func theAsideSaysTheSameOfAFolderOnce() {
  let lines = DetailProjection.worktreeLines(
    resume: folder("web-2"), warnings: [branchChanged("codex:b"), branchChanged("claude:c")])
  #expect(lines == [.init(path: "~/src/acme/web-2", notes: ["now on main"])])
}

@Test func theUncommittedBoxListsFiveFilesAndSaysWhenTheFolderDidNotAnswer() throws {
  let listed = projection([uncommitted(files: changed(7), since: today(13, 10))], sessions: [], worktree: nil)
  let box = try #require(listed.warnings.first)
  #expect(box.title.plain == "7 uncommitted files in ~/src/acme/api")
  #expect(
    box.body.plain
      == "The task was marked done at 13:10 with changes on feat/audit-paging that are still not committed. This "
      + "clears when the folder is clean, on another branch or gone, after a commit, or once a turn starts there.")
  #expect(box.files?.lines.map(\.marker) == ["M", "M", "?", "D", "M"])
  #expect(box.files?.more == "and 2 more")
  #expect(listed.worktrees == [.init(path: "~/src/acme/api", notes: ["7 uncommitted files"])])

  let silent = projection([uncommitted(files: nil, since: today(13, 10))], sessions: [], worktree: nil)
  #expect(silent.warnings.first?.title.plain == "3 uncommitted files in ~/src/acme/api")
  #expect(
    silent.warnings.first?.body.plain
      == "That many were there when the task was marked done at 13:10, on feat/audit-paging. The folder didn’t "
      + "answer, so Kanban couldn’t check them again.")
  #expect(silent.warnings.first?.files == nil)
  #expect(silent.worktrees.map(\.notes) == [["3 uncommitted files, not checked again"]])
}

@Test func theDoneSheetListsFiveFilesOfEachFolderThenHowManyMore() throws {
  let api = UncommittedWorktree(worktree: folder("api"), branch: "feat/audit-paging", files: changed(17))
  let web = UncommittedWorktree(worktree: folder("web"), branch: "fix/webhook-retry", files: changed(2))
  let question = DoneQuestion(taskID: "KAN-31", found: [api, web])

  #expect(question.title == "Mark KAN-31 as done?")
  #expect(
    question.folders.map(\.lead.plain) == [
      "~/src/acme/api has changes that are not committed, on feat/audit-paging:",
      "~/src/acme/web has changes that are not committed, on fix/webhook-retry:",
    ])
  let first = try #require(question.folders.first?.files)
  #expect(first.lines.map { "\($0.marker) \($0.path)" } == [
    "M src/audit/file0.rs", "M src/audit/file1.rs", "? src/audit/file2.rs", "D src/audit/file3.rs",
    "M src/audit/file4.rs",
  ])
  #expect(first.more == "and 12 more")
  #expect(question.folders.last?.files?.lines.count == 2)
  #expect(question.folders.last?.files?.more == nil)
  #expect(question.footnote == "The task’s card will say so until those folders are clean.")
  let one = DoneQuestion(taskID: "KAN-31", found: [web])
  #expect(one.footnote == "The task’s card will say so until that folder is clean.")
  let main = UncommittedWorktree(worktree: folder("web"), branch: "main", files: changed(2))
  #expect(DoneQuestion(taskID: "KAN-31", found: [api, main]).footnote == "The task’s card will say so until that folder is clean.")
  #expect(DoneQuestion(taskID: "KAN-31", found: [main]).footnote == nil, "the card doesn't watch the default branch")
  #expect(ChangedFileList(changed(5)).more == nil)
}

@Test func aFolderThatDidNotAnswerIsNamedAsNotCheckedNeverAsClean() {
  let silent = UncommittedWorktree(worktree: folder("api"), branch: "feat/audit-paging", files: nil)
  let question = DoneQuestion(taskID: "KAN-31", found: [silent])
  #expect(
    question.folders.map(\.lead.plain) == [
      "~/src/acme/api on feat/audit-paging wasn’t checked, because it didn’t answer in time."
    ])
  #expect(question.folders.first?.files == nil)
  #expect(question.footnote == nil, "a folder that wasn't checked is not recorded, so the card won't say so")
}

private func news(_ news: WarningNews, agent: String? = nil) -> CatchUpChange {
  CatchUpChange(kind: .warning, text: nil, agent: agent, pull: nil, warning: news)
}

@Test func aSharedWorktreeReadsFromTheRowsTask() {
  let started = turn("codex:x", task: "KAN-36")
  let working = turn("claude:a", task: "KAN-35")
  let change = news(.sharedWorktree(worktree: folder("web"), started: started, working: working))
  #expect(
    CatchUpRow.line(change, task: "KAN-35", now: today(14, 45)) == "Codex on KAN-36 started working in the same worktree, ~/src/acme/web")
  #expect(
    CatchUpRow.line(change, task: "KAN-36", now: today(14, 45))
      == "Codex started working where KAN-35’s Claude is working, ~/src/acme/web")

  let loose = news(.sharedWorktree(worktree: folder("web"), started: turn("codex:z", task: nil), working: working))
  #expect(
    CatchUpRow.line(loose, task: "KAN-35", now: today(14, 45))
      == "An unassigned Codex session started working in the same worktree, ~/src/acme/web")
  let own = news(.sharedWorktree(worktree: folder("web"), started: turn("codex:b", task: "KAN-35"), working: working))
  #expect(CatchUpRow.line(own, task: "KAN-35", now: today(14, 45)) == "Codex started working where Claude is working, ~/src/acme/web")
  let beside = news(
    .sharedWorktree(
      worktree: folder("web"), started: turn("codex:b", task: "KAN-35"), working: turn("claude:z", task: nil)))
  #expect(
    CatchUpRow.line(beside, task: "KAN-35", now: today(14, 45))
      == "Codex started working where an unassigned Claude session is working, ~/src/acme/web")

  let entry = catchUpEntry(.task(id: "KAN-36"), .needsYou, [change])
  #expect(CatchUpRow(entry, task: warned("KAN-36", []), now: today(14, 45)).lines == [
    "Codex started working where KAN-35’s Claude is working, ~/src/acme/web"
  ])
}

@Test func theOtherWarningsReadInTheWordsOfTheMockup() {
  func overlap(_ agent: String, _ otherAgent: String, from start: UInt64 = today(13, 5)) -> CatchUpChange {
    news(
      .sharedWorktreeEnded(
        worktree: folder("ui"), agent: agent, otherAgent: otherAgent, startMs: start, endMs: start + 7 * 60_000))
  }
  let ended = overlap("claude", "codex")
  #expect(CatchUpRow.line(ended, now: today(14, 45)) == "Claude and Codex worked in ~/src/acme/ui at the same time, 13:05–13:12")
  let earlier = Calendar.current.date(byAdding: .day, value: -10, to: Date(timeIntervalSince1970: Double(today(13, 5)) / 1000))!
  let day = earlier.formatted(Date.FormatStyle().month(.abbreviated).day().locale(Locale(identifier: "en_US_POSIX")))
  #expect(
    CatchUpRow.line(overlap("claude", "codex", from: earlier.ms), now: today(14, 45))
      == "Claude and Codex worked in ~/src/acme/ui at the same time, \(day) 13:05–13:12")
  let twins = overlap("claude", "claude")
  #expect(CatchUpRow.line(twins, now: today(14, 45)) == "Two Claude sessions worked in ~/src/acme/ui at the same time, 13:05–13:12")

  let branch = news(
    .branchChanged(worktree: folder("web-2"), agent: "claude", from: "fix/AUTH-123-redirect", to: "main"))
  #expect(
    CatchUpRow.line(branch, now: today(14, 45))
      == "The branch in ~/src/acme/web-2 changed from fix/AUTH-123-redirect to main during Claude’s turn")
  let detached = news(.branchChanged(worktree: folder("web-2"), agent: "codex", from: "52-new-tokens", to: nil))
  #expect(
    CatchUpRow.line(detached, now: today(14, 45))
      == "The branch in ~/src/acme/web-2 changed from 52-new-tokens to a detached HEAD during Codex’s turn")

  let done = news(.doneUncommitted(worktree: folder("api"), files: 3, moreWorktrees: 0), agent: "claude")
  #expect(CatchUpRow.line(done, now: today(14, 45)) == "Claude marked it done with 3 uncommitted files in ~/src/acme/api")
  let byNoAgent = news(.doneUncommitted(worktree: folder("api"), files: 1, moreWorktrees: 2))
  #expect(
    CatchUpRow.line(byNoAgent, now: today(14, 45))
      == "Marked done with 1 uncommitted file in ~/src/acme/api, and more in 2 other worktrees")
}

/// A data folder with KAN-35 and KAN-36, each with one session in the same Git repository
private struct GitFixture {
  let root: URL
  var data: URL { root.appendingPathComponent("data") }
  var repo: URL { root.appendingPathComponent("api") }

  /// `open` leaves both turns open. Otherwise only KAN-35's session has run, and its turn ended.
  init(files: [String], open: Bool = false) throws {
    root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: repo, withIntermediateDirectories: true)
    try git("init", "-q", "-b", "feat/audit-paging")
    for file in files {
      try "fn list() {}\n".write(to: repo.appendingPathComponent(file), atomically: true, encoding: .utf8)
    }
    let now = wallMs()
    let worktree = repo.path
    func lines(_ agent: String, _ id: String, _ event: String, _ ms: UInt64) -> [String] {
      let session = #""ts_ms":\#(ms),"agent":"\#(agent)","session_id":"\#(id)","cwd":"\#(worktree)""#
      let git = #""repo_id":"\#(worktree)/.git","worktree":"\#(worktree)","branch":"feat/audit-paging""#
      return [
        #"{\#(session),"event":"\#(event)"}"#,
        #"{\#(session),"event":"KanbanGitInfo","for_event":"\#(event)",\#(git)}"#,
      ]
    }
    let events =
      open
      ? lines("claude", "a", "UserPromptSubmit", now - 60_000) + lines("codex", "x", "UserPromptSubmit", now - 30_000)
      : lines("claude", "a", "UserPromptSubmit", now - 2_000) + lines("claude", "a", "Stop", now - 1_000)
    try (events.joined(separator: "\n") + "\n").write(
      to: data.appendingPathComponent("events.jsonl"), atomically: true, encoding: .utf8)
    try """
      {"ts_ms":1,"op":"create","task":"KAN-35","text":"Fix the login redirect","by":"user"}
      {"ts_ms":2,"op":"claim","task":"KAN-35","session":"claude:a"}
      {"ts_ms":3,"op":"create","task":"KAN-36","text":"Retry the webhook client","by":"user"}
      {"ts_ms":4,"op":"claim","task":"KAN-36","session":"codex:x"}

      """.write(to: data.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
    try #"{"version":1,"baseline_ms":0,"tasks":{},"sessions":{},"warnings_since_ms":0}"#
      .write(to: data.appendingPathComponent("seen.json"), atomically: true, encoding: .utf8)
  }

  /// `git status` asks this hook first, and it answers later than Kanban waits.
  func slowDownStatus() throws {
    let hook = root.appendingPathComponent("slow-fsmonitor")
    try "#!/bin/sh\nsleep 5\nexit 1\n".write(to: hook, atomically: true, encoding: .utf8)
    try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: hook.path)
    try git("add", ".")
    try git("config", "core.fsmonitor", hook.path)
  }

  /// Without the user's Git settings, so a template or hook of theirs changes nothing here
  private func git(_ arguments: String...) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    process.arguments = ["git", "-C", repo.path] + arguments
    process.environment = ProcessInfo.processInfo.environment.merging(
      ["GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1"], uniquingKeysWith: { $1 })
    try process.run()
    process.waitUntilExit()
    try #require(process.terminationStatus == 0, "git \(arguments)")
  }

  func doneOps() throws -> [String] {
    try String(contentsOf: data.appendingPathComponent("tasks.jsonl"), encoding: .utf8)
      .split(separator: "\n").map(String.init).filter { $0.contains(#""op":"done""#) }
  }

  func remove() { try? FileManager.default.removeItem(at: root) }
}

@MainActor
@Suite(.endsHangs)
struct WarningModelTests {
  @Test func aTaskWithNothingUncommittedIsDoneAtOnce() async throws {
    let fixture = try GitFixture(files: [])
    defer { fixture.remove() }
    let (model, _) = try await makeModel(in: fixture.data)
    await model.open("KAN-35")

    await model.markDone()
    #expect(model.doneQuestion == nil)
    #expect(model.detail?.task.status == .done)
    let ops = try fixture.doneOps()
    #expect(ops.count == 1 && !ops[0].contains("uncommitted"))
  }

  @Test func anotherTaskOpenedDuringTheDoneCheckDoesNotWaitForIt() async throws {
    let fixture = try GitFixture(files: ["list.rs"])
    defer { fixture.remove() }
    try fixture.slowDownStatus()
    let (model, _) = try await makeModel(in: fixture.data)
    await model.open("KAN-35")

    let check = Task { await model.markDone() }
    #expect(await eventually { model.checkingDone == "KAN-35" })
    #expect(!model.canActOnDetail)
    await model.open("KAN-36")
    #expect(model.canActOnDetail, "only KAN-35's detail waits for its check")
    await check.value
    #expect(model.checkingDone == nil)
    let question = try #require(model.doneQuestion)
    #expect(question.taskID == "KAN-35" && question.found.map(\.files) == [nil], "the folder didn't answer in time")
  }

  @Test func uncommittedChangesAskFirstAndMarkDoneAnywayRecordsThem() async throws {
    let fixture = try GitFixture(files: ["list.rs"])
    defer { fixture.remove() }
    let (model, _) = try await makeModel(in: fixture.data)
    await model.open("KAN-35")

    await model.markDone()
    let question = try #require(model.doneQuestion)
    #expect(question.taskID == "KAN-35")
    #expect(
      question.found == [
        UncommittedWorktree(
          worktree: fixture.repo.path, branch: "feat/audit-paging", files: [ChangedFile(change: .new, path: "list.rs")])
      ])
    #expect(model.sheetOpen && model.pagesCovered)
    #expect(model.detail?.task.status != .done)
    #expect(try fixture.doneOps().isEmpty, "nothing is written before the answer")

    model.doneQuestion = nil
    #expect(try fixture.doneOps().isEmpty, "Cancel keeps the task open")

    await model.markDone(on: "KAN-35")
    await model.markDone(try #require(model.doneQuestion))
    #expect(model.doneQuestion == nil)
    #expect(model.detail?.task.status == .done)
    let ops = try fixture.doneOps()
    #expect(ops.count == 1)
    #expect(
      ops.first?.contains(
        #""uncommitted":[{"worktree":"\#(fixture.repo.path)","branch":"feat/audit-paging","files":1}]"#) == true)
    let card = model.projection?.cards(in: .done).first { $0.id == "KAN-35" }
    #expect(card?.warning?.cardText == "1 uncommitted file in api")
  }

  @Test func twoOpenTurnsInOneWorktreeWarnBothTasksAndOpeningOneMarksItsLinesSeen() async throws {
    let fixture = try GitFixture(files: [], open: true)
    defer { fixture.remove() }
    let model = BoardModel(dataDirectory: fixture.data.path, loadNow: false)
    await model.refresh()
    model.setPagePresentationActive(true)

    let projection = try #require(model.projection)
    let worktree = try #require(projection.task("KAN-35")?.warnings.first?.worktree)
    let path = DetailProjection.abbreviatingHome(worktree)
    let cards = Dictionary(uniqueKeysWithValues: projection.cards(in: .working).map { ($0.id, $0.warning?.cardText) })
    #expect(cards == ["KAN-35": "KAN-36 is also working in api", "KAN-36": "KAN-35 is also working in api"])
    let rows = Dictionary(uniqueKeysWithValues: projection.catchUpRows.map { ($0.id, $0) })
    let mine = try #require(rows[.task("KAN-35")])
    let theirs = try #require(rows[.task("KAN-36")])
    #expect(mine.lines.contains("Codex on KAN-36 started working in the same worktree, \(path)"))
    #expect(theirs.lines.contains("Codex started working where KAN-35’s Claude is working, \(path)"))
    #expect(projection.catchUp.first?.id == .needsYou)
    #expect(projection.attention.isEmpty, "the sidebar's Needs you stays about agents")
    #expect(mine.marks.contains { $0.source == .warnings(taskId: "KAN-35") })

    await model.open("KAN-35")
    #expect(await eventually { model.projection?.catchUpRows.map(\.id).contains(.task("KAN-35")) == false })
    #expect(model.projection?.catchUpRows.map(\.id).contains(.task("KAN-36")) == true)
    await model.shutdown()
  }
}

extension PaletteWindowTests {
  @Test func theDoneSheetKeepsTheTaskOpenOnReturnOrEscAndMarksItDoneOnlyWhenAsked() async throws {
    let fixture = try GitFixture(files: ["list.rs"])
    defer { fixture.remove() }
    _ = NSApplication.shared
    let model = BoardModel(dataDirectory: fixture.data.path, loadNow: false)
    await model.refresh()
    await model.open("KAN-35")
    let window = SwitchingWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.windowMinimum), styleMask: [.titled, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let host = NSHostingView(rootView: BoardWindowView(model: model).environment(TemporaryKeymap().keymap))
    host.sizingOptions = []
    window.contentView = host

    func showTheSheet() async throws -> NSWindow {
      await model.markDone()
      #expect(await eventually(in: window) { window.attachedSheet != nil })
      return try #require(window.attachedSheet)
    }
    func press(_ keyCode: Int, _ characters: String, in sheet: NSWindow) async throws {
      try #require(sheet.performKeyEquivalent(with: try keyEvent(keyCode, characters, [])), "nothing took \(keyCode)")
      await window.update()
    }

    var sheet = try await showTheSheet()
    try await withVoiceOver {
      #expect(await eventually(in: sheet) { sheet.speaks("Mark KAN-35 as done?") })
      #expect(sheet.spoken.contains { $0.text.hasSuffix("has changes that are not committed, on feat/audit-paging:") })
      #expect(sheet.speaks("The task’s card will say so until that folder is clean."))
    }
    try await press(36, "\r", in: sheet)
    #expect(await eventually(in: window) { window.attachedSheet == nil && model.doneQuestion == nil })

    sheet = try await showTheSheet()
    try await press(53, "\u{1b}", in: sheet)
    #expect(await eventually(in: window) { window.attachedSheet == nil && model.doneQuestion == nil })
    #expect(try fixture.doneOps().isEmpty)

    sheet = try await showTheSheet()
    try await withVoiceOver {
      #expect(await eventually(in: sheet) { sheet.speaks("Mark Done Anyway") })
      try sheet.press("Mark Done Anyway")
    }
    #expect(await eventually(in: window) { window.attachedSheet == nil && model.detail?.task.status == .done })
    #expect(try fixture.doneOps().count == 1)
  }
}
