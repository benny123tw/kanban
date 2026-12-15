import SwiftUI

/// A filled disc with a check, green unless told otherwise. It draws itself when `drawn` turns true, and stays still when it is already drawn
/// as it first appears.
struct DrawnCheck: View {
  /// Seconds from the start: the ring closes around the edge, the disc fills it, then the check is drawn.
  struct Timing {
    let ring: TimeInterval?
    let disc: TimeInterval
    let check: TimeInterval
    /// The check's stroke, as a part of the size.
    var weight: CGFloat = 0.115

    static let mark = Timing(ring: 0.28, disc: 0.18, check: 0.28)
    static let large = Timing(ring: 0.42, disc: 0.30, check: 0.46, weight: 0.0875)
    static let icon = Timing(ring: nil, disc: 0.04, check: 0.14)
  }

  let drawn: Bool
  let size: CGFloat
  var timing = Timing.mark
  var delay: TimeInterval = 0
  var animates = true
  var halo = false
  /// The disc is a circle without one.
  var cornerRadius: CGFloat?
  var fill = Theme.success
  var check = Color.white
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.checkSpeed) private var speed

  var body: some View {
    ZStack {
      if halo, !reduceMotion {
        Circle()
          .stroke(Theme.success, lineWidth: size * 0.14)
          .modifier(Halo(progress: drawn ? 1 : 0))
          .animation(motion(.easeOut(duration: 0.5), after: timing.check), value: drawn)
      }
      if let ring = timing.ring {
        let width = size * SetupMarkView.ringWidth / 16
        Circle()
          .inset(by: width / 2)
          .trim(from: 0, to: drawn ? 1 : 0)
          .stroke(Theme.success, style: StrokeStyle(lineWidth: width, lineCap: .round))
          .rotationEffect(.degrees(-90))
          .animation(motion(.easeOut(duration: ring), after: 0), value: drawn)
      }
      RoundedRectangle(cornerRadius: cornerRadius ?? size / 2)
        .fill(fill)
        .scaleEffect(drawn ? 1 : 0)
        .animation(motion(Theme.Motion.checkFill, after: timing.disc, leaving: Theme.Motion.checkLeave), value: drawn)
      CheckShape()
        .trim(from: 0, to: drawn ? 1 : 0)
        .stroke(check, style: StrokeStyle(lineWidth: size * timing.weight, lineCap: .round, lineJoin: .round))
        .animation(motion(Theme.Motion.checkDraw, after: timing.check), value: drawn)
    }
    .frame(width: size, height: size)
    .opacity(drawn || !reduceMotion ? 1 : 0)
    .animation(reduceMotion && animates ? Theme.Motion.hover.speed(speed) : nil, value: drawn)
    // Otherwise the pieces also animate to a new place when the row around them moves.
    .geometryGroup()
    .accessibilityHidden(true)
  }

  private func motion(_ entering: Animation, after start: TimeInterval, leaving: Animation? = nil) -> Animation? {
    guard animates, !reduceMotion else { return nil }
    return drawn ? entering.delay(start + delay).speed(speed) : leaving
  }
}

private struct CheckShape: Shape {
  func path(in rect: CGRect) -> Path {
    Path { path in
      path.move(to: CGPoint(x: 7, y: 12.6))
      path.addLine(to: CGPoint(x: 10.4, y: 16))
      path.addLine(to: CGPoint(x: 17.2, y: 8.8))
    }
    .applying(CGAffineTransform(scaleX: rect.width / 24, y: rect.height / 24))
  }
}

/// Invisible at both ends, so a halo at rest leaves nothing behind.
private struct Halo: ViewModifier, Animatable {
  var progress: Double
  nonisolated var animatableData: Double {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    content
      .scaleEffect(0.9 + 0.85 * progress)
      .opacity(progress > 0 ? 0.5 * (1 - progress) : 0)
  }
}

enum SetupMark {
  case idle, working, ok, attention, failed, skipped
}

/// Where one item of the setup guide stands. Callers supply the words.
struct SetupMarkView: View {
  nonisolated static let ringWidth: CGFloat = 1.5

  let mark: SetupMark
  var delay: TimeInterval = 0
  /// False where the result was already there and the guide only read it.
  var animates = true
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.checkSpeed) private var speed

  var body: some View {
    ZStack {
      Circle()
        .strokeBorder(Theme.done, lineWidth: Self.ringWidth)
        .opacity(mark == .idle || mark == .working ? 1 : 0)
        .animation(
          mark == .ok && animates && !reduceMotion ? .easeOut(duration: 0.28).delay(delay).speed(speed) : nil,
          value: mark)
      switch mark {
      case .idle, .ok: EmptyView()
      case .working: SetupSpinner(spins: !reduceMotion)
      case .attention, .failed: SetupDot(failed: mark == .failed)
      case .skipped: Capsule().fill(Theme.done).frame(width: 8, height: 1.5)
      }
      DrawnCheck(drawn: mark == .ok, size: 16, delay: delay, animates: animates)
    }
    .frame(width: 16, height: 16)
    .geometryGroup()
    .accessibilityHidden(true)
  }
}

struct SetupDot: View {
  let failed: Bool

  var body: some View {
    RoundedRectangle(cornerRadius: failed ? 2 : 4)
      .fill(failed ? Theme.blocked : Theme.needsYou)
      .frame(width: 8, height: 8)
  }
}

private struct SetupSpinner: View {
  let spins: Bool
  @State private var shown = false

  var body: some View {
    WorkingSpinner(color: NSColor(Theme.success), spins: spins, arc: .setupMark)
      .frame(width: 16, height: 16)
      .opacity(shown ? 1 : 0)
      .task {
        try? await Task.sleep(for: Theme.Motion.loaderDelay)
        if !Task.isCancelled { shown = true }
      }
  }
}
