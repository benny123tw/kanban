import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Pictures go to the folder `KANBAN_TEST_PICTURES` names, when it is set, for a person to look at. Nothing checks them.
@MainActor
func savePicture(of view: NSView, named name: String) throws {
  guard let folder = ProcessInfo.processInfo.environment["KANBAN_TEST_PICTURES"] else { return }
  view.layoutSubtreeIfNeeded()
  let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
  view.cacheDisplay(in: view.bounds, to: rep)
  let data = try #require(rep.representation(using: .png, properties: [:]))
  try data.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(name).png"))
}

extension PaletteWindowTests {
  private func hostProjects(_ appearance: NSAppearance.Name = .darkAqua, scope: BoardScope? = Acme.acme) async throws
    -> Hosted
  {
    let hosted = try await host(showing: .board())
    hosted.window.appearance = NSAppearance(named: appearance)
    hosted.board.snapshot = Acme.snapshot()
    await hosted.model.refresh()
    hosted.model.choose(scope)
    await hosted.window.update()
    return hosted
  }

  /// The sidebar's lists keep room for both headers below the Projects section at the smallest window, also with more
  /// favorites than have rows.
  @Test func theSessionListsKeepRoomUnderTheProjectsSection() async throws {
    let hosted = try await hostProjects()
    defer { hosted.close() }
    var crowded = Acme.snapshot()
    crowded.projects = (1...9).map { Project(id: "p\($0)", name: "Project \($0)", favorite: true) }
    crowded.scopes += crowded.projects.map { ScopeMembers(scope: .project(id: $0.id), taskIds: [], sessionKeys: []) }
    hosted.board.snapshot = crowded
    await hosted.model.refresh()
    var height: CGFloat = 0
    #expect(
      await eventually(in: hosted.window) {
        height = (try? Self.sessionLists(in: hosted).height) ?? 0
        return height >= 2 * Theme.Metric.navRowHeight
      }, "the lists are \(height) pt tall")
  }

  @Test(arguments: [NSAppearance.Name.darkAqua, .aqua])
  func picturesOfTheBoardScopedToAProject(_ appearance: NSAppearance.Name) async throws {
    let suffix = appearance == .darkAqua ? "dark" : "light"
    let hosted = try await hostProjects(appearance)
    defer { hosted.close() }
    hosted.window.setContentSize(Theme.Metric.windowDefault)
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "board-acme-\(suffix)")

    hosted.model.choose(.repository(id: Acme.api))
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "board-acme-api-\(suffix)")

    hosted.model.choose(Acme.internalTools)
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "board-more-chosen-\(suffix)")

    hosted.model.section = .needsYou
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "needs-you-tags-\(suffix)")
  }

  /// The badges that a held ⌘ shows on the sidebar, and the Keyboard Shortcuts sheet.
  @Test(arguments: [NSAppearance.Name.darkAqua, .aqua])
  func picturesOfTheNumberKeys(_ appearance: NSAppearance.Name) async throws {
    guard ProcessInfo.processInfo.environment["KANBAN_TEST_PICTURES"] != nil else { return }
    let suffix = appearance == .darkAqua ? "dark" : "light"
    let hosted = try await hostProjects(appearance)
    defer { hosted.close() }
    hosted.window.setContentSize(Theme.Metric.windowDefault)
    await hosted.window.switchAppsAndBack()
    // The board reads ⌘ from the app's local event monitor, which sees only what NSApp dispatches.
    let holdCommand = try #require(
      NSEvent.keyEvent(
        with: .flagsChanged, location: .zero, modifierFlags: .command,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: hosted.window.windowNumber, context: nil,
        characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 55))
    NSApp.sendEvent(holdCommand)
    try await Task.sleep(for: .milliseconds(700))
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "badges-\(suffix)")

    let sheet = NSHostingView(rootView: KeyboardShortcutsView {}.environment(hosted.keymap.keymap))
    sheet.appearance = NSAppearance(named: appearance)
    sheet.frame = NSRect(origin: .zero, size: sheet.fittingSize)
    try savePicture(of: sheet, named: "shortcuts-sheet-\(suffix)")
  }
}

