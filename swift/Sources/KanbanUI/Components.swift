import AppKit
import SwiftUI

public struct StatusGlyph: View {
  let kind: StatusKind
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  public init(_ kind: StatusKind) { self.kind = kind }

  public var body: some View {
    shape
      .frame(width: 10, height: 10)
      .accessibilityHidden(true)
  }

  @ViewBuilder private var shape: some View {
    switch kind {
    case .needsYou:
      Circle().fill(Theme.needsYou).frame(width: 8, height: 8)
    case .blocked:
      RoundedRectangle(cornerRadius: 2).fill(Theme.blocked).frame(width: 8, height: 8)
    case .working:
      WorkingGlyph(reduceMotion: reduceMotion)
    case .waiting:
      Circle().strokeBorder(Theme.waiting, lineWidth: 1.5).frame(width: 9, height: 9)
    case .done:
      Circle().fill(Theme.done).frame(width: 8, height: 8)
    }
  }
}

struct WorkingGlyph: View {
  let reduceMotion: Bool

  var body: some View {
    WorkingSpinner(color: NSColor(Theme.working), spins: !reduceMotion)
      .frame(width: 10, height: 10)
  }
}

/// Core Animation turns it, because a per-frame SwiftUI timeline relayouts its hosting view on every frame, even while
/// the window is closed.
struct WorkingSpinner: NSViewRepresentable {
  struct Arc {
    let side: CGFloat
    let diameter: CGFloat
    let lineWidth: CGFloat
    let sweep: CGFloat

    static let glyph = Arc(side: 10, diameter: 7, lineWidth: 2, sweep: 0.75)
    static let setupMark = Arc(
      side: 16, diameter: 16 - SetupMarkView.ringWidth, lineWidth: SetupMarkView.ringWidth, sweep: 0.28)
  }

  let color: NSColor
  let spins: Bool
  var arc = Arc.glyph

  func makeNSView(context: Context) -> SpinnerView { SpinnerView(shape: arc) }

  func updateNSView(_ view: SpinnerView, context: Context) {
    view.update(color: color, spins: spins)
  }

  final class SpinnerView: NSView {
    static let animationKey = "spin"
    private let shape: Arc
    private let arc = CAShapeLayer()
    private var strokeColor: NSColor = .clear
    private var spins = false
    private var visibilityObserver: NSObjectProtocol?
    var isWindowVisible: (NSWindow) -> Bool = { $0.occlusionState.contains(.visible) }

    init(frame: NSRect = .zero, shape: Arc = .glyph) {
      self.shape = shape
      super.init(frame: frame)
      wantsLayer = true
      arc.fillColor = nil
      arc.lineWidth = shape.lineWidth
      // Unflipped layer space, so clockwise here is clockwise on screen.
      let path = CGMutablePath()
      let radius = shape.diameter / 2
      path.addArc(
        center: CGPoint(x: radius, y: radius), radius: radius, startAngle: 0, endAngle: -2 * .pi * shape.sweep,
        clockwise: true)
      arc.path = path
      arc.bounds = CGRect(x: 0, y: 0, width: shape.diameter, height: shape.diameter)
      layer?.addSublayer(arc)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override var intrinsicContentSize: NSSize { NSSize(width: shape.side, height: shape.side) }

    // An AppKit view would take the click from the SwiftUI button the glyph sits in.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
      super.layout()
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      arc.position = CGPoint(x: bounds.midX, y: bounds.midY)
      CATransaction.commit()
    }

    // SwiftUI keeps a closed window's views in it, so closing never moves this view out of its window.
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let visibilityObserver { NotificationCenter.default.removeObserver(visibilityObserver) }
      visibilityObserver = window.map { window in
        NotificationCenter.default.addObserver(
          forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
        ) { [weak self] _ in
          MainActor.assumeIsolated { self?.applySpin() }
        }
      }
      applySpin()
    }

    func update(color: NSColor, spins: Bool) {
      strokeColor = color
      updateStrokeColor()
      guard spins != self.spins else { return }
      self.spins = spins
      applySpin()
    }

    var isSpinning: Bool { arc.animation(forKey: Self.animationKey) != nil }

    override func viewDidChangeEffectiveAppearance() {
      super.viewDidChangeEffectiveAppearance()
      updateStrokeColor()
    }

    private func updateStrokeColor() {
      effectiveAppearance.performAsCurrentDrawingAppearance {
        arc.strokeColor = strokeColor.cgColor
      }
    }

    private func applySpin() {
      guard spins, let window, isWindowVisible(window) else {
        arc.removeAnimation(forKey: Self.animationKey)
        return
      }
      guard !isSpinning else { return }
      let turn = Theme.Motion.workingTurn
      let spin = CABasicAnimation(keyPath: "transform.rotation.z")
      spin.fromValue = 0
      spin.toValue = -2 * Double.pi
      spin.duration = turn
      spin.repeatCount = .infinity
      spin.isRemovedOnCompletion = false
      // The same phase for every spinner, so glyphs on one screen turn together.
      spin.timeOffset = CACurrentMediaTime().truncatingRemainder(dividingBy: turn)
      arc.add(spin, forKey: Self.animationKey)
    }
  }
}

struct BoardGlyph: View {
  var body: some View {
    RoundedRectangle(cornerRadius: 3)
      .strokeBorder(Theme.inkNav, lineWidth: 1.5)
      .frame(width: 10, height: 10)
      .accessibilityHidden(true)
  }
}

struct CatchUpGlyph: View {
  var body: some View {
    Image(systemName: "clock.arrow.circlepath")
      .font(.system(size: 11, weight: .semibold))
      .foregroundStyle(Theme.inkNav)
      .frame(width: 10, height: 10)
      .accessibilityHidden(true)
  }
}

