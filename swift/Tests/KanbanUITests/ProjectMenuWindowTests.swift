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

extension PaletteWindowTests {
  /// The sheet empty, filled with a repository that moves, and editing with a folder outside Git. An open menu and
  /// the ··· button that hover shows can't be drawn offscreen, so the row menus' items go to a text file.
  @Test(arguments: [NSAppearance.Name.darkAqua, .aqua])
  func picturesOfTheProjectSheetAndTheRowMenu(_ appearance: NSAppearance.Name) async throws {
    guard let pictures = ProcessInfo.processInfo.environment["KANBAN_TEST_PICTURES"] else { return }
    let suffix = appearance == .darkAqua ? "dark" : "light"
    let hosted = try await hostFavorites()
    defer { hosted.close() }
    let model = hosted.model
    let index = try #require(model.projection?.index)

    func picture(_ sheet: ProjectSheetModel, named name: String) throws {
      let view = NSHostingView(rootView: ProjectSheet(sheet).environment(hosted.keymap.keymap))
      view.appearance = NSAppearance(named: appearance)
      view.frame = NSRect(origin: .zero, size: view.fittingSize)
      try savePicture(of: view, named: "\(name)-\(suffix)")
    }

    let fromSidebar = ProjectSheetRequest(purpose: .create(fromSidebar: true))
    try picture(ProjectSheetModel(fromSidebar, board: model), named: "project-new-empty")

    let filled = ProjectSheetModel(fromSidebar, board: model)
    filled.draft.name = "Acme"
    for id in [Acme.dotfiles, Acme.api] { filled.add(try #require(index.repository(id))) }
    try picture(filled, named: "project-new-filled")

    let root = try canonicalTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: root) }
    let downloads = root.appendingPathComponent("Downloads")
    try FileManager.default.createDirectory(at: downloads, withIntermediateDirectories: true)
    hosted.folders.chosen = downloads
    let tools = try project("Tools", in: hosted)
    let edit = ProjectSheetModel(.edit(tools, in: index), board: model)
    await edit.addFolder()
    try picture(edit, named: "project-edit-error")

    func lines(_ menu: NSMenu, depth: Int = 0) -> [String] {
      menu.items.filter { !$0.isHidden }.flatMap { item -> [String] in
        let indent = String(repeating: "    ", count: depth)
        let title =
          item.isSeparatorItem
          ? "———" : item.isSectionHeader ? "[\(item.title)]" : item.title + (item.isEnabled ? "" : " (disabled)")
        let badge = item.badge?.stringValue.map { "    \($0)" } ?? ""
        return ["\(indent)\(title)\(badge)\(item.submenu == nil ? "" : " ▸")"]
          + (item.submenu.map { lines($0, depth: depth + 1) } ?? [])
      }
    }
    let menus = try ["Docs", "Acme web", "Tools"].enumerated().map { position, name in
      "\(name), with \(["no repository", "one repository", "two repositories"][position]):\n"
        + lines(try rowMenu(position, in: hosted)).joined(separator: "\n")
    }
    try menus.joined(separator: "\n\n").write(
      to: URL(fileURLWithPath: pictures).appendingPathComponent("project-row-menus.txt"), atomically: true,
      encoding: .utf8)
  }
}
