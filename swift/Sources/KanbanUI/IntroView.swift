import SwiftUI

extension View {
  /// Covers the setup guide with the intro until the intro finishes.
  func intro(_ intro: IntroModel?, over guide: SetupModel) -> some View {
    modifier(IntroCover(intro: intro, guide: guide))
  }
}

private struct IntroCover: ViewModifier {
  let intro: IntroModel?
  let guide: SetupModel
  @State private var onScreen = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func body(content: Content) -> some View {
    let showing = intro.flatMap { $0.phase == .finished ? nil : $0 }
    content
      .environment(
        \.guideEntrance,
        showing.map { GuideEntrance(handoff: $0.handoff, reduceMotion: reduceMotion) } ?? GuideEntrance()
      )
      .environment(\.dimsDisabledButtons, showing == nil)
      .disabled(showing != nil)
      .allowsHitTesting(showing == nil)
      .accessibilityHidden(showing != nil)
      .background {
        if let intro {
          WindowVisibilityReader {
            onScreen = $0
          } onClose: {
            onScreen = false
            intro.windowClosed()
          }
        }
      }
      .overlayPreferenceValue(BoardMarkBounds.self) { mark in
        if let showing {
          GeometryReader { window in
            IntroView(
              intro: showing, guide: guide, size: window.size, target: mark.map { window[$0] }, onScreen: onScreen,
              reduceMotion: reduceMotion)
          }
          .ignoresSafeArea(.container, edges: .top)
        }
      }
  }
}

private struct IntroView: View {
  let intro: IntroModel
  let guide: SetupModel
  let size: CGSize
  /// The guide's welcome mark, in this view's coordinates.
  let target: CGRect?
  let onScreen: Bool
  let reduceMotion: Bool
  @Environment(\.pixelLength) private var pixelLength

  var body: some View {
    let stage = IntroStage(window: size)
    let frame = IntroFrame(
      time: intro.time, handoff: intro.handoff, reduceMotion: reduceMotion,
      target: target.map { stage.mark(inWindow: $0, pixelLength: pixelLength) })
    ZStack(alignment: .top) {
      IntroBackdrop(stage: stage, frame: frame)
      ZStack(alignment: .topLeading) {
        ForEach(IntroSample.columns.indices, id: \.self) { index in
          if frame.columns[index].content > 0 {
            IntroColumn(sample: IntroSample.columns[index], column: frame.columns[index])
          }
        }
        IntroGreeting(intro: intro, frame: frame)
      }
      .frame(width: IntroStage.size.width, height: IntroStage.size.height, alignment: .topLeading)
      .scaleEffect(stage.scale)
      .frame(width: size.width, height: size.height)
      header(frame)
    }
    .foregroundStyle(Theme.ink)
    .background { ticker }
  }

  /// The controls sit where the guide's Set Up Later does.
  private func header(_ frame: IntroFrame) -> some View {
    ZStack(alignment: .trailing) {
      if intro.phase == .playing || frame.skip > 0 {
        Button { intro.skip() } label: { ShortcutLabel(title: "Skip", keys: "esc") }
          .keyboardShortcut(.cancelAction)
          .opacity(frame.skip)
      }
      if intro.phase != .playing {
        Button("Set Up Later") { guide.setUpLater() }
          .disabled(guide.isBusy)
          .opacity(frame.setUpLater)
      }
    }
    .buttonStyle(KanbanButtonStyle(kind: .ghost))
    .frame(maxWidth: .infinity, alignment: .trailing)
    .padding(.horizontal, 16)
    .frame(height: Theme.Metric.toolbarHeight)
  }

  private var ticker: some View {
    let running = onScreen && intro.isAnimating
    return TimelineView(.animation(paused: !running)) { timeline in
      Color.clear.onChange(of: timeline.date) { _, date in
        if running { intro.tick(at: date) }
      }
    }
    .accessibilityHidden(true)
  }
}

/// The lights, the ring, and the columns that fold into the bars.
private struct IntroBackdrop: View {
  let stage: IntroStage
  let frame: IntroFrame

  var body: some View {
    Canvas { context, _ in
      context.translateBy(x: stage.origin.x, y: stage.origin.y)
      context.scaleBy(x: stage.scale, y: stage.scale)
      light(Theme.introAmbient, frame.ambient, in: CGRect(x: 90, y: 380, width: 1100, height: 640), &context)
      light(Theme.introGlow, frame.glow, in: CGRect(x: 290, y: -70, width: 700, height: 700), &context)
      if let ring = frame.ring {
        context.stroke(
          Path(ellipseIn: CGRect(x: 640, y: 280, width: 0, height: 0).insetBy(dx: -ring.radius, dy: -ring.radius)),
          with: .color(Theme.introRing.opacity(ring.opacity)), lineWidth: ring.radius / 40)
      }
      for (sample, column) in zip(IntroSample.columns, frame.columns) { draw(column, sample.color, context) }
      if frame.stillMark > 0 {
        for (sample, bar) in zip(IntroSample.columns, IntroStage.mark.rects) {
          context.fill(
            Path(roundedRect: bar, cornerRadius: IntroStage.mark.cornerRadius),
            with: .color(sample.color.opacity(frame.stillMark)))
        }
      }
    }
    .accessibilityHidden(true)
    .allowsHitTesting(false)
  }