struct BoardMark: View {
  enum Style {
    case filled(Color)
    case outlined(Color)
  }

  struct Bars: Equatable {
    fileprivate static let heights: [CGFloat] = [9, 6, 3.5]
    fileprivate static let width: CGFloat = 2.6
    fileprivate static let gap: CGFloat = 1.1

    var rects: [CGRect]
    var cornerRadius: CGFloat

    init(in bounds: CGRect) {
      let unit = bounds.width / (3 * Self.width + 2 * Self.gap)
      rects = Self.heights.indices.map { index in
        CGRect(
          x: bounds.minX + CGFloat(index) * (Self.width + Self.gap) * unit, y: bounds.minY,
          width: Self.width * unit, height: Self.heights[index] * unit)
      }
      cornerRadius = unit
    }
  }

  let size: CGFloat
  let style: Style

  var body: some View {
    let unit = size / 12
    HStack(alignment: .top, spacing: Bars.gap * unit) {
      ForEach(Bars.heights, id: \.self) { height in
        bar(unit: unit).frame(width: Bars.width * unit, height: height * unit)
      }
    }
    .frame(height: 9 * unit, alignment: .top)
    .accessibilityHidden(true)
  }

  // A centered stroke would close the gaps between the bars.
  @ViewBuilder private func bar(unit: CGFloat) -> some View {
    let shape = RoundedRectangle(cornerRadius: unit)
    switch style {
    case .filled(let color): shape.fill(color)
    case .outlined(let color): shape.strokeBorder(color, lineWidth: 1)
    }
  }
}

struct BoardMarkTile: View {
  let size: CGFloat
  let radius: CGFloat
  let fill: Color
  let markSize: CGFloat
  let style: BoardMark.Style

  var body: some View {
    RoundedRectangle(cornerRadius: radius)
      .fill(fill)
      .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(Theme.tileBorder))
      .overlay {
        BoardMark(size: markSize, style: style)
          .guideEntrance(\.mark)
          .anchorPreference(key: BoardMarkBounds.self, value: .bounds) { $0 }
      }
      .frame(width: size, height: size)
      .accessibilityHidden(true)
  }
}

struct BoardMarkBounds: PreferenceKey {
  static let defaultValue: Anchor<CGRect>? = nil

  static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
    value = value ?? nextValue()
  }
}

struct Keycap: View {
  let text: String
  var onPrimary = false

  var body: some View {
    Text(text)
      .font(Theme.Font.keycap)
      .foregroundStyle(onPrimary ? Theme.primaryKeycapInk : Theme.inkSecondary)
      .padding(.horizontal, onPrimary ? 0 : 4)
      .frame(minWidth: onPrimary ? nil : 18, minHeight: 18)
      .background(
        RoundedRectangle(cornerRadius: Theme.Metric.keycapRadius)
          .fill(onPrimary ? Color.clear : Theme.keycapFill)
      )
      .overlay(
        RoundedRectangle(cornerRadius: Theme.Metric.keycapRadius)
          .strokeBorder(onPrimary ? Color.clear : Theme.keycapBorder, lineWidth: 1)
      )
      .accessibilityHidden(true)
  }
}

extension EnvironmentValues {
  @Entry var showsShortcutBadges = false
  @Entry var overlayFade = Theme.Motion.hoverDuration
  @Entry var dimsDisabledButtons = true
  @Entry var guideEntrance = GuideEntrance()
  @Entry var checkSpeed = 1.0
}

extension View {
  func entrance(_ entrance: Entrance) -> some View {
    opacity(entrance.opacity).offset(y: entrance.offset)
  }

  func guideEntrance(_ piece: KeyPath<GuideEntrance, Entrance>) -> some View {
    modifier(GuideEntrancePiece(piece: piece))
  }
}

private struct GuideEntrancePiece: ViewModifier {
  let piece: KeyPath<GuideEntrance, Entrance>
  @Environment(\.guideEntrance) private var guide

  func body(content: Content) -> some View { content.entrance(guide[keyPath: piece]) }
}

struct ShortcutBadge: View {
  let action: KeyAction
  @Environment(Keymap.self) private var keymap
  @Environment(\.showsShortcutBadges) private var visible
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(_ action: KeyAction) { self.action = action }

  var body: some View {
    if let keys = keymap.display(action) {
      Keycap(text: keys)
        .fixedSize()
        .opacity(visible ? 1 : 0)
        .animation(reduceMotion ? nil : Theme.Motion.hover, value: visible)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
  }
}

/// The field has the same name for VoiceOver.
struct SheetFieldLabel: View {
  let text: String

  init(_ text: String) { self.text = text }

  var body: some View {
    Text(text)
      .font(.system(size: 12, weight: .medium))
      .foregroundStyle(Theme.inkSecondary)
      .accessibilityHidden(true)
  }
}

extension View {
  func sheetFieldStyle() -> some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
    return textFieldStyle(.plain)
      .font(Theme.Font.title)
      .padding(.horizontal, 10)
      .frame(height: 32)
      .background(shape.fill(Theme.field))
      .overlay(shape.strokeBorder(Theme.cardBorderStrong))
  }
}

struct KanbanButtonStyle: ButtonStyle {
  enum Kind { case primary, secondary, ghost }

  var kind: Kind
  var height: CGFloat = Theme.Metric.buttonHeight

  func makeBody(configuration: Configuration) -> some View {
    KanbanButtonBody(kind: kind, height: height, configuration: configuration)
  }
}

