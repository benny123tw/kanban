import CoreGraphics
import Testing

@testable import KanbanUI

private func frame(
  at time: Double, handoff: Double? = nil, reduceMotion: Bool = false, target: BoardMark.Bars? = nil
) -> IntroFrame {
  IntroFrame(time: time, handoff: handoff, reduceMotion: reduceMotion, target: target)
}

private func isClose(_ first: CGRect, _ second: CGRect) -> Bool {
  zip([first.minX, first.minY, first.maxX, first.maxY], [second.minX, second.minY, second.maxX, second.maxY])
    .allSatisfy { abs($0 - $1) < 0.001 }
}

struct IntroFrameTests {
  @Test(arguments: [0, 1, 2], [false, true])
  func eachCardLandsOnItsNote(index: Int, reduceMotion: Bool) {
    let note = [2.5, 3.75, 5.0][index]
    func column(at time: Double) -> IntroFrame.Column { frame(at: time, reduceMotion: reduceMotion).columns[index] }
    #expect(column(at: note - 0.5).card.opacity == 0)
    #expect(column(at: note - 0.01).count == 0)
    #expect(column(at: note).count == 1)
    #expect(column(at: note).edge > column(at: note - 0.01).edge + 0.5, "the column flashes")
    #expect(column(at: note + 0.11).card == Entrance())
  }

  @Test func theBoardFoldsIntoTheMarkOnTheStrike() {
    let board = frame(at: 7.5)
    #expect(board.columns.map(\.solidity) == [0, 0, 0])
    #expect(board.columns.map(\.content) == [1, 1, 1])
    #expect(board.columns.map(\.rect.width) == [300, 300, 300])

    let folding = frame(at: 7.9)
    #expect(folding.columns.allSatisfy { 0 < $0.solidity && $0.solidity < 1 && $0.content == 0 })

    let mark = frame(at: 8.4).columns
    #expect(mark.map(\.solidity) == [1, 1, 1])
    #expect(zip(mark.map(\.rect.height), [72, 48, 28]).allSatisfy { abs($0 - $1) < 0.001 })
    #expect(mark.allSatisfy { abs($0.rect.minY - 244) < 0.001 })
  }

  @Test func theRingSpreadsFromTheStrikeAndGoes() throws {
    #expect(frame(at: 7.49).ring == nil)
    let start = try #require(frame(at: 7.5).ring)
    let later = try #require(frame(at: 8).ring)
    #expect(later.radius > start.radius)
    #expect(later.opacity < start.opacity)
    #expect(frame(at: 9).ring == nil)
  }

  @Test(arguments: zip([0, 1, 2], [8.333, 8.542, 8.75]))
  func reduceMotionKeepsEachWordOnItsNote(word: Int, note: Double) {
    #expect(frame(at: note, reduceMotion: true).words[word].opacity == 0)
    #expect(frame(at: note + 0.05, reduceMotion: true).words[word].opacity > 0)
  }

  @Test(arguments: zip([0, 1, 2], [8.333, 8.542, 8.75]))
  func eachWordComesInOnItsNoteWithItsBar(word: Int, note: Double) {
    let before = frame(at: note - 0.01)
    let after = frame(at: note + 0.05)
    #expect(before.words[word].opacity == 0)
    #expect(after.words[word].opacity > 0)
    #expect(after.columns[word].halo > before.columns[word].halo + 0.4, "its bar glows")
    #expect(frame(at: note + 0.4).words[word] == Entrance())
  }

  @Test func setUpLaterReplacesSkipWhenGetStartedAppears() {
    let playing = frame(at: 9.2)
    #expect(playing.skip == 1)
    #expect(playing.setUpLater == 0)
    #expect(playing.start.opacity == 0)

    let welcome = frame(at: 11)
    #expect(welcome.skip == 0)
    #expect(welcome.setUpLater == 1)
    #expect(welcome.start == Entrance())
    #expect(welcome.tagline == Entrance())
  }

  /// The guide's mark is 18 pt wide here, so its bars' edges fall between the pixels of a Retina display.
  @Test(
    arguments: [CGSize(width: 1280, height: 800), CGSize(width: 960, height: 600), CGSize(width: 1728, height: 1000)])
  func theBarsEndOnTheGuidesMark(window: CGSize) {
    let target = CGRect(x: window.width / 2 - 267, y: 150, width: 18, height: 16.2)
    let stage = IntroStage(window: window)
    let last = frame(at: 11, handoff: 1.3, target: stage.mark(inWindow: target, pixelLength: 0.5))
    let drawn = [
      CGRect(x: 0, y: 0, width: 4.5, height: 16), CGRect(x: 6.5, y: 0, width: 5, height: 11),
      CGRect(x: 13.5, y: 0, width: 4.5, height: 6.5),
    ]
    for (column, bar) in zip(last.columns, drawn) {
      let inWindow = CGRect(
        x: stage.origin.x + column.rect.minX * stage.scale, y: stage.origin.y + column.rect.minY * stage.scale,
        width: column.rect.width * stage.scale, height: column.rect.height * stage.scale)
      #expect(isClose(inWindow, bar.offsetBy(dx: target.minX, dy: target.minY)))
    }
    #expect(last.ink == 1)
  }

  @Test func theStageIsCentredAndOnlyEverScaledDown() {
    let small = IntroStage(window: CGSize(width: 960, height: 700))
    #expect(small.scale == 0.75)
    #expect(small.origin == CGPoint(x: 0, y: 50))
    let large = IntroStage(window: CGSize(width: 1680, height: 1000))
    #expect(large.scale == 1)
    #expect(large.origin == CGPoint(x: 200, y: 100))
  }

  @Test func theGuideComesInAfterGetStarted() {
    let waiting = GuideEntrance(handoff: nil, reduceMotion: false)
    for piece in [waiting.tile, waiting.heading, waiting.card, waiting.note, waiting.chrome, waiting.setUpLater] {
      #expect(piece.opacity == 0)
    }
    let last = GuideEntrance(handoff: IntroFrame.handoffDuration, reduceMotion: false)
    for piece in [last.tile, last.heading, last.card, last.note, last.chrome] {
      #expect(piece.opacity > 0.999)
      #expect(abs(piece.offset) < 0.01)
    }
    #expect(frame(at: 11, handoff: 0.25).words.allSatisfy { $0.opacity == 0 })
  }

  @Test func reduceMotionFadesEverythingInPlace() {
    let steps = stride(from: 0, through: 11, by: 0.05)
    let frames =
      steps.map { frame(at: $0, reduceMotion: true) }
      + stride(from: 0, through: 1.3, by: 0.05).map { frame(at: 11, handoff: $0, reduceMotion: true) }
    for frame in frames {
      #expect(frame.columns.map(\.rect) == IntroStage.columns)
      #expect((frame.words + [frame.tagline, frame.start] + frame.columns.map(\.card)).allSatisfy { $0.offset == 0 })
      #expect(frame.ring == nil)
    }
    for handoff in stride(from: 0, through: 1.3, by: 0.05) {
      let guide = GuideEntrance(handoff: handoff, reduceMotion: true)
      let pieces = [guide.tile, guide.mark, guide.heading, guide.card, guide.note, guide.chrome]
      #expect(pieces.allSatisfy { $0.offset == 0 })
    }

    let welcome = frame(at: 11, reduceMotion: true)
    #expect(welcome.columns.allSatisfy { $0.opacity == 0 })
    #expect(welcome.stillMark == 1)
    #expect(welcome.words == [Entrance(), Entrance(), Entrance()])
    #expect(frame(at: 7.5, reduceMotion: true).stillMark == 0)
  }
}
