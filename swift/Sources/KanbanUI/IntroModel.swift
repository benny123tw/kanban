import Foundation
import Observation

/// Plays the intro's music.
@MainActor
public protocol IntroPlayer: AnyObject {
  /// Starts from the beginning, and says whether the music plays.
  func play() -> Bool
  /// Seconds into the music, or nil when it is not playing.
  var position: TimeInterval? { get }
  func stop(fadingOver duration: TimeInterval)
}

/// The welcome intro: it plays along with the music, waits for Get Started, and hands over to the setup guide.
/// The music can ring on after the intro has finished.
@MainActor @Observable
final class IntroModel {
  enum Phase: Equatable {
    case playing
    case waiting
    /// The seconds since Get Started.
    case handingOff(TimeInterval)
    case finished
  }

  /// What moves `time` while the intro plays.
  private enum Clock {
    case unstarted
    case music(position: TimeInterval, reachedAt: Date)
    case ticks
  }

  static let fadeDuration: TimeInterval = 0.6
  static let stallLimit: TimeInterval = 3

  private(set) var phase = Phase.playing
  private(set) var time: TimeInterval = 0

  private let player: (any IntroPlayer)?
  /// Called once the intro has been seen or skipped, so it does not play again.
  private let played: @MainActor () -> Void
  private var clock = Clock.unstarted
  private var lastTick: Date?

  init(player: (any IntroPlayer)?, played: @escaping @MainActor () -> Void) {
    self.player = player
    self.played = played
  }

  /// Seconds since Get Started, until the guide has taken over.
  var handoff: TimeInterval? {
    if case .handingOff(let seconds) = phase { seconds } else { nil }
  }

  /// False once ticks no longer change the picture.
  var isAnimating: Bool {
    switch phase {
    case .playing, .handingOff: true
    case .waiting: time < IntroScore.settled
    case .finished: false
    }
  }

  func tick(at date: Date) {
    let elapsed = lastTick.map { max(0, date.timeIntervalSince($0)) } ?? 0
    lastTick = date
    switch phase {
    case .playing:
      play(at: date, elapsed: elapsed)
      if time >= IntroScore.ready { welcome() }
    case .waiting:
      advance(to: time + elapsed)
    case .handingOff(let seconds):
      advance(to: time + elapsed)
      let seconds = seconds + elapsed
      phase = seconds < IntroFrame.handoffDuration ? .handingOff(seconds) : .finished
    case .finished:
      break
    }
  }

  func skip() {
    // The button is still fading out when the welcome screen begins to wait.
    guard phase == .playing || (phase == .waiting && isAnimating) else { return }
    player?.stop(fadingOver: Self.fadeDuration)
    advance(to: IntroScore.settled)
    if phase == .playing { welcome() }
  }

  func getStarted() {
    guard phase == .waiting else { return }
    // Ticks stop on the settled welcome screen, so the last one may be minutes old.
    lastTick = nil
    phase = .handingOff(0)
  }

  /// Ends the intro wherever it is, and the music with it.
  func end() {
    player?.stop(fadingOver: Self.fadeDuration)
    if phase == .playing { played() }
    phase = .finished
  }

  func windowClosed() {
    switch phase {
    case .playing:
      player?.stop(fadingOver: 0)
      clock = .unstarted
      lastTick = nil
      time = 0
    case .waiting:
      player?.stop(fadingOver: Self.fadeDuration)
    case .handingOff, .finished:
      end()
    }
  }

  private func welcome() {
    phase = .waiting
    played()
  }

  private func play(at date: Date, elapsed: TimeInterval) {
    switch clock {
    case .unstarted:
      clock = player?.play() == true ? .music(position: 0, reachedAt: date) : .ticks
    case .music(let reached, let reachedAt):
      if let position = player?.position, position > reached {
        clock = .music(position: position, reachedAt: date)
        advance(to: position)
      } else if player?.position == nil || date.timeIntervalSince(reachedAt) >= Self.stallLimit {
        player?.stop(fadingOver: 0)
        clock = .ticks
        advance(to: time + elapsed)
      }
    case .ticks:
      advance(to: time + elapsed)
    }
  }

  /// `time` only moves forward, and not past the settled welcome screen.
  private func advance(to newTime: TimeInterval) {
    time = max(time, min(newTime, IntroScore.settled))
  }
}
