import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// The issue that a branch names, on its card and in the detail. Part of the serialized `PaletteWindowTests`, because
/// these tests host the board window.
extension PaletteWindowTests {
  private static func suggesting(_ suggestion: IssueSuggestion) -> TaskView {
    task("KAN-33", .working, updated: 1_000_000_000, suggestion: suggestion)
  }

  private static let tokens = issueSuggestion("acme/web#52", branch: "52-new-tokens")
  private static let band =
    "Gitea, acme/web#52  Move buttons to the new tokens, Named by the branch 52-new-tokens · Open · No assignee"

  @Test func voiceOverReadsTheSuggestionInTheCard() async throws {
    let f = try await hostIssues([Self.suggesting(Self.tokens)])
    defer { f.close() }
    try await withVoiceOver {
      let label = "KAN-33, Task KAN-33, Working, suggested Gitea issue acme/web#52, No sessions, updated just now"
      #expect(await eventually(in: f.window) { f.window.speaks(label) }, "\(f.window.spoken)")
      #expect(!f.window.speaks("Link acme/web#52?"), "the card is one element")
      try f.window.press(label)
      #expect(await eventually(in: f.window) { f.window.speaks(Self.band) }, "\(f.window.spoken)")
      #expect(f.board.service.calls == [.refresh(.all)], "opening the task answers nothing")
    }
  }

  @Test(.enabled("this Mac takes no clicks in a test", { await Pointer.isAvailable() }))
  func aClickOnTheSuggestionOpensTheTask() async throws {
    let f = try await hostIssues([Self.suggesting(Self.tokens)], onScreen: true)
    defer { f.close() }
    let help = Pointer.help(in: f.host)
    let line = try #require(help.first { $0.text.hasSuffix("Click to review.") }, "no suggestion in \(help)")
    #expect(line.text == "Move buttons to the new tokens\nThe branch names this issue. Click to review.")
    try await Pointer.click(CGPoint(x: line.frame.midX, y: line.frame.midY), in: f.host)
    #expect(await eventually(in: f.window) { f.model.detail?.task.id == "KAN-33" })
    #expect(f.board.service.calls == [.refresh(.all)])
  }

  @Test(arguments: [true, false])
  func theBandGoesAwayWithTheAnswer(links: Bool) async throws {
    let f = try await hostIssues([Self.suggesting(Self.tokens)], open: "KAN-33")
    defer { f.close() }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.speaks(Self.band) }, "\(f.window.spoken)")
      #expect(f.window.speaks("Not linked to an issue."))
      let button = links ? "Link KAN-33 to acme/web#52" : "Not This One"

      f.board.service.writeError = .Invalid(message: "tasks.jsonl is locked")
      try f.window.press(button)
      #expect(await eventually(in: f.window) { f.window.speaks("tasks.jsonl is locked") })
      #expect(await eventually(in: f.window) { f.window.isEnabled(button) == true }, "it can be tried again")

      f.board.service.writeError = nil
      try f.window.press(button)
      #expect(await eventually(in: f.window) { !f.window.speaks(Self.band) })
      #expect(!f.window.speaks(button) && !f.window.speaks("tasks.jsonl is locked"))
      #expect(f.window.speaks("Open acme/web#52 in Gitea") == links)
      #expect(f.window.speaks("Not linked to an issue.") == !links)
    }
  }

  @Test func noAnswerIsPossibleWhileAnEditIsOpen() async throws {
    let f = try await hostIssues([Self.suggesting(Self.tokens)], open: "KAN-33")
    defer { f.close() }
    try await withVoiceOver {
      #expect(await eventually(in: f.window) { f.window.isEnabled("Not This One") == true })
      f.model.beginEditing(.intent)
      #expect(await eventually(in: f.window) { f.window.isEnabled("Not This One") == false })
      #expect(f.window.isEnabled("Link KAN-33 to acme/web#52") == false)
    }
  }

  @Test func theDetailKeepsTheWholeTextOfALongSuggestion() async throws {
    let title = String(repeating: "The print view cuts off the last page. ", count: 5) + "End"
    let branch = "feature/AUTH-123-" + String(repeating: "print-view-", count: 8) + "end"
    let f = try await hostIssues(
      [Self.suggesting(issueSuggestion("AUTH-123", branch: branch, title: title, assignee: "Dana Reyes"))],
      open: "KAN-33")
    defer { f.close() }
    let short = try await hostIssues([Self.suggesting(Self.tokens)], open: "KAN-33")
    defer { short.close() }
    try await withVoiceOver {
      #expect(await eventually(in: short.window) { short.window.speaks(Self.band) })
      let oneLine = try #require(short.window.element(Self.band)?.accessibilityFrame?())
      let band = "Jira, AUTH-123  \(title), Named by the branch \(branch) · Open · Dana Reyes"
      #expect(await eventually(in: f.window) { f.window.speaks(band) }, "\(f.window.spoken)")
      let frames = ["Not This One", "Link KAN-33 to AUTH-123"].compactMap { f.window.element($0)?.accessibilityFrame?() }
      let text = try #require(f.window.element(band)?.accessibilityFrame?())
      #expect(text.height > 2 * oneLine.height, "the long text wraps")
      #expect(frames.count == 2)
      for button in frames { #expect(!button.intersects(text), "\(button) is on \(text)") }
    }
  }
}
