import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Suite struct SettingsLayoutTests {
  private struct HostedSettings {
    let window: NSWindow
    let split: NSSplitViewController

    var sidebarWidth: CGFloat? {
      split.splitViewItems.first { $0.behavior == .sidebar }?.viewController.view.frame.width
    }

    func settle() async { await window.settle() }
  }

  private func host(width: CGFloat, keymap: Keymap, defaults: UserDefaults) async throws -> HostedSettings {
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: defaults)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: width, height: 760), styleMask: [.titled, .resizable, .closable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, setUpBusy: false) {}.environment(keymap))
    window.setContentSize(NSSize(width: width, height: 760))
    var splitView: NSSplitView?
    for _ in 0..<10 where splitView == nil {
      await window.settle(turns: 1)
      splitView = window.contentView.flatMap(Self.firstSplitView(in:))
    }
    let split = try #require(splitView?.delegate as? NSSplitViewController)
    let hosted = HostedSettings(window: window, split: split)
    await hosted.settle()
    return hosted
  }

  private static func firstSplitView(in view: NSView) -> NSSplitView? {
    (view as? NSSplitView) ?? view.subviews.lazy.compactMap(firstSplitView(in:)).first
  }

  @Test(arguments: [Theme.Metric.settingsMinimum.width, 640, Theme.Metric.settingsDefault.width, 1_000])
  func theSidebarKeepsItsWidthAtEveryWindowWidth(width: CGFloat) async throws {
    let defaults = try TemporaryDefaults()
    let keymap = try TemporaryKeymap()
    defer { keymap.remove() }
    let hosted = try await host(width: width, keymap: keymap.keymap, defaults: defaults.defaults)
    defer { hosted.window.close() }

    #expect(hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth)
  }

  /// The row and the sheet at the smallest window, with a path that cannot fit and a text that has to scroll.
  @Test(arguments: [NSAppearance.Name.aqua, .darkAqua])
  func theAgentWorkflowFitsTheSmallestWindow(_ appearance: NSAppearance.Name) async throws {
    let service = FakeSetupService()
    let shadowed = InstructionsWarning(notLoaded: true, message: "~/.codex/AGENTS.override.md is not empty")
    var agent = FakeSetupService.instructions(.codex, .updateAvailable, warnings: [shadowed])
    agent.filePath = "~/Library/Application Support/a folder with a long name/and another one/.codex/AGENTS.md"
    agent.change?.text = (1...60).map { "- Rule \($0) that is long enough to wrap in the sheet, with `kan claim <ID>`." }
      .joined(separator: "\n")
    service.workflow = [agent]
    let workflow = AgentWorkflowModel(service: service)
    await workflow.read()

    let pane = Theme.Metric.settingsMinimum.width - Theme.Metric.settingsSidebarWidth
    let row = NSHostingView(rootView: InstructionsRow(agent: agent, workflow: workflow).frame(width: pane - 40))
    row.appearance = NSAppearance(named: appearance)
    #expect(row.fittingSize.width == pane - 40)
    #expect(row.fittingSize.height < 50)

    let sheet = NSHostingView(rootView: InstructionsSheet(agent: agent, workflow: workflow))
    sheet.appearance = NSAppearance(named: appearance)
    #expect(sheet.fittingSize == InstructionsSheet.size)
    #expect(sheet.fittingSize.width <= Theme.Metric.settingsMinimum.width)
    #expect(sheet.fittingSize.height <= Theme.Metric.settingsMinimum.height)
  }

  /// Windows saved before #128 restore a narrower sidebar through the split view's autosave.
  @Test func aSavedNarrowSidebarWidensToTheSidebarWidth() async throws {
    let defaults = try TemporaryDefaults()
    let keymap = try TemporaryKeymap()
    defer { keymap.remove() }
    let hosted = try await host(width: 640, keymap: keymap.keymap, defaults: defaults.defaults)
    defer { hosted.window.close() }
    let name = "KanbanUITests-\(UUID().uuidString)"
    let key = "NSSplitView Subview Frames \(name)"
    UserDefaults.standard.set(
      ["0.000000, 0.000000, 148.000000, 760.000000, NO, NO", "0.000000, 0.000000, 640.000000, 760.000000, NO, NO"],
      forKey: key)
    defer { UserDefaults.standard.removeObject(forKey: key) }

    hosted.split.splitView.autosaveName = name
    await hosted.settle()
    #expect(hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth)
  }
}
