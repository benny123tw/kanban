import KanbanBindings
import SwiftUI

extension EnvironmentValues {
  /// Opens Settings at its Issues pane. The app sets it, because the board window cannot open another window.
  @Entry var openIssueSettings: (@MainActor () -> Void)?
}

extension View {
  public func opensIssueSettings(_ action: @escaping @MainActor () -> Void) -> some View {
    environment(\.openIssueSettings, action)
  }
}

extension IssueSystem {
  var symbol: String {
    switch self {
    case .jira: "ticket"
    case .gitea: "smallcircle.filled.circle"
    }
  }
}

/// An issue's status in the server's own words. It is always gray, because the colors belong to the status of tasks.
struct IssueStatusTag: View {
  let status: String

  init(_ status: String) { self.status = status }

  var body: some View {
    Text(status)
      .font(Theme.Font.issueStatus)
      .foregroundStyle(Theme.inkBody)
      .lineLimit(1)
      .padding(.horizontal, 6)
      .padding(.vertical, 2)
      .background(RoundedRectangle(cornerRadius: 4).fill(Theme.tagFill))
  }
}

struct StaleGlyph: View {
  var body: some View {
    Image(systemName: "exclamationmark.triangle")
      .font(.system(size: 10.5, weight: .medium))
      .foregroundStyle(Theme.needsYou)
  }
}

/// The issue's line on a card: the key, which opens the issue, and the status. The card speaks for it.
struct CardIssueLine: View {
  let issue: LinkedIssue
  let now: UInt64
  let open: () -> Void
  @State private var hoveringKey = false

  var body: some View {
    HStack(spacing: 0) {
      KeyAndStatus(spacing: 7) {
        if issue.page == nil {
          key
        } else {
          // The card is a button too. The inner one takes the clicks on it.
          Button(action: open) { key.contentShape(Rectangle().inset(by: -4)) }
            .buttonStyle(.plain)
            .pointerStyle(.link)
            .onHover { hoveringKey = $0 }
        }
        if let status = issue.status {
          IssueStatusTag(status).help(issue.isGone ? issue.reason ?? "" : status)
        }
      }
      .layoutPriority(1)
      if let stale = issue.staleHover(now: now) {
        Spacer(minLength: 5)
        StaleGlyph().help(stale)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .accessibilityHidden(true)
  }

  private var key: some View {
    HStack(spacing: 5) {
      Image(systemName: issue.system.symbol).font(.system(size: 9.5))
      Text(issue.key)
        .font(Theme.Font.issueKey)
        .underline(hoveringKey)
        .lineLimit(1)
        .truncationMode(.middle)
    }
    .foregroundStyle(hoveringKey ? Theme.ink : Theme.inkNav)
    .help(issue.hover(now: now))
  }
}

/// The card's line for an issue that the branch names. The card opens its task, where the user decides.
struct CardSuggestionLine: View {
  let suggestion: IssueSuggestion

  var body: some View {
    HStack(spacing: 6) {
      Image(systemName: suggestion.system.symbol).font(.system(size: 9.5))
      Text("Link \(suggestion.key)?")
        .font(Theme.Font.small)
        .lineLimit(1)
        .truncationMode(.middle)
    }
    .foregroundStyle(Theme.inkNav)
    .padding(.horizontal, 8)
    .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
    .suggestionOutline(cornerRadius: 5)
    .help("\(suggestion.values.title)\nThe branch names this issue. Click to review.")
    .accessibilityHidden(true)
  }
}

/// Below the title of a task whose branch names an issue: what the issue is, and whether it is the task's.
struct SuggestionBand: View {
  let suggestion: IssueSuggestion
  let taskID: String
  let model: BoardModel

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 14) {
        text
        buttons
      }
      VStack(alignment: .trailing, spacing: 10) {
        text
        buttons
      }
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 12)
    .suggestionOutline(cornerRadius: Theme.Metric.cardRadius)
  }

  private var text: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline, spacing: 7) {
        Image(systemName: suggestion.system.symbol)
          .font(.system(size: 11))
          .foregroundStyle(Theme.inkNav)
          .accessibilityLabel(suggestion.system.name)
        Text("\(Text(suggestion.key).fontWeight(.medium))  \(suggestion.values.title)")
          .font(Theme.Font.emptyBody)
          .foregroundStyle(Theme.ink)
      }
      Text(
        "Named by the branch \(Text(suggestion.branch).font(Theme.Font.propertyMono)) · \(suggestion.values.status) · \(suggestion.values.assignee ?? "No assignee")"
      )
      .font(Theme.Font.meta)
      .foregroundStyle(Theme.inkSecondary)
    }
    .fixedSize(horizontal: false, vertical: true)
    .frame(idealWidth: Theme.Metric.suggestionMinWidth, maxWidth: .infinity, alignment: .leading)
    .accessibilityElement(children: .combine)
  }

  private var buttons: some View {
    HStack(spacing: 8) {
      Button("Not This One") {
        Task { await model.declineSuggestedIssue(suggestion.key, for: taskID) }
      }
      .buttonStyle(KanbanButtonStyle(kind: .ghost))
      .help("Kanban won’t suggest \(suggestion.key) for \(taskID) again.")
      Button("Link") {
        Task { await model.linkSuggestedIssue(suggestion.key, to: taskID) }
      }
      .buttonStyle(KanbanButtonStyle(kind: .primary))
      .accessibilityLabel(suggestion.linkTitle(for: taskID))
    }
    .fixedSize()
  }
}

extension IssueSuggestion {
  func linkTitle(for taskID: String) -> String { "Link \(taskID) to \(key)" }
}

