import SwiftUI

struct CatchUpView: View {
  let model: BoardModel
  let projection: BoardProjection
  let scroll: PageScroll

  var body: some View {
    let selection = model.listSelection(on: .catchUp)
    ScrollViewReader { proxy in
      ScrollView(.vertical) {
        LazyVStack(alignment: .leading, spacing: 0) {
          if let error = model.markSeenError {
            text("Could not save what you have seen: \(error)").foregroundStyle(Theme.blockedText)
          }
          if projection.catchUp.isEmpty {
            text(empty).foregroundStyle(Theme.inkSecondary)
          } else {
            ForEach(projection.catchUp) { group in
              GroupHeader(status: group.id.status, title: group.id.title, count: group.rows.count)
                .padding(.top, 8)
              ForEach(group.rows) { row in
                CatchUpRowView(row: row, now: model.nowMs, selected: row.id == selection) {
                  Task { await model.open(row.id) }
                }
              }
            }
            Text("A row leaves once you open its task or session. What you change yourself is not listed.")
              .font(Theme.Font.meta)
              .foregroundStyle(Theme.inkTertiary)
              .padding(.horizontal, 10)
              .padding(.top, 14)
          }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 8)
      }
      .remembersScroll(.catchUp, in: scroll)
      .onChange(of: selection) {
        if let selection { proxy.scrollTo(selection) }
      }
    }
  }

  private var empty: String {
    if model.projection == nil { return " " }
    return projection.catchUpUnavailable
      ? "Kanban can’t tell what is new. It could not read seen.json in its data directory, or a newer version of Kanban wrote it."
      : "You’re all caught up."
  }

  private func text(_ content: String) -> some View {
    Text(content)
      .font(Theme.Font.body)
      .fixedSize(horizontal: false, vertical: true)
      .padding(.horizontal, 10)
      .padding(.vertical, 14)
  }
}

private struct CatchUpRowView: View {
  let row: CatchUpRow
  let now: UInt64
  let selected: Bool
  let select: () -> Void
  @State private var hovering = false

  var body: some View {
    Button(action: select) {
      HStack(alignment: .firstTextBaseline, spacing: 12) {
        StatusGlyph(row.status)
          .alignmentGuide(.firstTextBaseline) { $0[.bottom] }
        name
          .fixedSize()
          .frame(width: 50, alignment: .leading)
        VStack(alignment: .leading, spacing: 3) {
          Text(row.title)
            .font(Theme.Font.title)
            .foregroundStyle(row.status == .done ? Theme.inkBody : Theme.ink)
          ForEach(Array(row.lines.enumerated()), id: \.offset) { _, line in
            Text(line)
              .font(Theme.Font.body)
              .foregroundStyle(Theme.inkSecondary)
          }
        }
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
        Text(RelativeTime.short(row.changedMs, now: now))
          .font(Theme.Font.meta)
          .monospacedDigit()
          .foregroundStyle(Theme.inkTertiary)
          .fixedSize()
          .frame(minWidth: 30, alignment: .trailing)
      }
      .padding(.horizontal, 10)
      .padding(.vertical, 10)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel(row.accessibilityLabel(now: now))
    .accessibilityAddTraits(selected ? .isSelected : [])
    .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(hovering ? Theme.rowHover : .clear))
    .overlay(alignment: .bottom) { Theme.rowDivider.frame(height: 1) }
    .selectionRing(selected, cornerRadius: Theme.Metric.rowRadius)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
  }

  @ViewBuilder private var name: some View {
    switch row.id {
    case .task(let id):
      Text(id)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
    case .session:
      if let agent = row.agent {
        AgentAvatars(agents: [agent], ring: Theme.window)
          .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 4 }
      }
    }
  }
}
