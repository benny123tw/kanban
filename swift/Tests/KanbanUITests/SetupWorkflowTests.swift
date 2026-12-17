import AppKit
import Foundation
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Suite(.endsHangs)
struct SetupWorkflowTests {
  /// A service whose command-line tools are this app's.
  private func service(_ workflow: [AgentInstructions]? = nil) -> FakeSetupService {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    if let workflow { service.workflow = workflow }
    return service
  }

  private func atWorkflow(_ service: FakeSetupService) async -> SetupModel {
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    if model.skipTitle == nil { await model.primary() } else { model.skip() }
    model.skip()
    await settle(model)
    #expect(model.step == .workflow)
    return model
  }

  @Test func nothingIsPickedAndOpeningOrLeavingWritesNothing() async {
    let service = service()
    let model = await atWorkflow(service)
    #expect(model.workflowPicked.isEmpty)
    #expect(model.primaryTitle == "Add Instructions" && !model.primaryEnabled)
    #expect(model.skipTitle == "Skip")

    model.toggleWorkflow(.claude)
    #expect(model.primaryEnabled)
    model.toggleWorkflow(.claude)
    #expect(!model.primaryEnabled)

    model.toggleWorkflow(.claude)
    model.back()
    #expect(model.step == .agents)
    model.skip()
    await settle(model)
    #expect(model.workflowPicked.isEmpty)

    model.toggleWorkflow(.codex)
    model.skip()
    await settle(model)
    #expect(model.step == .notify)
    #expect(service.instructionInstalls.isEmpty && service.instructionRemovals.isEmpty)
  }

  @Test(arguments: [[HookAgent.claude], [.codex], [.claude, .codex]])
  func addingAppliesThePreviewOfEachPickedAgent(_ agents: [HookAgent]) async {
    let service = service()
    service.workflow = [
      FakeSetupService.instructions(.claude, .notAdded, token: "claude preview"),
      FakeSetupService.instructions(.codex, .notAdded, token: "codex preview"),
    ]
    let model = await atWorkflow(service)
    agents.forEach(model.toggleWorkflow)
    var changing: Set<HookAgent> = []
    service.duringInstall = { changing = model.workflow.changing }
    await model.primary()

    #expect(changing == Set(agents))
    #expect(service.instructionInstalls.map(\.agent) == agents)
    #expect(service.instructionInstalls.map(\.token) == agents.map { $0 == .claude ? "claude preview" : "codex preview" })
    #expect(service.instructionInstalls.allSatisfy { $0.timestampMs == 1_765_000_000_000 })
    #expect(model.workflow.installed == Set(agents))
    #expect(model.step == .workflow)
    #expect(model.primaryTitle == "Continue" && model.primaryEnabled && model.skipTitle == nil)

    await model.primary()
    #expect(model.step == .notify)
    let names = agents.map(\.displayName).joined(separator: " and ")
    #expect(model.summary[3] == SummaryRow(label: "Agent workflow", note: "Added for \(names)", mark: .ok))
  }

  @Test func theOtherAgentCanBeAddedAfterTheFirst() async {
    let service = service()
    let model = await atWorkflow(service)
    model.toggleWorkflow(.claude)
    await model.primary()
    model.toggleWorkflow(.claude)
    #expect(model.workflowPicked.isEmpty)

    model.toggleWorkflow(.codex)
    #expect(model.primaryTitle == "Add Instructions" && model.primaryEnabled)
    await model.primary()
    #expect(service.instructionInstalls.map(\.agent) == [.claude, .codex])
    #expect(model.workflow.installed == [.claude, .codex])
  }

  @Test(arguments: [
    [(HookAgent.claude, InstructionsState.added), (.codex, .added)],
    [(.claude, .added), (.codex, .notFound)],
    [(.claude, .edited), (.codex, .conflict)],
    [(.claude, .invalid), (.codex, .notFound)],
  ])
  func thePrimaryContinuesWhenNothingCanBeChanged(_ states: [(HookAgent, InstructionsState)]) async {
    let service = service(states.map { FakeSetupService.instructions($0.0, $0.1) })
    let model = await atWorkflow(service)
    for (agent, _) in states { model.toggleWorkflow(agent) }
    #expect(model.workflowPicked.isEmpty)
    #expect(model.primaryTitle == "Continue" && model.primaryEnabled)
    #expect(model.skipTitle == nil)
    await model.primary()
    #expect(model.step == .notify)
    #expect(service.instructionInstalls.isEmpty)
  }

