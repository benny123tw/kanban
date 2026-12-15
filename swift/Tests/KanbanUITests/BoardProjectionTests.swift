import Foundation
import KanbanBindings
import Testing

@testable import KanbanUI

@Test func everyRollupMapsToOneColumnAndWaitingCardsKeepTheirLabel() {
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task("KAN-1", .needsYou), task("KAN-2", .blocked, blocked: "Need a label"),
      task("KAN-3", .working), task("KAN-4", .stale), task("KAN-5", .idle), task("KAN-6", .open),
      task("KAN-7", .done),
    ]))

  #expect(projection.cards(in: .needsYou).map(\.id) == ["KAN-1"])
  #expect(projection.cards(in: .blocked).map(\.id) == ["KAN-2"])
  #expect(projection.cards(in: .blocked).first?.blockedReason == "Need a label")
  #expect(projection.cards(in: .working).map(\.id) == ["KAN-3"])
  #expect(Set(projection.cards(in: .waiting).map(\.id)) == ["KAN-4", "KAN-5", "KAN-6"])
  #expect(Set(projection.cards(in: .waiting).compactMap(\.label)) == ["Stale", "Idle", "Open"])
  #expect(projection.cards(in: .done).map(\.id) == ["KAN-7"])
  #expect(projection.cards(in: .needsYou).first?.label == nil)
  #expect(projection.openTaskCount == 6)
}

@Test func columnsSortNewestFirstAndDoneIsCappedWithAnOverflowCount() {
  let done = (1...12).map { task("D-\($0)", .done, updated: 0, done: UInt64($0)) }
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [task("A", .working, updated: 1), task("B", .working, updated: 9)] + done))

  #expect(projection.cards(in: .working).map(\.id) == ["B", "A"])
  #expect(projection.cards(in: .done).count == BoardProjection.doneLimit)
  #expect(projection.cards(in: .done).first?.id == "D-12")
  #expect(projection.doneOverflow == 2)
}

@Test func cardTakesAgentsInSessionOrderAndTheNewestKnownBranch() {
  let card = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-1", .working,
        sessions: [
          session("a", agent: "claude", last: 5, branch: "old"),
          session("b", agent: "codex", last: 9, branch: nil),
          session("c", agent: "claude", last: 7, branch: "feat/new"),
        ])
    ])
  ).cards(in: .working)[0]

  #expect(card.agents.map(\.initial) == ["C", "X"])
  #expect(card.agents.map(\.name) == ["Claude", "Codex"])
  #expect(card.branch == "feat/new")
  #expect(card.sessionsText == "3 sessions")
}

@Test func cardFallsBackToTheLatestBindingBranch() {
  let card = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-1", .open,
        bindings: [
          TaskBinding(repoId: "r", branch: "first", boundMs: 1),
          TaskBinding(repoId: "r", branch: "second", boundMs: 2),
        ])
    ])
  ).cards(in: .waiting)[0]

  #expect(card.branch == "second")
  #expect(card.sessionsText == "No sessions")
}

@Test func unknownAgentsUseTheirFirstLetter() {
  #expect(AgentBadge(agent: "gemini") == AgentBadge(agent: "gemini"))
  #expect(AgentBadge(agent: "gemini").initial == "G")
  #expect(AgentBadge(agent: "gemini").name == "Gemini")
  #expect(AgentBadge(agent: "gemini").mark == nil)
}

@Test func knownAgentsDrawTheirMarks() {
  #expect(AgentBadge(agent: "claude").mark == .claude)
  #expect(AgentBadge(agent: "Codex").mark == .codex)
}

