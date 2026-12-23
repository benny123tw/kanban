import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

extension PaletteWindowTests {
  private static let tools = "/src/tools/.git"

  private func hostFavorites() async throws -> Hosted {
    let hosted = try await host(showing: .board(), fromLogs: true)
    let handle = try FileHandle(forWritingTo: hosted.directory.appendingPathComponent("tasks.jsonl"))
    try handle.seekToEnd()
    try handle.write(
      contentsOf: Data(
        #"{"ts_ms":1,"op":"create","task":"KAN-8","text":"Dotfiles task","repo_id":"\#(Acme.dotfiles)","branch":"main"}"#
          .utf8 + [0x0A]))
    try handle.close()
    let model = hosted.model
    _ = try await model.createProject(named: "Docs", favorite: true).get()
    _ = try await model.createProject(named: "Acme web", holding: [Acme.web], favorite: true).get()
    _ = try await model.createProject(named: "Tools", holding: [Self.tools, Acme.api], favorite: true).get()
    await hosted.window.update()
    return hosted
  }

  private func project(_ name: String, in hosted: Hosted) throws -> Project {
    try #require(hosted.model.projection?.index.projects.first { $0.name == name }, "no project \(name)")
  }

  private static func favoriteRows(in hosted: Hosted) throws -> [NSPoint] {
    let x = Theme.Metric.sidebarWidth / 2
    var bands: [ClosedRange<CGFloat>] = []
    var run: (top: CGFloat, bottom: CGFloat)?
    for y in stride(from: hosted.host.bounds.height - 1, to: 0, by: -1) {
      if try hosted.host.contextMenu(at: NSPoint(x: x, y: y))?.items.first?.title == "Edit Project…" {
        run = (run?.top ?? y, y)
      } else if let ended = run {
        bands.append(ended.bottom...ended.top)
        run = nil
      }
    }
    return bands.map { NSPoint(x: x, y: ($0.lowerBound + $0.upperBound) / 2) }
  }

  private func rowMenu(_ position: Int, in hosted: Hosted) throws -> NSMenu {
    let rows = try Self.favoriteRows(in: hosted)
    try #require(rows.indices.contains(position), "\(rows.count) favorite rows")
    return try #require(try hosted.host.contextMenu(at: rows[position]))
  }

  private static func submenu(_ title: String, of menu: NSMenu) throws -> NSMenu {
    try #require(menu.items.first { $0.title == title }?.submenu, "no submenu “\(title)” in \(menu.shown)")
  }

  private static func rowMenu(revealing reveal: ShownMenuItem) -> [ShownMenuItem] {
    [
      .init(title: "Edit Project…"), .init(title: "Add Repository"), reveal, .separator,
      .init(title: "Remove from Sidebar"), .separator, .init(title: "Delete Project…"),
    ]
  }

  @Test func aFavoritesRowMenuOffersItsActionsAndRevealsItsFolders() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let rows = try Self.favoriteRows(in: hosted)
    try #require(rows.count == 3, "rows at \(rows)")

    let docs = try rowMenu(0, in: hosted)
    #expect(docs.shown == Self.rowMenu(revealing: .init(title: "Reveal in Finder", enabled: false)))
    let add = try Self.submenu("Add Repository", of: docs)
    let shown = add.items.drop { $0.isSeparatorItem }
    #expect(shown.map(\.title) == ["Not in a project", "dotfiles", "", "Choose Folder…"])
    #expect(shown.map(\.isSectionHeader) == [true, false, false, false])
    #expect(shown.dropFirst().first?.badge?.stringValue == "/src/dotfiles")

    let acme = try rowMenu(1, in: hosted)
    #expect(acme.shown == Self.rowMenu(revealing: .init(title: "Reveal in Finder")))
    #expect(acme.items.first { $0.title == "Reveal in Finder" }?.submenu == nil)
    try acme.run("Reveal in Finder")
    #expect(hosted.folders.revealed == [URL(fileURLWithPath: "/src/acme/web", isDirectory: true)])

