import Foundation
import KanbanBindings

public enum PaletteAction: Hashable, Sendable {
  case openTask(String)
  case copyResumeCommand(String), copyHandoff(String)
  case showSection(BoardSection)
  case newTask, refresh, keyboardShortcuts, goBack, goForward
  case markDone(String), reopen(String)
  case archive(String), unarchive(String)
  case pin(String), unpin(String)
  case snooze(String, SnoozePreset), endSnooze(String)
  case openIssue(LinkedIssue)
  case linkIssue(String), unlinkIssue(String)
  case linkSuggestedIssue(String, key: String), declineSuggestedIssue(String, key: String)
  case markAllSeen([SeenMark])
  case dismissEndedSessions([String])
  /// Nil shows all projects.
  case showScope(BoardScope?)
  case setFavorite(projectID: String, Bool)
}

/// In the order the palette lists them.
public enum PaletteSection: CaseIterable, Hashable, Sendable {
  case scopes, branches, tasks, actions

  public var title: String {
    switch self {
    case .scopes: "Show on the board"
    case .branches: "Branches"
    case .tasks: "Tasks"
    case .actions: "Actions"
    }
  }
}

public struct PaletteEntry: Identifiable, Hashable, Sendable {
  public enum Kind: Hashable, Sendable {
    case task(id: String, status: StatusKind, resumeCommand: String?, issue: LinkedIssue? = nil)
    case action(shortcut: KeyAction?)
    /// A project or repository. `detail` says which.
    case scope(detail: String)
    /// A branch a session of the task recorded.
    case branch(detail: String)
  }

  /// Stable across board updates, so the selection survives a live refresh.
  public let id: String
  public let title: String
  public let kind: Kind
  public let action: PaletteAction
  public var searchOnly = false
  /// Other words that find the entry, such as a repository's folder or a project's repositories. The row names the
  /// one that matched when its title does not.
  public var keywords: [Keyword] = []

  public struct Keyword: Hashable, Sendable {
    let text: String
    /// How the row names it.
    let shown: String
    /// A folder matches only a query with a slash, because the folders share their first components, such as `src`.
    var isFolder = false

    func matches(_ query: String) -> Bool {
      (!isFolder || query.contains("/")) && PaletteSearch.contains(text, query)
    }
  }

  public var section: PaletteSection {
    switch kind {
    case .task: .tasks
    case .action: .actions
    case .scope: .scopes
    case .branch: .branches
    }
  }

  /// The detail the row shows for `query`.
  func detail(for query: String) -> String? {
    let base: String
    switch kind {
    case .scope(let detail), .branch(let detail): base = detail
    case .task, .action: return nil
    }
    let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !query.isEmpty, !PaletteSearch.contains(title, query),
      let keyword = keywords.first(where: { $0.matches(query) })
    else { return base }
    return "\(base) · \(keyword.shown)"
  }

  public var taskID: String? {
    if case .task(let id, _, _, _) = kind { id } else { nil }
  }

  /// Nil for other entries than a task with an issue.
  var issue: LinkedIssue? {
    if case .task(_, _, _, let issue) = kind { issue } else { nil }
  }

  /// What ⌘Return runs on this row.
  public var alternateAction: PaletteAction? {
    guard case .task(_, _, let command?, _) = kind else { return nil }
    return .copyResumeCommand(command)
  }

  /// The status glyph is hidden from VoiceOver, so the label names the status.
  public var accessibilityLabel: String {
    switch kind {
    case .task(let id, let status, _, let issue):
      ([title, id, status.name]
        + (issue.map { ["\($0.system.name) issue \($0.key)", $0.status].compactMap(\.self) } ?? []))
        .joined(separator: ", ")
    case .action: title
    case .scope(let detail), .branch(let detail): [title, detail].joined(separator: ", ")
    }
  }

  static func task(
    _ id: String, title: String, status: StatusKind, resumeCommand: String?, issue: LinkedIssue? = nil
  ) -> Self {
    Self(
      id: "task:\(id)", title: title, kind: .task(id: id, status: status, resumeCommand: resumeCommand, issue: issue),
      action: .openTask(id))
  }

  static func command(_ id: String, _ title: String, keyAction: KeyAction? = nil, _ action: PaletteAction) -> Self {
    Self(id: "command:\(id)", title: title, kind: .action(shortcut: keyAction), action: action)
  }

  static func section(_ section: BoardSection) -> Self {
    Self(
      id: "section:\(section)", title: "Go to \(section.title)", kind: .action(shortcut: section.keyAction),
      action: .showSection(section))
  }
}

/// Section headers are not rows, so the selection never lands on one.
struct PaletteResults: Equatable {
  struct Section: Equatable {
    let kind: PaletteSection
    let entries: [PaletteEntry]
  }

