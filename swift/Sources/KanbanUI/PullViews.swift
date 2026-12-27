import KanbanBindings
import Observation
import SwiftUI

/// SF Symbols has no glyph for a pull request, so this draws the one of the M6 mockups on a 16-point grid.
struct PullRequestGlyph: View {
  var size: CGFloat = 11

  var body: some View {
    Outline()
      .stroke(style: StrokeStyle(lineWidth: 1.3 * size / 13, lineCap: .round, lineJoin: .round))
      .frame(width: size, height: size)
      .accessibilityHidden(true)
  }

  private struct Outline: Shape {
    func path(in rect: CGRect) -> Path {
      let scale = rect.width / 16
      func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * scale, y: rect.minY + y * scale) }
      var path = Path()
      for (x, y) in [(4.5, 3.5), (4.5, 12.5), (11.5, 12.5)] {
        path.addEllipse(in: CGRect(x: rect.minX + (x - 1.6) * scale, y: rect.minY + (y - 1.6) * scale,
                                   width: 3.2 * scale, height: 3.2 * scale))
      }
      path.move(to: point(4.5, 5.1))
      path.addLine(to: point(4.5, 10.9))
      path.move(to: point(11.5, 10.9))
      path.addLine(to: point(11.5, 6.5))
      path.addArc(
        center: point(9.5, 6.5), radius: 2 * scale, startAngle: .zero, endAngle: .degrees(-90), clockwise: true)
      path.addLine(to: point(7.5, 4.5))
      path.move(to: point(8.8, 3.2))
      path.addLine(to: point(7.5, 4.5))
      path.addLine(to: point(8.8, 5.8))
      return path
    }
  }
}

struct FailedCheckMark: View {
  var size: CGFloat = 8

  var body: some View {
    Image(systemName: "xmark")
      .font(.system(size: size, weight: .bold))
      .foregroundStyle(Theme.blockedText)
      .accessibilityHidden(true)
  }
}

struct PullTag: View {
  let text: String
  let failed: Bool

  var body: some View {
    HStack(spacing: 4) {
      if failed { FailedCheckMark() }
      Text(text).lineLimit(1)
    }
    .font(Theme.Font.issueStatus)
    .foregroundStyle(Theme.inkBody)
    .padding(.horizontal, 6)
    .padding(.vertical, 2)
    .background(RoundedRectangle(cornerRadius: 4).fill(Theme.tagFill))
  }
}

struct CardPullLine: View {
  enum Fit: CaseIterable {
    case full, withoutCount, short
  }

  let pull: PullRequest
  let others: Int
  let now: UInt64
  let open: () -> Void
  @State private var hoveringKey = false

