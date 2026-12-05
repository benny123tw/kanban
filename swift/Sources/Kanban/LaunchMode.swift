import Foundation

enum LaunchMode {
  case window
  case snapshot

  func dataDirectory(from arguments: ArraySlice<String>) throws -> String? {
    if self == .snapshot && !arguments.isEmpty {
      guard arguments.count == 2, arguments.first == "--data-dir" else {
        throw LaunchError.invalidArguments
      }
    }

    guard let option = arguments.firstIndex(of: "--data-dir") else {
      return nil
    }
    let operands = arguments[option...].dropFirst()
    guard let path = operands.first, !path.isEmpty, !operands.contains("--data-dir") else {
      throw LaunchError.invalidArguments
    }
    return path
  }
}

enum LaunchError: LocalizedError {
  case invalidArguments

  var errorDescription: String? {
    "Expected --data-dir followed by an absolute directory path."
  }
}
