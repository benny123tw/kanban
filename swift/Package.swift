// swift-tools-version: 6.3
import PackageDescription

// Keep SwiftPM's copied binary artifacts separate across configurations.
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
    .testTarget(
      name: "KanbanBindingsTests",
      dependencies: ["KanbanBindings"],
      resources: [.copy("Fixtures")]
    ),
  ]
)