  var body: some View {
    HStack(spacing: 0) {
      ViewThatFits(in: .horizontal) {
        content(.full)
        content(.withoutCount)
        content(.short)
      }
      .layoutPriority(1)
      if let stale = pull.staleHover(now: now) {
        Spacer(minLength: 5)
        StaleGlyph().help(stale)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .accessibilityHidden(true)
  }

  /// `ViewThatFits` shows the last one even when it doesn't fit, so that one shortens its tag as an issue's line does.
  @ViewBuilder func content(_ fit: Fit) -> some View {
    switch fit {
    case .full:
      HStack(spacing: 7) {
        keyButton
        if others > 0 { count }
        tag(pull.tag)
      }
    case .withoutCount:
      HStack(spacing: 7) {
        keyButton
        tag(pull.tag)
      }
    case .short:
      KeyAndStatus(spacing: 7) {
        keyButton
        tag(pull.shortTag)
      }
    }
  }

  @ViewBuilder private var keyButton: some View {
    if pull.page == nil {
      key
    } else {
      // The card is a button too. The inner one takes the clicks on it.
      Button(action: open) { key.contentShape(Rectangle().inset(by: -4)) }
        .buttonStyle(.plain)
        .pointerStyle(.link)
        .onHover { hoveringKey = $0 }
    }
  }

  private var key: some View {
    HStack(spacing: 5) {
      PullRequestGlyph(size: 11)
      Text(pull.shortKey)
        .font(Theme.Font.issueKey)
        .underline(hoveringKey)
        .lineLimit(1)
    }
    .foregroundStyle(hoveringKey ? Theme.ink : Theme.inkNav)
    .help(pull.hover(now: now))
  }

  private var count: some View {
    Text("+\(others)")
      .font(Theme.Font.small)
      .foregroundStyle(Theme.inkTertiary)
      .help("\(others) more in the task’s detail")
  }

  @ViewBuilder private func tag(_ text: String?) -> some View {
    if let text {
      PullTag(text: text, failed: pull.checksFailed).help(pull.tagHover(now: now))
    }
  }
}

struct PullSection: View {
  private static let menuHeight: CGFloat = 20
  let pull: PullRequest
  let taskID: String
  let model: BoardModel
  let now: UInt64
  let interactive: Bool
  var repeatsReason = false
  @Environment(\.openIssueSettings) private var openIssueSettings

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(alignment: .firstTextBaseline) {
        DetailHeading("Pull request")
        Spacer(minLength: 8)
        menu
      }
      .frame(minHeight: Self.menuHeight)
      Button {
        model.openPull(pull)
      } label: {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          PullRequestGlyph(size: 12).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }
          Text(pull.key).font(Theme.Font.title).multilineTextAlignment(.leading)
          if pull.page != nil {
            Image(systemName: "arrow.up.right").font(.system(size: 8.5, weight: .semibold))
          }
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .foregroundStyle(pull.page == nil ? Theme.ink : Theme.link)
      .pointerStyle(pull.page == nil ? nil : .link)
      .allowsHitTesting(pull.page != nil)
      .accessibilityLabel(pull.page == nil ? "Pull request \(pull.key)" : pull.openTitle)
      if let title = pull.values?.title {
        Text(title)
          .font(Theme.Font.emptyBody)
          .foregroundStyle(Theme.ink)
          .fixedSize(horizontal: false, vertical: true)
          .textSelection(.enabled)
          .padding(.top, 5)
      }
      properties.padding(.top, 12)
      if let note = repeatsReason ? pull.repeatedNote(now: now) : pull.note {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
          if pull.notConnected == nil { StaleGlyph().accessibilityHidden(true) }
          Text(note)
            .font(Theme.Font.meta)
            .foregroundStyle(pull.notConnected == nil ? Theme.inkBody : Theme.inkTertiary)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.top, 12)
        if pull.needsSettings, !repeatsReason, let openIssueSettings {
          Button("Open Settings…", action: openIssueSettings)
            .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
            .padding(.top, 9)
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private var properties: some View {
    PropertyGrid {
      if pull.values != nil || pull.isGone {
        PropertyRow("In \(pull.system.name)") {
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            IssueStatusTag(pull.isGone ? "Not found" : pull.stateWord)
            if !pull.isGone {
              Text(pull.stateLine).foregroundStyle(Theme.inkTertiary)
            }
          }
        }
      }
      if pull.checksLine != nil || pull.checksNote != nil {
        PropertyRow("Checks") {
          VStack(alignment: .leading, spacing: 3) {
            if let checks = pull.checksLine {
              HStack(spacing: 6) {
                if !pull.failedChecks.isEmpty { FailedCheckMark(size: 9) }
                Text(checks)
              }
            }
            ForEach(Array(pull.failedChecks.enumerated()), id: \.offset) { _, check in
              failedCheck(check).padding(.leading, 15)
            }
            if let note = pull.checksNote {
              Text(note).foregroundStyle(Theme.inkTertiary).fixedSize(horizontal: false, vertical: true)
            }
          }
        }
      }
      if !pull.reviewLines.isEmpty {
        PropertyRow("Review") {
          VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(pull.reviewLines.enumerated()), id: \.offset) { _, line in
              Text(line.text).foregroundStyle(line.waiting ? Theme.inkTertiary : Theme.inkBody)
            }
          }
        }
      }
      if let conflicts = pull.conflicts {
        PropertyRow("Merge") { Text(conflicts) }
      }
      PropertyRow("Checked") { Text(checked) }
    }
  }

