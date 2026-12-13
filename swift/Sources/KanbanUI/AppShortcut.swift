import SwiftUI

public enum AppShortcut: Sendable {
  case board, needsYou, working, waiting, done
  case back, forward, refresh, newTask, commandPalette, settings, openBoard

  public var keyboardShortcut: KeyboardShortcut {
    switch self {
    case .board: KeyboardShortcut("1")
    case .needsYou: KeyboardShortcut("2")
    case .working: KeyboardShortcut("3")
    case .waiting: KeyboardShortcut("4")
    case .done: KeyboardShortcut("5")
    case .back: KeyboardShortcut("[")
    case .forward: KeyboardShortcut("]")
    case .refresh: KeyboardShortcut("r")
    case .newTask: KeyboardShortcut("n")
    case .commandPalette: KeyboardShortcut("k")
    case .settings: KeyboardShortcut(",")
    case .openBoard: KeyboardShortcut("o")
    }
  }

  var display: String {
    let shortcut = keyboardShortcut
    let symbols: [(EventModifiers, String)] = [
      (.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘"),
    ]
    let modifiers = symbols.compactMap { shortcut.modifiers.contains($0.0) ? $0.1 : nil }.joined()
    return modifiers + shortcut.key.character.uppercased()
  }

  func help(_ title: String) -> String { "\(title) (\(display))" }
}

extension BoardSection {
  var shortcut: AppShortcut {
    switch self {
    case .board: .board
    case .needsYou: .needsYou
    case .working: .working
    case .waiting: .waiting
    case .done: .done
    }
  }
}
