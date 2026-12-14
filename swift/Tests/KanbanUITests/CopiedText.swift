/// Stands in for the pasteboard, whose service a sandboxed test run cannot always reach.
@MainActor
final class CopiedText {
  private(set) var latest: String?

  func copy(_ text: String) { latest = text }
}
