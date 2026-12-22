import KanbanBindings
import SwiftUI

/// What a certificate says, as pairs of a label and a value
struct CertificateBox: View {
  struct Row: Identifiable {
    let label: String
    let value: String
    var isFingerprint = false
    /// A certificate that is no longer shown
    var isStruckOut = false
    var id: String { label }
  }

  let rows: [Row]

  /// Everything that the user compares before trusting `refused`
  static func rows(of refused: RefusedCertificate) -> [Row] {
    let issuer = refused.issuedBy.isEmpty ? [] : [Row(label: "Issued by", value: refused.issuedBy)]
    return [Row(label: "Issued to", value: listed(refused.issuedTo))] + issuer + rows(of: refused.certificate)
  }

  /// A certificate can name hundreds of hosts, and the sheet can't grow past the screen.
  static func listed(_ names: [String]) -> String {
    let shown = 3
    let first = names.prefix(shown).joined(separator: ", ")
    return names.count > shown ? "\(first) and \(names.count - shown) more" : first
  }

  static func rows(of certificate: TrustedCertificate, isStruckOut: Bool = false) -> [Row] {
    [
      Row(label: "Valid", value: certificate.validity),
      Row(label: "SHA-256", value: certificate.fingerprint, isFingerprint: true, isStruckOut: isStruckOut),
    ]
  }

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: 9)
    VStack(alignment: .leading, spacing: 5) {
      ForEach(rows) { row in
        HStack(alignment: .firstTextBaseline, spacing: 10) {
          Text(row.label)
            .foregroundStyle(Theme.inkTertiary)
            .frame(width: 76, alignment: .leading)
          value(row)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isStaticText)
        .accessibilityLabel(row.label)
        .accessibilityValue(row.isStruckOut ? "\(row.value), no longer shown" : row.value)
      }
    }
    .font(Theme.Font.meta)
    .padding(.vertical, 10)
    .padding(.horizontal, 12)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(shape.fill(Theme.field))
    .overlay(shape.strokeBorder(Theme.cardBorder))
  }

  private func value(_ row: Row) -> some View {
    Text(row.value)
      .font(row.isFingerprint ? Theme.Font.propertyMono : Theme.Font.meta)
      .foregroundStyle(row.isStruckOut ? Theme.inkTertiary : row.isFingerprint ? Theme.inkBody : Theme.ink)
      .strikethrough(row.isStruckOut)
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, alignment: .leading)
      .textSelection(.enabled)
  }
}

/// Shows a certificate that macOS refused for a connection, and trusts it on request with the connection's token.
struct CertificateReviewSheet: View {
  @State private var review: CertificateReviewModel
  @Environment(\.dismiss) private var dismiss

  init(_ review: CertificateReviewModel) {
    _review = State(initialValue: review)
  }

  var body: some View {
    let host = review.server.address.host
    let shown = review.shown
    VStack(alignment: .leading, spacing: 8) {
      Text(review.isChange ? "The certificate of \(host) changed" : "Trust the certificate of \(host)")
        .font(Theme.Font.heading)
        .padding(.bottom, 6)
        .accessibilityAddTraits(.isHeader)
      if let trusted = review.server.trustedCertificate {
        note(
          "Kanban trusted one certificate of this server, and the server now shows another one. Kanban sent it nothing. A server gets a new certificate when the old one is renewed, but so does anyone who poses as it."
        )
        heading("Trusted until now")
        CertificateBox(rows: CertificateBox.rows(of: trusted, isStruckOut: true))
        heading("Shown now")
      } else {
        note(review.reason ?? "Your Mac doesn’t trust the certificate of \(host), so Kanban sent it nothing.")
      }
      CertificateBox(rows: CertificateBox.rows(of: shown))
      if let error = review.error {
        note(error, Theme.blockedText)
      }
      if review.isChange {
        note("Compare it with what your browser shows, or ask whoever runs the server.")
      } else {
        note(
          "Compare the SHA-256 with the one your browser shows for this address, or ask whoever runs the server. If you trust it, Kanban accepts this one certificate from \(host) with the token that it has. Your Mac and other apps stay as they are. If the server gets another certificate, Kanban stops and asks you again."
        )
      }
      HStack(spacing: 8) {
        if review.pending {
          ProgressView().controlSize(.small)
          Text("Connecting to \(host)…")
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkSecondary)
            .lineLimit(1)
            .truncationMode(.middle)
        }
        Spacer()
        Button("Cancel") { dismiss() }
          .buttonStyle(KanbanButtonStyle(kind: .secondary))
          .keyboardShortcut(.cancelAction)
          .disabled(review.pending)
        // Return doesn't trust a certificate. Only a click on this button does.
        Button(review.isChange ? "Trust New Certificate" : "Trust Certificate") { trust(shown) }
          .buttonStyle(KanbanButtonStyle(kind: .primary))
          .disabled(!review.canTrust)
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: ProjectSheet.width)
    .background(Theme.card)
    .interactiveDismissDisabled(review.pending)
  }

  private func note(_ text: String, _ color: Color = Theme.inkTertiary) -> some View {
    Text(text)
      .font(Theme.Font.meta)
      .foregroundStyle(color)
      .fixedSize(horizontal: false, vertical: true)
  }

  /// Unlike the label of a field, VoiceOver reads it, because the box below has no name of its own.
  private func heading(_ text: String) -> some View {
    Text(text)
      .font(.system(size: 12, weight: .medium))
      .foregroundStyle(Theme.inkSecondary)
      .padding(.top, 6)
      .accessibilityAddTraits(.isHeader)
  }

  private func trust(_ shown: RefusedCertificate) {
    Task { if await review.trust(shown) { dismiss() } }
  }
}
