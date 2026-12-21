import KanbanBindings
import SwiftUI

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
