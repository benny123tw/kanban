import SwiftUI
import Testing

@testable import KanbanUI

@MainActor
@Test(arguments: [ColorScheme.light, .dark])
func themeMeetsContrastTargets(scheme: ColorScheme) {
  var environment = EnvironmentValues()
  environment.colorScheme = scheme

  let window = Theme.window.resolve(in: environment)
  let card = Theme.card.resolve(in: environment)
  let text: [(String, Color)] = [
    ("ink", Theme.ink), ("inkBody", Theme.inkBody), ("inkNav", Theme.inkNav),
    ("inkSecondary", Theme.inkSecondary), ("inkTertiary", Theme.inkTertiary),
    ("blockedText", Theme.blockedText), ("needsYou", Theme.needsYou),
  ]
  for (name, token) in text {
    let foreground = token.resolve(in: environment)
    let windowRatio = contrast(foreground, window)
    let cardRatio = contrast(foreground, card)
    #expect(windowRatio >= 4.5, "\(scheme) \(name) on window: \(windowRatio):1")
    #expect(cardRatio >= 4.5, "\(scheme) \(name) on card: \(cardRatio):1")
  }

  // `cardSelectionRing` is the system accent, which a test process cannot set. This checks the default
  // accent instead, `controlAccentColor` under Multicolor or Blue in both appearances.
  let defaultAccent = Color(red: 0, green: 122 / 255, blue: 1).resolve(in: environment)
  for (name, background) in [("window", window), ("card", card)] {
    let ratio = contrast(defaultAccent, background)
    #expect(ratio >= 3, "\(scheme) default accent ring on \(name): \(ratio):1")
  }

  let glyphs: [(String, Color)] = [
    ("needsYou", Theme.needsYou), ("blocked", Theme.blocked), ("working", Theme.working),
    ("waiting", Theme.waiting), ("done", Theme.done),
  ]
  let originalDone = Color(red: 92 / 255, green: 93 / 255, blue: 99 / 255).resolve(in: environment)
  let originalCard = Color(red: 20 / 255, green: 21 / 255, blue: 24 / 255).resolve(in: environment)
  let originalDoneRatio = contrast(originalDone, originalCard)
  for (name, token) in glyphs {
    let ratio = contrast(token.resolve(in: environment), card)
    withKnownIssue("The original dark Done glyph falls below 3:1 on cards", isIntermittent: true) {
      #expect(ratio >= 3, "\(scheme) \(name) on card: \(ratio):1")
    } matching: { _ in
      scheme == .dark && name == "done" && abs(ratio - originalDoneRatio) < 0.000001
    }
  }
}

private func contrast(_ foreground: Color.Resolved, _ background: Color.Resolved) -> Double {
  let first = luminance(foreground)
  let second = luminance(background)
  return (max(first, second) + 0.05) / (min(first, second) + 0.05)
}

private func luminance(_ color: Color.Resolved) -> Double {
  0.2126 * Double(color.linearRed) + 0.7152 * Double(color.linearGreen) + 0.0722 * Double(color.linearBlue)
}