  @Test func thePrimaryNamesWhatItDoes() async {
    let service = service([
      FakeSetupService.instructions(.claude, .updateAvailable),
      FakeSetupService.instructions(.codex, .conflict, change: .adopt),
    ])
    let model = await atWorkflow(service)
    #expect(model.primaryTitle == "Apply Changes")
    model.toggleWorkflow(.claude)
    #expect(model.primaryTitle == "Update Instructions")
    model.toggleWorkflow(.codex)
    #expect(model.primaryTitle == "Apply Changes")
    model.toggleWorkflow(.claude)
    #expect(model.primaryTitle == "Adopt Instructions")

    await model.primary()
    #expect(model.workflow.outcomes == [.codex: .installed(.adopt, backup: nil)])
  }

  @Test func withoutThisAppsToolsTheStepCanOnlyBeLeft() async {
    let service = FakeSetupService()
    let model = await atWorkflow(service)
    #expect(model.workflow.waitsForTools)
    model.toggleWorkflow(.claude)
    #expect(model.workflowPicked.isEmpty)
    #expect(!model.primaryEnabled)
    #expect(model.skipTitle == "Skip" && model.showsBack)
    await model.primary()
    #expect(model.step == .workflow && service.instructionInstalls.isEmpty)

    model.back()
    model.back()
    #expect(model.step == .tools)
    await model.primary()
    await model.primary()
    model.skip()
    await settle(model)
    #expect(!model.workflow.waitsForTools)
    model.toggleWorkflow(.claude)
    #expect(model.primaryEnabled)
  }

