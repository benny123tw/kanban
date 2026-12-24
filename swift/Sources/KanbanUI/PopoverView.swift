import AppKit
import Carbon.HIToolbox
import SwiftUI

public struct PopoverView: View {
  @Bindable var model: BoardModel
  let presentBoard: @MainActor () -> Void
  let presentSettings: @MainActor () -> Void
  let updateStatus: UpdateStatus?
  @Environment(Keymap.self) private var keymap
  @State private var contentHeight: CGFloat = 0

  public init(
    model: BoardModel, presentBoard: @escaping @MainActor () -> Void,
    presentSettings: @escaping @MainActor () -> Void,
    updateStatus: UpdateStatus? = nil
  ) {
    self.model = model
    self.presentBoard = presentBoard
    self.presentSettings = presentSettings
    self.updateStatus = updateStatus
  }

  public var body: some View {
    VStack(spacing: 0) {
      header
      Hairline()
      if let updateStatus, let availableVersion = updateStatus.availableVersion {
        HStack(spacing: 10) {
          Text("Kanban \(availableVersion) is available")
            .font(Theme.Font.small)
            .foregroundStyle(Theme.inkSecondary)
            .lineLimit(1)
          Spacer()
          Button("Install…", action: updateStatus.check)
            .buttonStyle(KanbanButtonStyle(kind: .secondary, height: 26))
            .disabled(!updateStatus.canCheck)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        Hairline()
      }
      body(for: model.phase)
      Hairline()
      footer
    }
    .frame(width: Theme.Metric.popoverWidth)
    .foregroundStyle(Theme.ink)
    .environment(\.snoozeTimes, model.snoozeTimes)
    .background(WindowVisibilityReader { if !$0 { model.popoverClosed() } })
    .background(UnusedEscapeReader())
  }

  /// Room for the menu bar, header, footer, update reminder, and a margin below the popover.
  private var maxContentHeight: CGFloat {
    let reservedHeight: CGFloat = updateStatus?.availableVersion == nil ? 160 : 204
    return max(200, screenHeight - reservedHeight)
  }

  private var screenHeight: CGFloat { max(200, NSScreen.main?.visibleFrame.height ?? 800) }

  private var header: some View {
    let counts = model.projection?.counts ?? BoardCounts()
    return HStack(spacing: 12) {
      Text("Kanban").font(Theme.Font.heading)
      Spacer()
      CountGlyph(status: .needsYou, count: counts.needsYou)
      CountGlyph(status: .blocked, count: counts.blocked)
      CountGlyph(status: .working, count: counts.working)
    }
    .padding(.horizontal, 16)
    .padding(.top, 14)
    .padding(.bottom, 10)
  }

  @ViewBuilder private func body(for phase: BoardModel.Phase) -> some View {
    switch phase {
    case .failed(let message):
      VStack(alignment: .leading, spacing: 8) {
        Text("Couldn’t read Kanban logs").font(Theme.Font.title)
        Text(message).font(Theme.Font.meta).foregroundStyle(Theme.inkSecondary).lineLimit(3)
        Button("Try again") { Task { await model.refresh() } }
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: 26))
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(16)
    case .loading, .ready:
      let projection = model.projection ?? .empty(now: 0)
      // A bare ScrollView collapses in a window that sizes to its content.
      ScrollView(.vertical) {
        VStack(alignment: .leading, spacing: 0) {
          if let failure = model.liveUpdateFailure {
            failureBanner(failure)
            Hairline()
          }
          sections(projection)
        }
        // The Unassigned list is lazy, and it refines its estimated height over dozens of passes. Above the screen's
        // height those changes can't move the frame, so they must not redraw the popover.
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = min($0, screenHeight) }
      }
      .scrollBounceBehavior(.basedOnSize)
      .frame(height: min(contentHeight, maxContentHeight))
      if let question = model.branchQuestion(on: .popover) {
        Hairline()
        BranchQuestionRow(question: question, model: model)
          .padding(.horizontal, 16)
          .padding(.vertical, 10)
      }
      if let notice = model.unassignedNotice {
        UnassignedNoticeRow(notice: notice, model: model)
          .padding(.horizontal, 16)
          .padding(.bottom, 8)
      }
    }
  }

  private func failureBanner(_ failure: String) -> some View {
    HStack(alignment: .center, spacing: 10) {
      Text(failure)
        .font(Theme.Font.small)
        .foregroundStyle(Theme.blockedText)
        .lineLimit(3)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
      Button("Try again") { Task { await model.refresh() } }
        .buttonStyle(KanbanButtonStyle(kind: .secondary, height: 26))
        .disabled(model.isRefreshing)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
  }

  private func sections(_ projection: BoardProjection) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      section("Needs you") {
        if projection.attention.isEmpty {
          Text(model.projection == nil ? " " : "Nothing needs you.")
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
        }
        ForEach(projection.popoverAttention) { item in
          PopoverAttentionRow(item: item, model: model) { openBoard(showing: .task(item.id)) }
        }
        let more = projection.attention.count - BoardProjection.popoverAttentionLimit
        if more > 0 {
          Button("\(more) more on the board") { openBoard() }
            .buttonStyle(.plain)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
        }
      }

      if !projection.halfDone.isEmpty {
        Hairline()
        section("Half-done") {
          ForEach(projection.halfDone) { item in
            PopoverHalfDoneRow(item: item, now: model.nowMs) { openBoard(showing: .task(item.id)) }
          }
        }
      }

      let working = projection.popoverWorking
      if !working.isEmpty {
        Hairline()
        section("Working") {
          ForEach(working) { card in
            PopoverWorkingRow(card: card, now: model.nowMs) { openBoard(showing: .task(card.id)) }
          }
        }
      }

      if !projection.unassigned.isEmpty {
        Hairline()
        LazyVStack(alignment: .leading, spacing: 0) {
          PopoverRowButton {
            model.toggle(.unassigned)
          } content: {
            HStack(spacing: 10) {
              Image(systemName: "chevron.right")
                .font(.system(size: 8, weight: .bold))
                .rotationEffect(.degrees(model.unassignedExpanded ? 90 : 0))
              Text("Unassigned").font(.system(size: 12, weight: .medium))
              Spacer()
              Text("\(projection.unassigned.count)").font(Theme.Font.meta).monospacedDigit()
            }
            .foregroundStyle(Theme.inkSecondary)
            .padding(.trailing, 20)
          }
          .accessibilityLabel("Unassigned, \(projection.unassigned.count) sessions")
          .accessibilityValue(model.unassignedExpanded ? "expanded" : "collapsed")
          .overlay(alignment: .trailing) {
            SessionListMenu(list: .unassigned, model: model, surface: .popover).padding(.trailing, 4)
          }
          .contextMenu { SessionListMenuItems(list: .unassigned, model: model, surface: .popover) }
          if model.unassignedExpanded {
            ForEach(projection.unassigned) { item in
              UnassignedRow(item: item, model: model, compact: true) { openBoard(showing: .session(item.id)) }
            }
          }
        }
        .padding(Theme.Metric.popoverPadding)
      }
    }
  }

  private func section<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      Text(title)
        .font(.system(size: 11.5, weight: .medium))
        .foregroundStyle(Theme.inkSecondary)
        .padding(.horizontal, 10)
        .padding(.top, 6)
        .padding(.bottom, 4)
        .accessibilityAddTraits(.isHeader)
      content()
    }
    .padding(Theme.Metric.popoverPadding)
  }

  private var footer: some View {
    HStack(spacing: 6) {
      Button {
        openBoard()
      } label: {
        ShortcutLabel(title: "Open Board", keys: keymap.display(.openBoard), onPrimary: true)
      }
      .buttonStyle(KanbanButtonStyle(kind: .primary))
      .keyboardShortcut(keymap.keyboardShortcut(for: .openBoard))

      Button {
        openBoard()
        model.requestNewTask()
      } label: {
        ShortcutLabel(title: "New Task", keys: keymap.display(.newTask))
      }
      .buttonStyle(KanbanButtonStyle(kind: .secondary))
      .keyboardShortcut(keymap.keyboardShortcut(for: .newTask))

      Spacer()
      Button {
        presentSettings()
      } label: {
        Image(systemName: "gearshape").frame(width: Theme.Metric.historyIconWidth + 8)
      }
      .buttonStyle(KanbanButtonStyle(kind: .ghost))
      .help(keymap.help("Settings", for: .settings))
      .accessibilityLabel("Settings")
      Button("Quit") { NSApp.terminate(nil) }
        .buttonStyle(KanbanButtonStyle(kind: .ghost))
    }
    .padding(.horizontal, 12)
    .padding(.vertical, 10)
  }

  private func openBoard(showing detail: DetailTarget? = nil) {
    if let detail { Task { await model.open(detail) } }
    presentBoard()
  }
}

