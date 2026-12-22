import AppKit
import Testing

/// SwiftUI draws its texts and buttons without views of their own, so this is how a test sees them.
struct Spoken: Equatable {
  let text: String
  let isEnabled: Bool
}

/// SwiftUI describes a window's elements only while VoiceOver is on.
@MainActor
func withVoiceOver<T>(_ body: () async throws -> T) async throws -> T {
  let key = "accessibilityEnhancedUserInterface"
  try #require(NSApp.responds(to: NSSelectorFromString("setAccessibilityEnhancedUserInterface:")))
  NSApp.setValue(true, forKey: key)
  defer { NSApp.setValue(false, forKey: key) }
  return try await body()
}

extension NSWindow {
  @MainActor var spoken: [Spoken] { spokenElements.map(\.spoken) }

  @MainActor private var spokenElements: [(spoken: Spoken, element: AnyObject)] {
    func elements(below element: AnyObject, depth: Int = 0) -> [(Spoken, AnyObject)] {
      guard depth < 100 else { return [] }
      let value: (() -> Any?)? = element.accessibilityValue
      let texts = [element.accessibilityLabel?(), value?() as? String]
      let text = texts.lazy.compactMap { $0 }.first { !$0.isEmpty }
      let children = (element.accessibilityChildren?() ?? []).flatMap {
        elements(below: $0 as AnyObject, depth: depth + 1)
      }
      return (text.map { [(Spoken(text: $0, isEnabled: element.isAccessibilityEnabled?() ?? true), element)] } ?? [])
        + children
    }
    return contentView.map { elements(below: $0) } ?? []
  }

  @MainActor func speaks(_ text: String) -> Bool { spoken.contains { $0.text == text } }

  @MainActor func isEnabled(_ text: String) -> Bool? { spoken.first { $0.text == text }?.isEnabled }

  @MainActor func element(_ text: String) -> AnyObject? { spokenElements.first { $0.spoken.text == text }?.element }

  @MainActor func press(_ text: String) throws {
    let element = try #require(self.element(text), "no \(text) in \(spoken)")
    try #require(element.accessibilityPerformPress?() == true, "\(text) took no press")
  }
}