@Test func attentionListsNeedsYouBeforeBlockedWithTheirTextAndResumeCommand() {
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-2", .blocked, updated: 99, sessions: [session("b", agent: "claude", last: 3, resume: "claude --resume b")],
        blocked: "Need a label"),
      task(
        "KAN-1", .needsYou, updated: 1,
        sessions: [
          session("old", state: .needsInput, last: 1, blocked: "PermissionRequest: old", resume: "codex resume old"),
          session("new", state: .needsInput, last: 2, blocked: "PermissionRequest: Bash", resume: "codex resume new"),
        ]),
      task("KAN-3", .needsYou, updated: 0, sessions: [session("x", state: .needsInput)]),
      task("KAN-4", .working),
    ]))

  #expect(projection.attention.map(\.id) == ["KAN-1", "KAN-3", "KAN-2"])
  let needs = projection.attention[0]
  #expect(needs.status == .needsYou)
  #expect(needs.text == "PermissionRequest: Bash")
  #expect(needs.resumeCommand == "codex resume new")
  #expect(needs.agent?.name == "Codex")
  #expect(projection.attention[1].text == "Waiting for your input")
  #expect(projection.attention[1].resumeCommand == nil)
  let blocked = projection.attention[2]
  #expect(blocked.text == "Need a label")
  #expect(blocked.agent?.name == "Claude")
  #expect(blocked.resumeCommand == "claude --resume b")
  #expect(projection.counts == BoardCounts(needsYou: 2, blocked: 1, working: 1))
  #expect(projection.counts.attention == 3)
}

@Test func halfDoneShowsTheTasksResolvedNextStep() {
  let next = { (text: String, source: NextStepSource) in
    NextStep(text: text, source: source, sessionKey: nil, agent: nil, tsMs: 1)
  }
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-1", .idle, updated: 4, sessions: [session("a", halfDone: true, next: "write docs")],
        next: next("write docs", .sessionTurn)),
      task("KAN-2", .stale, updated: 3, sessions: [session("b", next: "done")], next: next("check CI", .latestNote)),
      task("KAN-3", .open, updated: 2, sessions: [session("c", next: "agent step")], next: next("my step", .edited)),
      task("KAN-4", .idle, updated: 1, sessions: [session("d")]),
      task("KAN-5", .working, sessions: [session("e", halfDone: true, next: "busy")], next: next("busy", .sessionTurn)),
    ]))

  #expect(projection.halfDone.map(\.id) == ["KAN-1", "KAN-2", "KAN-3"])
  #expect(projection.halfDone.map(\.next) == ["write docs", "check CI", "my step"])
  #expect(projection.halfDone.map(\.label) == ["idle", "stale", "open"])
}

@Test func unassignedRowsShowFolderAndStateNewestFirst() {
  let projection = BoardProjection(
    snapshot: snapshot(
      tasks: [],
      unassigned: [
        session("a", agent: "claude", state: .working, last: 1, cwd: "/Users/me/src/kanban"),
        session("b", state: .needsInput, last: 2, cwd: "/tmp/scratch"),
      ], bad: 2))

  #expect(projection.unassigned.map(\.id) == ["codex:b", "claude:a"])
  #expect(projection.unassigned.map(\.folder) == ["scratch", "kanban"])
  #expect(projection.unassigned.map(\.state) == ["needs input", "working"])
  #expect(projection.skippedLines == 2)
  #expect(projection.counts.attention == 0)
}

@Test func dismissedSessionsStayOutOfTheUnassignedListAndItsEndedOnes() {
  let projection = BoardProjection(
    snapshot: snapshot(
      tasks: [],
      unassigned: [
        session("open", last: 5), session("ended", state: .completed, last: 4, ended: true),
        session("newest", state: .completed, last: 6, ended: true),
      ],
      dismissed: [
        session("old", state: .completed, last: 1, ended: true), session("revived", state: .working, last: 2),
      ]))

  #expect(projection.unassigned.map(\.id) == ["codex:newest", "codex:open", "codex:ended"])
  #expect(projection.endedUnassigned == ["codex:newest", "codex:ended"])
  #expect(projection.dismissed.map(\.id) == ["codex:revived", "codex:old"])
}

