import AppKit
import Darwin
import KanbanBindings
import Observation

public enum BoardSection: CaseIterable, Hashable, Sendable {
  case board, needsYou, working, waiting, done, catchUp
}

public enum DetailField: Hashable, Sendable {
  case intent, nextStep
}

/// Typing changes only `text`, so views that read `BoardModel.draft` to see whether an edit is open do not run again on
/// each keystroke.
@MainActor
@Observable
public final class DetailDraft {
  public let taskID: String
  public let field: DetailField
  public var text: String
  /// A refresh can change the shown value, and saving the opening text must still write nothing.
  public let original: String

  public init(taskID: String, field: DetailField, text: String, original: String? = nil) {
    self.taskID = taskID
    self.field = field
    self.text = text
    self.original = original ?? text
  }
}

public enum ActionOutcome: Equatable, Sendable {
  case created(taskID: String)
  case assigned(taskID: String)
  case failed(String)
  case cancelled
  case quitting
}

public enum UnassignedNotice: Equatable, Sendable {
  case failed(String)
  case dismissed([String])
  case restored([String])
}

struct ArchiveDoneConfirmation {
  let count: Int
  /// Nil archives every done task.
  var taskIDs: [String]?

  var title: String { "Archive \(count) done \(count == 1 ? "task" : "tasks")?" }
}

/// In pull mode every refresh reads the logs. In live mode the Rust worker publishes revisioned snapshots through one
/// ordered stream, and a refresh waits until the revision it forced is shown. Every switch between the modes bumps
/// `epoch` and `detailGeneration`, so reads started under the previous mode or session are discarded when they finish.
@MainActor
@Observable
public final class BoardModel {
  public enum Phase: Equatable, Sendable {
    case loading
    case ready
    case failed(String)
  }

  public private(set) var phase: Phase = .loading
  public private(set) var projection: BoardProjection?
  public private(set) var scoped: BoardProjection?
  public private(set) var chosenScope: BoardScope?
  public private(set) var isRefreshing = false
  public private(set) var liveUpdateFailure: String?
  public let dataDirectory: String

  public var section: BoardSection {
    get { shownSection }
    set {
      navigate {
        shownSection = newValue
        hideDetail()
        selectOnPage(nil)
      }
    }
  }
  private var shownSection: BoardSection = .board
  public var selectedTaskID: String?
  private var listSelection: ListSelection?
  private(set) var sessionSelection: SessionSelection?
  public var unassignedExpanded = false
  public var dismissedExpanded = false
  public var newTaskRequested = false {
    didSet { if newTaskRequested { shortcutsOpen = false } }
  }
  var projectSheet: ProjectSheetRequest? {
    didSet { if projectSheet != nil { shortcutsOpen = false } }
  }
  var linkSheet: LinkSheetModel? {
    didSet {
      if linkSheet != nil { shortcutsOpen = false }
      if oldValue !== linkSheet { oldValue?.close() }
    }
  }
  var addPullSheet: AddPullSheetModel? {
    didSet { if addPullSheet != nil { shortcutsOpen = false } }
  }
  var doneQuestion: DoneQuestion? {
    didSet { if doneQuestion != nil { shortcutsOpen = false } }
  }
  var choosingFolder = false
  public var sheetOpen: Bool {
    newTaskRequested || projectSheet != nil || linkSheet != nil || addPullSheet != nil || doneQuestion != nil
      || choosingFolder
  }

  public func requestNewTask() {
    guard projectSheet == nil, linkSheet == nil, addPullSheet == nil, doneQuestion == nil, !choosingFolder else {
      return
    }
    newTaskRequested = true
  }
  public var paletteOpen = false {
    didSet {
      if paletteOpen { shortcutsOpen = false }
      if paletteOpen, !oldValue { paletteOpenings += 1 }
    }
  }
  var shortcutsOpen = false {
    didSet { if shortcutsOpen, !oldValue { shortcutsOpenings += 1 } }
  }
  /// Each opening gets a new overlay view. SwiftUI would otherwise bring back one that is still fading out, with
  /// its old state and without running its appear handler, which gives the overlay the keyboard.
  private(set) var paletteOpenings = 0
  private(set) var shortcutsOpenings = 0
  var pagesCovered: Bool {
    sheetOpen || paletteOpen || shortcutsOpen || branchQuestion(on: .board) != nil
  }
  private(set) var halfPagePresses = HalfPagePresses()
  public var unassignedNotice: UnassignedNotice? {
    didSet { noticeOnCatchUp = false }
  }
  private(set) var noticeOnCatchUp = false
  var showsArchivedTasks = false {
    didSet { resolveListSelection() }
  }
  private var isArchivingDone = false
  private(set) var archiveDoneError: String?
  private(set) var archivesDoneTasks = false
  /// Rows, menus, and drops share this, so one session never has two writes racing.
  public private(set) var claimingSessions: Set<String> = []
  private var branchQuestion: BranchQuestion?
  @ObservationIgnored private var branchAnswer: CheckedContinuation<BranchChoice?, Never>?
  /// The user can leave while the first write still runs, before there is a question to cancel.
  @ObservationIgnored private var popoverClosings = 0
  @ObservationIgnored private var withdrawnFilings: Set<String> = []
  /// A drop must name this session, so plain text from another app cannot assign anything.
  @ObservationIgnored private var draggedSession: String?

  public private(set) var openDetail: DetailTarget?
  private var loadedDetail: LoadedDetail?
  public var openTaskID: String? {
    if case .task(let taskID) = openDetail { taskID } else { nil }
  }
  public var detail: TaskDetail? { loadedDetail?.taskDetail }
  public private(set) var detailError: String?
  public var draft: DetailDraft?
  public private(set) var detailActionError: String?
  public private(set) var isSavingDetail = false
  /// The task whose Done check runs. Only that task's detail waits for it.
  private(set) var checkingDone: String?
  private(set) var refreshingIssues: Set<String> = []
  private(set) var refreshingPulls: Set<PullID> = []
  @ObservationIgnored private var pullReads: Task<Void, Never>?

  public private(set) var backHistory: [HistoryEntry] = []
  public private(set) var forwardHistory: [HistoryEntry] = []
  private(set) var pageTurn: PageTurn?
  public var canGoBack: Bool { !backHistory.isEmpty }
  public var canGoForward: Bool { !forwardHistory.isEmpty }
  public var page: Page { entry().page }
  /// Views write this as they scroll and read it only when they appear, so it is not observed.
  @ObservationIgnored public var scroll: [ScrollKey: ScrollSpot] = [:]
  var boardSwipeDirections: Set<PageDirection> = [.back, .forward]

  /// Rust publishes only when the board changes, so relative times need a local clock while live.
  private var clockMs: UInt64 = 0
  public var nowMs: UInt64 { max(clockMs, projection?.nowMs ?? 0) }
  /// This can be one tick old, so a click counts from `clock`.
  var now: Date { Date(timeIntervalSince1970: TimeInterval(nowMs) / 1_000) }
  @ObservationIgnored let snoozeTimes: SnoozeTimes
  @ObservationIgnored let clock: @MainActor () -> Date
  public var notificationAuthorization: NotificationAuthorization? { notificationReading.value }
  private var notificationReading = LatestReading<NotificationAuthorization>()
  @ObservationIgnored private var reminders: [BoardReminder]?

  @ObservationIgnored private let board: Board?
  @ObservationIgnored private let explicitDirectory: String?
  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private var snapshot: BoardSnapshot?
  @ObservationIgnored private let readSnapshot: @Sendable (Board) throws -> BoardSnapshot
  @ObservationIgnored private let readDetail: @Sendable (Board, DetailTarget) throws -> LoadedDetail
  @ObservationIgnored private let readLiveDetail: @Sendable (Board, DetailTarget, UInt64) throws -> LoadedDetail
  @ObservationIgnored private let stopBoard: @Sendable (Board) async -> Void
  @ObservationIgnored private let beforeWrite: @Sendable () -> Void
  @ObservationIgnored private let notificationSink: (any NotificationSink)?
  @ObservationIgnored private let attentionNotifier: AttentionNotifier?
  @ObservationIgnored let copyText: @MainActor (String) -> Void
  @ObservationIgnored let chooseFolder: @MainActor (NSWindow?) async -> URL?
  @ObservationIgnored let revealInFinder: @MainActor (URL) -> Void
  @ObservationIgnored private let openInBrowser: @MainActor (URL) -> Void
  @ObservationIgnored let announce: @MainActor (String) -> Void
  @ObservationIgnored let issueService: (any IssueService)?
  @ObservationIgnored private let issueRefresh: IssueRefreshSchedule
  @ObservationIgnored private var detailGeneration = 0
  @ObservationIgnored private var requestedReads = 0
  /// Refreshes leave this unchanged so they can serve a pending J or K press.
  private(set) var navigation = 0
  /// The model also opens and reads details while no page shows: the window is closed, or the setup guide or a failure
  /// takes the pages' place.
  @ObservationIgnored private(set) var presentsPages = false
  @ObservationIgnored private var completedReads = 0
  @ObservationIgnored private var detailOpenedOutsideScope = false
  @ObservationIgnored private var reader: Task<Void, Never>?

