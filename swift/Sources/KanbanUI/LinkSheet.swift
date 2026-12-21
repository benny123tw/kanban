import Foundation
import KanbanBindings
import Observation
import SwiftUI

/// The sheet that links a task to the issue the user types. It reads the issue first, so the user sees what they link.
@MainActor @Observable
final class LinkSheetModel: Identifiable {
  enum Preview {
    /// Nothing typed, or not yet for long enough to read it
    case empty
    case reading
    case failed(String, needsSettings: Bool)
    case issue(IssuePreview)
  }

  /// How long the text has to stay the same before it is read
  static let pause: Duration = .milliseconds(400)

  let taskID: String
  var text = "" {
    didSet { if Self.trimmed(text) != Self.trimmed(oldValue) { textChanged() } }
  }
  /// An answer from servers that have gone since shows nothing.
  var preview: Preview { shown.servers == servers ? shown.preview : .empty }
  private(set) var linking = false
  /// Why the link could not be saved
  private(set) var linkError: String?

  @ObservationIgnored private let board: BoardModel
  @ObservationIgnored private let sleep: @Sendable (Duration) async throws -> Void
  /// Counts the texts, so a result that comes after the next one is dropped.
  @ObservationIgnored private var generation = 0
  @ObservationIgnored private var waiting: Task<Void, Never>?
  @ObservationIgnored private var closed = false
  private var shown: (preview: Preview, servers: [String]) = (.empty, [])

  init(
    taskID: String, board: BoardModel,
    sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
  ) {
    self.taskID = taskID
    self.board = board
    self.sleep = sleep
  }

  /// The connected servers. A new token gets a new ID too.
  var servers: [String] { board.projection?.issueServers.map(\.id) ?? [] }

  var hasServer: Bool { !servers.isEmpty }

  /// What a link would do to the task's link
  var linkNote: String? {
    guard let linked = board.projection?.task(taskID)?.issue else { return nil }
    if case .issue(let issue) = preview, isLinked(issue) { return "\(taskID) is already linked to \(issue.key)." }
    return "The link replaces \(linked.key)."
  }

  var canLink: Bool {
    if case .issue(let issue) = preview { !linking && !closed && !isLinked(issue) } else { false }
  }

  /// Return links the issue on show. Without one it reads the text now, also again after a failure. True once the task
  /// is linked.
  func submit() async -> Bool {
    switch preview {
    case .issue: return await link()
    case .reading: return false
    case .empty, .failed:
      waiting?.cancel()
      await read()
      return false
    }
  }

  func link() async -> Bool {
    guard canLink, case .issue(let issue) = preview else { return false }
    linking = true
    linkError = await board.link(taskID, to: issue.read)
    linking = false
    if let linkError { board.announce(linkError) }
    return linkError == nil
  }

  /// Reads the text again, because what a server answered says nothing about another server or token.
  func serversChanged() { textChanged() }

  /// Drops a read that is still on its way.
  func close() {
    closed = true
    generation += 1
    waiting?.cancel()
    waiting = nil
  }

  private func textChanged() {
    generation += 1
    waiting?.cancel()
    waiting = nil
    show(.empty)
    linkError = nil
    guard !Self.trimmed(text).isEmpty, !closed else { return }
    waiting = Task { [weak self, sleep] in
      do { try await sleep(Self.pause) } catch { return }
      guard !Task.isCancelled else { return }
      await self?.read()
    }
  }

  private func read() async {
    waiting = nil
    let text = Self.trimmed(text)
    guard let service = board.issueService, hasServer, !text.isEmpty, !closed else { return }
    let (reading, servers) = (generation, servers)
    show(.reading)
    let result = await board.readLedger { try service.readIssue(text: text) }
    guard reading == generation else { return }
    // The keyboard stays in the field, so VoiceOver would say nothing about either result.
    switch result {
    case .success(let issue):
      show(.issue(issue), from: servers)
      let linked = isLinked(issue) ? ". \(taskID) is already linked to it." : ""
      board.announce([issue.key, issue.values.title, issue.values.status].joined(separator: ", ") + linked)
    case .failure(let error):
      let (message, needsSettings) = Self.failure(error)
      show(.failed(message, needsSettings: needsSettings), from: servers)
      board.announce(message)
    }
  }

  private func show(_ preview: Preview, from servers: [String]? = nil) {
    shown = (preview, servers ?? self.servers)
  }

