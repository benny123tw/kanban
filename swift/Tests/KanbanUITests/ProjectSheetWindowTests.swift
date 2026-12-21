import AppKit
import KanbanBindings
import SwiftUI
import Testing

@testable import KanbanUI

/// The New project and Edit project sheet in a window of its own. Part of the serialized `PaletteWindowTests`, because
/// a field that takes the keyboard in another offscreen window can keep this one's from taking it.
extension PaletteWindowTests {
  @MainActor private struct HostedSheet {
    let window: NSWindow
    let model: ProjectSheetModel
    let keymap: TemporaryKeymap

    init(_ model: ProjectSheetModel) {
      _ = NSApplication.shared
      self.model = model
      keymap = TemporaryKeymap()
      window = NSWindow(
        contentRect: NSRect(origin: .zero, size: Theme.Metric.windowMinimum), styleMask: [.titled], backing: .buffered,
        defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = NSHostingView(rootView: ProjectSheet(model).environment(keymap.keymap))
    }

    var nameHasTheKeyboard: Bool { window.firstResponder is NSTextView }

    var height: CGFloat { window.contentView?.fittingSize.height ?? 0 }
  }

  private static let new = ProjectSheetRequest(purpose: .create(fromSidebar: true))

  private static func editing(_ id: String, _ board: BoardModel) throws -> ProjectSheetModel {
    let index = try #require(board.projection?.index)
    return ProjectSheetModel(.edit(try #require(index.project(id)), in: index), board: board)
  }

  private static func repository(_ id: String, in board: BoardModel) throws -> Repository {
    try #require(board.projection?.index.repository(id))
  }

  @Test func theSheetSaysWhichRepositoriesMoveAndWhyAFolderWasRefused() async throws {
    let folders = FolderStandIn()
    let (board, directory) = try await modelWithLooseRepositories(folders: folders)
    defer { try? FileManager.default.removeItem(at: directory) }
    _ = try await board.createProject(named: "Tools", holding: [Acme.api]).get()
    let sheet = HostedSheet(ProjectSheetModel(Self.new, board: board))
    defer { sheet.window.close() }
    for id in [Acme.web, Acme.api] { sheet.model.add(try Self.repository(id, in: board)) }

    try await withVoiceOver {
      #expect(await eventually(in: sheet.window) { sheet.window.speaks("api, /src/acme/api, Moves from Tools") })
      #expect(sheet.window.speaks("web, /src/acme/web"), "\(sheet.window.spoken)")

      let notes = try canonicalTemporaryDirectory()
      defer { try? FileManager.default.removeItem(at: notes) }
      folders.chosen = notes
      await sheet.model.addFolder(chosenOn: sheet.window)
      let refused = "\(DetailProjection.abbreviatingHome(notes.path)) is not in a Git repository."
      #expect(await eventually(in: sheet.window) { sheet.window.speaks(refused) })
    }
  }

  @Test(arguments: ["Create", "Save"])
  func theSheetNeedsAName(_ button: String) async throws {
    let (board, directory) = try await modelWithLooseRepositories(folders: FolderStandIn())
    defer { try? FileManager.default.removeItem(at: directory) }
    let id = try await board.createProject(named: "Acme").get()
    let sheet = HostedSheet(
      button == "Create" ? ProjectSheetModel(Self.new, board: board) : try Self.editing(id, board))
    defer { sheet.window.close() }

    try await withVoiceOver {
      sheet.model.draft.name = "Beta"
      #expect(await eventually(in: sheet.window) { sheet.window.isEnabled(button) == true })
      sheet.model.draft.name = "  "
      #expect(await eventually(in: sheet.window) { sheet.window.isEnabled(button) == false })
      #expect(sheet.window.isEnabled("Cancel") == true)
    }
  }

  @Test(.opensHolds) func cancelWaitsForAWriteAndTheNameTakesTheKeyboardBackWhenItIsRefused() async throws {
    let writes = Hold()
    let (board, directory) = try await modelWithLooseRepositories(folders: FolderStandIn(), beforeWrite: writes.wait)
    defer { try? FileManager.default.removeItem(at: directory) }
    writes.release()
    _ = try await board.createProject(named: "Acme").get()
    let sheet = HostedSheet(ProjectSheetModel(Self.new, board: board))
    defer { sheet.window.close() }
    #expect(await eventually(in: sheet.window) { sheet.nameHasTheKeyboard })

    try await withVoiceOver {
      sheet.model.draft.name = "Acme"
      let save = Task { await sheet.model.save() }
      #expect(await eventually(in: sheet.window) { sheet.window.isEnabled("Cancel") == false })
      #expect(sheet.window.isEnabled("Create") == false)
      #expect(await eventually(in: sheet.window) { !sheet.nameHasTheKeyboard })

      writes.release()
      #expect(!(await save.value))
      #expect(await eventually(in: sheet.window) { sheet.window.isEnabled("Cancel") == true })
      #expect(await eventually(in: sheet.window) { sheet.nameHasTheKeyboard })
    }
  }

  /// With `found`, Git finds the folder's repository.
  @Test(arguments: [true, false])
  func theNameHasTheKeyboardAfterChooseFolder(found: Bool) async throws {
    let folders = FolderStandIn()
    let (board, directory) = try await modelWithLooseRepositories(folders: folders)
    defer { try? FileManager.default.removeItem(at: directory) }
    let folder = try canonicalTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: folder) }
    if found { try makeGitRepository(at: folder) }
    folders.chosen = folder
    let sheet = HostedSheet(ProjectSheetModel(Self.new, board: board))
    defer { sheet.window.close() }
    #expect(await eventually(in: sheet.window) { sheet.nameHasTheKeyboard })

    await sheet.model.addFolder(chosenOn: sheet.window)
    #expect(sheet.model.draft.repositories.count == (found ? 1 : 0))
    #expect((sheet.model.error == nil) == found)
    #expect(await eventually(in: sheet.window) { sheet.nameHasTheKeyboard })
  }

