import SwiftUI

/// The two columns every detail shares: the content, which returns to its Activity row, and the properties.
struct DetailScaffold<Main: View, Properties: View>: View {
  let scroll: PageScroll
  @ViewBuilder let main: (LazyRowFrames) -> Main
  @ViewBuilder let properties: Properties
  @State private var activityFrames = LazyRowFrames()

  var body: some View {
    HStack(alignment: .top, spacing: 0) {
      ScrollView(.vertical) {
        main(activityFrames)
          .frame(maxWidth: Theme.Metric.detailMainMaxWidth, alignment: .leading)
          .padding(.horizontal, 48)
          .padding(.top, 32)
          .padding(.bottom, 24)
          .frame(maxWidth: .infinity, alignment: .leading)
          .coordinateSpace(.named(LazyRowFrames.space))
      }
      .remembersScroll(.detailMain, in: scroll, rows: activityFrames)
      Hairline(axis: .vertical)
      ScrollView(.vertical) {
        properties
          .padding(.horizontal, 20)
          .padding(.vertical, 24)
      }
      .remembersScroll(.detailProperties, in: scroll)
      .frame(width: Theme.Metric.detailPropertiesWidth)
      .background(Theme.properties)
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

/// Stands in for a detail with nothing to show yet, or whose read failed.
struct DetailPlaceholder: View {
  let name: String
  let failure: String?
  let retry: () -> Void

  var body: some View {
    Group {
      if let failure {
        FailureView(title: "Couldn’t open \(name)", message: failure, retry: retry)
      } else {
        Text("Opening \(name)…")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

struct DetailTitle<Actions: View>: View {
  let title: String
  let error: String?
  @ViewBuilder let actions: Actions

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(alignment: .firstTextBaseline, spacing: 16) {
        heading
        buttons
      }
      VStack(alignment: .leading, spacing: 12) {
        heading
        buttons
      }
    }
    if let error {
      Text(error)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.blockedText)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.top, 8)
    }
  }

  private var heading: some View {
    Text(title)
      .font(Theme.Font.detailTitle)
      .fixedSize(horizontal: false, vertical: true)
      .textSelection(.enabled)
      .frame(idealWidth: Theme.Metric.detailTitleMinWidth, maxWidth: .infinity, alignment: .leading)
  }

  private var buttons: some View {
    HStack(spacing: 8) { actions }
      .buttonStyle(KanbanButtonStyle(kind: .secondary))
      .fixedSize()
  }
}

struct DetailHeading: View {
  let text: String

  init(_ text: String) { self.text = text }

  var body: some View {
    Text(text)
      .font(Theme.Font.detailHeading)
      .foregroundStyle(Theme.inkTertiary)
      .padding(.bottom, 6)
      .accessibilityAddTraits(.isHeader)
  }
}

struct DetailText: View {
  let text: String?
  let placeholder: String

  init(_ text: String?, placeholder: String = "") {
    self.text = text
    self.placeholder = placeholder
  }

  var body: some View {
    Text(text ?? placeholder)
      .font(.system(size: 13.5))
      .lineSpacing(4)
      .foregroundStyle(text == nil ? Theme.inkTertiary : Theme.inkBody)
      .frame(maxWidth: 560, alignment: .leading)
      .fixedSize(horizontal: false, vertical: true)
      .textSelection(.enabled)
  }
}

struct NextStepHeading: View {
  let line: DetailProjection.NextStepLine?

  init(_ line: DetailProjection.NextStepLine?) { self.line = line }

  var body: some View {
    Text(line.map { "Next step · \($0.source)" } ?? "Next step")
      .font(Theme.Font.detailHeading)
      .foregroundStyle(Theme.inkTertiary)
  }
}

struct NextStepText: View {
  let text: String?

  init(_ text: String?) { self.text = text }

  var body: some View {
    Text(text ?? "No next step recorded yet.")
      .font(.system(size: 15, weight: text == nil ? .regular : .medium))
      .lineSpacing(3)
      .foregroundStyle(text == nil ? Theme.inkTertiary : Theme.ink)
      .fixedSize(horizontal: false, vertical: true)
      .textSelection(.enabled)
  }
}

extension View {
  func detailCard() -> some View {
    padding(.horizontal, 16)
      .padding(.vertical, 14)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).fill(Theme.card))
      .overlay(RoundedRectangle(cornerRadius: Theme.Metric.cardRadius).strokeBorder(Theme.cardBorder))
  }
}

struct ActivitySection: View {
  let rows: [DetailProjection.ActivityRow]
  let loading: Bool
  let frames: LazyRowFrames

