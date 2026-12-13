import Foundation

public enum PaletteAction: Hashable, Sendable {
  case openTask(String)
  case showSection(BoardSection)
  case newTask, refresh, keyboardShortcuts, goBack, goForward
  case markDone(String), reopen(String)
  case archive(String), unarchive(String)
}

public struct PaletteEntry: Identifiable, Hashable, Sendable {
  /// Stable across board updates, so the selection survives a live refresh.
  public let id: String
  public let title: String
  /// The task ID; nil for commands.
  public let detail: String?
  public let status: StatusKind?
  public let shortcut: String?
  public let action: PaletteAction

  /// The status glyph is hidden from VoiceOver, so the label names the status.
  public var accessibilityLabel: String {
    [title, detail, status?.name].compactMap(\.self).joined(separator: ", ")
  }

  static func task(_ card: TaskCard) -> Self {
    Self(
      id: "task:\(card.id)", title: card.title, detail: card.id, status: card.column.status, shortcut: nil,
      action: .openTask(card.id))
  }

  static func command(_ id: String, _ title: String, shortcut: AppShortcut? = nil, _ action: PaletteAction) -> Self {
    Self(id: "command:\(id)", title: title, detail: nil, status: nil, shortcut: shortcut?.display, action: action)
  }

  static func section(_ section: BoardSection) -> Self {
    Self(
      id: "section:\(section)", title: "Go to \(section.title)", detail: nil, status: nil,
      shortcut: section.shortcut.display, action: .showSection(section))
  }
}

enum PaletteSearch {
  /// How well an entry matches, best first.
  private enum Match: CaseIterable {
    case id, prefix, wordStart, substring, subsequence
  }

  static func results(for query: String, in entries: [PaletteEntry]) -> [PaletteEntry] {
    let query = folded(query.trimmingCharacters(in: .whitespacesAndNewlines))
    guard !query.isEmpty else { return entries }
    let matched = entries.compactMap { entry in match(entry, query).map { (entry, $0) } }
    return Match.allCases.flatMap { tier in matched.filter { $0.1 == tier }.map(\.0) }
  }

  private static func match(_ entry: PaletteEntry, _ query: String) -> Match? {
    let detail = entry.detail.map(folded)
    if let detail, detail == query || detail.split(separator: "-").last == Substring(query) { return .id }
    let title = folded(entry.title)
    let starts = title.ranges(of: query).map(\.lowerBound)
    if starts.first == title.startIndex { return .prefix }
    if starts.contains(where: { !title[title.index(before: $0)].isLetterOrNumber }) { return .wordStart }
    if !starts.isEmpty || detail?.contains(query) == true { return .substring }
    if isSubsequence(query, of: title) || detail.map({ isSubsequence(query, of: $0) }) == true {
      return .subsequence
    }
    return nil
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
  public var paletteEntries: [PaletteEntry] {
    var entries: [PaletteEntry] = []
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
    entries.append(.command("newTask", "New Task", shortcut: .newTask, .newTask))
    entries.append(.command("refresh", "Refresh", shortcut: .refresh, .refresh))
    entries.append(.command("keyboardShortcuts", "Keyboard Shortcuts", .keyboardShortcuts))
    if canGoBack { entries.append(.command("goBack", "Back", shortcut: .back, .goBack)) }
    if canGoForward { entries.append(.command("goForward", "Forward", shortcut: .forward, .goForward)) }
    entries += BoardSection.allCases.filter { $0 != section }.map(PaletteEntry.section)
    if let projection {
      entries += (projection.assignableTasks + projection.doneCards).map(PaletteEntry.task)
    }
    return entries
  }

  public func perform(_ action: PaletteAction) async {
    paletteOpen = false
    switch action {
    case .openTask(let taskID): await open(taskID)
    case .showSection(let section): self.section = section
    case .newTask: newTaskRequested = true
    case .refresh: await refresh()
    case .keyboardShortcuts: shortcutsOpen = true
    case .goBack: await goBack()?.value
    case .goForward: await goForward()?.value
    case .markDone(let taskID): await markDone(on: taskID)
    case .reopen(let taskID): await reopen(on: taskID)
    case .archive(let taskID): await archive(on: taskID)
    case .unarchive(let taskID): await unarchive(on: taskID)
    }
  }
}