extension PaletteWindowTests {
  /// Return on the first result of “api” shows the repository on the board.
  @Test(arguments: [NSAppearance.Name.darkAqua, .aqua])
  func thePalettesRepositoryResultScopesTheBoard(_ appearance: NSAppearance.Name) async throws {
    let hosted = try await host(showing: .palette)
    defer { hosted.close() }
    hosted.window.appearance = NSAppearance(named: appearance)
    hosted.board.snapshot = Acme.snapshot()
    await hosted.model.refresh()
    let editor = try #require(hosted.window.firstResponder as? NSTextView)
    editor.insertText("api", replacementRange: editor.selectedRange())
    #expect(
      await eventually(in: hosted.window) {
        PaletteResults(query: "api", entries: hosted.model.paletteEntries).rows.first?.title == "api"
      })
    try savePicture(of: hosted.host, named: "palette-api-\(appearance == .darkAqua ? "dark" : "light")")

    try await hosted.press("\r", keyCode: 36)
    #expect(await eventually(in: hosted.window) { hosted.model.scope == .repository(id: Acme.api) })
    #expect(!hosted.model.paletteOpen)
  }
}

@MainActor
@Suite(.endsHangs) struct ProjectsSettingsTests {
  private func hostSettings(_ appearance: NSAppearance.Name, board: BoardModel) async throws -> NSWindow {
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    settings.showProjects()
    let window = PaletteWindowTests.SwitchingWindow(
      contentRect: NSRect(origin: .zero, size: Theme.Metric.settingsDefault), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: appearance)
    window.contentViewController = NSHostingController(
      rootView: SettingsView(settings: settings, board: board, setUpBusy: false) {}.environment(TemporaryKeymap().keymap))
    window.setContentSize(Theme.Metric.settingsDefault)
    await window.update()
    return window
  }