  private func light(_ color: Color, _ opacity: Double, in rect: CGRect, _ context: inout GraphicsContext) {
    guard opacity > 0 else { return }
    let radius = rect.width / 2
    var context = context
    context.opacity = opacity
    context.translateBy(x: rect.midX, y: rect.midY)
    context.scaleBy(x: 1, y: rect.height / rect.width)
    context.fill(
      Path(ellipseIn: CGRect(x: -radius, y: -radius, width: 2 * radius, height: 2 * radius)),
      with: .radialGradient(
        Gradient(colors: [color, color.opacity(0)]), center: .zero, startRadius: 0, endRadius: radius))
  }

  private func draw(_ column: IntroFrame.Column, _ status: Color, _ context: GraphicsContext) {
    guard column.opacity > 0 else { return }
    var context = context
    context.opacity = column.opacity
    let shape = Path(roundedRect: column.rect, cornerRadius: column.cornerRadius)
    if column.halo > 0.001 {
      context.drawLayer { layer in
        layer.clip(to: shape, options: .inverse)
        layer.addFilter(.blur(radius: 18 * stage.scale))
        layer.fill(shape, with: .color(status.opacity(column.halo)))
      }
    }
    let bar = status.mix(with: Theme.inkBody, by: frame.ink, in: .device)
    context.fill(shape, with: .color(Theme.groupBand.opacity(1 - column.solidity)))
    context.fill(
      shape,
      with: .color(Color.white.mix(with: bar, by: column.solidity, in: .device).opacity(column.solidity)))
    if column.edge > 0 {
      context.stroke(
        Path(
          roundedRect: column.rect.insetBy(dx: 0.5, dy: 0.5), cornerRadius: max(0, column.cornerRadius - 0.5)),
        with: .color(status.opacity(column.edge)), lineWidth: 1)
    }
  }
}

private struct IntroColumn: View {
  let sample: IntroSample
  let column: IntroFrame.Column

  var body: some View {
    VStack(spacing: 10) {
      HStack(spacing: 9) {
        StatusGlyph(sample.status)
        Text(sample.status.name).font(Theme.Font.title)
        Text("\(column.count)").font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
        Spacer(minLength: 0)
      }
      .padding(.horizontal, 2)
      .frame(height: 40)
      card.entrance(column.card)
    }
    .padding(.horizontal, 12)
    .frame(width: column.rect.width, height: column.rect.height, alignment: .top)
    .clipShape(RoundedRectangle(cornerRadius: column.cornerRadius))
    .opacity(column.opacity * column.content)
    .offset(x: column.rect.minX, y: column.rect.minY)
    .accessibilityHidden(true)
    .allowsHitTesting(false)
  }

  private var card: some View {
    let shape = RoundedRectangle(cornerRadius: Theme.Metric.cardRadius)
    return VStack(alignment: .leading, spacing: Theme.Metric.cardGap) {
      HStack {
        Text(sample.id).font(Theme.Font.meta).foregroundStyle(Theme.inkTertiary)
        Spacer()
        AgentAvatars(agents: [AgentBadge(agent: sample.agent)], ring: Theme.card)
      }
      Text(sample.title).font(Theme.Font.title)
      HStack(spacing: 7) {
        StatusGlyph(sample.status)
        Text(sample.status.name).font(Theme.Font.small).foregroundStyle(Theme.inkTertiary)
      }
    }
    .padding(.horizontal, Theme.Metric.cardPaddingH)
    .padding(.vertical, Theme.Metric.cardPaddingV)
    .background(Theme.card, in: shape)
    .overlay(shape.strokeBorder(Theme.cardBorder))
    .shadow(color: Theme.cardShadow, radius: 1, y: 1)
  }
}

private struct IntroSample {
  let status: StatusKind
  let color: Color
  let id: String
  let title: String
  let agent: String

  static let columns = [
    IntroSample(
      status: .working, color: Theme.working, id: "KAN-12", title: "Wire up the welcome intro", agent: "claude"),
    IntroSample(
      status: .needsYou, color: Theme.needsYou, id: "KAN-7", title: "Approve the hook changes", agent: "codex"),
    IntroSample(status: .done, color: Theme.inkTertiary, id: "KAN-3", title: "Ship 0.5.0", agent: "claude"),
  ]
}

private struct IntroGreeting: View {
  let intro: IntroModel
  let frame: IntroFrame

  var body: some View {
    let center = IntroStage.size.width / 2
    HStack(spacing: 10.5) {
      ForEach(Array(zip(["Welcome", "to", "Kanban"], frame.words)), id: \.0) { word, entrance in
        Text(word).tracking(-1.1).entrance(entrance)
      }
    }
    .font(Theme.Font.introTitle)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("Welcome to Kanban")
    .accessibilityAddTraits(.isHeader)
    .accessibilityHidden(frame.words[0].opacity == 0)
    .position(x: center, y: 368)
    Text("Know when your agents need you.")
      .font(Theme.Font.introTagline)
      .foregroundStyle(Theme.inkSecondary)
      .entrance(frame.tagline)
      .accessibilityHidden(frame.tagline.opacity == 0)
      .position(x: center, y: 417)
    if intro.phase != .playing {
      // It stays through the hand-off, when it is invisible, so a second Return goes nowhere.
      Button { intro.getStarted() } label: { ShortcutLabel(title: "Get Started", keys: "⏎", onPrimary: true) }
        .buttonStyle(KanbanButtonStyle(kind: .primary, height: 36))
        .keyboardShortcut(.defaultAction)
        .entrance(frame.start)
        .accessibilityHidden(intro.phase != .waiting)
        .position(x: center, y: 476)
    }
  }
}