private struct KanbanButtonBody: View {
  let kind: KanbanButtonStyle.Kind
  let height: CGFloat
  let configuration: ButtonStyleConfiguration
  @Environment(\.isEnabled) private var isEnabled
  @Environment(\.dimsDisabledButtons) private var dimsDisabledButtons
  @State private var hovering = false

  var body: some View {
    let compact = height < Theme.Metric.buttonHeight
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.buttonRadius)
    HStack(spacing: 8) { configuration.label }
      .font(.system(size: compact ? 12 : 12.5, weight: .medium))
      .lineLimit(1)
      .padding(.horizontal, compact ? 8 : 10)
      .frame(height: height)
      .foregroundStyle(kind == .primary ? Theme.primaryInk : Theme.inkBody)
      .background(fill.clipShape(shape))
      .overlay(border.clipShape(shape))
      .contentShape(shape)
      .offset(y: configuration.isPressed ? 1 : 0)
      .opacity(isEnabled || !dimsDisabledButtons ? 1 : 0.5)
      .onHover { hovering = $0 }
      .animation(Theme.Motion.hover, value: hovering)
  }

  @ViewBuilder private var fill: some View {
    switch kind {
    case .primary:
      configuration.isPressed ? Theme.primaryBottom : hovering ? Theme.primaryHover : Theme.primaryTop
    case .secondary:
      configuration.isPressed ? Theme.secondaryPressed : hovering ? Theme.secondaryHover : Theme.secondaryFill
    case .ghost:
      configuration.isPressed ? Theme.ghostPressed : hovering ? Theme.ghostHover : .clear
    }
  }

  @ViewBuilder private var border: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.buttonRadius)
    switch kind {
    case .primary:
      shape.strokeBorder(Theme.primaryBorder, lineWidth: 1)
    case .secondary:
      shape.strokeBorder(Theme.secondaryBorder, lineWidth: 1)
    case .ghost:
      Color.clear
    }
  }
}

struct ShortcutLabel: View {
  let title: String
  let keys: String?
  var onPrimary = false

  var body: some View {
    Text(title)
    if let keys { Keycap(text: keys, onPrimary: onPrimary) }
  }
}

struct AgentAvatars: View {
  let agents: [AgentBadge]
  var surface: Color

  var body: some View {
    HStack(spacing: -4) {
      ForEach(agents, id: \.self) { agent in
        Group {
          if let mark = agent.mark {
            AgentMark(agent: mark, size: Theme.Metric.avatarMarkSize)
          } else {
            Text(agent.initial)
              .font(.system(size: 9.5, weight: .semibold))
              .foregroundStyle(Theme.avatarInk)
          }
        }
        .frame(width: Theme.Metric.avatarSize, height: Theme.Metric.avatarSize)
        .background(Circle().fill(Theme.avatar))
        .overlay(Circle().stroke(surface, lineWidth: 2))
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(ListFormatter.localizedString(byJoining: agents.map(\.name)))
  }
}

extension NSPasteboard {
  func replaceContents(with text: String) {
    clearContents()
    setString(text, forType: .string)
  }
}

struct CopyButton: View {
  let text: String
  let label: String
  var title = "Copy"
  var height: CGFloat = Theme.Metric.rowButtonHeight
  @State private var copied = false
  @State private var reset: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    Button {
      NSPasteboard.general.replaceContents(with: text)
      copied = true
      reset?.cancel()
      reset = Task {
        try? await Task.sleep(for: Theme.Motion.copiedFeedback)
        if !Task.isCancelled { copied = false }
      }
    } label: {
      HStack(spacing: 5) {
        ZStack {
          Image(systemName: "square.on.square")
            .font(.system(size: 10.5, weight: .medium))
            .scaleEffect(copied && !reduceMotion ? 0.3 : 1)
            .opacity(copied ? 0 : 1)
            .animation(copied ? Theme.Motion.checkLeave : Theme.Motion.hover, value: copied)
          DrawnCheck(drawn: copied, size: 14, timing: .icon)
        }
        .frame(width: 14, height: 14)
        .geometryGroup()
        ZStack(alignment: .leading) {
          Text(title).opacity(copied ? 0 : 1)
          Text("Copied").opacity(copied ? 1 : 0)
        }
      }
    }
    .buttonStyle(KanbanButtonStyle(kind: .secondary, height: height))
    .accessibilityLabel(copied ? "Copied" : label)
  }
}

struct CopyResumeButton: View {
  let command: String
  let subject: String
  var height: CGFloat = Theme.Metric.rowButtonHeight
  var title = "Copy resume"

  var body: some View {
    CopyButton(text: command, label: "Copy resume command for \(subject)", title: title, height: height)
  }
}

struct Hairline: View {
  var axis: Axis = .horizontal
  @Environment(\.colorSchemeContrast) private var contrast

  var body: some View {
    let color = contrast == .increased ? Theme.hairlineHighContrast : Theme.hairline
    switch axis {
    case .horizontal: color.frame(height: 1)
    case .vertical: color.frame(width: 1)
    }
  }
}

struct RefreshIcon: View {
  let model: BoardModel
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var turns = 0.0
  @State private var spin: Task<Void, Never>?

