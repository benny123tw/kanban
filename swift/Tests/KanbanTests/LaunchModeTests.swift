import Testing

@testable import Kanban

@Test func windowIgnoresSystemArguments() throws {
  let arguments = ["-NSDocumentRevisionsDebugMode", "YES", "-AppleLanguages", "(en)"]
  #expect(try LaunchMode.window.dataDirectory(from: arguments[...]) == nil)
}

@Test func windowFindsTheDataDirectoryAmongSystemArguments() throws {
  let arguments = [
    "-NSDocumentRevisionsDebugMode", "YES", "--data-dir", "/tmp/fixture logs",
    "-AppleLanguages", "(en)",
  ]
  #expect(try LaunchMode.window.dataDirectory(from: arguments[...]) == "/tmp/fixture logs")
}

@Test(arguments: [
  ["--data-dir"],
  ["--data-dir", ""],
  ["--data-dir", "/tmp/one", "--data-dir", "/tmp/two"],
])
func windowRejectsMalformedDataDirectoryOptions(_ arguments: [String]) {
  #expect(throws: LaunchError.self) {
    try LaunchMode.window.dataDirectory(from: arguments[...])
  }
}

@Test func snapshotAcceptsOnlyItsDataDirectoryOption() throws {
  #expect(try LaunchMode.snapshot.dataDirectory(from: []) == nil)
  let arguments = ["--data-dir", "/tmp/fixture logs"]
  #expect(try LaunchMode.snapshot.dataDirectory(from: arguments[...]) == "/tmp/fixture logs")

  let extraArguments = arguments + ["-AppleLanguages", "(en)"]
  #expect(throws: LaunchError.self) {
    try LaunchMode.snapshot.dataDirectory(from: extraArguments[...])
  }
}
