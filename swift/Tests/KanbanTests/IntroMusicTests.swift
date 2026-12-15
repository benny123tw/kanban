import Foundation
import Testing

@testable import Kanban

@MainActor
@Test func aMissingOrUnreadableIntroFilePlaysNothing() throws {
  let unreadable = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).m4a")
  try Data("not audio".utf8).write(to: unreadable)
  defer { try? FileManager.default.removeItem(at: unreadable) }

  for url in [nil, unreadable] {
    let music = IntroMusic(url: url)
    #expect(!music.play())
    #expect(music.position == nil)
    music.stop(fadingOver: 0.6)
  }
}