    let tools = try rowMenu(2, in: hosted)
    let reveal = try Self.submenu("Reveal in Finder", of: tools)
    #expect(reveal.items.map(\.title) == ["api", "tools"])
    try reveal.run("tools")
    #expect(hosted.folders.revealed.last == URL(fileURLWithPath: "/src/tools", isDirectory: true))

    let allProjects = NSPoint(x: rows[0].x, y: rows[0].y + Theme.Metric.navRowHeight)
    #expect(try hosted.host.contextMenu(at: allProjects)?.items.isEmpty ?? true, "All projects has no menu")
  }

  @Test func theRowMenuAddsARepositoryOrAFolderAndSaysWhyAFolderOutsideGitWasNot() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let model = hosted.model
    let docs = try project("Docs", in: hosted)
    func docsRepositories() -> [String] { model.projection?.index.repositories(in: docs.id).map(\.name) ?? [] }

    try Self.submenu("Add Repository", of: try rowMenu(0, in: hosted)).run("dotfiles")
    #expect(await eventually(in: hosted.window) { docsRepositories() == ["dotfiles"] })

    let root = try canonicalTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: root) }
    let notes = root.appendingPathComponent("notes")
    try FileManager.default.createDirectory(at: notes, withIntermediateDirectories: true)
    hosted.folders.chosen = notes
    try Self.submenu("Add Repository", of: try rowMenu(0, in: hosted)).run("Choose Folder…")
    let refused = "Docs was not updated: \(DetailProjection.abbreviatingHome(notes.path)) is not in a Git repository."
    #expect(await eventually(in: hosted.window) { model.unassignedNotice == .failed(refused) })

    let site = root.appendingPathComponent("site")
    try makeGitRepository(at: site)
    hosted.folders.chosen = site.appendingPathComponent("src")
    try Self.submenu("Add Repository", of: try rowMenu(0, in: hosted)).run("Choose Folder…")
    #expect(await eventually(in: hosted.window) { docsRepositories() == ["dotfiles", "site"] })

    let acme = try project("Acme web", in: hosted)
    hosted.folders.chosen = site
    try Self.submenu("Add Repository", of: try rowMenu(1, in: hosted)).run("Choose Folder…")
    #expect(
      await eventually(in: hosted.window) {
        model.projection?.index.repositories(in: acme.id).map(\.name) == ["site", "web"]
      }, "Choose Folder… moves a repository from another project")
    #expect(docsRepositories() == ["dotfiles"])
  }

  @Test func newTaskWaitsWhileTheRowMenusFolderPanelIsOpen() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let model = hosted.model
    hosted.folders.staysOpen = true
    try Self.submenu("Add Repository", of: try rowMenu(0, in: hosted)).run("Choose Folder…")
    #expect(await eventually(in: hosted.window) { hosted.folders.window != nil })
    #expect(hosted.folders.window === hosted.window)
    #expect(model.sheetOpen)
    model.requestNewTask()
    #expect(!model.newTaskRequested)

    hosted.folders.staysOpen = false
    #expect(await eventually(in: hosted.window) { !model.sheetOpen })
    model.requestNewTask()
    #expect(model.newTaskRequested)
    model.newTaskRequested = false
    await hosted.window.update()
  }

  @Test func eachFavoriteHasAMenuButtonAndAllProjectsHasNone() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    try await withVoiceOver {
      #expect(await eventually(in: hosted.window) { hosted.window.speaks("Docs") })
      let menus = hosted.window.spoken.map(\.text).filter { $0.hasSuffix(" menu") }
      #expect(menus == ["Docs menu", "Acme web menu", "Tools menu"])
    }
  }

  @Test func theNewProjectButtonAndTheRowMenuButtonsEndAtTheRowsTrailingEdge() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    try await withVoiceOver {
      #expect(await eventually(in: hosted.window) { hosted.window.speaks("Docs menu") })
      @MainActor func trailingEdge(_ text: String) throws -> CGFloat {
        let element = try #require(hosted.window.element(text), "no \(text)")
        return try #require(element.accessibilityFrame?(), "\(text) has no frame").maxX
      }
      let row = try trailingEdge("Docs")
      #expect(try trailingEdge("New Project") == row)
      #expect(try trailingEdge("Docs menu") == row)
    }
  }

  private func rowEnd(hovering: Bool, badges: Bool, in hosted: Hosted) throws -> NSBitmapImageRep {
    let model = hosted.model
    let project = try project("Docs", in: hosted)
    let row = ProjectRow(
      title: project.name, selected: false, keyAction: .showFavorite1,
      menu: ProjectRowMenu(project: project, model: model, window: WindowReference()) {}, hovering: hovering
    ) {}
    let host = NSHostingView(
      rootView: row.environment(\.showsShortcutBadges, badges).environment(TemporaryKeymap().keymap))
    host.frame = NSRect(x: 0, y: 0, width: 212, height: Theme.Metric.navRowHeight)
    host.layoutSubtreeIfNeeded()
    let end = NSRect(x: 160, y: 6, width: 46, height: 16)
    let pixels = try #require(host.bitmapImageRepForCachingDisplay(in: end))
    host.cacheDisplay(in: end, to: pixels)
    return pixels
  }

  private static func isBlank(_ pixels: NSBitmapImageRep) -> Bool {
    let first = pixels.colorAt(x: 0, y: 0)
    return (0..<pixels.pixelsHigh).allSatisfy { y in
      (0..<pixels.pixelsWide).allSatisfy { x in pixels.colorAt(x: x, y: y) == first }
    }
  }

  @Test func aRowUnderThePointerShowsItsMenuButtonInPlaceOfItsBadge() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    func end(hovering: Bool, badges: Bool = false) throws -> NSBitmapImageRep {
      try rowEnd(hovering: hovering, badges: badges, in: hosted)
    }
    #expect(try Self.isBlank(end(hovering: false)), "a row shows no count, and the ··· button waits for the pointer")
    #expect(try !Self.isBlank(end(hovering: false, badges: true)))

    let menuButton = try end(hovering: true)
    #expect(!Self.isBlank(menuButton), "the ··· button")
    #expect(try end(hovering: true, badges: true).tiffRepresentation == menuButton.tiffRepresentation)
  }

  @Test func removeFromSidebarTakesTheStarAndEditProjectOpensTheSheet() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let model = hosted.model
    let tools = try project("Tools", in: hosted)

    try rowMenu(2, in: hosted).run("Remove from Sidebar")
    #expect(await eventually(in: hosted.window) { model.projection?.index.project(tools.id)?.favorite == false })
    await hosted.window.update()
    #expect(try Self.favoriteRows(in: hosted).count == 2)

    try rowMenu(1, in: hosted).run("Edit Project…")
    let request = try #require(model.projectSheet)
    #expect(request.purpose == .edit(projectID: try project("Acme web", in: hosted).id))
    #expect(request.name == "Acme web")
    #expect(request.repositories.map(\.name) == ["web"])
    #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet != nil })
    model.projectSheet = nil
    #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet == nil })
  }

  @Test func deleteProjectAsksFirst() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let model = hosted.model
    let acme = try project("Acme web", in: hosted)

    for answer in ["Cancel", "Delete"] {
      try rowMenu(1, in: hosted).run("Delete Project…")
      #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet != nil })
      let alert = try #require(hosted.window.attachedSheet?.contentView)
      #expect(Self.texts(in: alert).contains("Delete “Acme web”?"))
      #expect(Self.texts(in: alert).contains("Its tasks and repositories stay."))
      try #require(Self.buttons(in: alert).first { $0.title == answer }, "no \(answer) in the alert").performClick(nil)
      #expect(await eventually(in: hosted.window) { hosted.window.attachedSheet == nil })
      if answer == "Cancel" { #expect(model.projection?.index.project(acme.id) != nil) }
    }
    #expect(await eventually(in: hosted.window) { model.projection?.index.project(acme.id) == nil })
    #expect(model.projection?.index.repository(Acme.web)?.projectId == nil)
  }

  static func texts(in view: NSView) -> [String] {
    [(view as? NSTextField)?.stringValue].compactMap(\.self) + view.subviews.flatMap { texts(in: $0) }
  }
}
