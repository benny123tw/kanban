import AVFoundation
import KanbanUI

final class IntroMusic: IntroPlayer {
  private let player: AVAudioPlayer?
  private var stopping: Task<Void, Never>?

  init(url: URL? = Bundle.main.url(forResource: "Intro", withExtension: "m4a")) {
    player = url.flatMap { try? AVAudioPlayer(contentsOf: $0) }
  }

  func play() -> Bool {
    guard let player else { return false }
    stopping?.cancel()
    player.volume = 1
    player.currentTime = 0
    return player.play()
  }

  var position: TimeInterval? {
    guard let player, player.isPlaying else { return nil }
    return player.currentTime
  }

  func stop(fadingOver duration: TimeInterval) {
    guard let player, player.isPlaying else { return }
    stopping?.cancel()
    guard duration > 0 else { return player.stop() }
    player.setVolume(0, fadeDuration: duration)
    // Holds the player until the fade ends, because its owner may let go of it right away.
    stopping = Task {
      try? await Task.sleep(for: .seconds(duration))
      if !Task.isCancelled { player.stop() }
    }
  }
}
