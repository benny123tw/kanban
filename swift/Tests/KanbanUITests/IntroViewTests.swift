import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

/// The first launch in an offscreen window, where the intro only moves when a test ticks it.
@MainActor
@Suite(.serialized) struct IntroViewTests {
  @MainActor struct Hosted {
    let window: NSWindow
    let gate: SetupGate
    let guide: SetupModel
    let intro: IntroModel
    let player: FakeIntroPlayer
    let defaults: TemporaryDefaults

    func tick(at seconds: TimeInterval) async {
      intro.tick(at: Date(timeIntervalSinceReferenceDate: seconds))
      await window.settle(turns: 3)
    }

    func press(_ characters: String, keyCode: UInt16) async throws {
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, characters: characters,
          charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode))
      _ = window.performKeyEquivalent(with: event)
      await window.settle(turns: 3)
    }

    func pressReturn() async throws { try await press("\r", keyCode: 36) }
    func pressEscape() async throws { try await press("\u{1b}", keyCode: 53) }

    func picture() throws -> NSBitmapImageRep {
      let host = try #require(window.contentView)
      let picture = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
      host.cacheDisplay(in: host.bounds, to: picture)
      return picture
    }

    func close() {
      window.close()
      defaults.remove()
    }
  }

  private func host(
    _ size: CGSize = Theme.Metric.windowDefault, appearance: NSAppearance.Name = .darkAqua, reduceMotion: Bool = false
  ) async throws -> Hosted {
    _ = NSApplication.shared
    let defaults = try TemporaryDefaults()
    let player = FakeIntroPlayer()
    player.starts = false
    let gate = SetupGate(defaults: defaults.defaults, makeIntroPlayer: { player }) {
      SetupModel(service: FakeSetupService(), finish: $0)
    }
    gate.launch()
    let window = NSWindow(
      contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: appearance)
    let root = SetupRoot(model: BoardModel(dataDirectory: nil, launchError: ""), setup: gate)
      .environment(\._accessibilityReduceMotion, reduceMotion)
    let host = NSHostingView(rootView: root)
    host.sizingOptions = []
    window.contentView = host
    await window.settle()
    return Hosted(
      window: window, gate: gate, guide: try #require(gate.guide), intro: try #require(gate.intro), player: player,
      defaults: defaults)
  }

  /// The intro leaves between two frames, so the last one it draws has to be the guide itself.
  @Test(
    arguments: [Theme.Metric.windowDefault, Theme.Metric.windowMinimum, CGSize(width: 1500, height: 900)],
    [NSAppearance.Name.darkAqua, .aqua])
  func theLastFrameIsTheGuide(size: CGSize, appearance: NSAppearance.Name) async throws {
    let hosted = try await host(size, appearance: appearance)
    defer { hosted.close() }
    await hosted.tick(at: 0)
    await hosted.tick(at: 11)
    hosted.intro.getStarted()
    await hosted.tick(at: 12)
    let early = try hosted.picture()
    await hosted.tick(at: 13.299)
    let last = try hosted.picture()
    #expect(hosted.intro.phase != .finished)
    await hosted.tick(at: 13.4)
    #expect(hosted.intro.phase == .finished)
    let guide = try hosted.picture()

    #expect(try looksTheSame(last, guide))
    #expect(try !looksTheSame(early, guide), "the pictures do differ earlier on")
  }

  @Test func returnGetsStartedOnceAndReachesTheGuideOnlyAfterTheHandOff() async throws {
    let hosted = try await host()
    defer { hosted.close() }
    await hosted.tick(at: 0)
    await hosted.tick(at: 5)
    try await hosted.pressReturn()
    #expect(hosted.intro.phase == .playing)
    #expect(hosted.guide.step == .welcome)

    await hosted.tick(at: 9.2)
    try await hosted.pressReturn()
    #expect(hosted.intro.handoff == 0)
    await hosted.tick(at: 10)
    await hosted.tick(at: 11)
    try await hosted.pressReturn()
    #expect(hosted.intro.handoff == 1)
    #expect(hosted.guide.step == .welcome)

    await hosted.tick(at: 11.4)
    #expect(hosted.intro.phase == .finished)
    try await hosted.pressReturn()
    #expect(hosted.guide.step == .tools)
  }

  @Test func escapeSkipsFromTheFirstFrame() async throws {
    let hosted = try await host()
    defer { hosted.close() }
    try await hosted.pressEscape()
    #expect(hosted.intro.phase == .waiting)
    #expect(hosted.guide.step == .welcome)
    try await hosted.pressReturn()
    #expect(hosted.intro.handoff == 0)
  }

  @Test func closingTheWindowStartsTheIntroOver() async throws {
    let hosted = try await host()
    defer { hosted.close() }
    await hosted.tick(at: 0)
    await hosted.tick(at: 5)
    #expect(hosted.intro.time == 5)
    hosted.window.close()
    #expect(hosted.intro.time == 0)
    #expect(hosted.intro.phase == .playing)
  }

  /// Whether every channel of every pixel is the same, give or take the rounding at a curve's edge.
  private func looksTheSame(_ first: NSBitmapImageRep, _ second: NSBitmapImageRep) throws -> Bool {
    let width = first.bytesPerRow
    try #require(first.bitsPerSample == 8 && second.bytesPerRow == width && second.pixelsHigh == first.pixelsHigh)
    let (a, b) = (try #require(first.bitmapData), try #require(second.bitmapData))
    for row in 0..<first.pixelsHigh where memcmp(a + row * width, b + row * width, width) != 0 {
      for index in row * width..<(row + 1) * width where abs(Int(a[index]) - Int(b[index])) > 8 { return false }
    }
    return true
  }
}