/// The menu bar panel answers an Esc by closing, and having no close button, it plays the alert sound instead. A key
/// equivalent comes before the view with the keyboard, so a field keeps its own Esc while it is edited.
private struct UnusedEscapeReader: NSViewRepresentable {
  func makeNSView(context: Context) -> NSView { ReaderView() }
  func updateNSView(_ view: NSView, context: Context) {}

  private final class ReaderView: NSView {
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
      let editing = (window?.firstResponder as? NSText)?.isFieldEditor == true
      return event.keyCode == UInt16(kVK_Escape) && !event.modifierFlags.contains(.command) && !editing
    }
  }
}

public struct MenuBarLabel: View {
  let count: Int

  public init(count: Int) { self.count = count }

  public var body: some View {
    HStack(spacing: 3) {
      Image(systemName: "rectangle.split.3x1")
      if count > 0 {
        Text("\(count)").monospacedDigit()
      }
    }
    .accessibilityLabel(count > 0 ? "Kanban, \(count) need you" : "Kanban")
  }
}

private struct CountGlyph: View {
  let status: StatusKind
  let count: Int

  var body: some View {
    HStack(spacing: 6) {
      StatusGlyph(status)
      Text("\(count)").font(Theme.Font.meta).monospacedDigit().foregroundStyle(Theme.inkSecondary)
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(count) \(status.name)")
  }
}

private struct PopoverRowButton<Content: View>: View {
  let action: () -> Void
  @ViewBuilder let content: Content
  @State private var hovering = false