@Test func relativeTimeFollowsTheSpecBuckets() {
  let now: UInt64 = 10_000_000_000
  let ago = { (seconds: UInt64) in now - seconds * 1_000 }
  #expect(RelativeTime.short(ago(3), now: now) == "now")
  #expect(RelativeTime.short(ago(12), now: now) == "12s")
  #expect(RelativeTime.short(ago(180), now: now) == "3m")
  #expect(RelativeTime.short(ago(7_200), now: now) == "2h")
  #expect(RelativeTime.short(ago(3 * 86_400), now: now) == "3d")
  #expect(RelativeTime.short(now + 5_000, now: now) == "now")
  #expect(RelativeTime.spoken(ago(12), now: now) == "12 seconds ago")
  #expect(RelativeTime.spoken(ago(60), now: now) == "1 minute ago")
  #expect(RelativeTime.ago(ago(3), now: now) == "just now")
  #expect(RelativeTime.ago(ago(180), now: now) == "3m ago")
  #expect(RelativeTime.ago(ago(8 * 86_400), now: now) == RelativeTime.short(ago(8 * 86_400), now: now))
  #expect(!RelativeTime.ago(ago(8 * 86_400), now: now).hasSuffix("ago"))
}

@Test func cardAccessibilityLabelReadsLikeTheSpec() {
  let card = BoardProjection(
    snapshot: snapshot(
      now: 20_000,
      tasks: [
        task(
          "KAN-19", .working, updated: 8_000,
          sessions: [session("a", agent: "claude"), session("b"), session("c", agent: "claude")])
      ])
  ).cards(in: .working)[0]

  #expect(
    card.accessibilityLabel(now: 20_000)
      == "KAN-19, Task KAN-19, Working, Claude and Codex, 3 sessions, updated 12 seconds ago")
}

@Test func needsYouRowNeverBorrowsAnotherSessionsResumeCommand() {
  let item = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-1", .needsYou,
        sessions: [
          session("waiting", state: .needsInput, last: 1, blocked: "PermissionRequest: Bash"),
          session("other", state: .idle, last: 9, resume: "codex resume other"),
        ])
    ])
  ).attention[0]

  #expect(item.text == "PermissionRequest: Bash")
  #expect(item.resumeCommand == nil)
}

@Test func statusListsGroupWaitingByLabelAndKeepEveryDoneTask() {
  let done = (1...12).map { task("D-\($0)", .done, done: UInt64($0)) }
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task("O", .open, updated: 9), task("I-1", .idle, updated: 2), task("I-2", .idle, updated: 5),
    ] + done))

  #expect(projection.waitingGroups.map(\.title) == ["Idle", "Open"])
  #expect(projection.waitingGroups[0].cards.map(\.id) == ["I-2", "I-1"])
  #expect(projection.doneCards.count == 12)
  #expect(projection.doneCards.first?.id == "D-12")
  #expect(projection.cards(in: .done).count == BoardProjection.doneLimit)
}

@Test func doneGroupsFollowTheCalendarDayEachTaskFinished() throws {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
  let day: UInt64 = 86_400_000
  let now = 20 * day + 9 * 3_600_000
  let projection = BoardProjection(
    snapshot: snapshot(
      now: now,
      tasks: [
        task("today", .done, done: 20 * day + 1), task("yesterday", .done, done: 20 * day - 1),
        task("week", .done, done: 14 * day), task("older", .done, done: 14 * day - 1),
        task("no-done-time", .done, updated: 20 * day + 2),
      ]))

  let groups = projection.doneGroups(now: now, calendar: calendar)
  #expect(groups.map(\.title) == ["Today", "Yesterday", "Last 7 days", "Older"])
  #expect(groups.map { $0.cards.map(\.id) } == [["no-done-time", "today"], ["yesterday"], ["week"], ["older"]])
}

@Test func listNoteShowsTheNextStepOrNoteThenAnIntentThatAddsToTheTitle() {
  let next = NextStep(text: "Run the suite", source: .sessionTurn, sessionKey: nil, agent: nil, tsMs: 3)
  let note = NextStep(text: "Mirrors the core record", source: .latestNote, sessionKey: nil, agent: nil, tsMs: 3)
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task("A", .idle, next: next, intent: "Fix login"),
      task("B", .idle, next: note, intent: "Fix login"),
      task("C", .idle, intent: "Fix login"),
      task("D", .open, intent: "  "),
      task("Same", .open, intent: "Task Same"),
      task("E", .done, sessions: [session("s", resume: "codex resume s")], next: next, intent: "Ship it"),
      task("F", .working, sessions: [session("old", last: 1, resume: "old"), session("new", last: 9, resume: "new")]),
    ]))
  let card = { (id: String) in projection.waitingGroups.flatMap(\.cards).first { $0.id == id } }

  #expect(card("A")?.note == "Next: Run the suite")
  #expect(card("B")?.note == "Note: Mirrors the core record")
  #expect(card("C")?.note == "Fix login")
  #expect(card("D")?.note == nil)
  #expect(card("Same")?.note == nil, "an intent that repeats the title adds nothing")
  #expect(projection.doneCards.first?.note == "Ship it", "a done task has no next step")
  #expect(projection.doneCards.first?.resumeCommand == nil)
  #expect(projection.cards(in: .working).first?.resumeCommand == "new")
}