  var body: some View {
    Image(systemName: "arrow.clockwise")
      .font(.system(size: 11, weight: .semibold))
      .rotationEffect(.degrees(turns * 360))
      .onChange(of: model.isRefreshing) { _, refreshing in
        guard refreshing, spin == nil, !reduceMotion else { return }
        spin = Task {
          try? await Task.sleep(for: Theme.Motion.loaderDelay)
          while model.isRefreshing && !Task.isCancelled {
            withAnimation(.linear(duration: 0.64)) { turns += 1 }
            try? await Task.sleep(for: Theme.Motion.refreshTurn)
          }
          spin = nil
        }
      }
      .accessibilityHidden(true)
  }
}

struct TaskCardView: View {
  let card: TaskCard
  let now: UInt64
  let times: SnoozeTimes
  let formats: FormatKey
  let selected: Bool
  var repository: String?
  var dropSession: ((String) -> Bool)? = nil
  let openIssue: (LinkedIssue) -> Void
  let openPull: (PullRequest) -> Void
  let openTask: (String) -> Void
  let select: () -> Void
  @State private var hovering = false
  @State private var dropTargeted = false

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    Button(action: select) {
      VStack(alignment: .leading, spacing: Theme.Metric.cardGap) {
        HStack(spacing: 6) {
          Text(card.id).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
          if card.pinned { PinGlyph() }
          Spacer(minLength: 4)
          AgentAvatars(agents: card.agents, surface: hovering ? Theme.cardHover : Theme.card)
        }
        Text(card.title)
          .font(Theme.Font.title)
          .foregroundStyle(Theme.ink)
          .lineLimit(2)
          .multilineTextAlignment(.leading)
          .frame(maxWidth: .infinity, alignment: .leading)
        if let reason = card.blockedReason {
          Text(reason)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.blockedText)
            .lineLimit(2)
            .multilineTextAlignment(.leading)
        }
        if let warning = card.warning {
          CardWarningLine(warning: warning, others: card.otherWarnings, now: now, openTask: openTask)
        }
        if let issue = card.issue {
          CardIssueLine(issue: issue, now: now) { openIssue(issue) }
        } else if let suggestion = card.suggestion {
          CardSuggestionLine(suggestion: suggestion)
        }
        if let pull = card.pull {
          CardPullLine(pull: pull, others: card.otherPulls, now: now) { openPull(pull) }
        }
        if let untilMs = card.snoozedUntilMs {
          SnoozedUntil(untilMs: untilMs, now: now)
            .font(Theme.Font.small)
            .foregroundStyle(Theme.inkTertiary)
        }
        ViewThatFits(in: .horizontal) {
          footer(repository: repository, sessions: true)
          footer(repository: repository, sessions: false)
          footer(repository: nil, sessions: false)
        }
        .font(Theme.Font.small)
        .foregroundStyle(Theme.inkTertiary)
      }
      .padding(.horizontal, Theme.Metric.cardPaddingH)
      .padding(.vertical, Theme.Metric.cardPaddingV)
      .background(shape.fill(hovering || dropTargeted ? Theme.cardHover : Theme.card))
      .overlay(
        shape.strokeBorder(
          dropTargeted ? Theme.dropTarget : hovering ? Theme.cardBorderStrong : Theme.cardBorder,
          style: StrokeStyle(lineWidth: dropTargeted ? 1.5 : 1, dash: dropTargeted ? [4, 3] : []))
      )
      .shadow(color: Theme.cardShadow, radius: 1, y: 1)
      .contentShape(shape)
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
    .animation(Theme.Motion.hover, value: dropTargeted)
    .sessionDrop(dropSession, targeted: $dropTargeted)
    .opacity(card.column == .done ? 0.55 : 1)
    .accessibilityLabel(card.accessibilityLabel(now: now, speakingIssue: true, times: times))
    .accessibilityAddTraits(selected ? .isSelected : [])
    .accessibilityActions {
      if let issue = card.issue, issue.page != nil {
        Button(issue.openTitle) { openIssue(issue) }
      }
      if let pull = card.pull, pull.page != nil {
        Button(pull.openTitle) { openPull(pull) }
      }
      if let task = card.warning?.otherTask {
        Button("Open \(task)") { openTask(task) }
      }
    }
    // After the opacity, so a Done card's ring stays at full strength.
    .selectionRing(selected && !dropTargeted, cornerRadius: Theme.Metric.cardRadius)
  }

  private func footer(repository: String?, sessions: Bool) -> some View {
    let time = RelativeTime.short(card.updatedMs, now: now)
    return HStack(spacing: 10) {
      if let label = card.label {
        Text(label)
      }
      if let repository {
        Text(repository).foregroundStyle(Theme.inkSecondary).lineLimit(1)
      }
      if let branch = card.branch {
        HStack(spacing: 4) {
          Image(systemName: "arrow.triangle.branch").font(.system(size: 9.5))
          Text(branch).font(Theme.Font.mono).lineLimit(1).truncationMode(.tail)
        }
      }
      Spacer(minLength: 4)
      Text(sessions ? "\(card.sessionsText) · \(time)" : time)
        .monospacedDigit()
        .lineLimit(1)
        .layoutPriority(1)
    }
  }
}

/// An equal view keeps its closures from an earlier revision, so they must not capture what a revision changes.
extension TaskCardView: @MainActor Equatable {
  static func == (lhs: TaskCardView, rhs: TaskCardView) -> Bool {
    lhs.card.showsSame(as: rhs.card, now: lhs.now, otherNow: rhs.now, times: lhs.times) && lhs.formats == rhs.formats
      && lhs.selected == rhs.selected && lhs.repository == rhs.repository
      && (lhs.dropSession == nil) == (rhs.dropSession == nil)
  }
}

