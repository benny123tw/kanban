import Foundation
import SwiftUI

@main
enum KanbanMain {
  @MainActor
  static func main() {
    let arguments = CommandLine.arguments.dropFirst()
    guard arguments.first == "--snapshot" else {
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
  var body: some Scene {
    Window("Kanban", id: "board") {
      SnapshotView(arguments: CommandLine.arguments.dropFirst())
    }
  }
}