  @ObservationIgnored private var mode: Mode = .pull
  @ObservationIgnored private var epoch = 0
  @ObservationIgnored private var lastLiveSessionID = 0
  @ObservationIgnored private var shuttingDown = false
  @ObservationIgnored private let lifetime = LiveLifetime()
  /// Revisions increase across restarts of the same board, so this is never reset.
  @ObservationIgnored private var appliedRevision: UInt64 = 0
  @ObservationIgnored private var revisionWaiters: [(revision: UInt64, resume: CheckedContinuation<Void, Never>)] = []
  @ObservationIgnored private var liveRefreshes = 0
  /// True while the shown failure is a refresh timeout, which a later successful refresh clears. Failures from the
  /// worker stay until it publishes again.
  @ObservationIgnored private var timeoutShown = false
  @ObservationIgnored private var loadedKey: DetailKey?
  /// A page restored from history shows a cached copy until the detail is read, and edits must not act on it.
  private var detailWasRead = false
  @ObservationIgnored private var visitMarked = false
  private(set) var markSeenError: String?
  @ObservationIgnored private var liveDetailLoad: (key: DetailKey, generation: Int, task: Task<Void, Never>)?
  /// Pull reads wait for this, because a board that is still running serves its last publication.
  @ObservationIgnored private var nativeStop: Task<Void, Never>?
  @ObservationIgnored private var quitHolds = 0
  @ObservationIgnored private var quitWaiters: [CheckedContinuation<Void, Never>] = []
  @ObservationIgnored private let quitWaitLimit: Duration
  /// Each pass waits for the one before, so a pass started by a setting change does not wait for tasks.lock alongside
  /// the previous pass, where both could give up.
  @ObservationIgnored private var autoArchivePass: Task<UInt64, Never>?

  private enum Mode {
    case pull
    case live(LiveSession)
  }

  private static let historyLimit = 50
  private static let workerStopped = "worker_stopped"
  private static let clockTick: Duration = .seconds(10)

  public convenience init(
    dataDirectory: String?, launchError: String? = nil, loadNow: Bool = true, live: Bool = false,
    environment: [String: String] = [:], notificationSink: (any NotificationSink)? = nil,
    defaults: UserDefaults = .standard
  ) {
    self.init(
      dataDirectory: dataDirectory, launchError: launchError, loadNow: loadNow && !live,
      environment: environment, readSnapshot: { try $0.snapshot() }, notificationSink: notificationSink,
      defaults: defaults)
    if live && loadNow && board != nil {
      Task { await self.startLive() }
    }
  }