extension TaskCard {
  /// Whether the card shows at `now` what `other` shows at `otherNow`. Its views read `updatedMs` and `now` only
  /// through `RelativeTime`, the ages of the issue and the pull request, the snooze, and the warning's time.
  func showsSame(as other: TaskCard, now: UInt64, otherNow: UInt64, times: SnoozeTimes) -> Bool {
    var aligned = other
    aligned.updatedMs = updatedMs
    return aligned == self
      && RelativeTime.step(updatedMs, now: now) == RelativeTime.step(other.updatedMs, now: otherNow)
      && issue?.ageStep(now: now) == other.issue?.ageStep(now: otherNow)
      && pull?.ageSteps(now: now) == other.pull?.ageSteps(now: otherNow)
      && snoozedUntilMs.map { times.until($0, now: now) == times.until($0, now: otherNow) } ?? true
      && warning.map { $0.cardHelp(now: now) == $0.cardHelp(now: otherNow) } ?? true
  }
}

extension View {
  /// Drawn inside the edge, so no scroll view clips it.
  func selectionRing(_ shown: Bool, cornerRadius: CGFloat) -> some View {
    overlay {
      if shown {
        let shape = RoundedRectangle(cornerRadius: cornerRadius)
        ZStack {
          shape.strokeBorder(Theme.cardSelectionRingBacking, lineWidth: 3)
          shape.strokeBorder(Theme.cardSelectionRing, lineWidth: 2)
        }
        .allowsHitTesting(false)
      }
    }
  }
}

extension View {
  /// Done cards get no drop destination at all, so the cursor does not promise a drop there.
  @ViewBuilder fileprivate func sessionDrop(
    _ accept: ((String) -> Bool)?, targeted: Binding<Bool>
  ) -> some View {
    if let accept {
      dropDestination(for: String.self) { keys, _ in
        guard let key = keys.first else { return false }
        return accept(key)
      } isTargeted: { targeted.wrappedValue = $0 }
    } else {
      self
    }
  }
}

struct PinGlyph: View {
  var body: some View {
    Image(systemName: "pin.fill")
      .font(.system(size: 9.5))
      .foregroundStyle(Theme.inkTertiary)
      .accessibilityLabel("pinned")
  }
}

struct PinnedTitle: View {
  let title: String
  let pinned: Bool
  var lines = 1

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 6) {
      Text(title).font(Theme.Font.title).lineLimit(lines)
      if pinned { PinGlyph() }
    }
  }
}

struct SnoozedUntil: View {
  let untilMs: UInt64
  let now: UInt64
  @Environment(\.snoozeTimes) private var times

  var body: some View {
    HStack(spacing: 4) {
      Image(systemName: "clock").font(.system(size: 9.5))
      Text("Until \(times.until(untilMs, now: now))").monospacedDigit().lineLimit(1)
    }
  }
}

struct AttentionRow: View {
  let item: AttentionItem
  let model: BoardModel
  let now: UInt64
  let formats: FormatKey
  var height: CGFloat = Theme.Metric.attentionRowHeight
  var selected = false
  var tagged = false
  let select: () -> Void
  @State private var hovering = false
  @FocusState private var menuFocused: Bool

  var body: some View {
    HStack(spacing: 12) {
      Button(action: select) {
        HStack(spacing: 12) {
          StatusGlyph(item.status)
          Text(item.id)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .frame(width: 50, alignment: .leading)
          PinnedTitle(title: item.title, pinned: item.pinned)
            .foregroundStyle(Theme.ink)
            .layoutPriority(1)
          Text(item.text)
            .font(Theme.Font.body)
            .foregroundStyle(item.status == .blocked ? Theme.blockedText : Theme.inkSecondary)
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
          if let agent = item.agent {
            AgentAvatars(agents: [agent], surface: Theme.window)
          }
          if tagged, let tag = item.tag {
            ProjectTag(name: tag)
          }
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel(item.accessibilityLabel(now: now, times: times, tagged: tagged))
      .accessibilityAddTraits(selected ? .isSelected : [])
      .accessibilityActions { SnoozeActions(taskID: item.id, snoozed: item.snoozedUntilMs != nil, model: model) }
      ZStack(alignment: .trailing) {
        time.opacity(offersSnooze ? 0 : 1).allowsHitTesting(false).accessibilityHidden(true)
        SnoozeMenu(
          taskID: item.id, snoozedUntilMs: item.snoozedUntilMs, model: model,
          label: .compact(height: Theme.Metric.rowButtonHeight)
        )
        .focused($menuFocused)
        .opacity(offersSnooze ? 1 : 0)
      }
      if let command = item.resumeCommand {
        CopyResumeButton(command: command, subject: item.id)
      }
    }
    .padding(.horizontal, 10)
    .frame(height: height)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(hovering ? Theme.rowHover : .clear))
    .overlay(alignment: .bottom) { Theme.rowDivider.frame(height: 1) }
    .selectionRing(selected, cornerRadius: Theme.Metric.rowRadius)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
  }

  private var offersSnooze: Bool { hovering || menuFocused }
  private var times: SnoozeTimes { model.snoozeTimes }

  @ViewBuilder private var time: some View {
    if let untilMs = item.snoozedUntilMs {
      SnoozedUntil(untilMs: untilMs, now: now)
        .font(Theme.Font.meta)
        .foregroundStyle(Theme.inkTertiary)
        .fixedSize()
    } else {
      Text(RelativeTime.short(item.updatedMs, now: now))
        .font(Theme.Font.meta)
        .monospacedDigit()
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: 30, alignment: .trailing)
    }
  }
}

/// An equal view keeps its closures from an earlier revision, so they must not capture what a revision changes.
extension AttentionRow: @MainActor Equatable {
  static func == (lhs: AttentionRow, rhs: AttentionRow) -> Bool {
    lhs.item.showsSame(as: rhs.item, now: lhs.now, otherNow: rhs.now, times: lhs.times) && lhs.formats == rhs.formats
      && lhs.model === rhs.model && lhs.height == rhs.height && lhs.selected == rhs.selected
      && lhs.tagged == rhs.tagged
  }
}

