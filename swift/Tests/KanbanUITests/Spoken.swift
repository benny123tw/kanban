import AppKit
import Testing

/// An element as VoiceOver finds it. SwiftUI draws its texts and buttons without views of their own, so this is how a
/// test sees them.
struct Spoken: Equatable {
  let text: String
  let isEnabled: Bool
}

/// Runs `body` as if VoiceOver were on. SwiftUI describes a window's elements only then.
@MainActor
func withVoiceOver<T>(_ body: () async throws -> T) async throws -> T {
  let key = "accessibilityEnhancedUserInterface"
  try #require(NSApp.responds(to: NSSelectorFromString("setAccessibilityEnhancedUserInterface:")))
  NSApp.setValue(true, forKey: key)
  defer { NSApp.setValue(false, forKey: key) }
  return try await body()
}

extension NSWindow {
  /// The elements in the window that have a text, in the order VoiceOver reads them.
  @MainActor var spoken: [Spoken] {
    func elements(below element: AnyObject, depth: Int = 0) -> [Spoken] {
      guard depth < 100 else { return [] }
      let value: (() -> Any?)? = element.accessibilityValue
      let texts = [element.accessibilityLabel?(), value?() as? String]
      let text = texts.lazy.compactMap { $0 }.first { !$0.isEmpty }
      let children = (element.accessibilityChildren?() ?? []).flatMap {
        elements(below: $0 as AnyObject, depth: depth + 1)
      }
      return (text.map { [Spoken(text: $0, isEnabled: element.isAccessibilityEnabled?() ?? true)] } ?? []) + children
    }
    return contentView.map { elements(below: $0) } ?? []
  }

  @MainActor func speaks(_ text: String) -> Bool { spoken.contains { $0.text == text } }

  /// Nil without the element.
  @MainActor func isEnabled(_ text: String) -> Bool? { spoken.first { $0.text == text }?.isEnabled }
}