  init(
    dataDirectory: String?, launchError: String?, loadNow: Bool, environment: [String: String] = [:],
    readSnapshot: @escaping @Sendable (Board) throws -> BoardSnapshot,
    readDetail: @escaping @Sendable (Board, DetailTarget) throws -> LoadedDetail = { try $0.detail(of: $1) },
    readLiveDetail: @escaping @Sendable (Board, DetailTarget, UInt64) throws -> LoadedDetail = {
      try $0.detail(of: $1, at: $2)
    },
    stopBoard: @escaping @Sendable (Board) async -> Void = { board in
      await runBlocking { board.stop() }
    },
    beforeWrite: @escaping @Sendable () -> Void = {},
    notificationSink: (any NotificationSink)? = nil,
    copyText: @escaping @MainActor (String) -> Void = { NSPasteboard.general.replaceContents(with: $0) },
    chooseFolder: @escaping @MainActor (NSWindow?) async -> URL? = FolderPanel.choose,
    revealInFinder: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.activateFileViewerSelecting([$0]) },
    openInBrowser: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) },
    announce: @escaping @MainActor (String) -> Void = IssueServersModel.announceError,
    issueService: (any IssueService)? = nil, issueRefresh: IssueRefreshSchedule = IssueRefreshSchedule(),
    snoozeTimes: SnoozeTimes = SnoozeTimes(), clock: @escaping @MainActor () -> Date = { Date() },
    quitWaitLimit: Duration = .milliseconds(lockStaleAfterMs()), defaults: UserDefaults = .standard
  ) {
    explicitDirectory = dataDirectory
    self.defaults = defaults
    self.copyText = copyText
    self.chooseFolder = chooseFolder
    self.revealInFinder = revealInFinder
    self.openInBrowser = openInBrowser
    self.announce = announce
    self.issueRefresh = issueRefresh
    self.quitWaitLimit = quitWaitLimit
    self.readSnapshot = readSnapshot
    self.readDetail = readDetail
    self.readLiveDetail = readLiveDetail
    self.stopBoard = stopBoard
    self.beforeWrite = beforeWrite
    self.snoozeTimes = snoozeTimes
    self.clock = clock
    self.notificationSink = notificationSink
    attentionNotifier = notificationSink.map(AttentionNotifier.init)
    if let launchError {
      board = nil
      self.issueService = nil
      self.dataDirectory = dataDirectory ?? ""
      phase = .failed(launchError)
      return
    }
    do {
      let board = try Board(dataDir: dataDirectory, environment: environment)
      self.board = board
      self.issueService = issueService ?? board
      self.dataDirectory = board.dataDir()
    } catch {
      board = nil
      self.issueService = nil
      self.dataDirectory = dataDirectory ?? ""
      phase = .failed(Self.message(for: error))
      return
    }
    chosenScope = scopeMemory.read()
    issueRefresh.round = { [weak self] in await self?.roundOfIssues($0) ?? false }
    if loadNow {
      Task { await self.refresh() }
    }
  }

  deinit {
    lifetime.end()
  }

  var issueConnections: IssueConnections? { board?.issueConnections() }

  var isLive: Bool {
    if case .live = mode { return true }
    return false
  }

  var liveObserver: BoardObserver? {
    if case .live(let session) = mode { return session.observer }
    return nil
  }

  /// Returns once a snapshot that started after this call has been applied, so a call made during a read queues one
  /// more.
  public func refresh() async {
    guard board != nil else { return }
    // A pull reader exits once live starts, so a request that began in pull mode is served by the session that replaced
    // it.
    while true {
      while case .live(let session) = mode {
        if await refreshLive(session) { return }
      }
      requestedReads += 1
      if reader == nil {
        reader = Task { await self.readUntilCurrent() }
      }
      await reader?.value
      guard isLive, !shuttingDown else { return }
    }
  }

  private func readUntilCurrent() async {
    guard let board else { return }
    isRefreshing = true
    var catchUps = 0
    // Refresh requests arriving during loadDetail join this reader, so recheck before exiting.
    repeat {
      while completedReads < requestedReads, !isLive {
        let readEpoch = epoch
        if let nativeStop {
          await nativeStop.value
          guard epoch == readEpoch, !isLive else { continue }
        }
        let generation = requestedReads
        let directory = explicitDirectory
        let read = readSnapshot
        let result = await runBlocking {
          Result {
            if let directory {
              try DataDirectory.require(directory)
            }
            return try read(board)
          }
        }
        guard epoch == readEpoch else { continue }
        apply(result)
        completedReads = generation
      }
      if !isLive, openDetail != nil, case .ready = phase, await loadDetail(), catchUps < 2 {
        catchUps += 1
        requestedReads += 1
      }
    } while completedReads < requestedReads && !isLive
    isRefreshing = liveRefreshes > 0
    reader = nil
  }

  private func apply(_ result: Result<BoardSnapshot, any Error>) {
    switch result {
    case .success(let snapshot):
      self.snapshot = snapshot
      projection = BoardProjection(snapshot: snapshot)
      forgetVanishedScope()
      narrow()
      phase = .ready
      if let selectedTaskID, !snapshot.tasks.contains(where: { $0.id == selectedTaskID }) {
        self.selectedTaskID = nil
      }
      resolveListSelection()
      resolveSessionSelection()
      attentionNotifier?.reconcile(eligibleIDs: snapshot.notificationIds)
      issueRefresh.boardChanged(
        servers: snapshot.issueServers, linkedTasks: snapshot.linkedTasks, candidateTasks: snapshot.candidateTasks,
        readsPulls: snapshot.readsPulls)
      if reminders != snapshot.reminders {
        reminders = snapshot.reminders
        // Immediate, so that quitting right after this already waits for it.
        Task.immediate { await scheduleReminders() }
      }
    case .failure(let error):
      phase = .failed(Self.message(for: error))
    }
  }

  public func startLive() async {
    guard let board, case .pull = mode, !shuttingDown else { return }
    lastLiveSessionID += 1
    let id = lastLiveSessionID
    let (stream, continuation) = AsyncStream.makeStream(of: LiveEvent.self, bufferingPolicy: .unbounded)
    let observer = LiveObserver(continuation)
    let consumer = Task { [weak self] in
      for await event in stream where !observer.isSuperseded(event) {
        guard let self else { return }
        self.receive(event, from: id)
      }
    }
    let previousStop = nativeStop
    let start = Task.detached(priority: .userInitiated) { () async -> Result<Void, any Error> in
      // Rust rejects a start while the previous worker is still stopping.
      await previousStop?.value
      return await runBlocking { Result { try board.start(observer: observer) } }
    }
    let session = LiveSession(
      id: id, continuation: continuation, observer: observer, consumer: consumer, start: start)
    mode = .live(session)
    invalidateInFlightReads()
    clockMs = wallClockMs()
    lifetime.begin(session, clock: makeClock())
    // A stopLive that raced this start waits for it before stopping, so the worker cannot outlive it.
    if case .failure(let error) = await start.value, isCurrent(session) {
      startFailed(session, error)
      await refresh()
    }
  }

  public func stopLive() async {
    guard case .live(let session) = mode else {
      if let nativeStop { await nativeStop.value }
      return
    }
    endSession(session)
    await stopWorker(after: session).value
  }

  public func shutdown() async {
    shuttingDown = true
    stopRefreshingIssues()
    if quitHolds > 0 {
      // A write can hang on a volume that does not answer.
      let deadline = Task { [weak self, quitWaitLimit] in
        do { try await Task.sleep(for: quitWaitLimit) } catch { return }
        self?.resumeQuitWaiters()
      }
      await withCheckedContinuation { quitWaiters.append($0) }
      deadline.cancel()
    }
    await stopLive()
  }

  /// Every write to the data directory goes through here, apart from what an issue refresh saves. Shutdown waits for
  /// each one, because `tasks.lock` and the new `seen.json` before its rename are files only their writer removes.
  func writeLedger<T: Sendable>(
    _ write: @escaping @Sendable () throws -> T
  ) async -> Result<T, any Error>? {
    guard !shuttingDown else { return nil }
    quitHolds += 1
    defer { releaseQuit() }
    let directory = explicitDirectory
    let beforeWrite = beforeWrite
    return await runBlocking {
      beforeWrite()
      return Result {
        try DirectoryUnavailable.check(directory)
        return try write()
      }
    }
  }

  /// Without the check, a directory that is gone would read as one without files.
  func readLedger<T: Sendable>(_ read: @escaping @Sendable () throws -> T) async -> Result<T, any Error> {
    let directory = explicitDirectory
    return await runBlocking {
      Result {
        try DirectoryUnavailable.check(directory)
        return try read()
      }
    }
  }

  private func releaseQuit() {
    quitHolds -= 1
    if quitHolds == 0 { resumeQuitWaiters() }
  }

  private func resumeQuitWaiters() {
    let waiters = quitWaiters
    quitWaiters = []
    for waiter in waiters { waiter.resume() }
  }

  private func isCurrent(_ session: LiveSession) -> Bool {
    isCurrent(session.id)
  }

  private func isCurrent(_ id: Int) -> Bool {
    if case .live(let current) = mode { return current.id == id }
    return false
  }

  private func receive(_ event: LiveEvent, from id: Int) {
    guard case .live(let session) = mode, session.id == id else { return }
    switch event {
    case .change(let revision, let snapshot):
      guard revision > appliedRevision else { return }
      appliedRevision = revision
      clockMs = wallClockMs()
      liveUpdateFailure = nil
      timeoutShown = false
      apply(.success(snapshot))
      resumeWaiters(through: revision)
      if openDetail != nil {
        Task { await self.ensureLiveDetail() }
      }
    case .notification(let notification):
      attentionNotifier?.post(notification)
    case .issue(let issue) where issue.code == Self.workerStopped:
      endSession(session)
      _ = stopWorker(after: session)
      report(issue.message)
    case .issue(let issue):
      report(issue.message)
    }
  }

  private func report(_ message: String) {
    if projection == nil {
      phase = .failed(message)
    } else {
      liveUpdateFailure = message
      timeoutShown = false
    }
  }

  private func startFailed(_ session: LiveSession, _ error: any Error) {
    endSession(session)
    report(Self.message(for: error))
  }

  /// Returns false once `session` is no longer current, so the caller can serve the refresh in
  /// whatever mode replaced it.
  private func refreshLive(_ session: LiveSession) async -> Bool {
    guard let board else { return true }
    liveRefreshes += 1
    isRefreshing = true
    defer {
      liveRefreshes -= 1
      if liveRefreshes == 0, reader == nil { isRefreshing = false }
    }
    if case .failure(let error) = await session.start.value {
      if isCurrent(session) { startFailed(session, error) }
      return false
    }
    guard isCurrent(session) else { return false }
    let shownBefore = appliedRevision
    let result = await runBlocking { Result { try board.refresh() } }
    guard isCurrent(session) else { return false }
    switch result {
    case .success(let revision):
      await waitForRevision(revision)
      guard isCurrent(session) else { return false }
      if timeoutShown {
        liveUpdateFailure = nil
        timeoutShown = false
      }
      await ensureLiveDetail(reread: true)
      return isCurrent(session)
    case .failure(let error):
      switch error as? BoardError {
      case .Unavailable?:
        endSession(session)
        _ = stopWorker(after: session)
        return false
      case .RefreshTimedOut(let message)?:
        // A snapshot that arrived meanwhile is newer than this report.
        if appliedRevision == shownBefore {
          liveUpdateFailure = message
          timeoutShown = true
        }
        return true
      default:
        // The worker delivered this failure through the stream before throwing it.
        return true
      }
    }
  }

  /// Rust delivers a refresh's `onChange` before returning its revision, so the wait ends
  /// once the stream consumer reaches it, or when the session ends.
  private func waitForRevision(_ revision: UInt64) async {
    guard isLive, appliedRevision < revision else { return }
    await withCheckedContinuation { revisionWaiters.append((revision, $0)) }
  }

  private func resumeWaiters(through revision: UInt64) {
    let ready = revisionWaiters.filter { $0.revision <= revision }
    revisionWaiters.removeAll { $0.revision <= revision }
    for waiter in ready { waiter.resume.resume() }
  }

  private func endSession(_ session: LiveSession) {
    guard isCurrent(session) else { return }
    mode = .pull
    invalidateInFlightReads()
    lifetime.end()
    resumeWaiters(through: .max)
  }

  private func invalidateInFlightReads() {
    epoch += 1
    detailGeneration += 1
    liveDetailLoad = nil
    loadedKey = nil
  }

  private func stopWorker(after session: LiveSession) -> Task<Void, Never> {
    let board = board
    let start = session.start
    let stopBoard = stopBoard
    let stop = Task.detached {
      _ = await start.value
      if let board { await stopBoard(board) }
    }
    nativeStop = stop
    return stop
  }

  private func makeClock() -> Task<Void, Never> {
    Task { [weak self] in
      while !Task.isCancelled {
        try? await Task.sleep(for: Self.clockTick)
        guard let self, !Task.isCancelled else { return }
        self.clockMs = self.wallClockMs()
        await self.rescheduleReminders()
      }
    }
  }

  private func scheduleReminders() async {
    guard let notificationSink, let reminders else { return }
    quitHolds += 1
    defer { releaseQuit() }
    let reading = notificationReading.start()
    notificationReading.show(await notificationSink.schedule(reminders), from: reading)
  }

  /// System Settings changes the permission without telling Kanban, and a snooze that has not ended still needs its
  /// request once notifications are on.
  func rescheduleReminders() async {
    guard reminders?.contains(where: { $0.dueMs > nowMs }) == true else { return }
    await scheduleReminders()
  }

  private func wallClockMs() -> UInt64 {
    UInt64(clock().timeIntervalSince1970 * 1_000)
  }

  /// `reread` reads again even at the same revision: a recap comes from an agent's files, which can change without a
  /// new revision, and a refresh promises to show them.
  private func ensureLiveDetail(reread: Bool = false) async {
    guard case .live(let session) = mode, let openDetail, appliedRevision > 0 else { return }
    let key = DetailKey(target: openDetail, revision: appliedRevision)
    if !reread {
      if loadedKey == key { return }
      if let load = liveDetailLoad, load.key == key, load.generation == detailGeneration {
        await load.task.value
        return
      }
    }
    detailGeneration += 1
    let generation = detailGeneration
    let task = Task { await self.loadLiveDetail(key, session: session, generation: generation) }
    liveDetailLoad = (key, generation, task)
    await task.value
  }

  private func loadLiveDetail(_ key: DetailKey, session: LiveSession, generation: Int) async {
    guard let board else { return }
    let read = readLiveDetail
    let result = await runBlocking {
      Result { try read(board, key.target, key.revision) }
    }
    if liveDetailLoad?.generation == generation { liveDetailLoad = nil }
    guard isCurrent(session), generation == detailGeneration, openDetail == key.target,
      appliedRevision == key.revision
    else { return }
    switch result {
    case .success(let loaded):
      if loadedDetail?.showsSame(as: loaded, at: nowMs) != true { loadedDetail = loaded }
      detailError = nil
      detailWasRead = true
      loadedKey = key
      markVisit()
    case .failure(let error):
      switch error as? BoardError {
      case .Superseded?, .Unavailable?:
        // A newer snapshot, or the worker's final issue, is already queued and reloads or falls back.
        return
      default:
        loadedDetail = nil
        detailWasRead = false
        detailError = Self.message(for: error)
        loadedKey = key
      }
    }
  }

  public var scope: BoardScope? {
    guard let chosenScope, projection?.index.knows(chosenScope) == true else { return nil }
    return chosenScope
  }

  private var scopeMemory: ScopeMemory { ScopeMemory(defaults: defaults, dataDirectory: dataDirectory) }

  public func choose(_ scope: BoardScope?) {
    remember(scope)
    navigate {
      if shownSection == .needsYou { shownSection = .board }
      hideDetail()
      selectOnPage(nil)
    }
    resolveSessionSelection()
  }

  public func chooseByKey(_ scope: BoardScope?) {
    paletteOpen = false
    shortcutsOpen = false
    choose(scope)
  }

  @discardableResult
  public func chooseFavorite(at slot: Int) -> Bool {
    guard let favorites = projection?.index.favorites, favorites.indices.contains(slot) else { return false }
    chooseByKey(.project(id: favorites[slot].id))
    return true
  }

  func chooseNextScope(_ step: Int) {
    guard let index = projection?.index else { return }
    choose(index.choice(after: scope, step: step))
  }

  private func remember(_ scope: BoardScope?) {
    chosenScope = scope
    scopeMemory.write(scope)
    narrow()
  }

  /// projects.json can be unreadable for a moment, and such a snapshot lists no projects at all, so only a snapshot
  /// that lists projects shows that the chosen one is gone.
  private func forgetVanishedScope() {
    guard let chosenScope, let index = projection?.index, !index.projects.isEmpty, !index.knows(chosenScope) else {
      return
    }
    remember(nil)
  }

  private func narrow() {
    guard let snapshot, let projection, let scope else {
      scoped = projection
      return
    }
    scoped = BoardProjection(snapshot: snapshot.narrowed(to: scope, in: projection.index))
  }

  var newTaskProject: Project? {
    scope.flatMap { projection?.index.project(of: $0) }
  }

  func createProject(named name: String, holding repoIDs: [String] = [], favorite: Bool = false) async -> Result<
    String, ProjectsError
  > {
    let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !name.isEmpty else { return .failure(ProjectsError("Enter a name.")) }
    let creation = ProjectCreation(
      named: name, holding: repoIDs, favorite: favorite, in: projection?.index ?? .empty)
    return await writeProjects { try creation.write(to: $0) }
  }

  func deleteProject(_ id: String) async -> ProjectsError? {
    let failure = await writeProjects { try $0.deleteProject(id: id) }.failure
    if failure == nil, chosenScope == .project(id: id) { remember(nil) }
    return failure
  }

  func setFavorite(_ favorite: Bool, project id: String) async -> ProjectsError? {
    await writeProjects { try $0.setProjectFavorite(id: id, favorite: favorite) }.failure
  }

  func addRepository(_ repoID: String, to projectID: String) async -> ProjectsError? {
    await writeProjects { try $0.addRepository(projectId: projectID, repoId: repoID) }.failure
  }

  func removeRepository(_ repoID: String, from projectID: String) async -> ProjectsError? {
    await writeProjects { try $0.removeRepository(projectId: projectID, repoId: repoID) }.failure
  }

  func changeProject(
    _ id: String, _ changes: [ProjectChange]
  ) async -> (written: [ProjectChange], failure: ProjectsError?) {
    let result = await writeProjects { board -> (written: [ProjectChange], error: (any Error)?) in
      var written: [ProjectChange] = []
      do {
        for change in changes {
          switch change {
          case .rename(let name): try board.renameProject(id: id, name: name)
          case .add(let repoID): try board.addRepository(projectId: id, repoId: repoID)
          case .remove(let repoID): try board.removeRepository(projectId: id, repoId: repoID)
          }
          written.append(change)
        }
        return (written, nil)
      } catch {
        return (written, error)
      }
    }
    switch result {
    case .success(let (written, error)): return (written, error.map(Self.projectsError))
    case .failure(let failure): return ([], failure)
    }
  }

  func repository(forFolder folder: URL) async -> Result<Repository, ProjectsError> {
    guard let board else { return .failure(ProjectsError("The board is not available.")) }
    let path = folder.path
    return await runBlocking { Result { try board.repositoryForFolder(path: path) } }
      .mapError { ProjectsError(Self.message(for: $0)) }
  }

  func noteFailure(_ failure: ProjectsError?, changing project: String) {
    guard let failure else { return }
    unassignedNotice = .failed("\(project) was not updated: \(failure.message)")
  }

  private func writeProjects<T: Sendable>(_ write: @escaping @Sendable (Board) throws -> T) async -> Result<
    T, ProjectsError
  > {
    guard let board else { return .failure(ProjectsError("The board is not available.")) }
    guard let result = await writeLedger({ try write(board) }) else {
      return .failure(ProjectsError("Kanban is quitting."))
    }
    await refresh()
    return result.mapError(Self.projectsError)
  }

  static func projectsError(for error: any Error) -> ProjectsError {
    if let error = error as? ProjectCreation.NotPutBack {
      let cause = projectsError(for: error.cause).message
      let left = error.moves.map { "\($0.repositoryName) could not be put back in \($0.from.name)." }
      return ProjectsError(([cause.hasSuffix(".") ? cause : "\(cause)."] + left).joined(separator: " "))
    }
    if case .NotFound = error as? BoardError { return ProjectsError("That project no longer exists.") }
    return ProjectsError(message(for: error))
  }

  public func createTask(title: String) async -> ActionOutcome {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let board else { return .failed("The board is not available.") }
    guard !title.isEmpty else { return .failed("Enter a title.") }
    let projectID = newTaskProject?.id
    guard let result = await writeLedger({ try board.createTask(title: title, projectId: projectID) }) else {
      return .quitting
    }
    if case .failure(let error) = result, case .NotFound = error as? BoardError {
      await refresh()
      return .failed("That project no longer exists.")
    }
    return await finish(result)
  }

  public func createTask(
    fromSession sessionKey: String, title: String, on surface: FilingSurface = .board
  ) async -> ActionOutcome {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let board else { return .failed("The board is not available.") }
    guard !title.isEmpty else { return .failed("Enter a title.") }
    guard claimingSessions.insert(sessionKey).inserted else { return .failed("Already being filed") }
    defer { claimingSessions.remove(sessionKey) }
    unassignedNotice = nil
    let startedOn = navigation
    let fromItsPage = openDetail == .session(sessionKey)
    let result: Result<String, any Error>
    switch await file(
      sessionKey, on: surface,
      { try board.createTaskFromSession(sessionKey: sessionKey, title: title, choice: $0) })
    {
    case .ended(let written): result = written
    case .stopped(let outcome): return outcome
    }
    if fromItsPage, case .success(let taskID) = result {
      await refresh()
      await replacePage(ofSession: sessionKey, with: .task(taskID), ifStillOn: startedOn)
      return .created(taskID: taskID)
    }
    let outcome = await finish(result)
    if case .failed(let message) = outcome {
      unassignedNotice = .failed(message)
    }
    return outcome
  }

  var detailReadThisVisit: TaskDetail? {
    guard detailWasRead, loadedDetail?.target == openDetail else { return nil }
    return detail
  }

  public var canActOnDetail: Bool {
    openTaskID != nil && detailWasRead && !isSavingDetail && checkingDone != openTaskID
  }

  var handoff: String? { canActOnDetail ? detailReadThisVisit?.handoff : nil }

  private enum FilingEnd {
    case ended(Result<String, any Error>)
    case stopped(ActionOutcome)
  }

  /// The core asks again when the session has moved to another shared branch by the time the user answers.
  private func file(
    _ sessionKey: String, on surface: FilingSurface,
    _ write: @escaping @Sendable (BranchChoice) throws -> Filing
  ) async -> FilingEnd {
    var choice = BranchChoice.undecided
    let closings = popoverClosings
    withdrawnFilings.remove(sessionKey)
    while true {
      let asked = choice
      guard let result = await writeLedger({ try write(asked) }) else { return .stopped(.quitting) }
      switch result {
      case .failure(let error): return .ended(.failure(error))
      case .success(.filed(let taskID)): return .ended(.success(taskID))
      case .success(.branchShared(let repoID, let branch, let others)):
        if withdrawnFilings.contains(sessionKey) { return .stopped(.cancelled) }
        if surface == .popover, popoverClosings != closings {
          unassignedNotice = .failed("Not assigned, because other sessions are on “\(branch)”. Assign it again to choose.")
          return .stopped(.cancelled)
        }
        let question = BranchQuestion(
          surface: surface, sessionKey: sessionKey, repoID: repoID, branch: branch, others: others.count)
        guard let answer = await ask(question) else { return .stopped(.cancelled) }
        choice = answer
      }
    }
  }

  private func ask(_ question: BranchQuestion) async -> BranchChoice? {
    // An alert keeps the text it opened with, so a second question cannot take its place.
    if let shown = branchQuestion, shown.surface == .board, question.surface == .board { return nil }
    if let shown = branchQuestion { answer(shown, with: nil) }
    return await withCheckedContinuation {
      branchQuestion = question
      branchAnswer = $0
    }
  }

  func branchQuestion(on surface: FilingSurface) -> BranchQuestion? {
    branchQuestion?.surface == surface ? branchQuestion : nil
  }

  func answer(_ question: BranchQuestion, with choice: BranchChoice?) {
    guard branchQuestion?.id == question.id else { return }
    branchQuestion = nil
    let waiting = branchAnswer
    branchAnswer = nil
    waiting?.resume(returning: choice)
  }

  func popoverClosed() {
    popoverClosings += 1
    if let question = branchQuestion(on: .popover) { answer(question, with: nil) }
  }

  func cancelFiling(ofSession sessionKey: String) {
    if claimingSessions.contains(sessionKey) { withdrawnFilings.insert(sessionKey) }
    if let question = branchQuestion, question.sessionKey == sessionKey { answer(question, with: nil) }
  }

  private func assignReserved(
    _ sessionKey: String, to taskID: String, on surface: FilingSurface
  ) async -> ActionOutcome {
    defer { claimingSessions.remove(sessionKey) }
    guard let board else { return .failed("The board is not available.") }
    unassignedNotice = nil
    let startedOn = navigation
    let result: Result<String, any Error>
    switch await file(
      sessionKey, on: surface,
      { try board.assignSession(sessionKey: sessionKey, taskId: taskID, choice: $0) })
    {
    case .ended(let written): result = written
    case .stopped(let outcome): return outcome
    }
    switch result {
    case .success(let taskID):
      await refresh()
      if openDetail == nil, navigation == startedOn { select(taskID) }
      await replacePage(ofSession: sessionKey, with: .task(taskID), ifStillOn: startedOn)
      return .assigned(taskID: taskID)
    case .failure(let error):
      if let error = error as? DirectoryUnavailable {
        unassignedNotice = .failed(error.message)
        return .failed(error.message)
      }
      let message: String
      switch error as? BoardError {
      case .Conflict(_, let owner): message = "Already assigned to \(owner)"
      case .NotFound: message = "That session or task no longer exists"
      default: message = Self.message(for: error)
      }
      unassignedNotice = .failed(message)
      // Every refusal means the board on screen is behind, such as a task finished elsewhere.
      await refresh()
      return .failed(message)
    }
  }

  @discardableResult
  public func dismiss(sessions sessionKeys: [String]) -> Task<Void, Never> {
    dismiss(sessions: sessionKeys, onCatchUp: false)
  }

  @discardableResult
  func dismiss(sessions sessionKeys: [String], onCatchUp: Bool) -> Task<Void, Never> {
    changeDismissal(of: sessionKeys, notice: UnassignedNotice.dismissed, onCatchUp: onCatchUp) {
      try $0.dismissSessions(sessionKeys: $1)
    }
  }

  @discardableResult
  public func dismissEnded(sessions sessionKeys: [String]) -> Task<Void, Never> {
    changeDismissal(of: sessionKeys, notice: UnassignedNotice.dismissed) {
      try $0.dismissEndedSessions(sessionKeys: $1)
    }
  }

  @discardableResult
  public func undismiss(sessions sessionKeys: [String]) -> Task<Void, Never> {
    changeDismissal(of: sessionKeys, notice: nil) { try $0.undismissSessions(sessionKeys: $1) }
  }

  @discardableResult
  public func restore(sessions sessionKeys: [String]) -> Task<Void, Never> {
    changeDismissal(of: sessionKeys, notice: UnassignedNotice.restored) {
      try $0.undismissSessions(sessionKeys: $1)
    }
  }

  @discardableResult
  public func undo(_ notice: UnassignedNotice) -> Task<Void, Never>? {
    switch notice {
    case .failed: nil
    case .dismissed(let sessionKeys):
      changeDismissal(of: sessionKeys, notice: nil, onCatchUp: noticeOnCatchUp) {
        try $0.undismissSessions(sessionKeys: $1)
      }
    case .restored(let sessionKeys):
      changeDismissal(of: sessionKeys, notice: nil, onCatchUp: noticeOnCatchUp) {
        try $0.dismissSessions(sessionKeys: $1)
      }
    }
  }

  /// Reserves the sessions before the task starts, so nothing else can claim them in between.
  private func changeDismissal(
    of sessionKeys: [String], notice: (([String]) -> UnassignedNotice)?, onCatchUp: Bool = false,
    _ write: @escaping @Sendable (Board, [String]) throws -> [String]
  ) -> Task<Void, Never> {
    let reserved = sessionKeys.filter { claimingSessions.insert($0).inserted }
    let startedOn = navigation
    let outsideScope = openSessionKey.map { walksEveryProject(from: .session($0)) } ?? false
    let listed = sessions(in: .unassigned, everyProject: outsideScope)
    return Task {
      let changed = await writeDismissal(of: reserved, onCatchUp: onCatchUp, write)
      // An Undo skips sessions that are still reserved, so the notice waits until they are free.
      guard let notice, !changed.isEmpty else { return }
      let shown = notice(changed)
      unassignedNotice = shown
      noticeOnCatchUp = onCatchUp
      guard case .dismissed = shown, case .session(let key) = openDetail, changed.contains(key) else { return }
      let next = unassignedSession(after: key, in: listed, everyProject: outsideScope)
      await replacePage(ofSession: key, with: next.map { .session($0) }, ifStillOn: startedOn)
    }
  }

  private func unassignedSession(after key: String, in listed: [String], everyProject: Bool) -> String? {
    let current = sessions(in: .unassigned, everyProject: everyProject)
    return listed.drop { $0 != key }.first(where: current.contains)
      ?? listed.prefix { $0 != key }.last(where: current.contains)
      ?? current.first
  }

  private func writeDismissal(
    of sessionKeys: [String], onCatchUp: Bool, _ write: @escaping @Sendable (Board, [String]) throws -> [String]
  ) async -> [String] {
    defer { claimingSessions.subtract(sessionKeys) }
    guard let board, !sessionKeys.isEmpty else { return [] }
    unassignedNotice = nil
    switch await writeLedger({ try write(board, sessionKeys) }) {
    case .success(let changed)?:
      await refresh()
      return changed
    case .failure(let error)?:
      unassignedNotice = .failed(Self.message(for: error))
      noticeOnCatchUp = onCatchUp
      return []
    case nil:
      return []
    }
  }

  private func replacePage(
    ofSession sessionKey: String, with next: DetailTarget?, ifStillOn visit: Int
  ) async {
    guard navigation == visit, openDetail == .session(sessionKey) else { return }
    if let next { await moveDetail(to: next) } else { closeDetail() }
  }

  /// SwiftUI asks for the payload when the drag starts.
  public func sessionDragPayload(_ sessionKey: String) -> String {
    draggedSession = sessionKey
    return sessionKey
  }

  public func dropSession(_ sessionKey: String, on taskID: String) -> Bool {
    guard sessionKey == draggedSession else { return false }
    draggedSession = nil
    return startAssign(session: sessionKey, to: taskID) != nil
  }

  /// Reserves the session before the task starts, so nothing else can claim it in between.
  @discardableResult
  public func startAssign(
    session sessionKey: String, to taskID: String, on surface: FilingSurface = .board
  ) -> Task<ActionOutcome, Never>? {
    guard claimingSessions.insert(sessionKey).inserted else { return nil }
    return Task { await assignReserved(sessionKey, to: taskID, on: surface) }
  }

  public func beginEditing(_ field: DetailField) {
    guard draft == nil, canActOnDetail, let taskID = openTaskID else { return }
    let task = detail?.task.id == taskID ? detail?.task : nil
    let shown = field == .intent ? task?.intent?.text : task?.nextStep?.text
    draft = DetailDraft(taskID: taskID, field: field, text: shown ?? "")
    detailActionError = nil
  }

  public func cancelEditing() {
    guard !isSavingDetail else { return }
    draft = nil
    detailActionError = nil
  }

  /// Unchanged text writes nothing, so opening and saving an agent's next step does not turn it into the user's edit.
  /// `clicked` is the draft at the click, so a save queued behind navigation does not save another.
  public func saveDraft(_ clicked: DetailDraft? = nil) async {
    guard let draft, draft.taskID == openTaskID, clicked == nil || clicked === draft, canActOnDetail
    else { return }
    let text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
    let task = detail?.task.id == draft.taskID ? detail?.task : nil
    let shown = (draft.field == .intent ? task?.intent?.text : task?.nextStep?.text) ?? ""
    if text == draft.original.trimmingCharacters(in: .whitespacesAndNewlines)
      || text == shown.trimmingCharacters(in: .whitespacesAndNewlines)
    {
      cancelEditing()
      return
    }
    let field = draft.field
    let saved = await updateOpenTask(draft.taskID) { board, taskID in
      switch field {
      case .intent: try board.setIntent(taskId: taskID, text: text)
      case .nextStep: try board.setNextStep(taskId: taskID, text: text)
      }
    }
    if saved, self.draft?.taskID == draft.taskID, self.draft?.field == field {
      self.draft = nil
    }
  }

  /// Each action takes the task the click was on, so one queued behind navigation does not act on the next page.
  public func clearEdit(_ field: DetailField, on clicked: String? = nil) async {
    guard let taskID = actionTarget(clicked) else { return }
    await updateOpenTask(taskID) { board, taskID in
      switch field {
      case .intent: try board.setIntent(taskId: taskID, text: "")
      case .nextStep: try board.setNextStep(taskId: taskID, text: "")
      }
    }
  }

  /// The check runs `git status` and can take seconds, so the task's detail waits for it as for a write.
  public func markDone(on clicked: String? = nil) async {
    guard let taskID = actionTarget(clicked), let board, checkingDone == nil else { return }
    checkingDone = taskID
    detailActionError = nil
    let found = await readLedger { try board.uncommittedChanges(taskId: taskID) }
    checkingDone = nil
    switch found {
    case .success(let found) where found.isEmpty:
      await updateOpenTask(taskID) { board, taskID in try board.markDone(taskId: taskID, uncommitted: []) }
    case .success(let found):
      guard !sheetOpen else { return }
      doneQuestion = DoneQuestion(taskID: taskID, found: found)
    case .failure(let error):
      await actionFailed(error, on: taskID)
    }
  }

  func markDone(_ question: DoneQuestion) async {
    doneQuestion = nil
    await updateOpenTask(question.taskID) { board, taskID in
      try board.markDone(taskId: taskID, uncommitted: question.found)
    }
  }

  public func reopen(on clicked: String? = nil) async {
    guard let taskID = actionTarget(clicked) else { return }
    await updateOpenTask(taskID) { board, taskID in try board.reopen(taskId: taskID) }
  }

  func archive(on clicked: String? = nil) async {
    guard let taskID = actionTarget(clicked), let task = detail?.task,
      task.status == .done, task.archivedMs == nil
    else { return }
    await updateOpenTask(taskID) { board, taskID in try board.archive(taskId: taskID) }
  }

  func unarchive(on clicked: String? = nil) async {
    guard let taskID = actionTarget(clicked), detail?.task.archivedMs != nil else { return }
    await updateOpenTask(taskID) { board, taskID in try board.unarchive(taskId: taskID) }
  }

  public func setPinned(_ pinned: Bool, on taskID: String) async {
    await updateAnyTask(taskID) { board in
      pinned ? try board.pin(taskId: taskID) : try board.unpin(taskId: taskID)
    }
  }

  public func snooze(_ taskID: String, _ preset: SnoozePreset) async {
    await snooze(taskID, until: snoozeTimes.end(of: preset, from: clock()))
  }

  func snooze(_ taskID: String, until end: Date) async {
    let untilMs = UInt64(max(0, end.timeIntervalSince1970) * 1_000)
    await updateAnyTask(taskID) { board in try board.snooze(taskId: taskID, untilMs: untilMs) }
  }

  public func endSnooze(of taskID: String) async {
    await updateAnyTask(taskID) { board in try board.unsnooze(taskId: taskID) }
  }

  private func updateAnyTask(
    _ taskID: String, _ write: @escaping @Sendable (Board) throws -> String
  ) async {
    guard openTaskID != taskID else {
      await updateOpenTask(taskID) { board, _ in try write(board) }
      return
    }
    quitHolds += 1
    defer { releaseQuit() }
    guard let board, let result = await writeLedger({ try write(board) }) else { return }
    if case .failure(let error) = result {
      let message = Self.message(for: error)
      unassignedNotice = .failed("\(taskID) was not updated: \(message)")
      announce("\(taskID) was not updated: \(message)")
    }
    await refresh()
  }

  public func refreshWithIssues() async {
    issueRefresh.start()
    await refresh()
  }

  public func appBecameActive() {
    issueRefresh.appBecameActive()
  }

  /// True when a server did not answer at all. A failure to save says nothing about a server, and the next round tries
  /// again.
  private func roundOfIssues(_ which: IssuesToRefresh) async -> Bool {
    let issues = (try? await refreshIssues(which).get()) ?? false
    // After the issues and not beside them. Each sends up to 4 requests at once to the same server.
    guard let pulls = which.pulls else { return issues }
    let unanswered = (try? await refreshPulls(pulls).get()) ?? false
    return issues || unanswered
  }

  struct PullID: Hashable {
    let taskID: String
    let id: String
  }

  /// `id` is the pull request's, which tells it from one of the same number on the other host.
  func refreshPull(_ id: String, of taskID: String) async {
    let refreshing = PullID(taskID: taskID, id: id)
    guard refreshingPulls.insert(refreshing).inserted else { return }
    defer { refreshingPulls.remove(refreshing) }
    if openTaskID == taskID { detailActionError = nil }
    let result = await refreshPulls(.pull(taskId: taskID, id: id))
    guard openTaskID == taskID, !shuttingDown else { return }
    if case .failure(let error) = result {
      let message = Self.message(for: error)
      detailActionError = message
      announce(message)
    } else if let note = detail?.task.pulls.first(where: { $0.id == id }).flatMap({ PullRequest($0).note }) {
      announce(note)
    }
  }

  /// One read of pull requests at a time, because a round sends up to 4 requests at once to the same server and a read
  /// of one pull request up to 8 more.
  private func refreshPulls(_ which: PullsToRefresh) async -> Result<Bool, any Error> {
    let before = pullReads
    let read = Task { [weak self] () -> Result<Bool, any Error> in
      await before?.value
      return await self?.readPulls(which) ?? .success(false)
    }
    pullReads = Task { _ = await read.value }
    return await read.value
  }

  private func readPulls(_ which: PullsToRefresh) async -> Result<Bool, any Error> {
    guard let issueService, !shuttingDown else { return .success(false) }
    let result = await readLedger { try issueService.refreshPulls(which: which) }
    guard !shuttingDown else { return .success(false) }
    let readsOpenTask = if case .pull(let id, _) = which { id == openTaskID } else { true }
    await showRead(inDetail: readsOpenTask && detail?.task.pulls.isEmpty == false)
    return result
  }

  func refreshIssue(of taskID: String) async {
    guard refreshingIssues.insert(taskID).inserted else { return }
    defer { refreshingIssues.remove(taskID) }
    if openTaskID == taskID { detailActionError = nil }
    let result = await refreshIssues(.task(id: taskID))
    guard openTaskID == taskID, !shuttingDown else { return }
    if case .failure(let error) = result {
      let message = Self.message(for: error)
      detailActionError = message
      announce(message)
    } else if let note = detail?.task.issue.flatMap({ LinkedIssue($0).note }) {
      announce(note)
    }
  }

  private func refreshIssues(_ which: IssuesToRefresh) async -> Result<Bool, any Error> {
    guard let issueService, !shuttingDown else { return .success(false) }
    let result = await readLedger { try issueService.refreshIssues(which: which) }
    guard !shuttingDown else { return .success(false) }
    let readsOpenTask = if case .task(let id) = which { id == openTaskID } else { true }
    await showRead(inDetail: readsOpenTask && detail?.task.issue != nil)
    return result
  }

  /// A read that found nothing new publishes no revision, but the detail shows when it was.
  private func showRead(inDetail: Bool) async {
    if openTaskID != nil, inDetail {
      if isLive { await ensureLiveDetail(reread: true) } else { await refresh() }
    } else if !isLive {
      await refresh()
    }
  }

  /// Only the save that a refresh has begun holds the quit. Its requests do not.
  private func stopRefreshingIssues() {
    issueRefresh.stop()
    guard let issueService else { return }
    quitHolds += 1
    Task {
      await runBlocking { issueService.stopRefreshingIssues() }
      releaseQuit()
    }
  }

  func openIssue(_ issue: LinkedIssue) {
    if let page = issue.page { openInBrowser(page) }
  }

  func copyLink(to issue: LinkedIssue) {
    if let page = issue.page { copyText(page.absoluteString) }
  }

  func requestLink(of taskID: String) {
    guard !sheetOpen else { return }
    linkSheet = LinkSheetModel(taskID: taskID, board: self)
  }

  var connectedToPullHost: Bool { projection?.issueServers.contains { $0.system.pullHost != nil } ?? false }

  func openPull(_ pull: PullRequest) {
    if let page = pull.page { openInBrowser(page) }
  }

  func copyAddress(of pull: PullRequest) {
    if let page = pull.page { copyText(page.absoluteString) }
  }

  func openCheck(_ log: URL) {
    openInBrowser(log)
  }

  func requestAddPull(to taskID: String) {
    guard !sheetOpen else { return }
    addPullSheet = AddPullSheetModel(taskID: taskID, board: self)
  }

  func addPull(_ address: String, to taskID: String) async -> String? {
    guard let issueService else { return "The board is not available." }
    guard let result = await writeLedger({ try issueService.addPull(taskId: taskID, address: address) }) else {
      return "Kanban is quitting."
    }
    switch result {
    case .failure(let error):
      return Self.message(for: error)
    case .success(let id):
      await refresh()
      Task { await refreshPull(id, of: taskID) }
      return nil
    }
  }

  func declinePull(_ id: String, of taskID: String) async {
    guard let issueService else { return }
    await updateAnyTask(taskID) { _ in try issueService.declinePull(taskId: taskID, id: id) }
  }

  /// Returns why it failed, or nil.
  func link(_ taskID: String, to issue: ReadIssue) async -> String? {
    guard let issueService else { return "The board is not available." }
    guard let result = await writeLedger({ try issueService.linkIssue(taskId: taskID, issue: issue) }) else {
      return "Kanban is quitting."
    }
    if let error = result.failure {
      return Self.message(for: error)
    }
    await refresh()
    return nil
  }

  func unlinkIssue(of taskID: String) async {
    guard let issueService else { return }
    await updateAnyTask(taskID) { _ in try issueService.unlinkIssue(taskId: taskID) }
  }

  public func setSuggestsIssues(_ on: Bool) {
    issueService?.setSuggestsIssues(on: on)
    guard phase != .loading else { return }
    Task {
      await refresh()
      if on { issueRefresh.start() }
    }
  }

  func pullsFromBranchesChanged(on: Bool) async {
    await refresh()
    if on { issueRefresh.start() }
  }

  func linkSuggestedIssue(_ key: String, to taskID: String) async {
    guard let issueService else { return }
    await updateAnyTask(taskID) { _ in try issueService.linkSuggestedIssue(taskId: taskID, key: key) }
  }

  func declineSuggestedIssue(_ key: String, for taskID: String) async {
    guard let issueService else { return }
    await updateAnyTask(taskID) { _ in try issueService.declineSuggestedIssue(taskId: taskID, key: key) }
  }

  var archivedTasksLabel: String? {
    guard let count = scoped?.archivedCount, count > 0 else { return nil }
    return "\(count) archived"
  }

  var visibleArchivedCards: [TaskCard] {
    showsArchivedTasks ? scoped?.archivedCards ?? [] : []
  }

  var archiveDoneConfirmation: ArchiveDoneConfirmation? {
    guard page == .done, phase == .ready, !isArchivingDone, !isSavingDetail, draft == nil,
      let scoped, scoped.doneCount > 0
    else { return nil }
    return ArchiveDoneConfirmation(count: scoped.doneCount, taskIDs: scope == nil ? nil : scoped.doneTasks.map(\.id))
  }

  func archiveAllDone(confirmed: ArchiveDoneConfirmation) async {
    guard let board, archiveDoneConfirmation != nil else { return }
    isArchivingDone = true
    defer { isArchivingDone = false }
    archiveDoneError = nil
    guard
      let result = await writeLedger({
        try board.archiveAllDone(expectedCount: UInt64(confirmed.count), taskIds: confirmed.taskIDs)
      })
    else { return }
    if case .failure(let error) = result {
      archiveDoneError = Self.message(for: error)
    }
    await refresh()
  }

  func setAutoArchive(days: UInt32?) {
    archivesDoneTasks = days != nil
    board?.setAutoArchiveDays(days: days)
  }

  func archiveDone() async {
    guard let board else { return }
    let previous = autoArchivePass
    let pass = Task {
      _ = await previous?.value
      return (try? await writeLedger({ try board.autoArchiveDone() })?.get()) ?? 0
    }
    autoArchivePass = pass
    if await pass.value > 0, !shuttingDown { await refresh() }
  }

  private func actionTarget(_ clicked: String?) -> String? {
    guard draft == nil, canActOnDetail, let openTaskID, clicked == nil || clicked == openTaskID
    else { return nil }
    return openTaskID
  }

  /// Holds quitting until the board was read again, because the reminders that macOS keeps while Kanban is not running
  /// come from that board.
  @discardableResult
  private func updateOpenTask(
    _ taskID: String, _ write: @escaping @Sendable (Board, String) throws -> String
  ) async -> Bool {
    guard let board else {
      detailActionError = "The board is not available."
      return false
    }
    guard !isSavingDetail else { return false }
    isSavingDetail = true
    quitHolds += 1
    defer {
      isSavingDetail = false
      releaseQuit()
    }
    detailActionError = nil
    guard let result = await writeLedger({ try write(board, taskID) }) else { return false }
    switch result {
    case .success:
      await refresh()
      return true
    case .failure(let error):
      await actionFailed(error, on: taskID)
      return false
    }
  }

  private func actionFailed(_ error: any Error, on taskID: String) async {
    let message = Self.message(for: error)
    let shown = openTaskID == taskID ? message : "\(taskID) was not updated: \(message)"
    detailActionError = shown
    announce(shown)
    if case .NotFound = error as? BoardError { await refresh() }
  }

  private func endDetailEditing() {
    draft = nil
    detailActionError = nil
  }

  public func select(_ taskID: String) {
    navigate {
      selectedTaskID = taskID
      shownSection = .board
    }
  }

  public func open(_ taskID: String) async {
    await open(.task(taskID))
  }

  public func open(_ target: DetailTarget) async {
    await open(target, selectingIn: nil)
  }

  private func open(_ target: DetailTarget, selectingIn list: SessionListKind?) async {
    // Before `navigate` records the page, so Back returns to it with the opened row selected.
    if openDetail == nil { selectOnPage(target) }
    // Opening the detail that is already open, as from a notification, is a visit too.
    visitMarked = false
    navigate {
      selectOnPage(target)
      show(target, cached: nil)
    }
    if let list, case .session(let key) = target {
      sessionSelection = RowSelection(key, in: sessionRows(list)).map { SessionSelection(list: list, rows: $0) }
    }
    await loadOpenDetail()
    markVisit()
  }

  public func closeDetail() {
    navigate { hideDetail() }
  }

  func listSelection(on list: ListPage) -> DetailTarget? {
    selection(on: list)?.target
  }

  func selection(on list: ListPage) -> ListSelection? {
    shownSection.listPage == list ? listSelection : nil
  }

  /// Sets the selection directly, because `select` would add a history page.
  func moveCursor(_ move: CursorMove) {
    sessionSelection = nil
    if let list = page.listPage {
      listSelection = ListSelection.target(move, from: listSelection, in: listRows(list))
    } else if page == .board, let target = shownBoard?.cursorTarget(move, from: selectedTaskID) {
      selectedTaskID = target
    }
  }

  func extendSelection(_ move: CursorMove) {
    guard let list = page.listPage, list.selectsSeveralRows else { return moveCursor(move) }
    sessionSelection = nil
    listSelection = ListSelection.extending(move, from: listSelection, in: listRows(list))
  }

  func click(_ target: DetailTarget, _ click: RowClick) async {
    guard let list = page.listPage, list.selectsSeveralRows, click != .open else { return await open(target) }
    let rows = listRows(list)
    sessionSelection = nil
    listSelection =
      if click == .toggle {
        listSelection.map { $0.toggling(target, in: rows) } ?? ListSelection(target, in: rows)
      } else {
        ListSelection.extending(listSelection, to: target, in: rows)
      }
  }

  func click(session key: String, in list: SessionListKind, _ click: RowClick) async {
    guard click != .open else { return await open(.session(key), selectingIn: list) }
    let rows = sessionRows(list)
    let current =
      sessionSelection?.list == list
      ? sessionSelection?.rows : openSessionKey.flatMap { RowSelection($0, in: rows) }
    let selected =
      if click == .toggle {
        current.map { $0.toggling(key, in: rows) } ?? RowSelection(key, in: rows)
      } else {
        RowSelection.extending(current, to: key, in: rows)
      }
    sessionSelection = selected.map { SessionSelection(list: list, rows: $0) }
    listSelection = listSelection?.single
  }

  func pickedSessions(in list: SessionListKind) -> Set<String> {
    guard let sessionSelection, sessionSelection.list == list, sessionSelection.isPicked(open: openSessionKey) else {
      return []
    }
    return sessionSelection.rows.rows
  }

  func clearPickedRows() -> Bool {
    if let sessionSelection, sessionSelection.isPicked(open: openSessionKey) {
      self.sessionSelection = nil
      return true
    }
    guard page.listPage != nil, let listSelection, listSelection.isMultiple else { return false }
    self.listSelection = listSelection.single
    return true
  }

  func dismissSelectedSessions() {
    if let sessionSelection {
      guard sessionSelection.list == .unassigned else { return }
      let keys = sessionSelection.rows.ordered(in: sessionRows(.unassigned))
      if keys.allSatisfy(canDismiss) { dismiss(sessions: keys) }
    } else if let key = openSessionKey {
      if canDismiss(key) { dismiss(sessions: [key]) }
    } else if page == .catchUp, let listSelection {
      let keys = listSelection.ordered(in: listRows(.catchUp)).compactMap(\.sessionKey)
      guard keys.count == listSelection.rows.count, keys.allSatisfy(canDismiss) else { return }
      dismiss(sessions: keys, onCatchUp: true)
    }
  }

  @discardableResult
  func clearSelection() -> Bool {
    let drawn = cursorTarget != nil
    selectOnPage(nil)
    return drawn
  }

  private func selectOnPage(_ target: DetailTarget?) {
    if let list = shownSection.listPage {
      listSelection = target.flatMap { ListSelection($0, in: listRows(list)) }
    } else if case .task(let taskID) = target {
      selectedTaskID = taskID
    } else {
      selectedTaskID = nil
    }
  }

  func scrollHalfPage(_ direction: HalfPage) {
    halfPagePresses.append(direction)
  }

  func openCursor() async {
    guard !pagesCovered else { return }
    if let sessionSelection, sessionSelection.isPicked(open: openSessionKey) {
      guard !sessionSelection.rows.isMultiple else { return }
      return await open(.session(sessionSelection.rows.target), selectingIn: sessionSelection.list)
    }
    guard page.listPage == nil || listSelection?.isMultiple != true, let target = cursorTarget else { return }
    await open(target)
  }

  private var cursorTarget: DetailTarget? {
    if let list = page.listPage {
      guard let target = listSelection?.target, listRows(list).contains(target) else { return nil }
      return target
    }
    guard page == .board, let selectedTaskID, shownBoard?.drawsCard(selectedTaskID) == true else { return nil }
    return .task(selectedTaskID)
  }

  private func listRows(_ list: ListPage) -> [DetailTarget] {
    projection(for: list)?.listOrder(list, showingArchived: showsArchivedTasks) ?? []
  }

  func projection(for list: ListPage) -> BoardProjection? {
    list == .needsYou ? projection : scoped
  }

  func projection(for surface: FilingSurface) -> BoardProjection? {
    surface == .popover ? projection : scoped
  }

  private func resolveListSelection() {
    guard let list = shownSection.listPage, let listSelection else { return }
    let resolved = listSelection.resolved(in: listRows(list))
    if resolved != listSelection { self.listSelection = resolved }
  }

  func sessionRows(_ list: SessionListKind) -> [String] {
    guard isExpanded(list) else { return [] }
    return sessions(in: list, everyProject: false)
  }

  func resolveSessionSelection() {
    guard let sessionSelection else { return }
    let resolved = sessionSelection.rows.keeping(sessionRows(sessionSelection.list))
    if resolved != sessionSelection.rows {
      self.sessionSelection = resolved.map { SessionSelection(list: sessionSelection.list, rows: $0) }
    }
  }

  private var openSessionKey: String? {
    if case .session(let key) = openDetail { key } else { nil }
  }

  private var shownBoard: BoardProjection? { phase == .ready ? scoped : nil }

  @discardableResult
  public func goBack(animated: Bool = true) -> Task<Void, Never>? {
    guard let target = backHistory.popLast() else { return nil }
    let left = entry()
    forwardHistory.append(left)
    return restore(target, turn: animated ? .back : nil, from: left)
  }

  @discardableResult
  public func goForward(animated: Bool = true) -> Task<Void, Never>? {
    guard let target = forwardHistory.popLast() else { return nil }
    let left = entry()
    backHistory.append(left)
    return restore(target, turn: animated ? .forward : nil, from: left)
  }

  func stepHistory(_ direction: PageDirection, fromSwipe: Bool) {
    guard !fromSwipe || pageTurn == nil else { return }
    switch direction {
    case .back: goBack(animated: !fromSwipe)
    case .forward: goForward(animated: !fromSwipe)
    }
  }

  func finishPageTurn(_ id: Int) {
    if pageTurn?.id == id { pageTurn = nil }
  }

  func setPagePresentationActive(_ active: Bool) {
    if active != presentsPages { sessionSelection = nil }
    if openDetail == nil, active != presentsPages { selectOnPage(nil) }
    if active {
      presentsPages = true
      markVisit()
    } else {
      leaveDetail()
      presentsPages = false
      pageTurn = nil
    }
  }

  func detailPage(for taskID: String, revealing: HistoryEntry? = nil) -> DetailPage<TaskDetail, TaskView> {
    page(of: .task(taskID), revealing: revealing, partial: projection?.task(taskID), read: \.taskDetail)
  }

  func sessionPage(for key: String, revealing: HistoryEntry? = nil) -> DetailPage<SessionDetail, SessionView> {
    page(of: .session(key), revealing: revealing, partial: projection?.session(key)?.view, read: \.sessionDetail)
  }

  private func page<Loaded, Partial>(
    of target: DetailTarget, revealing: HistoryEntry?, partial: Partial?, read: (LoadedDetail) -> Loaded?
  ) -> DetailPage<Loaded, Partial> {
    if let revealing {
      if let cached = revealing.detail.flatMap(read) { return .loaded(cached) }
    } else if openDetail == target {
      if let loaded = loadedDetail.flatMap(read) { return .loaded(loaded) }
      if let detailError { return .failed(detailError) }
    }
    return partial.map(DetailPage.partial) ?? .loading
  }

  private func entry() -> HistoryEntry {
    HistoryEntry(
      section: shownSection, openDetail: openDetail, selectedTaskID: selectedTaskID,
      listSelection: shownSection.listPage == nil ? nil : listSelection,
      detail: loadedDetail?.target == openDetail ? loadedDetail : nil, scroll: scroll)
  }

  private func navigate(_ change: () -> Void) {
    let left = entry()
    change()
    guard left.page != page else { return }
    advanceNavigation(turn: nil, from: left)
    backHistory.append(left)
    if backHistory.count > Self.historyLimit { backHistory.removeFirst() }
    forwardHistory.removeAll()
    scroll = scroll.filter { !$0.key.belongsToDetail }
  }

  private func restore(
    _ target: HistoryEntry, turn: PageDirection?, from left: HistoryEntry
  ) -> Task<Void, Never>? {
    advanceNavigation(turn: target.page == left.page ? nil : turn, from: left)
    shownSection = target.section
    selectedTaskID = target.selectedTaskID
    listSelection = target.section.listPage.flatMap { target.listSelection?.resolved(in: listRows($0)) }
    let restored = target.page.scrollKeys
    scroll = scroll.filter { !$0.key.belongsToDetail && !restored.contains($0.key) }
      .merging(target.scroll.filter { restored.contains($0.key) }) { _, saved in saved }
    guard let opened = target.openDetail else {
      hideDetail()
      return nil
    }
    show(opened, cached: target.detail)
    return Task { await loadOpenDetail() }
  }

  private func advanceNavigation(turn: PageDirection?, from left: HistoryEntry) {
    navigation += 1
    sessionSelection = nil
    shortcutsOpen = false
    if presentsPages, let turn {
      pageTurn = PageTurn(id: navigation, direction: turn, from: left, replacing: pageTurn)
    } else {
      pageTurn = nil
    }
  }

  private func show(_ target: DetailTarget, cached: LoadedDetail?) {
    guard openDetail != target else { return }
    leaveDetail()
    endDetailEditing()
    detailWasRead = false
    openDetail = target
    detailOpenedOutsideScope = !inScope(target)
    if loadedDetail?.target != target { loadedDetail = cached?.target == target ? cached : nil }
    detailError = nil
    loadedKey = nil
  }

  private func hideDetail() {
    leaveDetail()
    endDetailEditing()
    detailWasRead = false
    detailOpenedOutsideScope = false
    detailGeneration += 1
    openDetail = nil
    loadedDetail = nil
    detailError = nil
    loadedKey = nil
    liveDetailLoad = nil
  }

  private var marksOnScreen: [SeenMark]? {
    guard presentsPages, detailWasRead, let loadedDetail, loadedDetail.target == openDetail else { return nil }
    return loadedDetail.unseen
  }

  /// Marks once per visit: the user may have walked away from the open page, so later reads mark nothing until they
  /// leave it.
  private func markVisit() {
    guard !visitMarked, let marks = marksOnScreen else { return }
    visitMarked = true
    Task { await markSeen(marks) }
  }

  private func leaveDetail() {
    if let marks = marksOnScreen { Task { await markSeen(marks) } }
    visitMarked = false
  }

  func markSeen(_ marks: [SeenMark]) async {
    guard let board, !marks.isEmpty, let result = await writeLedger({ try board.markSeen(marks: marks) }) else { return }
    switch result {
    case .success(let revision):
      markSeenError = nil
      if let revision, isLive { await waitForRevision(revision) } else { await refresh() }
    case .failure(let error):
      markSeenError = Self.message(for: error)
    }
  }

  private func loadOpenDetail() async {
    if isLive {
      let visit = navigation
      await ensureLiveDetail()
      guard !isLive, navigation == visit, !shuttingDown, !detailWasRead, detailError == nil
      else { return }
    }
    if await loadDetail() { await refresh() }
  }

  public func openNeighbor(_ offset: Int) async {
    let pressedOn = navigation
    var attempts = 0
    while !detailMatchesBoard, attempts < 3 {
      attempts += 1
      let live = isLive
      if live {
        await ensureLiveDetail()
      } else {
        await refresh()
      }
      guard navigation == pressedOn else { return }
      if !live { break }
    }
    // An edit or overlay can open while this press waits for a read.
    guard draft == nil, !pagesCovered, detailMatchesBoard, let openDetail else { return }
    let targets = neighbors(of: openDetail)
    guard let index = targets.firstIndex(of: openDetail), targets.indices.contains(index + offset)
    else { return }
    await moveDetail(to: targets[index + offset])
  }

  private func neighbors(of target: DetailTarget) -> [DetailTarget] {
    let everyProject = walksEveryProject(from: target)
    switch target {
    case .task(let taskID):
      guard let shown = everyProject ? projection : scoped, let column = shown.column(of: taskID) else { return [] }
      return shown.navigableCards(in: column).map { .task($0.id) }
    case .session(let key):
      guard let list = sessionList(of: key) else { return [] }
      return sessions(in: list, everyProject: everyProject).map { .session($0) }
    }
  }

  /// Stays true until the detail closes, so that a step into the chosen project and back returns to a detail outside
  /// it.
  private func walksEveryProject(from target: DetailTarget) -> Bool {
    detailOpenedOutsideScope || !inScope(target)
  }

  private func inScope(_ target: DetailTarget) -> Bool {
    switch target {
    case .task(let taskID): scoped?.column(of: taskID) != nil
    case .session(let key): sessionList(of: key).map { sessions(in: $0, everyProject: false).contains(key) } ?? true
    }
  }

  private func sessionList(of key: String) -> SessionListKind? {
    switch projection?.session(key)?.place {
    case .unassigned: .unassigned
    case .dismissed: .dismissed
    case .task, nil: nil
    }
  }

  private func sessions(in list: SessionListKind, everyProject: Bool) -> [String] {
    guard let shown = everyProject ? projection : scoped else { return [] }
    return (list == .unassigned ? shown.unassigned : shown.dismissed).map(\.id)
  }

  /// Replaces the open detail without `navigate`, because J and K add no history page.
  private func moveDetail(to target: DetailTarget) async {
    let openedOutsideScope = detailOpenedOutsideScope
    navigation += 1
    sessionSelection = nil
    pageTurn = nil
    selectOnPage(target)
    show(target, cached: nil)
    detailOpenedOutsideScope = openedOutsideScope
    scroll = scroll.filter { !$0.key.belongsToDetail }
    await loadOpenDetail()
  }

  /// Returns true when the logs changed between the two reads, so the board is behind.
  @discardableResult
  private func loadDetail() async -> Bool {
    guard let board, let target = openDetail, !isLive else { return false }
    detailGeneration += 1
    let generation = detailGeneration
    let readEpoch = epoch
    func isCurrentRead() -> Bool {
      epoch == readEpoch && !isLive && generation == detailGeneration && openDetail == target
    }
    if let nativeStop {
      await nativeStop.value
      guard isCurrentRead() else { return false }
    }
    let directory = explicitDirectory
    let read = readDetail
    let result = await runBlocking {
      Result {
        if let directory {
          try DataDirectory.require(directory)
        }
        return try read(board, target)
      }
    }
    guard isCurrentRead() else { return false }
    switch result {
    case .success(let loaded):
      loadedDetail = loaded
      detailError = nil
      detailWasRead = true
      markVisit()
      return boardHasOpenDetail && !detailMatchesBoard
    case .failure(let error):
      loadedDetail = nil
      detailWasRead = false
      detailError = Self.message(for: error)
      return false
    }
  }

  /// Live, the detail must come from the revision on screen. Pulled, the two reads can differ,
  /// so only the place J and K navigate from matters.
  private var detailMatchesBoard: Bool {
    guard let openDetail else { return true }
    if isLive {
      return loadedKey == DetailKey(target: openDetail, revision: appliedRevision)
    }
    guard let loadedDetail, loadedDetail.target == openDetail else { return true }
    switch loadedDetail {
    case .task(let detail):
      let detailColumn = detail.task.archivedMs == nil ? BoardColumn(rollup: detail.task.rollup) : nil
      return projection?.column(of: detail.task.id) == detailColumn
    case .session(let detail):
      return projection?.session(detail.session.key)?.place == detail.place
    }
  }

  private var boardHasOpenDetail: Bool {
    switch openDetail {
    case .task(let taskID): projection?.task(taskID) != nil
    case .session(let key): projection?.session(key) != nil
    case nil: false
    }
  }

  private func finish(_ result: Result<String, any Error>) async -> ActionOutcome {
    switch result {
    case .success(let taskID):
      navigate { hideDetail() }
      await refresh()
      select(taskID)
      return .created(taskID: taskID)
    case .failure(let error):
      let message: String
      switch error as? BoardError {
      case .Conflict(_, let taskID):
        message = "Already assigned to \(taskID)"
        await refresh()
      case .NotFound:
        message = "This session no longer exists"
        await refresh()
      default:
        message = Self.message(for: error)
      }
      return .failed(message)
    }
  }

  public nonisolated static func message(for error: any Error) -> String {
    if let error = error as? DirectoryUnavailable { return error.message }
    guard let error = error as? BoardError else { return error.localizedDescription }
    switch error {
    case .Io(let path, let message): return "\(message) (\(path))"
    case .NotFound(let message), .Invalid(let message), .Unavailable(let message),
      .RefreshTimedOut(let message):
      return message
    case .Ambiguous(let message, _), .Conflict(let message, _):
      return message
    case .Superseded:
      return "The board changed while this was loading."
    }
  }
}

struct ProjectsError: Error, Equatable {
  let message: String

  init(_ message: String) { self.message = message }
}

extension Result {
  var failure: Failure? {
    if case .failure(let error) = self { error } else { nil }
  }
}

/// An explicit data directory went missing. Writing anyway would make Rust create it.
struct DirectoryUnavailable: Error {
  let message: String

  static func check(_ directory: String?) throws {
    guard let directory else { return }
    do {
      try DataDirectory.require(directory)
    } catch {
      throw DirectoryUnavailable(message: BoardModel.message(for: error))
    }
  }
}

public enum DataDirectory {
  public static func require(_ path: String) throws {
    var info = stat()
    guard stat(path, &info) == 0 else {
      let code = errno
      if code == ENOENT || code == ENOTDIR {
        throw BoardError.NotFound(message: "data directory does not exist: \(path)")
      }
      throw BoardError.Io(path: path, message: String(cString: strerror(code)))
    }
    guard info.st_mode & mode_t(S_IFMT) == mode_t(S_IFDIR) else {
      throw BoardError.Invalid(message: "data path is not a directory: \(path)")
    }
  }
}
