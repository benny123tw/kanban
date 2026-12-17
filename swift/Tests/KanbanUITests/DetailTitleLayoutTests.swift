import AppKit
import SwiftUI
import Testing

@testable import KanbanUI

/// The frame of each button of a task's title row, in a row of this width.
@MainActor
private func buttonFrames(archived: Bool, row width: CGFloat) async -> [String: CGRect] {
  let model = BoardModel(dataDirectory: nil, launchError: "")
  var frames: [String: CGRect] = [:]
  func measured(_ name: String, _ button: some View) -> some View {
    button.onGeometryChange(for: CGRect.self) { $0.frame(in: .named("row")) } action: { frames[name] = $0 }
  }
  let title = DetailTitle(
    title: "Keep the query string when the login page redirects to the page that asked for a session", error: nil
  ) {
    let copy = "Copy handoff"
    measured(copy, CopyButton(text: "", label: copy, title: copy, height: Theme.Metric.buttonHeight))
    if archived {
      measured("Reopen", Button("Reopen") {})
      measured("Unarchive", Button("Unarchive") {})
    } else {
      measured("Pin", PinButton(taskID: "KAN-1", pinned: true, model: model))
      measured("Snooze", SnoozeMenu(taskID: "KAN-1", snoozedUntilMs: 1, model: model))
      measured("Mark done", Button("Mark done") {})
    }
  }
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: width, height: 400), styleMask: [.borderless], backing: .buffered,
    defer: false)
  window.isReleasedWhenClosed = false
  window.contentView = NSHostingView(rootView: title.frame(width: width).coordinateSpace(.named("row")))
  await window.settle()
  window.close()
  return frames
}

@MainActor
@Test(arguments: [Theme.Metric.windowMinimum.width, 1_100, Theme.Metric.windowDefault.width], [true, false])
func theButtonsAndALongTitleFitTheDetail(window width: CGFloat, archived: Bool) async throws {
  let row = width - Theme.Metric.sidebarWidth - Theme.Metric.detailPropertiesWidth - 2 * 48
  let frames = await buttonFrames(archived: archived, row: row)
  let roomy = await buttonFrames(archived: archived, row: 2_000)
  let count = archived ? 3 : 4
  try #require(frames.count == count && roomy.count == count)

  #expect(frames.mapValues(\.width) == roomy.mapValues(\.width), "no label is cut off")
  #expect(frames.values.allSatisfy { $0.minX >= 0 && $0.maxX <= row })
  let first = try #require(frames["Copy handoff"])
  #expect(first.minX == 0 || first.minX >= Theme.Metric.detailTitleMinWidth, "the title keeps its width")
}