extension AttentionItem {
  /// Whether the row shows at `now` what `other` shows at `otherNow`. Its views read `updatedMs` and `now` only
  /// through `RelativeTime` and the snooze.
  func showsSame(as other: AttentionItem, now: UInt64, otherNow: UInt64, times: SnoozeTimes) -> Bool {
    var aligned = other
    aligned.updatedMs = updatedMs
    return aligned == self
      && RelativeTime.step(updatedMs, now: now) == RelativeTime.step(other.updatedMs, now: otherNow)
      && snoozedUntilMs.map { times.until($0, now: now) == times.until($0, now: otherNow) } ?? true
  }
}

struct TaskListRow: View {
  let card: TaskCard
  let status: StatusKind
  let now: UInt64
  var selected = false
  var dimmed = false
  let select: () -> Void
  @Environment(\.snoozeTimes) private var times
  @State private var hovering = false

  var body: some View {
    HStack(spacing: 12) {
      Button(action: select) {
        HStack(spacing: 12) {
          StatusGlyph(status)
          Text(card.id)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .frame(width: 50, alignment: .leading)
          PinnedTitle(title: card.title, pinned: card.pinned)
            .foregroundStyle(status == .done ? Theme.inkBody : Theme.ink)
            .layoutPriority(1)
          Text(card.note ?? "")
            .font(Theme.Font.body)
            .foregroundStyle(Theme.inkSecondary)
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
          if let untilMs = card.snoozedUntilMs {
            SnoozedUntil(untilMs: untilMs, now: now)
              .font(Theme.Font.meta)
              .foregroundStyle(Theme.inkTertiary)
              .fixedSize()
              .frame(minWidth: Theme.Metric.listBranchWidth, alignment: .leading)
          } else {
            Text(card.branch ?? "")
              .font(Theme.Font.monoSmall)
              .foregroundStyle(Theme.inkTertiary)
              .lineLimit(1)
              .truncationMode(.middle)
              .frame(width: Theme.Metric.listBranchWidth, alignment: .leading)
          }
          AgentAvatars(agents: card.agents, surface: Theme.window)
            .frame(width: 32, alignment: .trailing)
          Text(card.sessionsText)
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkTertiary)
            .frame(width: 72, alignment: .trailing)
          Text(RelativeTime.short(card.finishedMs ?? card.updatedMs, now: now))
            .font(Theme.Font.meta)
            .monospacedDigit()
            .foregroundStyle(Theme.inkTertiary)
            .fixedSize()
            .frame(minWidth: 30, alignment: .trailing)
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel(accessibilityLabel)
      .accessibilityAddTraits(selected ? .isSelected : [])
      if let command = card.resumeCommand {
        CopyResumeButton(command: command, subject: card.id)
      }
    }
    .padding(.horizontal, 10)
    .frame(height: Theme.Metric.listRowHeight)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(hovering ? Theme.rowHover : .clear))
    .overlay(alignment: .bottom) { Theme.rowDivider.frame(height: 1) }
    .opacity(dimmed ? 0.75 : 1)
    .selectionRing(selected, cornerRadius: Theme.Metric.rowRadius)
    .onHover { hovering = $0 }
    .animation(Theme.Motion.hover, value: hovering)
  }

  private var accessibilityLabel: String {
    var label = card.accessibilityLabel(now: now, speakingFinish: true, times: times)
    if let note = card.note { label += ", \(note)" }
    if let branch = card.branch { label += ", branch \(branch)" }
    return label
  }
}

struct GroupHeader: View {
  let status: StatusKind?
  let title: String
  let count: Int
  var note: String?

  var body: some View {
    HStack(spacing: 10) {
      if let status { StatusGlyph(status) }
      Text(title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.inkBody)
      Text("\(count)").font(Theme.Font.body).monospacedDigit().foregroundStyle(Theme.inkTertiary)
      Spacer()
      if let note {
        Text(note).font(Theme.Font.body).foregroundStyle(Theme.inkTertiary).lineLimit(1)
      }
    }
    .padding(.horizontal, 10)
    .frame(height: Theme.Metric.groupHeaderHeight)
    .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.groupBand))
    .accessibilityElement(children: .combine)
    .accessibilityAddTraits(.isHeader)
  }
}

struct ProjectTag: View {
  static let maxTextWidth: CGFloat = 140
  let name: String

  var body: some View {
    Text(name)
      .font(Theme.Font.small)
      .foregroundStyle(Theme.inkSecondary)
      .lineLimit(1)
      .frame(maxWidth: Self.maxTextWidth, alignment: .leading)
      .fixedSize()
      .padding(.horizontal, 7)
      .padding(.vertical, 1)
      .background(RoundedRectangle(cornerRadius: 5).fill(Theme.tagFill))
  }
}

private struct SessionRow<Content: View>: View {
  let item: UnassignedItem
  let model: BoardModel
  let selected: Bool
  var picked = false
  let open: (() -> Void)?
  @ViewBuilder let content: Content
  @State private var hovering = false

