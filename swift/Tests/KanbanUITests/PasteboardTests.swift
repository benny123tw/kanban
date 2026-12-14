import AppKit
import Testing

@testable import KanbanUI

/// A sandboxed run may not reach the pasteboard service, and then every write fails.
private let pasteboardServiceIsAvailable: Bool = {
  let pasteboard = NSPasteboard.withUniqueName()
  defer { pasteboard.releaseGlobally() }
  pasteboard.clearContents()
  return pasteboard.setString("probe", forType: .string)
}()

@Test(.enabled(if: pasteboardServiceIsAvailable, "needs the pasteboard service"))
func copiedTextReplacesEverythingThePasteboardHeld() throws {
  let pasteboard = NSPasteboard.withUniqueName()
  defer { pasteboard.releaseGlobally() }
  pasteboard.declareTypes([.URL], owner: nil)
  pasteboard.setString("https://example.com", forType: .URL)

  pasteboard.replaceContents(with: "claude --resume a1")

  #expect(pasteboard.string(forType: .URL) == nil)
  #expect(pasteboard.string(forType: .string) == "claude --resume a1")
}