  @Test(arguments: [NSAppearance.Name.darkAqua, .aqua])
  func picturesOfSettingsProjects(_ appearance: NSAppearance.Name) async throws {
    let (board, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    let window = try await hostSettings(appearance, board: board)
    defer { window.close() }
    for _ in 0..<5 { await window.update() }
    let frame = try #require(window.contentView?.superview)
    try savePicture(of: frame, named: "settings-projects-\(appearance == .darkAqua ? "dark" : "light")")

    let pane = NSHostingView(
      rootView: ProjectsSettingsView(board: board).frame(
        width: Theme.Metric.settingsDefault.width - Theme.Metric.settingsSidebarWidth, height: 640))
    pane.appearance = NSAppearance(named: appearance)
    pane.frame = NSRect(origin: .zero, size: pane.fittingSize)
    try savePicture(of: pane, named: "settings-projects-pane-\(appearance == .darkAqua ? "dark" : "light")")
  }

  @Test func editProjectInAProjectsMenuOpensTheSheetAndSavesTheName() async throws {
    let directory = try TemporaryDirectory().url
    defer { try? FileManager.default.removeItem(at: directory) }
    try #"{"ts_ms":1,"op":"create","task":"KAN-1","text":"Web task","repo_id":"\#(Acme.web)","branch":"main"}"#
      .write(to: directory.appendingPathComponent("tasks.jsonl"), atomically: true, encoding: .utf8)
    let board = BoardModel(
      dataDirectory: directory.path, launchError: nil, loadNow: false, readSnapshot: { try $0.snapshot() },
      defaults: MemoryDefaults())
    let id = try await board.createProject(named: "Acme", holding: [Acme.web]).get()
    let window = try await hostSettings(.darkAqua, board: board)
    defer { window.close() }
    for _ in 0..<5 { await window.update() }

    let content = try #require(window.contentView)
    let actions = try #require(Self.popUps(in: content).first { $0.title.isEmpty }, "no ··· menu")
    let menu = try Self.filledMenu(of: actions)
    #expect(menu.items.map(\.title).filter { !$0.isEmpty } == ["Edit Project…", "Delete…"])
    menu.delegate?.menuWillOpen?(menu)
    try menu.run("Edit Project…")
    menu.delegate?.menuDidClose?(menu)
    #expect(await eventually(in: window) { window.attachedSheet != nil })
    let sheet = try #require(window.attachedSheet)
    #expect(await eventually(in: sheet) { Self.textFields(in: sheet.contentView).contains { $0.stringValue == "Acme" } })
    let editor = try #require(sheet.firstResponder as? NSTextView, "the name field has the keyboard")
    editor.selectAll(nil)
    editor.insertText("Acme web", replacementRange: editor.selectedRange())
    editor.insertNewline(nil)
    #expect(await eventually(in: window) { board.projection?.index.project(id)?.name == "Acme web" })
    #expect(await eventually(in: window) { window.attachedSheet == nil })
    #expect(board.projection?.index.repositories(in: id).map(\.name) == ["web"])
  }

  /// SwiftUI fills a pop-up button's menu when AppKit tells it that the menu is about to show. The test says so
  /// itself, because a menu that really opens stops the main run loop once it closes, and that ends the test run
  /// early with a success.
  private static func filledMenu(of popUp: NSPopUpButton) throws -> NSMenu {
    let menu = try #require(popUp.menu)
    let delegate = try #require(menu.delegate as? NSObject)
    let willShow = NSSelectorFromString("popUpButtonCell:willShowMenu:")
    try #require(delegate.responds(to: willShow), "SwiftUI fills the menu another way")
    delegate.perform(willShow, with: popUp.cell, with: menu)
    return menu
  }

  private static func textFields(in view: NSView?) -> [NSTextField] {
    guard let view else { return [] }
    return [view as? NSTextField].compactMap(\.self) + view.subviews.flatMap { textFields(in: $0) }
  }

  private static func popUps(in view: NSView) -> [NSPopUpButton] {
    [view as? NSPopUpButton].compactMap(\.self) + view.subviews.flatMap { popUps(in: $0) }
  }

  @Test func searchFindsProjectsByTheirRepositoriesAndLooseRepositoriesByFolder() async throws {
    let (board, directory) = try await Acme.model()
    defer { try? FileManager.default.removeItem(at: directory) }
    let settings = SettingsModel(service: FakeSetupService(), dataDirectory: "/fixture/data", defaults: MemoryDefaults())
    let keymap = TemporaryKeymap()
    let entries = SettingsSearch.entries(settings: settings, keymap: keymap.keymap, updateStatus: nil, board: board)
    func found(_ query: String) -> [String] {
      SettingsSearch.results(query, in: entries).first { $0.pane == .projects }?.entries.map(\.label) ?? []
    }
    #expect(found("api") == ["Acme web"])
    #expect(found("/src/dotfiles") == ["dotfiles"])
    #expect(found("new project") == ["New Project"])
    #expect(SettingsSearch.entries(settings: settings, keymap: keymap.keymap, updateStatus: nil).allSatisfy {
      $0.pane != .projects
    })
  }
}

extension PaletteWindowTests {
  /// Either sheet hands the keyboard back to the edit that was open under it.
  @Test(arguments: [false, true])
  func closingASheetGivesTheKeyboardBackToAnOpenEdit(projectSheet: Bool) async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    try #require(hosted.model.detail?.task.id == "KAN-5")
    hosted.model.beginEditing(.nextStep)
    try await hosted.waitForTheEditField()

    if projectSheet {
      hosted.model.projectSheet = ProjectSheetRequest(purpose: .create(fromSidebar: true))
    } else {
      hosted.model.requestNewTask()
    }
    try #require(await eventually(in: hosted.window) { hosted.window.attachedSheet != nil }, "no sheet opened")
    // In the app the sheet takes the keyboard, and the window keeps it once the sheet closes. An offscreen sheet never
    // becomes key, so the test takes the keyboard from the edit itself.
    hosted.window.makeFirstResponder(nil)
    if projectSheet { hosted.model.projectSheet = nil } else { hosted.model.newTaskRequested = false }
    try #require(await eventually(in: hosted.window) { hosted.window.attachedSheet == nil }, "the sheet stayed")
    try await hosted.waitForTheEditField()
    #expect(hosted.model.draft != nil)
  }
}

@MainActor
@Test func aLongProjectTagTruncatesAndAShortOneKeepsItsWidth() {
  let long = NSHostingView(rootView: ProjectTag(name: String(repeating: "Acme web, ", count: 12)))
  #expect(long.fittingSize.width <= ProjectTag.maxTextWidth + 14 + 1)
  let short = NSHostingView(rootView: ProjectTag(name: "api"))
  #expect(short.fittingSize.width < 50)
}

