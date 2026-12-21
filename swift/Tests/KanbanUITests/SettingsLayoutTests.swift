import AppKit
import Carbon
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Suite(.endsHangs) struct SettingsLayoutTests {
  private struct HostedSettings {
    let window: NSWindow
    let split: NSSplitViewController

    var sidebarWidth: CGFloat? {
      split.splitViewItems.first { $0.behavior == .sidebar }?.viewController.view.frame.width
    }
  }

  private func host(
    width: CGFloat, keymap: Keymap, defaults: UserDefaults, appearance: NSAppearance.Name? = nil
  ) async throws -> HostedSettings {
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: defaults)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: width, height: 760), styleMask: [.titled, .resizable, .closable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = appearance.flatMap(NSAppearance.init(named:))
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, setUpBusy: false) {}.environment(keymap))
    window.setContentSize(NSSize(width: width, height: 760))
    func splitView() -> NSSplitView? { window.contentView.flatMap(Self.firstSplitView(in:)) }
    try #require(await eventually(in: window) { splitView() != nil })
    return HostedSettings(window: window, split: try #require(splitView()?.delegate as? NSSplitViewController))
  }

  private static func firstSplitView(in view: NSView) -> NSSplitView? {
    (view as? NSSplitView) ?? view.subviews.lazy.compactMap(firstSplitView(in:)).first
  }

  @Test(arguments: [Theme.Metric.settingsMinimum.width, 640, Theme.Metric.settingsDefault.width, 1_000])
  func theSidebarKeepsItsWidthAtEveryWindowWidth(width: CGFloat) async throws {
    let keymap = TemporaryKeymap()
    let hosted = try await host(width: width, keymap: keymap.keymap, defaults: MemoryDefaults())
    defer { hosted.window.close() }

    #expect(await eventually(in: hosted.window) { hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth })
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

    await workflow.remove(agent)
    let removed = InstructionsSheet(agent: try #require(workflow.status?.agents.first), workflow: workflow)
    #expect(removed.shown.change == nil)
    let result = NSHostingView(rootView: removed)
    result.appearance = NSAppearance(named: appearance)
    #expect(result.fittingSize == InstructionsSheet.size)
  }

  private struct WorkflowSheet: View {
    let workflow: AgentWorkflowModel
    var body: some View {
      if let agent = workflow.status?.agents.first { InstructionsSheet(agent: agent, workflow: workflow) }
    }
  }

  @Test(arguments: [nil, "permission denied"])
  func afterARemovalTheSheetOffersDoneAndNoChange(error: String?) async throws {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    service.workflow = [FakeSetupService.instructions(.codex, .updateAvailable)]
    let workflow = AgentWorkflowModel(service: service)
    await workflow.read()
    let window = NSWindow(
      contentRect: NSRect(origin: .zero, size: InstructionsSheet.size), styleMask: [.titled], backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    window.contentView = NSHostingView(rootView: WorkflowSheet(workflow: workflow))

    /// Whether a button took the key.
    func press(_ keyCode: Int, _ characters: String) async throws -> Bool {
      await window.update()
      let taken = window.contentView?.performKeyEquivalent(with: try keyEvent(keyCode, characters, []))
      await window.update()
      return try #require(taken)
    }
    #expect(try await press(kVK_Escape, "\u{1b}"), "the preview has Cancel")

    service.nextInstructionErrors[.codex] = error
    await workflow.remove(try #require(workflow.status?.agents.first))
    let agent = try #require(workflow.status?.agents.first)
    #expect(agent.change != nil)
    let shown = InstructionsSheet(agent: agent, workflow: workflow).shown
    #expect(shown.change == nil && shown.isInstalled == (error != nil))
    #expect(try await !press(kVK_Escape, "\u{1b}"), "nothing is left to cancel")
    #expect(try await press(kVK_Return, "\r"), "Done is the default")
    #expect(service.instructionInstalls.isEmpty)

    workflow.forgetOutcome(of: .codex)
    #expect(try await press(kVK_Return, "\r"))
    #expect(service.instructionInstalls.count == 1, "opened again, the sheet offers the change")
  }

  @Test(arguments: [(NSAppearance.Name.aqua, NSAppearance.Name.darkAqua), (.darkAqua, .aqua)])
  func anAppearanceChangeReplacesBackAndForward(from: NSAppearance.Name, to: NSAppearance.Name) async throws {
    let keymap = TemporaryKeymap()
    let hosted = try await host(width: 640, keymap: keymap.keymap, defaults: MemoryDefaults(), appearance: from)
    defer { hosted.window.close() }
    let window = hosted.window
    func items() -> [NSToolbarItem] { window.toolbar?.items ?? [] }
    try #require(await eventually(in: window) { !items().isEmpty })
    // Keeps the old items alive: a new item can take the address of a freed one and pass for it.
    let before = items()

    window.appearance = NSAppearance(named: to)
    #expect(
      await eventually(in: window) {
        items().count == before.count && items().contains { item in !before.contains { $0 === item } }
      },
      "the toolbar items made in the old appearance are replaced")
  }

  @Test func aSavedNarrowSidebarWidensToTheSidebarWidth() async throws {
    let keymap = TemporaryKeymap()
    let hosted = try await host(width: 640, keymap: keymap.keymap, defaults: MemoryDefaults())
    defer { hosted.window.close() }
    let name = "KanbanUITests-\(UUID().uuidString)"
    let key = "NSSplitView Subview Frames \(name)"
    UserDefaults.standard.set(
      ["0.000000, 0.000000, 148.000000, 760.000000, NO, NO", "0.000000, 0.000000, 640.000000, 760.000000, NO, NO"],
      forKey: key)
    defer { UserDefaults.standard.removeObject(forKey: key) }

    hosted.split.splitView.autosaveName = name
    #expect(await eventually(in: hosted.window) { hosted.sidebarWidth == Theme.Metric.settingsSidebarWidth })
  }
}
