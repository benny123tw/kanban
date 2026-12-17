import AppKit
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests open the palette too.
extension PaletteWindowTests {
  /// Unassigned lists loose and then alpha, which has enough activity to scroll.
  private func hostSessions() async throws -> Hosted {
    let hosted = try await host(showing: .board(reduceMotion: true), fromLogs: true)
    let start = wallMs() - 120_000
    for turn in UInt64(0)..<30 {
      for (event, offset) in [("UserPromptSubmit", turn * 2), ("Stop", turn * 2 + 1)] {
        try append(
          #"{"ts_ms":\#(start + offset),"agent":"claude","session_id":"alpha-1","event":"\#(event)"}"#,
          to: hosted.directory.appendingPathComponent("events.jsonl"))
      }
    }
    await hosted.model.refresh()
    return hosted
  }

  @Test func sessionKeysWalkTheListScrollAndEscComesBack() async throws {
    let hosted = try await hostSessions()
    defer { hosted.close() }
    hosted.model.section = .waiting
    await hosted.model.open(.session("codex:loose"))
    try await hosted.waitForTheBoardToTakeKeys()

    try await hosted.press(Self.j)
    #expect(await eventually(in: hosted.window) { hosted.model.page == .session("claude:alpha-1") })
    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.press(Self.controlD)
    #expect(await eventually(in: hosted.window) { (hosted.model.scroll[.detailMain]?.offset.y ?? 0) > 0 })
    for key in [TypedKey.letter, .returnKey, .down, .left, .space, Self.h] {
      try await hosted.press(key)
      #expect(hosted.model.page == .session("claude:alpha-1"), "\(key.name) left the page")
    }
    try await hosted.press(Self.k)
    #expect(await eventually(in: hosted.window) { hosted.model.page == .session("codex:loose") })
    try await hosted.waitForTheBoardToTakeKeys()

    try await hosted.pressEscape()
    #expect(hosted.model.page == .waiting)
    #expect(hosted.window.alertSounds == 0)
  }

  @Test(arguments: [Overlay.palette, .shortcuts])
  func escClosesAnOverlayBeforeTheSessionUnderIt(overlay: Overlay) async throws {
    let hosted = try await hostSessions()
    defer { hosted.close() }
    await hosted.model.open(.session("codex:loose"))
    try await hosted.waitForTheBoardToTakeKeys()

    try await hosted.open(overlay)
    try #require(hosted.model.pagesCovered)
    try await hosted.pressEscape()
    #expect(!hosted.model.pagesCovered)
    #expect(hosted.model.page == .session("codex:loose"))
    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.pressEscape()
    #expect(hosted.model.page == .board)
  }
}