extension PaletteWindowTests {
  /// The six section keys on ⌥⌘ and the ten project keys read as one keycap each, so the sheet keeps its size.
  @Test func theShortcutsSheetShowsTheNumberKeysAsRanges() {
    let keymap = TemporaryKeymap()
    #expect(
      KeyboardShortcutsView.numberedRows("Go to section", BoardSection.allCases.map(\.keyAction), keymap: keymap.keymap)
        .map(\.keys) == [["⌥⌘1–6"]])
    #expect(
      KeyboardShortcutsView.numberedRows("Go to All projects / a favorite", KeyAction.projectKeys, keymap: keymap.keymap)
        .map(\.keys) == [["⌘0–9"]])
    #expect(keymap.keymap.bind(KeyChord("p", [.option, .command]), to: .showFavorite3) == nil)
    #expect(
      KeyboardShortcutsView.numberedRows("Go to All projects / a favorite", KeyAction.projectKeys, keymap: keymap.keymap)
        .count == 10)
  }
}

extension PaletteWindowTests {
  private static let controlTab = TypedKey(name: "⌃Tab", characters: "\t", keyCode: 48, modifiers: .control)
  private static let controlShiftTab = TypedKey(
    name: "⌃⇧Tab", characters: "\u{19}", keyCode: 48, modifiers: [.control, .shift])

  /// SwiftUI's focus handling takes ⌃Tab before the board root's key handlers, so the window's key monitor steps the
  /// project.
  @Test func controlTabStepsTheProjectOnEveryPageButNotUnderThePalette() async throws {
    let hosted = try await hostProjects(scope: nil)
    defer { hosted.close() }
    await hosted.window.switchAppsAndBack()
    try await hosted.waitForTheBoardToTakeKeys()
    let press = { (key: TypedKey) in try await hosted.pressThroughTheApp(key) }

    try await press(Self.controlTab)
    #expect(hosted.model.scope == Acme.acme)
    try await press(Self.controlTab)
    #expect(hosted.model.scope == nil)
    try await press(Self.controlShiftTab)
    #expect(hosted.model.scope == Acme.acme)

    hosted.model.section = .working
    try await hosted.waitForTheBoardToTakeKeys()
    try await press(Self.controlShiftTab)
    #expect(hosted.model.scope == nil)
    #expect(hosted.model.section == .working)

    hosted.model.section = .board
    await hosted.model.open("KAN-1")
    try await hosted.waitForTheBoardToTakeKeys()
    try await press(Self.controlTab)
    #expect(hosted.model.scope == Acme.acme)

    hosted.model.paletteOpen = true
    #expect(await eventually(in: hosted.window) { hosted.window.firstResponder is NSTextView })
    try await press(Self.controlTab)
    #expect(hosted.model.scope == Acme.acme)
  }

  /// The edit's field keeps ⌃Tab.
  @Test func controlTabLeavesAnOpenEditAlone() async throws {
    let hosted = try await host(showing: .board(openTask: "KAN-5"), fromLogs: true)
    defer { hosted.close() }
    try #require(await hosted.model.createProject(named: "Docs", favorite: true).get().isEmpty == false)
    await hosted.window.switchAppsAndBack()
    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.pressThroughTheApp(Self.controlTab)
    let docs = try #require(hosted.model.scope)
    hosted.model.choose(nil)

    await hosted.model.open("KAN-5")
    try #require(await eventually(in: hosted.window) { hosted.model.canActOnDetail })
    hosted.model.beginEditing(.nextStep)
    try await hosted.waitForTheEditField()
    try await hosted.pressThroughTheApp(Self.controlTab)
    #expect(hosted.model.scope == nil)
    #expect(hosted.model.draft != nil)
    hosted.model.cancelEditing()
    try await hosted.waitForTheBoardToTakeKeys()
    try await hosted.pressThroughTheApp(Self.controlShiftTab)
    #expect(hosted.model.scope == docs)
  }
}

extension PaletteWindowTests.Hosted {
  /// The board window's key monitor sees only what NSApp dispatches, as in the app.
  func pressThroughTheApp(_ key: PaletteWindowTests.TypedKey) async throws {
    NSApp.sendEvent(try event(key))
    await window.update()
  }
}