  var body: some View {
    VStack(alignment: .leading, spacing: 4) { content }
      .padding(.vertical, 6)
      .padding(.leading, 25)
      .padding(.trailing, 8)
      .background {
        let background = RoundedRectangle(cornerRadius: Theme.Metric.rowRadius)
          .fill(fill)
          .contentShape(Rectangle())
        if let open {
          Button(action: open) { background }
            .buttonStyle(.plain)
            .accessibilityLabel(
              "\(item.title), \(item.agent.name), \(item.state), active \(RelativeTime.spoken(item.lastEventMs, now: model.nowMs))"
            )
            .accessibilityAddTraits(selected || picked ? .isSelected : [])
            .accessibilitySortPriority(1)
        } else {
          background
        }
      }
      .accessibilityElement(children: .contain)
      .onHover { hovering = $0 }
  }

  private var fill: Color {
    if picked {
      Theme.rowMultiSelected
    } else if selected {
      Theme.rowSelected
    } else {
      hovering ? Theme.rowHover : .clear
    }
  }
}

private struct SessionRowText: View {
  let text: String
  let font: Font
  let style: Color

  /// The row's button behind the text takes its clicks and speaks for it.
  var body: some View {
    Text(text)
      .font(font)
      .foregroundStyle(style)
      .lineLimit(1)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}

struct UnassignedRow: View {
  let item: UnassignedItem
  let model: BoardModel
  var compact = false
  var selected = false
  var picked = false
  var hasRowMenu = false
  let open: () -> Void
  @State private var editing = false

  var body: some View {
    SessionRow(item: item, model: model, selected: selected, picked: picked, open: editing ? nil : open) {
      if editing {
        NewTaskTitleField(
          sessionKey: item.id, sessionTitle: item.title, model: model, placement: compact ? .popover : .sidebar
        ) { editing = false }
      } else {
        SessionRowText(
          text: item.title, font: compact ? Theme.Font.body : .system(size: 12.5), style: Theme.inkBody)
        HStack(spacing: 0) {
          SessionRowText(
            text: compact ? item.agent.name : item.detail(now: model.nowMs), font: Theme.Font.small,
            style: Theme.inkTertiary)
          Spacer(minLength: 0)
          AssignMenu(
            sessionKey: item.id, sessionTitle: item.title, model: model, surface: compact ? .popover : .board
          ) { editing = true }
            .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
            .disabled(claiming)
            .help(compact ? "Assign to a new or open task" : "Assign to a new or open task, or drag onto a card")
          dismissButton
        }
        .padding(.trailing, -4)
      }
    }
    .modifier(SessionDrag(item: item, model: model, enabled: !compact && !editing && !claiming))
    .contextMenu {
      if hasRowMenu && !editing { SessionRowMenu(key: item.id, list: .unassigned, model: model) }
    }
  }

  private var dismissButton: some View {
    Button {
      model.dismiss(sessions: [item.id])
    } label: {
      Image(systemName: "xmark")
        .font(.system(size: 8.5, weight: .bold))
        .foregroundStyle(Theme.inkTertiary)
        .frame(width: Theme.Metric.historyIconWidth)
    }
    .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
    .disabled(claiming)
    .help("Dismiss this session without assigning it")
    .accessibilityLabel("Dismiss \(item.title)")
  }

  private var claiming: Bool { model.claimingSessions.contains(item.id) }
}

struct DismissedRow: View {
  let item: UnassignedItem
  let model: BoardModel
  let selected: Bool
  var picked = false
  let open: () -> Void

  var body: some View {
    SessionRow(item: item, model: model, selected: selected, picked: picked, open: open) {
      SessionRowText(text: item.title, font: .system(size: 12.5), style: Theme.inkSecondary)
      HStack(spacing: 0) {
        SessionRowText(text: item.detail(now: model.nowMs), font: Theme.Font.small, style: Theme.inkTertiary)
        Spacer(minLength: 0)
        Button("Restore") { model.undismiss(sessions: [item.id]) }
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
          .disabled(model.claimingSessions.contains(item.id))
          .help("Return this session to Unassigned")
          .accessibilityLabel("Restore \(item.title)")
      }
    }
  }
}

struct AssignMenu: View {
  let sessionKey: String
  let sessionTitle: String
  let model: BoardModel
  let surface: FilingSurface
  let nameNewTask: () -> Void

  var body: some View {
    let tasks = model.projection?.assignableTasks ?? []
    Menu("Assign") {
      Button("New Task…", action: nameNewTask)
      if !tasks.isEmpty {
        Section("Open tasks") {
          ForEach(tasks) { task in
            Button("\(task.id)  \(task.title)") {
              model.startAssign(session: sessionKey, to: task.id, on: surface)
            }
          }
        }
      }
    }
    .menuStyle(.button)
    .menuIndicator(.hidden)
    .fixedSize()
    .accessibilityLabel("Assign \(sessionTitle) to a task")
  }
}

struct NewTaskTitleField: View {
  enum Placement {
    case sidebar, popover, page
  }

  let sessionKey: String
  let sessionTitle: String
  let model: BoardModel
  let placement: Placement
  let close: () -> Void
  /// In a lazy list the row's views are rebuilt each time it scrolls back into view, and its state outlives them. So the
  /// session's title is only where the text starts, and the field takes the keyboard only when it first opens: AppKit
  /// takes it away before the row leaves, so a field can't tell whether it still had it.
  @State private var title: String
  @State private var tookFocus = false
  @FocusState private var focused: Bool

  init(
    sessionKey: String, sessionTitle: String, model: BoardModel, placement: Placement, close: @escaping () -> Void
  ) {
    self.sessionKey = sessionKey
    self.sessionTitle = sessionTitle
    self.model = model
    self.placement = placement
    self.close = close
    _title = State(initialValue: sessionTitle)
  }