  var body: some View {
    Hairline().padding(.top, 28)
    DetailHeading("Activity").padding(.top, 20).padding(.bottom, 8)
    // A swipe moves the whole page every frame, and SwiftUI places every row of an eager stack
    // again on each move, so the list that grows with the detail stays lazy.
    LazyVStack(alignment: .leading, spacing: 0) {
      if loading {
        Text("Loading activity…")
          .font(Theme.Font.meta)
          .foregroundStyle(Theme.inkTertiary)
          .padding(.vertical, 8)
      }
      ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
        ActivityRowView(row: row, last: index == rows.count - 1)
          // `scrollTargetLayout()` would track the top row too, but it also makes the scroll
          // view read a saved offset from the top of the Activity instead of the page.
          .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(LazyRowFrames.space)) } action: { frame in
            frames.set(row.id, minY: frame.minY, maxY: frame.maxY)
          }
          .onDisappear { frames.remove(row.id) }
      }
    }
  }
}

private struct ActivityRowView: View {
  let row: DetailProjection.ActivityRow
  let last: Bool

  var body: some View {
    HStack(alignment: .top, spacing: 12) {
      VStack(spacing: 4) {
        TimelineMarker(marker: row.marker).padding(.top, 5)
        if !last {
          Theme.timelineRule.frame(width: 1).frame(maxHeight: .infinity)
        }
      }
      .frame(width: 14)

      VStack(alignment: .leading, spacing: 4) {
        let who = Text(row.who).foregroundStyle(Theme.inkBody).fontWeight(.medium)
        let action = Text(row.action).foregroundStyle(Theme.inkSecondary)
        Text("\(who) \(action)")
          .font(Theme.Font.body)
        if let text = row.text {
          Text(text)
            .font(.system(size: 13))
            .lineSpacing(3)
            .foregroundStyle(Theme.inkBody)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
        }
      }
      .padding(.bottom, 14)
      .frame(maxWidth: .infinity, alignment: .leading)

      Text(row.time)
        .font(Theme.Font.meta)
        .monospacedDigit()
        .foregroundStyle(Theme.inkTertiary)
        .padding(.top, 1)
    }
    .fixedSize(horizontal: false, vertical: true)
    .accessibilityElement(children: .combine)
  }
}

private struct TimelineMarker: View {
  let marker: DetailProjection.Marker

  var body: some View {
    Group {
      switch marker {
      case .session:
        Circle().strokeBorder(Theme.done, lineWidth: 1.5)
      case .working:
        Circle().fill(Theme.working)
      case .needsYou:
        Circle().fill(Theme.needsYou)
      case .idle:
        Circle().strokeBorder(Theme.waiting, lineWidth: 1.5)
      case .note:
        Circle().fill(Theme.inkBody)
      case .op:
        RoundedRectangle(cornerRadius: 1).fill(Theme.done)
      case .blocked:
        RoundedRectangle(cornerRadius: 2).fill(Theme.blocked)
      case .done:
        Circle().fill(Theme.done).frame(width: 8, height: 8)
      }
    }
    .frame(width: 7, height: 7)
    .accessibilityHidden(true)
  }
}

struct PropertyGrid<Rows: View>: View {
  @ViewBuilder let rows: Rows

  var body: some View {
    Grid(alignment: .topLeading, horizontalSpacing: 12, verticalSpacing: 14) { rows }
  }
}

struct PropertyRow<Value: View>: View {
  let label: String
  let value: Value

  init(_ label: String, @ViewBuilder value: () -> Value) {
    self.label = label
    self.value = value()
  }

  var body: some View {
    GridRow {
      Text(label)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: 84, alignment: .leading)
        .padding(.top, 2)
      value
        .font(Theme.Font.body)
        .foregroundStyle(Theme.inkBody)
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .accessibilityElement(children: .combine)
  }
}