  @ViewBuilder private func failedCheck(_ check: PullCheck) -> some View {
    if let log = check.url.flatMap(LinkedIssue.webPage) {
      Button(check.name) { model.openCheck(log) }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.link)
        .pointerStyle(.link)
        .accessibilityLabel("Open the log of \(check.name)")
    } else {
      Text(check.name)
    }
  }

  private var menu: some View {
    Menu {
      if pull.page != nil {
        Button("Open in \(pull.system.name)") { model.openPull(pull) }
        Button("Copy Address") { model.copyAddress(of: pull) }
      }
      Button("Refresh Pull Request") { Task { await model.refreshPull(pull.id, of: taskID) } }
        .disabled(pull.host == nil || refreshing)
      Divider()
      Group {
        Button("Add Pull Request…") { model.requestAddPull(to: taskID) }
        Button("Not About This Task") { Task { await model.declinePull(pull.id, of: taskID) } }
      }
      .disabled(changesDisabled)
    } label: {
      Image(systemName: "ellipsis")
        .font(.system(size: 11, weight: .medium))
        .foregroundStyle(Theme.inkSecondary)
        .frame(width: 12)
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .buttonStyle(KanbanButtonStyle(kind: .ghost, height: Self.menuHeight))
    .fixedSize()
    .disabled(!interactive)
    .accessibilityLabel("Actions for \(pull.key)")
  }

  private var changesDisabled: Bool { !interactive || !model.canActOnDetail || model.draft != nil }
  private var refreshing: Bool { model.refreshingPulls.contains(BoardModel.PullID(taskID: taskID, id: pull.id)) }

  private var checked: String {
    guard !refreshing else { return "Checking…" }
    return pull.checkedMs.map { RelativeTime.spoken($0, now: now) } ?? "Not yet"
  }
}

struct NoPullSection: View {
  let taskID: String
  let model: BoardModel
  let interactive: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      DetailHeading("Pull request")
      Text("No pull request.")
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
      Button("Add Pull Request…") { model.requestAddPull(to: taskID) }
        .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
        .disabled(!interactive || !model.canActOnDetail || model.draft != nil)
        .padding(.top, 10)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

@MainActor @Observable
final class AddPullSheetModel: Identifiable {
  let taskID: String
  var address = "" {
    didSet { if address != oldValue { error = nil } }
  }
  private(set) var adding = false
  private(set) var error: String?
  @ObservationIgnored private let board: BoardModel

  init(taskID: String, board: BoardModel) {
    self.taskID = taskID
    self.board = board
  }

  var canAdd: Bool { !adding && !address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

  private var hosts: [IssueServer] {
    let servers = board.projection?.issueServers ?? []
    return [ServerSystem.gitea, .github].compactMap { system in servers.first { $0.system == system } }
  }

  var example: String {
    guard let server = hosts.first else { return "https://gitea.example.com/acme/web/pulls/482" }
    let path = server.system == .github ? "pull" : "pulls"
    return "\(server.address.url)/acme/web/\(path)/482"
  }

  var source: String { hosts.isEmpty ? "Gitea" : hosts.map(\.system.name).joined(separator: " or ") }

  func add() async -> Bool {
    guard canAdd else { return false }
    adding = true
    error = await board.addPull(address, to: taskID)
    adding = false
    if let error { board.announce(error) }
    return error == nil
  }
}

struct AddPullSheet: View {
  let sheet: AddPullSheetModel
  @Environment(\.dismiss) private var dismiss
  @FocusState private var focused: Bool

  var body: some View {
    @Bindable var sheet = sheet
    VStack(alignment: .leading, spacing: 8) {
      Text("Add a pull request to \(sheet.taskID)")
        .font(Theme.Font.heading)
        .padding(.bottom, 6)
      SheetFieldLabel("Pull request address")
      TextField(sheet.example, text: $sheet.address)
        .sheetFieldStyle()
        .focused($focused)
        .reportsUndo(while: focused)
        .disabled(sheet.adding)
        .onSubmit(submit)
        .accessibilityLabel("Pull request address")
      note(
        "Copy it from \(sheet.source). A pull request from a fork works too, which the task’s branches don’t find.",
        Theme.inkTertiary)
      if let error = sheet.error {
        note(error, Theme.blockedText)
      }
      HStack(spacing: 8) {
        Spacer()
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .keyboardShortcut(.cancelAction)
          .disabled(sheet.adding)
        Button("Add", action: submit)
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .keyboardShortcut(.defaultAction)
          .disabled(!sheet.canAdd)
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: ProjectSheet.width)
    .background(Theme.card)
    .interactiveDismissDisabled(sheet.adding)
    .onAppear { focused = true }
    .onChange(of: sheet.adding) { if !sheet.adding { focused = true } }
  }

  private func note(_ text: String, _ color: Color) -> some View {
    Text(text)
      .font(Theme.Font.meta)
      .foregroundStyle(color)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func submit() {
    Task { if await sheet.add() { dismiss() } }
  }
}