  @Test func aLongListScrollsInsideASheetThatFitsTheSmallestWindow() async throws {
    let folders = FolderStandIn()
    let (board, directory) = try await modelWithLooseRepositories(folders: folders)
    defer { try? FileManager.default.removeItem(at: directory) }
    let notes = try canonicalTemporaryDirectory()
      .appendingPathComponent(String(repeating: "a-folder-with-a-long-name-", count: 9))
    try FileManager.default.createDirectory(at: notes, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: notes.deletingLastPathComponent()) }
    let sheet = HostedSheet(ProjectSheetModel(Self.new, board: board))
    defer { sheet.window.close() }
    let rowHeight: CGFloat = 42
    func add(_ positions: Range<Int>) async {
      for position in positions {
        sheet.model.add(
          Repository(id: "/r/\(position)/.git", name: "r\(position)", folder: "/r/\(position)", projectId: nil))
      }
      await sheet.window.update()
    }

    await add(0..<1)
    let one = sheet.height
    await add(1..<4)
    #expect((sheet.height - one).rounded() == 3 * rowHeight, "a short list shows every row")

    folders.chosen = notes
    await sheet.model.addFolder(chosenOn: sheet.window)
    #expect(sheet.model.error != nil)
    await add(4..<30)
    #expect(sheet.height <= Theme.Metric.windowMinimum.height, "\(sheet.height) pt")

    let content = try #require(sheet.window.contentView)
    let list = try #require(Self.first(NSScrollView.self, in: content))
    let rows = try #require(list.documentView).frame.height
    #expect(rows.rounded() == 30 * rowHeight)
    #expect(await eventually(in: sheet.window) { list.documentVisibleRect.maxY >= rows }, "the added row shows")
  }

  /// The sheet's menu opens only by tracking the mouse, so its items stand in a context menu here.
  @Test func addRepositoryOffersWhatTheSheetTookOffTheList() async throws {
    let repositories = Acme.repositories
    var added: [String] = []
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let host = NSHostingView(
      rootView: Color.white.frame(width: 200, height: 200).contextMenu {
        AddRepositoryItems(
          takenOff: repositories.filter { $0.id == Acme.api }, loose: repositories.filter { $0.id == Acme.dotfiles }
        ) {
          added.append($0.name)
        } chooseFolder: {
        }
      })
    window.contentView = host
    await window.update()

    let menu = try #require(try host.contextMenu(at: NSPoint(x: 100, y: 100)))
    let shown = menu.items.filter { !$0.isSeparatorItem }
    #expect(shown.map(\.title) == ["In this project", "api", "Not in a project", "dotfiles", "Choose Folder…"])
    #expect(shown.map(\.isSectionHeader) == [true, false, true, false, false])
    try menu.run("api")
    #expect(await eventually(in: window) { added == ["api"] })
  }
}
