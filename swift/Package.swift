// swift-tools-version: 6.3
import PackageDescription

// The Makefile selects the matching archive independently of SwiftPM's build configuration.
let profile = Context.environment["KANBAN_RUST_PROFILE"] == "release" ? "release" : "debug"
let generated = ".generated/\(profile)"

let package = Package(
  name: "Kanban",
  platforms: [.macOS(.v26)],
  dependencies: [
    .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.1"),
  ],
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
    .target(name: "KanbanUI", dependencies: ["KanbanBindings"]),
    .executableTarget(
      name: "Kanban",
      dependencies: ["KanbanBindings", "KanbanUI", .product(name: "Sparkle", package: "Sparkle")]
    ),
    .testTarget(name: "KanbanTests", dependencies: ["Kanban"]),
    .testTarget(name: "KanbanUITests", dependencies: ["KanbanUI", "KanbanBindings"]),
    .testTarget(
      name: "KanbanBindingsTests",
      dependencies: ["KanbanBindings"],
      resources: [.copy("Fixtures")]
    ),
  ]
)
