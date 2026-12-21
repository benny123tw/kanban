import KanbanBindings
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
    ("link", Theme.link),
  ]
  for (name, token) in text {
    let foreground = token.resolve(in: environment)
    let windowRatio = contrast(foreground, window)
    let cardRatio = contrast(foreground, card)
    #expect(windowRatio >= 4.5, "\(scheme) \(name) on window: \(windowRatio):1")
    #expect(cardRatio >= 4.5, "\(scheme) \(name) on card: \(cardRatio):1")
  }

  let glyphs: [(String, Color)] = [
    ("needsYou", Theme.needsYou), ("blocked", Theme.blocked), ("working", Theme.working),
    ("waiting", Theme.waiting), ("done", Theme.done), ("success", Theme.success),
  ]
  for (name, token) in glyphs {
    let ratio = contrast(token.resolve(in: environment), card)
    #expect(ratio >= 3, "\(scheme) \(name) on card: \(ratio):1")
  }

  let box = Theme.sidebar.resolve(in: environment)
  for mark in [InstructionsChange.Line.Mark.none, .added, .removed] {
    let row = blend(InstructionsText.tint(mark).resolve(in: environment), over: box)
    let ratio = contrast(Theme.inkBody.resolve(in: environment), row)
    #expect(ratio >= 4.5, "\(scheme) inkBody on a line marked \(mark): \(ratio):1")
  }
  let position = contrast(Theme.inkTertiary.resolve(in: environment), box)
  #expect(position >= 4.5, "\(scheme) inkTertiary in a diff: \(position):1")

  let check = contrast(Color.white.resolve(in: environment), Theme.success.resolve(in: environment))
  #expect(check >= 3, "\(scheme) white check on success: \(check):1")
}

@Test func selectionRingIsTheSystemAccent() {
  #expect(Theme.cardSelectionRing == Color(nsColor: .controlAccentColor))
}

@MainActor
@Test(arguments: [ColorScheme.light, .dark])
func selectionRingStandsOutOnCardsWithEverySystemAccent(scheme: ColorScheme) {
  var environment = EnvironmentValues()
  environment.colorScheme = scheme
  let card = Theme.card.resolve(in: environment)
  let backing = Theme.inkTertiary.resolve(in: environment)

  // `controlAccentColor` for each accent in System Settings, light then dark, measured on macOS 26.5.
  let accents: [(String, UInt32, UInt32)] = [
    ("Blue", 0x007AFF, 0x007AFF), ("Purple", 0x953D96, 0xA550A7), ("Pink", 0xF74F9E, 0xF74F9E),
    ("Red", 0xE0383E, 0xFF5257), ("Orange", 0xF7821B, 0xF7821B), ("Yellow", 0xFFC726, 0xFFC600),
    ("Green", 0x62BA46, 0x62BA46), ("Graphite", 0x989898, 0x8C8C8C),
  ]
  for (name, light, dark) in accents {
    let accent = sRGB(scheme == .dark ? dark : light).resolve(in: environment)
    let ringRatio = contrast(accent, card)
    let backed = Theme.selectionRingNeedsBacking(accent: accent, on: card)
    let backingRatio = contrast(backing, card)
    #expect(
      ringRatio >= 3 || (backed && backingRatio >= 3),
      "\(scheme) \(name): ring \(ringRatio):1, backing \(backed ? "\(backingRatio):1" : "none")")
    if name == "Blue" {
      #expect(!backed, "\(scheme) the default accent ring has no backing")
    }
  }
}

private func sRGB(_ hex: UInt32) -> Color {
  Color(
    red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
}

private func blend(_ top: Color.Resolved, over bottom: Color.Resolved) -> Color.Resolved {
  func mix(_ top: Float, _ bottom: Float, _ opacity: Float) -> Float { top * opacity + bottom * (1 - opacity) }
  return Color.Resolved(
    red: mix(top.red, bottom.red, top.opacity), green: mix(top.green, bottom.green, top.opacity),
    blue: mix(top.blue, bottom.blue, top.opacity))
}

private func contrast(_ foreground: Color.Resolved, _ background: Color.Resolved) -> Double {
  let first = luminance(foreground)
  let second = luminance(background)
  return (max(first, second) + 0.05) / (min(first, second) + 0.05)
}

private func luminance(_ color: Color.Resolved) -> Double {
  0.2126 * Double(color.linearRed) + 0.7152 * Double(color.linearGreen) + 0.0722 * Double(color.linearBlue)
}
