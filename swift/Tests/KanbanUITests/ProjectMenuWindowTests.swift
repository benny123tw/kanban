import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// Part of the serialized `PaletteWindowTests`, because these tests host the board window.
extension PaletteWindowTests {
  private static let tools = "/src/tools/.git"

  /// Favorites Docs with no repository, Acme web with web, and Tools with api and tools. dotfiles is in no project.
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

  /// The middle of each row whose right-click opens a project's menu, top to bottom.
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

  /// The window can show one sheet, and the panel is one.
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
      #expect(await eventually(in: hosted.window) { hosted.window.speaks("Docs, favorite") })
      let menus = hosted.window.spoken.map(\.text).filter { $0.hasSuffix(" menu") }
      #expect(menus == ["Docs menu", "Acme web menu", "Tools menu"])
    }
  }

  /// The pixels at the trailing end of a row, where the count, the ⌘ badge, and the `···` button each go.
  private static func rowEnd(at row: NSPoint, in hosted: Hosted) throws -> NSBitmapImageRep {
    let host = hosted.host
    let size = NSSize(width: 40, height: 16)
    let y = host.isFlipped ? host.bounds.height - row.y : row.y
    let end = NSRect(
      origin: NSPoint(x: Theme.Metric.sidebarWidth - 14 - size.width, y: y - size.height / 2), size: size)
    host.layoutSubtreeIfNeeded()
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

  @Test func aRowUnderThePointerShowsItsMenuButtonAndNoShortcutBadge() async throws {
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let window = hosted.window
    await window.switchAppsAndBack()
    let rows = try Self.favoriteRows(in: hosted)
    try #require(rows.count == 3, "rows at \(rows)")
    func pixels(_ position: Int) throws -> Data? { try Self.rowEnd(at: rows[position], in: hosted).tiffRepresentation }
    let atRest = try [pixels(0), pixels(1)]

    let move = try #require(
      NSEvent.mouseEvent(
        with: .mouseMoved, location: rows[0], modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0))
    hosted.host.mouseMoved(with: move)
    #expect(try await eventually(in: window) { try pixels(0) != atRest[0] })
    #expect(try !Self.isBlank(Self.rowEnd(at: rows[0], in: hosted)))
    #expect(try pixels(1) == atRest[1])
    let hovered = try pixels(0)

    // The board takes a ⌘ that comes with a change of Caps Lock for another key.
    let holdCommand = try #require(
      NSEvent.keyEvent(
        with: .flagsChanged, location: .zero,
        modifierFlags: NSEvent.modifierFlags.intersection(.capsLock).union(.command),
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
        characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 55))
    NSApp.sendEvent(holdCommand)
    #expect(try await eventually(in: window) { try pixels(1) != atRest[1] }, "the other rows show their badge")
    #expect(try pixels(0) == hovered)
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