@Test func doneGroupsUseTheLiveClockAndEachDaysOwnStartAcrossDST() throws {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = try #require(TimeZone(identifier: "America/Santiago"))
  func ms(_ text: String) throws -> UInt64 {
    let formatter = ISO8601DateFormatter()
    formatter.timeZone = calendar.timeZone
    formatter.formatOptions = [.withFullDate, .withTime, .withColonSeparatorInTime, .withTimeZone]
    return UInt64(try #require(formatter.date(from: text)).timeIntervalSince1970 * 1000)
  }
  // Clocks went from 00:00 to 01:00 on 2024-09-08 in Santiago, so that day starts at 01:00.
  let projection = BoardProjection(
    snapshot: snapshot(
      now: try ms("2024-09-08T10:00:00-03:00"),
      tasks: [task("sat", .done, done: try ms("2024-09-07T00:30:00-04:00"))]))

  #expect(projection.doneGroups(now: try ms("2024-09-08T10:00:00-03:00"), calendar: calendar).map(\.title) == ["Yesterday"])
  #expect(
    projection.doneGroups(now: try ms("2024-09-09T08:00:00-03:00"), calendar: calendar).map(\.title)
      == ["Last 7 days"], "a later live clock moves the task even though the snapshot did not change")
}

@Test func jAndKWalkTheWholeDoneListAndDoneRowsSpeakTheirFinishTime() {
  let done = (1...12).map { task("D-\($0)", .done, updated: 500_000_000, done: UInt64($0)) }
  let projection = BoardProjection(snapshot: snapshot(tasks: done))

  #expect(projection.column(of: "D-1") == .done, "found past the column's ten")
  #expect(projection.navigableCards(in: .done).map(\.id).suffix(2) == ["D-2", "D-1"])
  let card = projection.doneCards[0]
  #expect(card.accessibilityLabel(now: 1_000_000_000, speakingFinish: true).contains("finished"))
  #expect(card.accessibilityLabel(now: 1_000_000_000).contains("updated"))
}

@Test func anIntentEqualToTheTitleIsHiddenAfterTheSameTrimming() {
  let titled = TaskView(
    id: "Z", title: "Fix login\u{200B}", status: .open, rollup: .open, blockedReason: nil, createdMs: 0, updatedMs: 0,
    doneMs: nil, bindings: [], activity: [], sessions: [],
    intent: Intent(text: "Fix login\u{200B}", source: .firstPrompt, sessionKey: nil, tsMs: 0))
  #expect(BoardProjection(snapshot: snapshot(tasks: [titled])).cards(in: .waiting).first?.note == nil)
}

@Test func aTaskThatNeedsYouResumesOnlyItsWaitingSession() {
  let projection = BoardProjection(
    snapshot: snapshot(tasks: [
      task(
        "KAN-1", .needsYou, updated: 2,
        sessions: [
          session("wait", state: .needsInput, last: 1, resume: "claude --resume wait"),
          session("busy", state: .working, last: 2, resume: "codex resume busy"),
        ]),
      task(
        "KAN-2", .needsYou, updated: 1,
        sessions: [
          session("wait", state: .needsInput, last: 1),
          session("busy", state: .working, last: 2, resume: "codex resume busy"),
        ]),
    ]))

  #expect(projection.cards(in: .needsYou).map(\.resumeCommand) == ["claude --resume wait", nil])
  #expect(projection.attention.map(\.resumeCommand) == ["claude --resume wait", nil])
}
