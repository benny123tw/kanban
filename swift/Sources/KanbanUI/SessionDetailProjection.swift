import Foundation
import KanbanBindings

/// What a session's page shows, whether or not a task has the session.
struct SessionDetailProjection: Sendable {
  let id: String
  let title: String
  let nextStep: DetailProjection.NextStepLine?
  let firstPrompt: String?
  /// Nil in a snapshot preview: only the detail read opens the agents' files.
  let recap: DetailProjection.RecapLine?
  let resumeCommand: String?
  /// Newest first.
  let activity: [DetailProjection.ActivityRow]
  let isLoadingActivity: Bool
  let status: StatusKind
  let statusLabel: String
  let agent: String
  let folder: String?
  let repo: String?
  let branch: String?
  /// Nil when it is the folder.
  let worktree: String?
  let started: String
  let lastActive: String

  var name: String { DetailProjection.sessionName(id) }

  /// `now` advances relative times past the detail's own read time.
  init(detail: SessionDetail, now: UInt64? = nil, timeZone: TimeZone = .current) {
    let now = max(now ?? 0, detail.nowMs)
    self.init(
      session: detail.session, nextStep: detail.nextStep.map { .init($0, now: now) },
      recap: detail.recap.map { .init($0, now: now) }, timeline: detail.timeline, now: now, timeZone: timeZone)
  }

  init(session: SessionView, now: UInt64, timeZone: TimeZone = .current) {
    // Core sets `halfDone` for every next step apart from `NEXT: done`, which is none.
    let next = session.halfDone ? session.nextStep : nil
    self.init(
      session: session,
      nextStep: next.map { .init(text: $0, source: "from \(AgentBadge(agent: session.agent).name)’s last turn") },
      recap: nil, timeline: nil, now: now, timeZone: timeZone)
  }

  private init(
    session: SessionView, nextStep: DetailProjection.NextStepLine?, recap: DetailProjection.RecapLine?,
    timeline: [TimelineEntry]?, now: UInt64, timeZone: TimeZone
  ) {
    let dates = AbsoluteTime.Formatter(now: now, timeZone: timeZone)
    id = session.key
    title = session.title
    self.nextStep = nextStep
    firstPrompt = session.intent.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty }
    self.recap = recap
    resumeCommand = session.resumeCommand
    agent = AgentBadge(agent: session.agent).name
    activity = DetailProjection.activity(timeline ?? [], agentNames: [session.key: agent], dates: dates)
    isLoadingActivity = timeline == nil
    status = DetailProjection.status(session.state)
    statusLabel = session.state.word.prefix(1).uppercased() + session.state.word.dropFirst()
    folder = session.cwd.nilIfEmpty.map(DetailProjection.abbreviatingHome)
    repo = session.repo?.nilIfEmpty
    branch = session.branch?.nilIfEmpty
    worktree = session.worktree?.nilIfEmpty.flatMap {
      $0 == session.cwd ? nil : DetailProjection.abbreviatingHome($0)
    }
    started = dates.withTime(session.startedMs)
    lastActive = RelativeTime.spoken(session.lastEventMs, now: now)
  }
}
