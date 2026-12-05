// swift-tools-version: 6.3
import PackageDescription

// The Makefile selects the matching archive independently of SwiftPM's build configuration.
let profile = Context.environment["KANBAN_RUST_PROFILE"] == "release" ? "release" : "debug"
let generated = ".generated/\(profile)"

let package = Package(
  name: "Kanban",
  platforms: [.macOS(.v26)],
  targets: [
    .binaryTarget(
      name: "KanbanBindingsFFI",
      path: "\(generated)/KanbanBindingsFFI.xcframework"
    ),
    .target(
      name: "KanbanBindings",
      dependencies: ["KanbanBindingsFFI"],
      path: "\(generated)/Sources"
    ),
    .executableTarget(name: "Kanban", dependencies: ["KanbanBindings"]),
    .testTarget(name: "KanbanTests", dependencies: ["Kanban"]),
    .testTarget(
      name: "KanbanBindingsTests",
      dependencies: ["KanbanBindings"],
      resources: [.copy("Fixtures")]
    ),
  ]
)
