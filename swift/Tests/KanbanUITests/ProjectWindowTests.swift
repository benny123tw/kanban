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

  /// The sidebar's lists keep room below the Projects section at the smallest window.
  @Test func theSessionListsKeepRoomUnderTheProjectsSection() async throws {
    let hosted = try await hostProjects()
    defer { hosted.close() }
    #expect(await eventually(in: hosted.window) { (try? Self.sessionLists(in: hosted).height ?? 0) ?? 0 > 0 })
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

    hosted.model.section = .needsYou
    await hosted.window.update()
    try savePicture(of: hosted.host, named: "needs-you-tags-\(suffix)")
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
    let window = NSWindow(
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