extension View {
  fileprivate func suggestionOutline(cornerRadius: CGFloat) -> some View {
    overlay(
      RoundedRectangle(cornerRadius: cornerRadius)
        .strokeBorder(Theme.suggestionBorder, style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
  }
}

/// Puts the status after the key. When both don't fit, the status gets shorter first, until the key has `keyShare` of
/// the width.
private struct KeyAndStatus: Layout {
  static let keyShare: CGFloat = 0.6
  let spacing: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let widths = widths(in: proposal.width, subviews)
    let heights = zip(subviews, widths).map { $0.sizeThatFits(.init(width: $1, height: nil)).height }
    return CGSize(width: widths.reduce(0, +) + spacing(subviews), height: heights.max() ?? 0)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    var x = bounds.minX
    for (view, width) in zip(subviews, widths(in: bounds.width, subviews)) {
      view.place(at: CGPoint(x: x, y: bounds.midY), anchor: .leading, proposal: .init(width: width, height: nil))
      x += width + spacing
    }
  }

  private func spacing(_ subviews: Subviews) -> CGFloat { subviews.count > 1 ? spacing : 0 }

  private func widths(in width: CGFloat?, _ subviews: Subviews) -> [CGFloat] {
    let ideal = subviews.map { $0.sizeThatFits(.unspecified).width }
    guard let key = ideal.first else { return [] }
    let room = max(0, (width ?? .infinity) - spacing(subviews))
    guard ideal.reduce(0, +) > room else { return ideal }
    guard ideal.count > 1 else { return [room] }
    let offered = min(key, max(room - ideal[1], room * Self.keyShare))
    let shown = min(offered, subviews[0].sizeThatFits(.init(width: offered, height: nil)).width)
    return [shown, min(ideal[1], room - shown)]
  }
}

/// The Issue section at the top of a task's properties
struct IssueSection: View {
  private static let menuHeight: CGFloat = 20
  let issue: LinkedIssue?
  let taskID: String
  let model: BoardModel
  let now: UInt64
  /// False for history layers.
  let interactive: Bool
  @Environment(\.openIssueSettings) private var openIssueSettings

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(alignment: .firstTextBaseline) {
        DetailHeading("Issue")
        Spacer(minLength: 8)
        if let issue { menu(issue) }
      }
      .frame(minHeight: Self.menuHeight)
      if let issue {
        linked(issue)
      } else {
        Text("Not linked to an issue.")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
        Button("Link Issue…") { model.requestLink(of: taskID) }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
          .disabled(changesDisabled)
          .padding(.top, 10)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func linked(_ issue: LinkedIssue) -> some View {
    Button {
      model.openIssue(issue)
    } label: {
      HStack(alignment: .firstTextBaseline, spacing: 6) {
        Image(systemName: issue.system.symbol).font(.system(size: 11))
        Text(issue.key).font(Theme.Font.title).multilineTextAlignment(.leading)
        if issue.page != nil {
          Image(systemName: "arrow.up.right").font(.system(size: 8.5, weight: .semibold))
        }
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .foregroundStyle(issue.page == nil ? Theme.ink : Theme.link)
    .pointerStyle(issue.page == nil ? nil : .link)
    .allowsHitTesting(issue.page != nil)
    .accessibilityLabel(issue.page == nil ? issue.key : issue.openTitle)
    if let title = issue.values?.title {
      Text(title)
        .font(Theme.Font.emptyBody)
        .foregroundStyle(Theme.ink)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
        .padding(.top, 5)
    }
    PropertyGrid {
      if let status = issue.status {
        PropertyRow("In \(issue.system.name)") { IssueStatusTag(status) }
      }
      if let values = issue.values {
        PropertyRow("Assignee") {
          Text(values.assignee ?? "No assignee")
            .foregroundStyle(values.assignee == nil ? Theme.inkTertiary : Theme.inkBody)
        }
      }
      PropertyRow("Checked") { Text(checked(issue)) }
    }
    .padding(.top, 12)
    if let note = issue.note {
      HStack(alignment: .firstTextBaseline, spacing: 7) {
        if issue.notConnected == nil { StaleGlyph().accessibilityHidden(true) }
        Text(note)
          .font(Theme.Font.meta)
          .foregroundStyle(issue.notConnected == nil ? Theme.inkBody : Theme.inkTertiary)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(.top, 12)
      if issue.needsSettings, let openIssueSettings {
        Button("Open Settings…", action: openIssueSettings)
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: Theme.Metric.rowButtonHeight))
          .padding(.top, 9)
      }
    }
  }

  private func menu(_ issue: LinkedIssue) -> some View {
    Menu {
      if issue.page != nil {
        Button("Open in \(issue.system.name)") { model.openIssue(issue) }
        Button("Copy Link") { model.copyLink(to: issue) }
      }
      Button("Refresh Issue") { Task { await model.refreshIssue(of: taskID) } }
        .disabled(issue.host == nil || refreshing)
      Divider()
      Group {
        Button("Link Another Issue…") { model.requestLink(of: taskID) }
        Button("Unlink") { Task { await model.unlinkIssue(of: taskID) } }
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
    .accessibilityLabel("Actions for \(issue.key)")
  }

  private var changesDisabled: Bool { !interactive || !model.canActOnDetail || model.draft != nil }
  private var refreshing: Bool { model.refreshingIssues.contains(taskID) }

  private func checked(_ issue: LinkedIssue) -> String {
    guard !refreshing else { return "Checking…" }
    return issue.checkedMs.map { RelativeTime.spoken($0, now: now) } ?? "Not yet"
  }
}