  /// A link to it would write nothing.
  private func isLinked(_ issue: IssuePreview) -> Bool {
    guard let linked = board.projection?.task(taskID)?.issue else { return false }
    return linked.system == issue.system && linked.key.caseInsensitiveCompare(issue.key) == .orderedSame
  }

  private static func failure(_ error: any Error) -> (message: String, needsSettings: Bool) {
    switch error as? IssueReadError {
    case .Settings(let message): (message, true)
    case .Typed(let message), .Server(let message): (message, false)
    case nil: ((error as? DirectoryUnavailable)?.message ?? BoardModel.message(for: error), false)
    }
  }

  private static func trimmed(_ text: String) -> String {
    text.trimmingCharacters(in: .whitespacesAndNewlines)
  }
}

struct LinkSheet: View {
  let sheet: LinkSheetModel
  @Environment(\.dismiss) private var dismiss
  @Environment(\.openIssueSettings) private var openIssueSettings
  @FocusState private var focused: Bool

  var body: some View {
    @Bindable var sheet = sheet
    VStack(alignment: .leading, spacing: 8) {
      Text("Link \(sheet.taskID) to an issue")
        .font(Theme.Font.heading)
        .padding(.bottom, 6)
      SheetFieldLabel("Issue key or address")
      TextField("AUTH-123", text: $sheet.text)
        .sheetFieldStyle()
        .focused($focused)
        .reportsUndo(while: focused)
        .disabled(sheet.linking || !sheet.hasServer)
        .onSubmit(submit)
        .accessibilityLabel("Issue key or address")
      preview
        .frame(maxWidth: .infinity, minHeight: 56, alignment: .topLeading)
        .padding(.horizontal, 13)
        .padding(.vertical, 11)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).fill(Theme.field))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
        .padding(.top, 6)
      note("AUTH-123, acme/web#45, or a copied address all work.")
      if let linkNote = sheet.linkNote {
        note(linkNote)
      }
      if let error = sheet.linkError {
        note(error, Theme.blockedText)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Cancel") {
          sheet.close()
          dismiss()
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .keyboardShortcut(.cancelAction)
        .disabled(sheet.linking)
        Button("Link", action: submit)
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(!sheet.canLink)
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: ProjectSheet.width)
    .background(Theme.card)
    .interactiveDismissDisabled(sheet.linking)
    .onAppear { focused = true }
    // A field gives the keyboard up while it is disabled.
    .onChange(of: sheet.linking) { if !sheet.linking { focused = true } }
    .onChange(of: sheet.servers) {
      sheet.serversChanged()
      if sheet.hasServer { focused = true }
    }
    .onDisappear { sheet.close() }
  }

  @ViewBuilder private var preview: some View {
    if !sheet.hasServer {
      failure("Kanban isn’t connected to a Jira or Gitea server.", needsSettings: true, color: Theme.inkSecondary)
    } else {
      switch sheet.preview {
      case .empty:
        note("The issue shows here before you link it.")
      case .reading:
        HStack(spacing: 8) {
          ProgressView().controlSize(.small)
          note("Reading the issue…", Theme.inkSecondary)
        }
      case .failed(let message, let needsSettings):
        failure(message, needsSettings: needsSettings, color: Theme.blockedText)
      case .issue(let issue):
        VStack(alignment: .leading, spacing: 4) {
          HStack(spacing: 7) {
            Image(systemName: issue.system.symbol).font(.system(size: 11)).accessibilityLabel(issue.system.name)
            Text(issue.key).font(Theme.Font.title).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 8)
            IssueStatusTag(issue.values.status)
          }
          Text(issue.values.title)
            .font(Theme.Font.emptyBody)
            .foregroundStyle(Theme.inkBody)
            .lineLimit(3)
            .fixedSize(horizontal: false, vertical: true)
          note(issue.values.assignee ?? "No assignee")
        }
        .accessibilityElement(children: .combine)
      }
    }
  }

  private func failure(_ message: String, needsSettings: Bool, color: Color) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      note(message, color)
      if needsSettings, let openIssueSettings {
        Button("Open Settings…", action: openIssueSettings)
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
      }
    }
  }

  private func note(_ text: String, _ color: Color = Theme.inkTertiary) -> some View {
    Text(text)
      .font(Theme.Font.meta)
      .foregroundStyle(color)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func submit() {
    Task { if await sheet.submit() { dismiss() } }
  }
}
