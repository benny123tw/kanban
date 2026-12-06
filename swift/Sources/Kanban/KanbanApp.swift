import AppKit
import Foundation
import KanbanUI
import SwiftUI

@main
enum KanbanMain {
  @MainActor
  static func main() {
    let arguments = CommandLine.arguments.dropFirst()
    guard arguments.first == "--snapshot" else {
      // M2 is dark only. The app appearance, unlike a view's color scheme, also turns the
      // system glass behind the menu bar popover dark when the Mac is in light mode.
      NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
      KanbanApp.main()
      return
    }

    do {
      let dataDirectory = try LaunchMode.snapshot.dataDirectory(from: arguments.dropFirst())
      let summary = try SnapshotSummary.read(dataDirectory: dataDirectory)
      let json = try JSONEncoder().encode(summary)
      print(String(decoding: json, as: UTF8.self))
    } catch {
      FileHandle.standardError.write(Data("\(error.localizedDescription)\n".utf8))
      exit(EXIT_FAILURE)
    }
  }
}

private struct KanbanApp: App {
  @State private var model = Self.makeModel()

  var body: some Scene {
    MenuBarExtra {
      PopoverView(model: model)
    } label: {
      MenuBarLabel(count: model.projection?.counts.attention ?? 0)
    }
    .menuBarExtraStyle(.window)

    Window("Kanban", id: "board") {
      BoardWindowView(model: model)
    }
    .defaultLaunchBehavior(.suppressed)
    .defaultSize(Theme.Metric.windowDefault)
    .windowStyle(.hiddenTitleBar)
  }

  private static func makeModel() -> BoardModel {
    do {
      let dataDirectory = try LaunchMode.window.dataDirectory(from: CommandLine.arguments.dropFirst())
      return BoardModel(dataDirectory: dataDirectory)
    } catch {
      return BoardModel(dataDirectory: nil, launchError: error.localizedDescription)
    }
  }
}