  let sections: [Section]
  /// The row that matches the query best, a task on a tie, since the sections put tasks below projects and branches.
  private let bestID: String?

  init(query: String, entries: [PaletteEntry]) {
    let ranked = PaletteSection.allCases.map { kind in
      (kind, PaletteSearch.ranked(for: query, in: entries.filter { $0.section == kind }))
    }
    sections = ranked.compactMap { kind, matches in
      matches.isEmpty ? nil : Section(kind: kind, entries: matches.map(\.entry))
    }
    let matches = ranked.flatMap(\.1)
    let best = matches.compactMap(\.match).min()
    let top = matches.filter { $0.match == best }.map(\.entry)
    bestID = (top.first { $0.section == .tasks } ?? top.first)?.id
  }

  var rows: [PaletteEntry] { sections.flatMap(\.entries) }

  /// The best match stands in only until the user selects a row. A selected row that a live update takes out of the
  /// list leaves no selection, so Return and ⌘Return never run a row the user did not select.
  func selection(_ id: String?) -> PaletteEntry? {
    rows.first { $0.id == (id ?? bestID) }
  }

  func id(movingFrom id: String?, by step: Int) -> String? {
    let rows = rows
    guard let selected = selection(id), let index = rows.firstIndex(of: selected) else { return rows.first?.id }
    return rows[min(max(index + step, 0), rows.count - 1)].id
  }
}

enum PaletteSearch {
  /// How well an entry matches, best first.
  enum Match: Int, CaseIterable, Comparable {
    case id, prefix, wordStart, substring, subsequence

    static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }
  }

  static func results(for query: String, in entries: [PaletteEntry]) -> [PaletteEntry] {
    ranked(for: query, in: entries).map(\.entry)
  }

  /// Best match first. An empty query lists the entries that show without one, unranked.
  static func ranked(for query: String, in entries: [PaletteEntry]) -> [(entry: PaletteEntry, match: Match?)] {
    let query = folded(query.trimmingCharacters(in: .whitespacesAndNewlines))
    guard !query.isEmpty else { return entries.filter { !$0.searchOnly }.map { ($0, nil) } }
    let matched = entries.compactMap { entry in match(entry, query).map { (entry: entry, match: Match?.some($0)) } }
    return Match.allCases.flatMap { tier in matched.filter { $0.match == tier } }
  }

  private static func match(_ entry: PaletteEntry, _ query: String) -> Match? {
    let taskID = entry.taskID.map(folded)
    if let taskID, taskID == query || taskID.split(separator: "-").last == Substring(query) { return .id }
    let issueKey = entry.issue.map { folded($0.key) }
    if issueKey == query { return .id }
    let title = folded(entry.title)
    let starts = title.ranges(of: query).map(\.lowerBound)
    if starts.first == title.startIndex { return .prefix }
    if starts.contains(where: { !title[title.index(before: $0)].isLetterOrNumber })
      || issueKey.map({ startsWord(query, in: $0) }) == true
    {
      return .wordStart
    }
    if !starts.isEmpty || taskID?.contains(query) == true || issueKey?.contains(query) == true
      || entry.issue?.values.map({ folded($0.title).contains(query) }) == true
      || entry.keywords.contains(where: { $0.matches(query) })
    {
      return .substring
    }
    if isSubsequence(query, of: title) || taskID.map({ isSubsequence(query, of: $0) }) == true {
      return .subsequence
    }
    return nil
  }

  private static func startsWord(_ query: String, in text: String) -> Bool {
    text.ranges(of: query).contains {
      $0.lowerBound == text.startIndex || !text[text.index(before: $0.lowerBound)].isLetterOrNumber
    }
  }

  static func contains(_ text: String, _ query: String) -> Bool {
    folded(text).contains(folded(query))
  }

  /// Case folding, unlike lowercasing, also matches letters with several lowercase forms, such as
  /// the Greek final sigma.
  private static func folded(_ text: String) -> String {
    text.folding(options: .caseInsensitive, locale: nil)
  }

  private static func isSubsequence(_ query: String, of text: String) -> Bool {
    var remaining = text[...]
    for character in query {
      guard let found = remaining.firstIndex(of: character) else { return false }
      remaining = remaining[remaining.index(after: found)...]
    }
    return true
  }
}

extension Character {
  fileprivate var isLetterOrNumber: Bool { isLetter || isNumber }
}

extension BoardModel {
  static let paletteTaskLimit = 5
  private static let paletteSnoozes: [(id: String, title: String, preset: SnoozePreset)] = [
    ("snoozeOneHour", "Snooze for 1 hour", .oneHour),
    ("snoozeTomorrow", "Snooze until tomorrow", .tomorrow),
    ("snoozeNextWeek", "Snooze until next week", .nextWeek),
  ]

