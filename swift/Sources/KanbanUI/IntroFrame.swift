import CoreGraphics
import Foundation

/// When the picture lands on the music, in seconds. The notes' times come from the score in
/// swift/Resources/Intro.music.js, so a change on either side needs the same change on the other.
enum IntroScore {
  static let cards: [TimeInterval] = [2.5, 3.75, 5.0]
  static let resolve: TimeInterval = 7.5
  /// The last three notes of the harp run.
  static let words: [TimeInterval] = [8.333, 8.542, 8.75]
  static let tagline: TimeInterval = 8.95
  static let ready: TimeInterval = 9.2
  /// Everything on the welcome screen is in place, while the music's tail still rings.
  static let settled: TimeInterval = 11
}

/// Where the intro is drawn: a fixed-size stage, centred in the window and scaled down to fit, never up.
struct IntroStage: Equatable {
  static let size = CGSize(width: 1280, height: 800)
  static let columns = [170, 490, 810].map { CGRect(x: $0, y: 170, width: 300, height: 360) }
  static let mark = BoardMark.Bars(in: CGRect(x: 600, y: 244, width: 80, height: 72))

  let scale: CGFloat
  let origin: CGPoint

  init(window: CGSize) {
    scale = min(1, window.width / Self.size.width, window.height / Self.size.height)
    origin = CGPoint(
      x: (window.width - Self.size.width * scale) / 2, y: (window.height - Self.size.height * scale) / 2)
  }

  /// The bars SwiftUI draws for a mark at `bounds` in the window, in stage points. SwiftUI moves the edges of each
  /// bar's frame to whole pixels, so the bars' proportions alone would end a fraction of a point away.
  func mark(inWindow bounds: CGRect, pixelLength: CGFloat) -> BoardMark.Bars {
    func toPixels(_ value: CGFloat) -> CGFloat { (value / pixelLength).rounded() * pixelLength }
    var bars = BoardMark.Bars(in: bounds)
    bars.rects = bars.rects.map { bar in
      let (left, top) = (toPixels(bar.minX), toPixels(bar.minY))
      return CGRect(
        x: (left - origin.x) / scale, y: (top - origin.y) / scale,
        width: (toPixels(bar.maxX) - left) / scale, height: (toPixels(bar.maxY) - top) / scale)
    }
    bars.cornerRadius /= scale
    return bars
  }
}

/// How far a piece of a screen has come in. By default it is in place.
struct Entrance: Equatable {
  var opacity = 1.0
  var offset: CGFloat = 0
}

/// One moment of the welcome intro, in stage points.
struct IntroFrame: Equatable {
  struct Column: Equatable {
    var rect: CGRect
    var cornerRadius: CGFloat
    var opacity: Double
    /// 0 is the empty column's ground and 1 the solid bar it folds into.
    var solidity: Double
    var edge: Double
    var halo: Double
    var content: Double
    var card: Entrance
    var count: Int
  }

  struct Ring: Equatable {
    var radius: CGFloat
    var opacity: Double
  }

  static let handoffDuration: TimeInterval = 1.3

  let ambient: Double
  let glow: Double
  let ring: Ring?
  let columns: [Column]
  /// The mark that fades in where it stands when the columns may not fold into it.
  let stillMark: Double
  /// How far the bars have turned from their status colours to the guide mark's ink.
  let ink: Double
  let words: [Entrance]
  let tagline: Entrance
  let start: Entrance
  let skip: Double
  let setUpLater: Double