  @Test(arguments: [
    (ToolState.differs, "Replace Tools"), (.notInstalled, "Install"), (.installed, "Continue"),
  ])
  func goingBackToTheToolsReadsThemAgain(_ found: ToolState, _ title: String) async {
    let service = service()
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    #expect(model.primaryTitle == "Continue")
    await model.primary()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: found) }
    model.skip()
    await settle(model)
    #expect(model.workflow.waitsForTools == (found != .installed))

    model.back()
    model.back()
    #expect(model.step == .tools)
    #expect(model.primaryTitle == "Continue", "the last rows stay until the new ones are there")
    await service.waitForToolRead(2)
    #expect(model.primaryTitle == title && model.primaryEnabled)
    #expect(model.pathCheck == (found == .installed ? .found : .notChecked))
    guard found != .installed else { return }
    await model.primary()
    #expect(service.replaceRequests == [found == .differs])
    #expect(model.primaryTitle == "Continue")
  }

  @Test func aPressOnContinueDoesNotReplaceToolsThatTurnOutToDiffer() async {
    let service = service()
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .differs) }
    model.back()
    let shown = model.primaryAction
    #expect(model.primaryTitle == "Continue")
    await service.waitForToolRead(2)
    #expect(model.primaryTitle == "Replace Tools")

    await model.primary(shown)
    #expect(service.replaceRequests.isEmpty && model.step == .tools)
    await model.primary()
    #expect(service.replaceRequests == [true])
  }

  @Test func aPathCheckFromBeforeTheToolsWentAwayDoesNotCount() async {
    let service = service()
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()
    service.pausePathCheck = true
    model.back()
    await service.waitForPathCheck()
    await model.primary()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .notInstalled) }
    model.back()
    await service.waitForToolRead(3)
    #expect(model.pathCheck == .notChecked)

    service.resolvePathCheck(.found)
    for _ in 0..<10 { await Task.yield() }
    #expect(model.pathCheck == .notChecked)
  }

  @Test func goingBackForgetsAFailedReplacement() async {
    let service = FakeSetupService()
    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .differs) }
    service.nextToolStatuses = service.tools.map { ToolStatus(name: $0.name, state: .failed("busy")) }
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    await model.primary()
    #expect(model.primaryTitle == "Replace Tools")
    model.skip()

    service.tools = service.tools.map { ToolStatus(name: $0.name, state: .installed) }
    model.back()
    await service.waitForToolRead(2)
    #expect(model.primaryTitle == "Continue" && !model.toolsNeedReplace)
  }

  @Test func aReadFromBeforeAnInstallDoesNotUndoItsRows() async {
    let service = FakeSetupService()
    let model = SetupModel(service: service) { _ in }
    await model.primary()
    model.skip()
    service.duringToolRead = {
      await model.primary()
      #expect(model.primaryTitle == "Continue")
    }
    model.back()
    await service.waitForToolRead(2)
    #expect(service.toolInstalls == 1 && model.tools.map(\.state) == [.installed, .installed])
  }

  @Test func theCheckboxFollowsThePickUntilNothingIsLeftToPick() async throws {
    let service = service([
      FakeSetupService.instructions(.claude, .updateAvailable), FakeSetupService.instructions(.codex, .added),
    ])
    let model = await atWorkflow(service)
    func isChecked(_ index: Int) throws -> Bool {
      model.workflowIsChecked(try #require(model.workflow.status?.agents[index]))
    }
    #expect(try !isChecked(0) && isChecked(1))
    model.toggleWorkflow(.claude)
    #expect(try isChecked(0))
    model.toggleWorkflow(.claude)
    #expect(try !isChecked(0))

    model.toggleWorkflow(.claude)
    await model.primary()
    #expect(model.workflow.status?.agents[0].state == .added)
    #expect(try isChecked(0))
  }

  @Test(arguments: [InstructionsState.added, .updateAvailable])
  func instructionsThatAreAlreadyThereDoNotWaitForTheTools(_ state: InstructionsState) async {
    let service = FakeSetupService()
    service.workflow[0] = FakeSetupService.instructions(.claude, state)
    let model = await atWorkflow(service)
    #expect(model.primaryTitle == "Continue" && model.primaryEnabled)
    await model.primary()
    #expect(model.step == .notify)
    #expect(model.summary[3] == SummaryRow(label: "Agent workflow", note: "Added for Claude Code", mark: .ok))
  }

  /// A refused preview is the same: the error arrives, and the next press carries the token of the new preview.
  @Test func oneFailureKeepsTheOtherAndRetriesWithANewPreview() async {
    let service = service()
    service.nextInstructionErrors[.codex] = "AGENTS.md changed since the preview"
    let model = await atWorkflow(service)
    model.toggleWorkflow(.claude)
    model.toggleWorkflow(.codex)
    service.duringInstall = {
      service.workflow[1] = FakeSetupService.instructions(.codex, .notAdded, token: "preview 2")
    }
    await model.primary()

    #expect(
      model.workflow.outcomes == [
        .claude: .installed(.add, backup: nil),
        .codex: .failed("AGENTS.md changed since the preview", backup: nil),
      ])
    #expect(model.workflowPicked.map(\.agent) == [.codex])
    #expect(model.workflowPicked.first?.change?.token == "preview 2")
    #expect(model.primaryTitle == "Add Instructions" && model.skipTitle == "Skip")

    service.nextInstructionErrors = [:]
    await model.primary()
    #expect(service.instructionInstalls.map(\.agent) == [.claude, .codex, .codex])
    #expect(service.instructionInstalls.last?.token == "preview 2")
    #expect(model.workflow.failed.isEmpty && model.workflow.installed == [.claude, .codex])
  }

  @Test func backFromNotificationsReadsTheFilesAgain() async {
    let service = service()
    let model = await atWorkflow(service)
    model.toggleWorkflow(.claude)
    await model.primary()
    await model.primary()
    #expect(model.step == .notify)
    let reads = service.workflowReads

    service.workflow[0] = FakeSetupService.instructions(.claude, .edited, message: "You changed it")
    model.back()
    await settle(model)
    #expect(model.step == .workflow)
    #expect(service.workflowReads == reads + 1)
    #expect(model.workflow.status?.agents.first?.state == .edited)
    model.back()
    #expect(model.step == .agents)
  }

  @Test func checkingAgainFindsWhatTheUserFixed() async {
    let service = service([FakeSetupService.instructions(.claude, .conflict, message: "Not Kanban's")])
    let model = await atWorkflow(service)
    #expect(model.primaryTitle == "Continue")
    service.workflow = [FakeSetupService.instructions(.claude, .notAdded)]
    await model.checkWorkflowAgain()
    model.toggleWorkflow(.claude)
    #expect(model.primaryTitle == "Add Instructions" && model.primaryEnabled)
  }

  @Test func warningsDoNotBlockAndAShadowedFileIsNotDone() async {
    let shadowed = InstructionsWarning(notLoaded: true, message: "~/.codex/AGENTS.override.md is not empty")
    let service = service([FakeSetupService.instructions(.codex, .notAdded, warnings: [shadowed])])
    let model = await atWorkflow(service)
    model.toggleWorkflow(.codex)
    #expect(model.primaryEnabled)
    service.duringInstall = {
      service.workflow = [FakeSetupService.instructions(.codex, .added, warnings: [shadowed])]
    }
    await model.primary()
    service.workflow = [FakeSetupService.instructions(.codex, .added, warnings: [shadowed])]
    await model.checkWorkflowAgain()
    #expect(model.summary[3] == SummaryRow(label: "Agent workflow", note: "Not loaded by Codex", mark: .todo))
  }

  @Test func aQueuedSecondPressAddsNothingTwice() async {
    let service = service()
    let model = await atWorkflow(service)
    model.toggleWorkflow(.claude)
    let shown = model.primaryAction
    let first = Task { await model.primary(shown) }
    let second = Task { await model.primary(shown) }
    await first.value
    await second.value
    #expect(service.instructionInstalls.count == 1)
  }

  private static let longest = """
    ## Kanban

    \((1...40).map { "- Rule \($0) with `kan claim <ID>` and a sentence that is long enough to wrap in the card." }.joined(separator: "\n"))

    """

  /// The footer stays in the window, and the long text scrolls in its card instead of widening the column.
  @Test(arguments: [ColorScheme.light, .dark], [true, false])
  func aLongPreviewFitsTheSmallestWindow(_ scheme: ColorScheme, reduceMotion: Bool) async throws {
    _ = NSApplication.shared
    var long = FakeSetupService.instructions(.codex, .notAdded)
    long.filePath = "~/Library/Application Support/a folder with a long name/and another one inside it/.codex/AGENTS.md"
    long.change?.text = Self.longest
    let model = await atWorkflow(service([FakeSetupService.instructions(.claude, .notAdded), long]))
    model.toggleWorkflow(.claude)
    model.toggleWorkflow(.codex)

    let host = NSHostingView(
      rootView: SetupGuideView(model: model).environment(\._accessibilityReduceMotion, reduceMotion))
    host.sizingOptions = [.minSize]
    let window = NSWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.windowMinimum), styleMask: [.borderless],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
    window.contentView = host
    defer { window.close() }
    #expect(await eventually(in: window) { Self.scrollViews(in: host).count == 3 })

    #expect(window.contentMinSize == Theme.Metric.windowMinimum)
    let scrolls = Self.scrollViews(in: host)
    let page = try #require(scrolls.first?.documentView)
    #expect(page.frame.width <= Theme.Metric.windowMinimum.width)
    let boxes = scrolls.dropFirst()
    #expect(boxes.count == 2)
    for box in boxes {
      #expect(box.frame.height <= 220)
      #expect(box.convert(box.bounds, to: host).width <= Theme.Metric.setupColumnWidth)
    }
    let text = try #require(boxes.last?.documentView)
    #expect(text.frame.height > 220)
  }

  private static func scrollViews(in view: NSView) -> [NSScrollView] {
    ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrollViews(in:))
  }
}