  public var paletteEntries: [PaletteEntry] {
    let underPalette = taskUnderPalette
    func resumeCommand(_ taskID: String, _ own: String?) -> String? {
      taskID == underPalette?.id ? underPalette?.resumeCommand : own
    }
    var entries = (projection?.assignableTasks ?? []).pinnedFirst(\.pinned).map { card in
      PaletteEntry.task(
        card.id, title: card.title, status: card.column.status,
        resumeCommand: resumeCommand(card.id, card.resumeCommand), issue: card.issue)
    }
    entries += (projection?.doneTasks ?? []).map { task in
      PaletteEntry.task(
        task.id, title: task.title, status: .done, resumeCommand: resumeCommand(task.id, task.resumeCommand),
        issue: task.issue.map(LinkedIssue.init))
    }
    for index in entries.indices.dropFirst(Self.paletteTaskLimit) {
      entries[index].searchOnly = true
    }
    if draft == nil, canActOnDetail, let task = detail?.task {
      if task.status == .done {
        entries.append(.command("reopen", "Reopen", .reopen(task.id)))
        entries.append(
          task.archivedMs == nil
            ? .command("archive", "Archive", .archive(task.id))
            : .command("unarchive", "Unarchive", .unarchive(task.id)))
      } else {
        entries.append(.command("markDone", "Mark done", .markDone(task.id)))
      }
    }
    if let handoff {
      entries.append(.command("copyHandoff", "Copy handoff", .copyHandoff(handoff)))
    }
    if let command = underPalette?.resumeCommand {
      entries.append(.command("copyResumeCommand", "Copy resume command", .copyResumeCommand(command)))
    }
    if draft == nil, let task = underPalette, task.status != .done {
      entries.append(
        task.pinned ? .command("pin", "Unpin", .unpin(task.id)) : .command("pin", "Pin", .pin(task.id)))
      if task.snoozedUntilMs != nil {
        entries.append(.command("endSnooze", "End snooze", .endSnooze(task.id)))
      }
      for (id, title, preset) in Self.paletteSnoozes {
        entries.append(.command(id, title, .snooze(task.id, preset)))
      }
    }
    if let task = underPalette {
      let issue = task.issue.map(LinkedIssue.init)
      if let issue, issue.page != nil {
        entries.append(.command("openIssue", issue.openTitle, .openIssue(issue)))
      }
      if draft == nil {
        if let issue {
          entries.append(.command("unlinkIssue", "Unlink \(issue.key) from \(task.id)", .unlinkIssue(task.id)))
        } else if let suggestion = task.suggestion {
          let key = suggestion.key
          entries.append(
            .command(
              "linkSuggestedIssue", suggestion.linkTitle(for: task.id), .linkSuggestedIssue(task.id, key: key)))
          let decline = "Don’t suggest \(key) for \(task.id)"
          entries.append(.command("declineSuggestedIssue", decline, .declineSuggestedIssue(task.id, key: key)))
        }
        entries.append(.command("linkIssue", "Link Issue…", .linkIssue(task.id)))
      }
    }
    if page == .catchUp, let marks = scoped?.catchUpMarks, !marks.isEmpty {
      entries.append(.command("markAllSeen", "Mark All as Seen", .markAllSeen(marks)))
    }
    let dismissEnded = action(for: .unassigned)
    if !dismissEnded.sessions.isEmpty {
      entries.append(
        .command("dismissEndedSessions", "Dismiss Ended Sessions", .dismissEndedSessions(dismissEnded.sessions)))
    }
    if let index = projection?.index {
      entries += scopeEntries(index) + branchEntries(index) + favoriteEntries(index)
    }
    entries.append(.command("newTask", "New Task", keyAction: .newTask, .newTask))
    entries.append(.command("refresh", "Refresh", keyAction: .refresh, .refresh))
    entries.append(.command("keyboardShortcuts", "Keyboard Shortcuts", .keyboardShortcuts))
    if canGoBack { entries.append(.command("goBack", "Back", keyAction: .back, .goBack)) }
    if canGoForward { entries.append(.command("goForward", "Forward", keyAction: .forward, .goForward)) }
    // An open detail covers its section, and Go to that section closes the detail.
    let sectionOnScreen = openDetail == nil ? section : nil
    entries += BoardSection.allCases.filter { $0 != sectionOnScreen }.map(PaletteEntry.section)
    return entries
  }