  var body: some View {
    let onPage = placement == .page
    let layout =
      onPage
      ? AnyLayout(HStackLayout(spacing: 8)) : AnyLayout(VStackLayout(alignment: .trailing, spacing: 4))
    layout {
      TextField("Task title", text: $title)
        .textFieldStyle(.plain)
        .font(Theme.Font.body)
        .foregroundStyle(Theme.ink)
        .padding(.horizontal, 8)
        .frame(height: onPage ? Theme.Metric.buttonHeight : 26)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.field))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
        .focused($focused)
        .reportsUndo(while: focused)
        .disabled(claiming)
        .onSubmit(create)
        .onExitCommand(perform: cancel)
        .accessibilityLabel("Title for the new task from \(sessionTitle)")
      HStack(spacing: 6) {
        Button("Cancel", action: cancel)
          .buttonStyle(KanbanButtonStyle(kind: .ghost, height: onPage ? Theme.Metric.buttonHeight : 20))
        Button("Create", action: create)
          .buttonStyle(KanbanButtonStyle(kind: .secondary, height: onPage ? Theme.Metric.buttonHeight : 20))
          .disabled(title.trimmingCharacters(in: .whitespaces).isEmpty || claiming)
      }
    }
    .onAppear {
      guard !tookFocus else { return }
      tookFocus = true
      focused = true
    }
    .preference(key: UnassignedTitleEditing.self, value: true)
    // The board window's root leaves the keyboard alone while this field is open, so the field
    // takes it back itself when the last overlay closes. The overlays never cover the popover.
    .onChange(of: model.pagesCovered) { _, covered in
      if !covered, placement != .popover { focused = true }
    }
  }

  private var claiming: Bool { model.claimingSessions.contains(sessionKey) }

  private func create() {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !title.isEmpty, !claiming else { return }
    Task {
      switch await model.createTask(
        fromSession: sessionKey, title: title, on: placement == .popover ? .popover : .board)
      {
      case .created: close()
      case .cancelled: focused = true
      case .assigned, .failed, .quitting: break
      }
    }
  }

  private func cancel() {
    model.cancelFiling(ofSession: sessionKey)
    close()
  }
}

struct UnassignedTitleEditing: PreferenceKey {
  static let defaultValue = false

  static func reduce(value: inout Bool, nextValue: () -> Bool) {
    value = value || nextValue()
  }
}

private struct SessionDrag: ViewModifier {
  let item: UnassignedItem
  let model: BoardModel
  let enabled: Bool

  func body(content: Content) -> some View {
    if enabled {
      content.draggable(model.sessionDragPayload(item.id)) {
        HStack(spacing: 6) {
          Text(item.agent.name).foregroundStyle(Theme.inkTertiary)
          Text(item.title).foregroundStyle(Theme.ink).lineLimit(1)
        }
        .font(Theme.Font.small)
        .padding(.horizontal, 10)
        .frame(height: 26)
        .background(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: Theme.Metric.rowRadius).strokeBorder(Theme.cardBorderStrong))
      }
    } else {
      content
    }
  }
}

struct UnassignedNoticeRow: View {
  let notice: UnassignedNotice
  let model: BoardModel

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 6) {
      switch notice {
      case .failed(let message):
        Text(message)
          .foregroundStyle(Theme.blockedText)
          .fixedSize(horizontal: false, vertical: true)
        Spacer(minLength: 0)
      case .dismissed(let sessionKeys):
        undoable("Dismissed", sessionKeys)
      case .restored(let sessionKeys):
        undoable("Restored", sessionKeys)
      }
      Button {
        model.unassignedNotice = nil
      } label: {
        Image(systemName: "xmark").font(.system(size: 8.5, weight: .bold))
      }
      .buttonStyle(.plain)
      .foregroundStyle(Theme.inkTertiary)
      .accessibilityLabel("Close")
    }
    .font(Theme.Font.small)
    .padding(.trailing, 8)
    .padding(.vertical, 2)
  }

  @ViewBuilder private func undoable(_ verb: String, _ sessionKeys: [String]) -> some View {
    Text("\(verb) \(sessionKeys.count) \(sessionKeys.count == 1 ? "session" : "sessions")")
      .foregroundStyle(Theme.inkSecondary)
      .lineLimit(1)
    Spacer(minLength: 0)
    Button("Undo") { model.undo(notice) }
      .buttonStyle(KanbanButtonStyle(kind: .ghost, height: 20))
  }
}

/// SwiftUI keeps a closed window's views alive, so a `.task` in one would keep running after the window closes.
struct WindowVisibilityReader: NSViewRepresentable {
  let onChange: @MainActor (Bool) -> Void
  var onClose: @MainActor () -> Void = {}

  func makeNSView(context: Context) -> ReportingView {
    let view = ReportingView()
    updateNSView(view, context: context)
    return view
  }

  func updateNSView(_ view: ReportingView, context: Context) {
    view.onChange = onChange
    view.onClose = onClose
  }

  final class ReportingView: NSView {
    var onChange: (@MainActor (Bool) -> Void)?
    var onClose: (@MainActor () -> Void)?
    private var observers: [NSObjectProtocol] = []

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      observers.forEach(NotificationCenter.default.removeObserver)
      observers = window.map { window in
        [
          NotificationCenter.default.addObserver(
            forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
          ) { [weak self] _ in
            MainActor.assumeIsolated { self?.report() }
          },
          NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification, object: window, queue: .main
          ) { [weak self] _ in
            MainActor.assumeIsolated { self?.onClose?() }
          },
        ]
      } ?? []
      // SwiftUI moves the view into its window during an update, when state must not change.
      DispatchQueue.main.async { [weak self] in self?.report() }
    }

    private func report() {
      onChange?(window?.occlusionState.contains(.visible) == true)
    }
  }
}