  /// `handoff` is the seconds since Get Started, and `target` the guide's welcome mark, where the bars end.
  init(time: TimeInterval, handoff: TimeInterval?, reduceMotion: Bool, target: BoardMark.Bars?) {
    let go = handoff ?? 0
    let assembled = progress(go, over: 0.9)
    let content = 1 - progress(time, from: IntroScore.resolve, over: 0.25)
    let resolved = progress(time, from: IntroScore.resolve, over: 0.6)
    let fold = reduceMotion ? 0 : easeInOut(progress(time, from: IntroScore.resolve + 0.05, over: 0.85))
    let glide = reduceMotion ? 0 : easeInOut(progress(go, from: 0.05, over: 0.7))
    let target = target ?? IntroStage.mark
    let barRadius = lerp(IntroStage.mark.cornerRadius, target.cornerRadius, glide)

    ink = glide
    columns = IntroStage.columns.indices.map { index in
      let beat = IntroScore.cards[index]
      let arrival = easeOut(progress(time, from: 0.5 + Double(index) * 0.35, over: 1.1))
      let flash = decay(time, from: beat, over: 0.55)
      let chime = decay(time, from: IntroScore.words[index], over: 0.6)
      let drop = progress(time, from: beat - 0.45, over: 0.45)
      let bar = lerp(IntroStage.mark.rects[index], target.rects[index], glide)
      return Column(
        rect: lerp(IntroStage.columns[index], bar, fold)
          .offsetBy(dx: 0, dy: reduceMotion ? 0 : (1 - arrival) * 14),
        cornerRadius: lerp(10, barRadius, fold),
        opacity: arrival * (reduceMotion ? 1 - resolved : 1),
        solidity: fold,
        edge: (0.07 + 0.55 * flash) * (1 - fold),
        halo: max(0.22 * flash * content, 0.6 * chime * (1 - glide)),
        content: content,
        card: reduceMotion
          ? Entrance(opacity: progress(time, from: beat - 0.2, over: 0.3))
          : Entrance(opacity: min(1, drop * 2.2), offset: (1 - overshoot(drop)) * -150),
        count: time >= beat ? 1 : 0)
    }
    stillMark = reduceMotion ? resolved * (1 - progress(go, over: 0.3)) : 0

    ambient =
      0.9 * easeOut(progress(time, over: 2.6)) * (1 - 0.5 * progress(time, from: IntroScore.resolve, over: 1))
      * (1 - assembled)
    glow =
      time < IntroScore.resolve
      ? 0
      : (0.75 * decay(time, from: IntroScore.resolve, over: 0.9)
        + 0.35 * progress(time, from: IntroScore.resolve, over: 1.2)) * (1 - assembled)
    let spread = progress(time, from: IntroScore.resolve, over: 1.3)
    ring =
      reduceMotion || time < IntroScore.resolve || spread == 1
      ? nil : Ring(radius: 60 * (0.6 + 2 * easeOut(spread)), opacity: 0.36 * (1 - spread))

    let leaving = easeOut(progress(go, over: 0.25))
    func greeting(_ progress: Double, from distance: CGFloat) -> Entrance {
      var entrance = Entrance.rising(progress, from: distance, still: reduceMotion)
      entrance.opacity *= 1 - leaving
      if !reduceMotion { entrance.offset -= 12 * leaving }
      return entrance
    }
    words = IntroScore.words.map { note in
      greeting(
        reduceMotion
          ? progress(time, from: IntroScore.words[0], over: 0.5) : easeOut(progress(time, from: note, over: 0.4)),
        from: 12)
    }
    tagline = greeting(easeOut(progress(time, from: IntroScore.tagline, over: 0.6)), from: 8)
    let ready = easeOut(progress(time, from: IntroScore.ready, over: 0.6))
    start = .rising(ready * (1 - leaving), from: 8, still: reduceMotion)
    skip = ready > 0.5 ? 0 : progress(time, over: 0.6) * (1 - ready)
    setUpLater = ready > 0.5 ? ready : 0
  }
}

/// How far each piece of the guide's welcome page has come in behind the intro.
struct GuideEntrance: Equatable {
  var tile = Entrance()
  var mark = Entrance()
  var heading = Entrance()
  var card = Entrance()
  var note = Entrance()
  /// The progress dots and the footer.
  var chrome = Entrance()
  var setUpLater = Entrance()
}

extension GuideEntrance {
  /// The page behind an intro that handed over `handoff` seconds ago, or has not yet.
  init(handoff: TimeInterval?, reduceMotion: Bool) {
    let go = handoff ?? 0
    func piece(from start: TimeInterval, rising distance: CGFloat) -> Entrance {
      reduceMotion
        ? Entrance(opacity: progress(go, from: 0.2, over: 0.4))
        : .rising(easeOut(progress(go, from: start, over: 0.5)), from: distance, still: false)
    }
    tile = reduceMotion ? piece(from: 0, rising: 0) : Entrance(opacity: progress(go, from: 0.4, over: 0.35))
    // The intro draws the bars until it leaves, and Set Up Later too.
    mark = Entrance(opacity: reduceMotion ? 1 : 0)
    heading = piece(from: 0.5, rising: 10)
    card = piece(from: 0.62, rising: 10)
    note = piece(from: 0.74, rising: 8)
    chrome = piece(from: 0.8, rising: 0)
    setUpLater = Entrance(opacity: 0)
  }
}

extension Entrance {
  fileprivate static func rising(_ progress: Double, from distance: CGFloat, still: Bool) -> Entrance {
    Entrance(opacity: progress, offset: still ? 0 : (1 - progress) * distance)
  }
}

private func progress(_ time: TimeInterval, from start: TimeInterval = 0, over duration: TimeInterval) -> Double {
  min(1, max(0, (time - start) / duration))
}

private func decay(_ time: TimeInterval, from start: TimeInterval, over duration: TimeInterval) -> Double {
  time < start ? 0 : exp(-(time - start) / duration)
}

private func easeOut(_ progress: Double) -> Double { 1 - pow(1 - progress, 3) }

private func easeInOut(_ progress: Double) -> Double {
  progress < 0.5 ? 4 * pow(progress, 3) : 1 - pow(2 - 2 * progress, 3) / 2
}

private func overshoot(_ progress: Double) -> Double {
  1 + 2.7 * pow(progress - 1, 3) + 1.7 * pow(progress - 1, 2)
}

private func lerp(_ from: CGFloat, _ to: CGFloat, _ progress: Double) -> CGFloat {
  from + (to - from) * progress
}

private func lerp(_ from: CGRect, _ to: CGRect, _ progress: Double) -> CGRect {
  CGRect(
    x: lerp(from.minX, to.minX, progress), y: lerp(from.minY, to.minY, progress),
    width: lerp(from.width, to.width, progress), height: lerp(from.height, to.height, progress))
}