  private func scopeEntries(_ index: ProjectIndex) -> [PaletteEntry] {
    let all =
      scope == nil
      ? []
      : [
        PaletteEntry(
          id: "scope:all", title: "All projects", kind: .scope(detail: "Every project"), action: .showScope(nil),
          searchOnly: true)
      ]
    let projects = index.projects.map { project in
      let repositories = index.repositories(in: project.id)
      return PaletteEntry(
        id: "scope:project:\(project.id)", title: project.name, kind: .scope(detail: "Project"),
        action: .showScope(.project(id: project.id)), searchOnly: true,
        keywords: repositories.map { .init(text: $0.name, shown: "has \($0.name)") }
          + repositories.flatMap { repository in
            Self.folderForms(repository.folder).map { .init(text: $0, shown: "has \(repository.name)", isFolder: true) }
          })
    }
    let repositories = index.repositories.map { repository in
      let detail = repository.projectId.flatMap(index.project).map { "Repository in \($0.name)" }
      let folder = DetailProjection.abbreviatingHome(repository.folder)
      return PaletteEntry(
        id: "scope:repository:\(repository.id)", title: repository.name,
        kind: .scope(detail: detail ?? "Repository, not in a project"),
        action: .showScope(.repository(id: repository.id)), searchOnly: true,
        keywords: Self.folderForms(repository.folder).map { .init(text: $0, shown: folder, isFolder: true) })
    }
    return all + repositories + projects
  }

  /// The folder as the row shows it, with the home folder as `~`, and as a pasted path has it.
  private static func folderForms(_ folder: String) -> [String] {
    [DetailProjection.abbreviatingHome(folder), folder]
  }

  private func branchEntries(_ index: ProjectIndex) -> [PaletteEntry] {
    index.branches.map { branch in
      PaletteEntry(
        id: "branch:\(branch.taskID):\(branch.name)", title: branch.name,
        kind: .branch(detail: "\(branch.taskID) \(branch.taskTitle)"), action: .openTask(branch.taskID),
        searchOnly: true, keywords: branch.repositories.map { .init(text: $0, shown: $0) })
    }
  }

  private func favoriteEntries(_ index: ProjectIndex) -> [PaletteEntry] {
    index.projects.map { project in
      PaletteEntry(
        id: "command:favorite:\(project.id)",
        title: project.favorite ? "Remove \(project.name) from Favorites" : "Add \(project.name) to Favorites",
        kind: .action(shortcut: nil), action: .setFavorite(projectID: project.id, !project.favorite),
        searchOnly: true)
    }
  }

  /// In pull mode the open task's detail can be newer than the board, so it wins once read.
  private var taskUnderPalette: TaskView? {
    switch page {
    case .task(let taskID): detailReadThisVisit?.task ?? projection?.task(taskID)
    case .board: selectedTaskID.flatMap { projection?.task($0) }
    case .needsYou, .working, .waiting, .done, .catchUp, .session: nil
    }
  }

  public func perform(_ action: PaletteAction) async {
    paletteOpen = false
    switch action {
    case .openTask(let taskID): await open(taskID)
    case .copyResumeCommand(let text), .copyHandoff(let text): copyText(text)
    case .showSection(let section): self.section = section
    case .newTask: requestNewTask()
    case .refresh: await refreshWithIssues()
    case .keyboardShortcuts: shortcutsOpen = true
    case .goBack: await goBack()?.value
    case .goForward: await goForward()?.value
    case .markDone(let taskID): await markDone(on: taskID)
    case .reopen(let taskID): await reopen(on: taskID)
    case .archive(let taskID): await archive(on: taskID)
    case .unarchive(let taskID): await unarchive(on: taskID)
    case .pin(let taskID): await setPinned(true, on: taskID)
    case .unpin(let taskID): await setPinned(false, on: taskID)
    case .snooze(let taskID, let preset): await snooze(taskID, preset)
    case .endSnooze(let taskID): await endSnooze(of: taskID)
    case .openIssue(let issue): openIssue(issue)
    case .linkIssue(let taskID): requestLink(of: taskID)
    case .unlinkIssue(let taskID): await unlinkIssue(of: taskID)
    case .linkSuggestedIssue(let taskID, let key): await linkSuggestedIssue(key, to: taskID)
    case .declineSuggestedIssue(let taskID, let key): await declineSuggestedIssue(key, for: taskID)
    case .markAllSeen(let marks): await markSeen(marks)
    case .dismissEndedSessions(let sessionKeys): await dismissEnded(sessions: sessionKeys).value
    case .showScope(let scope): choose(scope)
    case .setFavorite(let projectID, let favorite):
      let name = projection?.index.project(projectID)?.name ?? "The project"
      noteFailure(await setFavorite(favorite, project: projectID), changing: name)
    }
  }
}
