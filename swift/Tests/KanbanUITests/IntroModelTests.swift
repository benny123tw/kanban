import Foundation
import Testing

@testable import KanbanUI

@MainActor
final class FakeIntroPlayer: IntroPlayer {
  var starts = true
  /// What the player reports, or nil when it is not playing.
  var position: TimeInterval?
  private(set) var plays = 0
  private(set) var stops: [TimeInterval] = []

  func play() -> Bool {
    plays += 1
    if starts { position = 0 }
    return starts
  }

  func stop(fadingOver duration: TimeInterval) {
    stops.append(duration)
    position = nil
  }
}

@MainActor
struct IntroModelTests {
  /// An intro whose ticks and player a test moves by hand.
  @MainActor final class Run {
    let player: FakeIntroPlayer?
    private(set) var seen = 0
    private(set) var intro: IntroModel!
    private var date = Date(timeIntervalSinceReferenceDate: 0)

    init(player: FakeIntroPlayer? = FakeIntroPlayer()) {
      self.player = player
      intro = IntroModel(player: player) { [weak self] in self?.seen += 1 }
    }

    func tick(after seconds: TimeInterval = 0) {
      date += seconds
      intro.tick(at: date)
    }

    /// Starts the intro and ticks once with the music at `position`.
    func play(to position: TimeInterval) {
      tick()
      player?.position = position
      tick(after: position)
    }
  }

  @Test func theMusicStartsWithTheFirstTickAndKeepsTheTime() {
    let run = Run()
    #expect(run.player?.plays == 0)
    run.tick()
    #expect(run.player?.plays == 1)
    #expect(run.intro.time == 0)

    run.player?.position = 2.1
    run.tick(after: 5)
    #expect(run.intro.time == 2.1, "the music's time, not the clock's")
    #expect(run.intro.phase == .playing)
    #expect(run.player?.plays == 1)
  }

  @Test func theWelcomeScreenWaitsForGetStarted() {
    let run = Run()
    run.play(to: 9.1)
    #expect(run.intro.phase == .playing)
    #expect(run.seen == 0)
    run.intro.getStarted()
    #expect(run.intro.phase == .playing, "nothing to press yet")

    run.player?.position = 9.2
    run.tick(after: 0.1)
    #expect(run.intro.phase == .waiting)
    #expect(run.seen == 1)
    #expect(run.intro.isAnimating, "Get Started is still fading in")

    run.tick(after: 2)
    #expect(!run.intro.isAnimating)
    run.tick(after: 600)
    #expect(run.intro.phase == .waiting)
    #expect(run.player?.stops == [])
  }

  @Test func timeDoesNotReverseWhenTheMusicEnds() {
    let run = Run()
    run.play(to: 9.3)
    let welcome = run.intro.time
    run.player?.position = 0
    run.tick(after: 0.1)
    #expect(run.intro.time >= welcome)
    #expect(run.intro.phase == .waiting)

    let hidden = Run()
    hidden.play(to: 6)
    hidden.player?.position = nil
    hidden.tick(after: 20)
    #expect(hidden.intro.phase == .waiting, "the music ended while nothing was drawn")
  }

  @Test func getStartedHandsOverWhileTheMusicRingsOn() {
    let run = Run()
    run.play(to: 9.2)
    run.tick(after: 5)
    run.intro.getStarted()
    #expect(run.intro.handoff == 0)
    run.tick(after: 60)
    #expect(run.intro.handoff == 0, "the hand-off starts with the first tick after the wait")
    run.tick(after: 1)
    #expect(run.intro.handoff == 1)
    #expect(run.intro.isAnimating)
    run.tick(after: 0.4)
    #expect(run.intro.phase == .finished)
    #expect(!run.intro.isAnimating)
    #expect(run.player?.stops == [])
    #expect(run.seen == 1)
  }

  @Test func skipGoesToTheWelcomeScreenAndFadesTheMusic() {
    let run = Run()
    run.play(to: 3)
    run.intro.skip()
    #expect(run.intro.phase == .waiting)
    #expect(!run.intro.isAnimating, "the welcome screen is complete at once")
    #expect(run.player?.stops == [0.6])
    #expect(run.seen == 1)

    run.intro.skip()
    #expect(run.player?.stops == [0.6])
    run.intro.getStarted()
    run.tick(after: 1)
    run.tick(after: 1.5)
    #expect(run.intro.phase == .finished)
  }

  @Test func skipStillFadesTheMusicAsTheWelcomeScreenComesIn() {
    let run = Run()
    run.play(to: 9.25)
    #expect(run.intro.phase == .waiting)
    run.intro.skip()
    #expect(run.player?.stops == [0.6])
    #expect(!run.intro.isAnimating)
    #expect(run.intro.phase == .waiting)
    #expect(run.seen == 1)
  }

  @Test func skipWorksBeforeTheFirstTick() {
    let run = Run()
    run.intro.skip()
    run.tick()
    #expect(run.intro.phase == .waiting)
    #expect(run.player?.plays == 0)
  }

  @Test(arguments: [true, false])
  func withoutMusicTheIntroRunsOnTheClock(hasPlayer: Bool) {
    let player = hasPlayer ? FakeIntroPlayer() : nil
    player?.starts = false
    let run = Run(player: player)
    run.tick()
    run.tick(after: 2.5)
    #expect(run.intro.time == 2.5)
    run.tick(after: 6.7)
    #expect(run.intro.phase == .waiting)
    #expect(run.seen == 1)
  }

  @Test func musicThatStopsPartwayLeavesTheClockToFinish() {
    let run = Run()
    run.play(to: 4)
    run.player?.position = nil
    run.tick(after: 0.5)
    #expect(run.intro.time == 4.5)
    run.tick(after: 5)
    #expect(run.intro.phase == .waiting)
  }

  @Test func musicThatStallsIsDroppedAfterThreeSeconds() {
    let run = Run()
    run.play(to: 4)
    for _ in 0..<5 { run.tick(after: 0.5) }
    #expect(run.intro.time == 4, "still waiting for the music")
    #expect(run.player?.stops == [])

    run.tick(after: 0.5)
    #expect(run.player?.stops == [0], "it must not come back out of step")
    let dropped = run.intro.time
    run.tick(after: 1)
    #expect(run.intro.time == dropped + 1)
    run.player?.position = 1
    run.tick(after: 1)
    #expect(run.intro.time == dropped + 2)
  }

  @Test func closingTheWindowMidIntroStartsItOver() {
    let run = Run()
    run.play(to: 6)
    run.intro.windowClosed()
    #expect(run.player?.stops == [0])
    #expect(run.intro.phase == .playing)
    #expect(run.intro.time == 0)
    #expect(run.seen == 0)

    run.tick(after: 60)
    #expect(run.player?.plays == 2)
    #expect(run.intro.time == 0)
  }

  @Test func closingTheWelcomeScreenFadesTheMusicAndKeepsWaiting() {
    let run = Run()
    run.play(to: 9.2)
    run.intro.windowClosed()
    #expect(run.player?.stops == [0.6])
    run.tick(after: 60)
    #expect(run.intro.phase == .waiting)
    #expect(run.player?.plays == 1)
  }

  @Test func closingDuringTheHandOffLeavesTheGuide() {
    let run = Run()
    run.play(to: 9.2)
    run.intro.getStarted()
    run.intro.windowClosed()
    #expect(run.intro.phase == .finished)
    #expect(run.player?.stops == [0.6])
  }
}