  var body: some View {
    Button(action: action) {
      content
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
          RoundedRectangle(cornerRadius: Theme.Metric.popoverRowRadius)
            .fill(hovering ? Theme.popoverRowHover : .clear)
        )
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
  }
}

private struct PopoverAttentionRow: View {
  let item: AttentionItem
  let model: BoardModel
  let open: () -> Void
  @Environment(\.snoozeTimes) private var times
  @State private var hovering = false
  @FocusState private var menuFocused: Bool

  var body: some View {
    HStack(alignment: .center, spacing: 8) {
      PopoverRowButton(action: open) {
        HStack(alignment: .top, spacing: 10) {
          StatusGlyph(item.status).padding(.top, 3)
          VStack(alignment: .leading, spacing: 3) {
            PinnedTitle(title: item.title, pinned: item.pinned, lines: 2)
            Text(item.text)
              .font(Theme.Font.meta)
              .foregroundStyle(item.status == .blocked ? Theme.blockedText : Theme.inkSecondary)
              .lineLimit(1)
            Text(meta)
              .font(.system(size: 11))
              .monospacedDigit()
              .foregroundStyle(Theme.inkSecondary)
          }
        }
      }
      .accessibilityLabel(item.accessibilityLabel(now: model.nowMs, times: times))
      .accessibilityActions { SnoozeActions(taskID: item.id, snoozed: false, model: model) }
      .overlay(alignment: .bottomTrailing) {
        SnoozeMenu(
          taskID: item.id, snoozedUntilMs: nil, model: model, label: .compact(height: 20), offersOtherTimes: false
        )
        .focused($menuFocused)
        .opacity(hovering || menuFocused ? 1 : 0)
        .padding(4)
      }
      if let command = item.resumeCommand {
        CopyResumeButton(command: command, subject: item.id, height: 26)
          .padding(.trailing, 8)
      }
    }
    .onHover { hovering = $0 }
  }

  private var meta: String {
    [item.id, item.agent?.name, RelativeTime.short(item.updatedMs, now: model.nowMs)]
      .compactMap(\.self).joined(separator: " · ")
  }
}

private struct PopoverHalfDoneRow: View {
  let item: HalfDoneItem
  let now: UInt64
  let open: () -> Void

  var body: some View {
    PopoverRowButton(action: open) {
      HStack(alignment: .top, spacing: 10) {
        StatusGlyph(.waiting).padding(.top, 3)
        VStack(alignment: .leading, spacing: 3) {
          PinnedTitle(title: item.title, pinned: item.pinned, lines: 2)
          if let next = item.next {
            Text("Next: \(next)")
              .font(Theme.Font.meta)
              .foregroundStyle(Theme.inkSecondary)
              .lineLimit(2)
          }
          Text("\(item.id) · \(item.label) · \(RelativeTime.short(item.updatedMs, now: now))")
            .font(.system(size: 11))
            .monospacedDigit()
            .foregroundStyle(Theme.inkSecondary)
        }
      }
    }
  }
}

private struct PopoverWorkingRow: View {
  let card: TaskCard
  let now: UInt64
  let open: () -> Void
  @Environment(\.snoozeTimes) private var times

  var body: some View {
    PopoverRowButton(action: open) {
      HStack(spacing: 10) {
        StatusGlyph(.working)
        PinnedTitle(title: card.title, pinned: card.pinned)
        Spacer(minLength: 4)
        Text(RelativeTime.short(card.updatedMs, now: now))
          .font(.system(size: 11))
          .monospacedDigit()
          .foregroundStyle(Theme.inkSecondary)
      }
    }
    .accessibilityLabel(card.accessibilityLabel(now: now, times: times))
  }
}