@Suite struct InstructionsPreviewTests {
  private func change(
    _ kind: InstructionsChangeKind, text: String = "## Kanban\n\n- One\n", diff: String = "", backup: String? = nil
  ) -> InstructionsChange {
    InstructionsChange(kind: kind, text: text, diff: diff, backupPath: backup, token: "", timestampMs: 0)
  }

  @Test func aNewFileShowsItsTextAndAnExistingOneTheDiff() {
    let diff = "--- AGENTS.md\n+++ AGENTS.md\n@@ -1 +1,2 @@\n mine\r\n+## Kanban\n-old\n\\ No newline at end of file\n"
    #expect(change(.add, diff: diff).lines.map(\.text) == ["## Kanban", "", "- One"])
    #expect(change(.adopt).lines.map(\.mark) == [.none, .none, .none])

    let lines = change(.add, diff: diff, backup: "~/backup").lines
    #expect(lines.map(\.mark) == [.position, .none, .added, .removed, .position])
    #expect(lines.map(\.text) == ["@@ -1 +1,2 @@", " mine", "+## Kanban", "-old", "\\ No newline at end of file"])
    #expect(lines[2].spoken == "Added: ## Kanban" && lines[3].spoken == "Removed: old" && lines[1].spoken == " mine")
    #expect(change(.update, diff: diff, backup: "~/backup").lines == lines)
  }

  /// The app and docs/install.md give the same rules.
  @Test func thePermissionRulesMatchTheDocs() throws {
    let docs = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appendingPathComponent("../../../docs/install.md")
    let install = try String(contentsOf: docs, encoding: .utf8)
    for agent in [HookAgent.claude, .codex] {
      let rules = PermissionRules.text(for: agent, kanPath: "/Users/you/.kanban/bin/kan")
      #expect(install.contains("\n\(rules)\n```"), "docs/install.md has other rules for \(agent)")
    }
  }

  @Test func theRulesQuoteThePathAndFollowTheAgentsDirectory() {
    let rules = PermissionRules.text(for: .codex, kanPath: #"/Users/a "b"\c/.kanban/bin/kan"#)
    #expect(rules.hasPrefix(#"host_executable(name = "kan", paths = ["/Users/a \"b\"\\c/.kanban/bin/kan"])"#))
    #expect(PermissionRules.file(for: .claude, instructions: "/work/claude/rules/kanban.md") == "/work/claude/settings.json")
    #expect(PermissionRules.file(for: .codex, instructions: "~/.codex/AGENTS.md") == "~/.codex/rules/default.rules")
  }
}
