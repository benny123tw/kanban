import KanbanBindings
import SwiftUI

struct IssueServerSheet: View {
  @State private var sheet: IssueServerSheetModel
  @Environment(\.dismiss) private var dismiss
  @Environment(\.openURL) private var openURL
  @FocusState private var focus: IssueServerSheetModel.Field?

  init(_ sheet: IssueServerSheetModel) {
    _sheet = State(initialValue: sheet)
  }

  var body: some View {
    @Bindable var sheet = sheet
    let system = sheet.system
    let address = sheet.parsedAddress
    VStack(alignment: .leading, spacing: 8) {
      Text("Connect to \(system.name)")
        .font(Theme.Font.heading)
        .padding(.bottom, 6)
      if system != .github {
        SheetFieldLabel("Server address")
        TextField("https://\(system.name.lowercased()).example.com", text: $sheet.address)
          .sheetFieldStyle()
          .focused($focus, equals: .address)
          .reportsUndo(while: focus == .address)
          .disabled(sheet.pending)
          .onSubmit(submit)
          .accessibilityLabel("Server address")
        if address?.isExposed == true {
          note("This address isn’t encrypted. Anyone on the network could read the token.", Theme.needsYou)
        }
      }
      SheetFieldLabel(system.tokenName).padding(.top, system == .github ? 0 : 6)
      SecureField("", text: $sheet.token)
        .sheetFieldStyle()
        .focused($focus, equals: .token)
        .keepsSecretsOutOfUndo()
        .disabled(sheet.pending)
        .onSubmit(submit)
        .accessibilityLabel(system.tokenName)
      if let error = sheet.error {
        note(error, Theme.blockedText)
      }
      if let offered = sheet.offered, let host = address?.host {
        CertificateBox(rows: CertificateBox.rows(of: offered))
        note(
          "Compare the SHA-256 with the one your browser shows for this address, or ask whoever runs the server. If you trust it, Kanban accepts this one certificate from \(host). Your Mac and other apps stay as they are. If the server gets another certificate, Kanban stops and asks you again."
        )
      } else {
        tokenHelp(address)
        note(system.tokenRisk)
      }
      HStack(spacing: 8) {
        if sheet.pending {
          ProgressView().controlSize(.small)
          Text("Connecting to \(address?.host ?? system.name)…")
            .font(Theme.Font.meta)
            .foregroundStyle(Theme.inkSecondary)
            .lineLimit(1)
            .truncationMode(.middle)
        }
        Spacer()
        Button("Cancel") {
          sheet.close()
          dismiss()
        }
        .buttonStyle(KanbanButtonStyle(kind: .secondary))
        .keyboardShortcut(.cancelAction)
        .disabled(sheet.saving)
        if let offered = sheet.offered {
          // Return doesn't trust a certificate. Only a click on this button does.
          Button("Trust and Connect") { connect(trusting: offered) }
            .buttonStyle(KanbanButtonStyle(kind: .primary))
            .disabled(!sheet.canConnect)
        } else {
          Button("Connect", action: submit)
            .buttonStyle(KanbanButtonStyle(kind: .primary))
            .keyboardShortcut(.defaultAction)
            .disabled(!sheet.canConnect)
        }
      }
      .padding(.top, 12)
    }
    .padding(20)
    .frame(width: ProjectSheet.width)
    .background(Theme.card)
    .interactiveDismissDisabled(sheet.saving)
    .onAppear { focus = sheet.neededField }
    // A field gives the keyboard up while Connect disables it.
    .onChange(of: sheet.pending) { if !sheet.pending { focus = sheet.neededField } }
    .onDisappear { sheet.close() }
  }

  private func note(_ text: String, _ color: Color = Theme.inkTertiary) -> some View {
    Text(text)
      .font(Theme.Font.meta)
      .foregroundStyle(color)
      .fixedSize(horizontal: false, vertical: true)
  }

  private func tokenHelp(_ address: IssueServerAddress?) -> some View {
    let link = Button("Open that page") {
      if let page = address.flatMap({ URL(string: $0.tokenPage) }) { openURL(page) }
    }
    .buttonStyle(.link)
    .font(Theme.Font.meta)
    .disabled(address == nil)
    let help = note(sheet.system.tokenHelp)
    return ViewThatFits(in: .horizontal) {
      HStack(alignment: .firstTextBaseline, spacing: 4) {
        help.fixedSize()
        link
      }
      VStack(alignment: .leading, spacing: 2) {
        help
        link
      }
    }
  }

  private func submit() {
    guard sheet.offered == nil else { return }
    connect(trusting: nil)
  }

  private func connect(trusting offered: RefusedCertificate?) {
    if let empty = sheet.emptyField {
      focus = empty
      return
    }
    let field = focus
    Task { if await sheet.connect(from: field, trusting: offered) { dismiss() } }
  }
}

extension ServerSystem {
  fileprivate var tokenName: String {
    switch self {
    case .jira, .github: "Personal access token"
    case .gitea: "Access token"
    }
  }

  fileprivate var tokenHelp: String {
    switch self {
    case .jira: "In Jira, open your profile, then Personal Access Tokens."
    case .gitea: "In Gitea, open Settings, then Applications. The token needs issue: Read and repository: Read."
    case .github:
      "Create a classic token with the repo scope, or with no scope for public repositories only. GitHub doesn’t let a fine-grained token read checks."
    }
  }

  fileprivate var tokenRisk: String {
    let kept =
      "The token is kept in your macOS keychain, where other programs you run, agents included, could also read it."
    return switch self {
    case .jira: "A Jira token has all of your own permissions. Kanban only sends requests that read. \(kept)"
    case .gitea: kept
    case .github:
      "A token with the repo scope can also change your repositories. Kanban only sends requests that read. \(kept)"
    }
  }
}
