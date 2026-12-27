import AppKit
import KanbanBindings
import SwiftUI

struct IssuesSettingsView: View {
  @Bindable var settings: SettingsModel
  let issues: IssueServersModel
  /// SwiftUI keeps the views of a closed window, so the pane has to be told whether it shows.
  let onScreen: Bool
  @State private var sheet: SheetRequest?
  @State private var disconnecting: IssueServer?
  @State private var stopTrusting: IssueServer?
  @State private var review: CertificateReviewModel?

  private struct SheetRequest: Identifiable {
    let id = UUID()
    let system: ServerSystem
    var address = ""
    var trusted: TrustedCertificate?
  }

  var body: some View {
    Form {
      if let error = issues.readError {
        Section {
          Text(error).foregroundStyle(Theme.blockedText).textSelection(.enabled)
        }
      }
      if let servers = issues.servers {
        ForEach(ServerSystem.all, id: \.self) { system in
          Section {
            if let server = servers[system] {
              connected(server)
            } else {
              notConnected(system)
            }
          } header: {
            SettingsHeading(system.name)
          }
        }
      }
      Section {
        Toggle(isOn: $settings.suggestsIssues) {
          Text("Suggest a link from the branch name")
          Text("Looks up keys such as AUTH-123 on the server")
        }
        .id(SettingsRowID.suggestIssues)
        Toggle(isOn: Binding(get: { issues.pullsFromBranches }, set: { on in Task { await issues.setPullsFromBranches(on) } })) {
          Text("Show pull requests from the task’s branches")
          Text("Finds them by branch and repository, without asking")
        }
        .id(SettingsRowID.pullsFromBranches)
        if let error = issues.pullsSettingError {
          Text(error).foregroundStyle(Theme.blockedText).font(.subheadline)
        }
      } header: {
        SettingsHeading("Tasks")
      }
      Section {
      } footer: {
        Text(
          "Kanban only reads. It never comments, approves, merges or runs checks again. While the app is open it checks issues and pull requests every 5 minutes, when you return to it, and on Refresh. For suggestions it also asks the server about the issue keys in branch names, each at most once an hour. Disconnecting deletes the token and the trusted certificate, and keeps the links and pull requests with their last known values."
        )
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .formStyle(.grouped)
    .task(id: onScreen) { if onScreen { await issues.paneOpened() } }
    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
      if onScreen { Task { await issues.check() } }
    }
    .sheet(item: $sheet) { request in
      IssueServerSheet(
        IssueServerSheetModel(request.system, address: request.address, trusted: request.trusted, servers: issues))
    }
    .sheet(item: $review) { review in
      CertificateReviewSheet(review)
    }
    .alert(
      stopTrusting.map { "Stop trusting the certificate of \($0.address.host)?" } ?? "",
      isPresented: Binding(get: { stopTrusting != nil }, set: { if !$0 { stopTrusting = nil } }),
      presenting: stopTrusting
    ) { server in
      Button("Cancel", role: .cancel) {}
      Button("Stop Trusting", role: .destructive) { Task { await issues.stopTrusting(server.system) } }
    } message: { server in
      Text(
        "Kanban then accepts only certificates that your Mac trusts, so it can’t reach \(server.address.host) until you trust this certificate again. The token and the links stay."
      )
    }
    .alert(
      disconnecting.map { "Disconnect \($0.system.name)?" } ?? "",
      isPresented: Binding(get: { disconnecting != nil }, set: { if !$0 { disconnecting = nil } }),
      presenting: disconnecting
    ) { server in
      Button("Cancel", role: .cancel) {}
      Button("Disconnect", role: .destructive) { Task { await issues.disconnect(server.system) } }
    } message: { server in
      Text(
        "Kanban deletes the token for \(server.address.host) from your macOS keychain. \(server.system.keptOnDisconnect)"
      )
    }
  }

  private func notConnected(_ system: ServerSystem) -> some View {
    IssueServerRow(system: system, title: "Not connected") {
      Text(system.offer).issueServerLine(.secondary)
    } buttons: {
      Button("Connect…") { sheet = SheetRequest(system: system) }
        .accessibilityLabel("Connect \(system.name)…")
    }
  }

  @ViewBuilder private func connected(_ server: IssueServer) -> some View {
    let system = server.system
    let check = issues.lastCheck(of: server)
    let offered = check?.offeredCertificate
    let changed = offered != nil && check?.certificateChanged == true
    IssueServerRow(system: system, title: server.address.host, help: server.address.url) {
      if changed {
        Text("The certificate changed, so Kanban sent nothing").issueServerLine(Theme.blockedText)
      } else {
        IssueServerState(server: server, check: check)
      }
      if let error = issues.disconnectErrors[system] {
        Text(error).issueServerLine(Theme.blockedText)
      }
    } buttons: {
      if let offered {
        Button("Review Certificate…") {
          review = CertificateReviewModel(server, shown: offered, reason: check?.problem, servers: issues)
        }
        .accessibilityLabel("Review \(system.name) Certificate…")
        .disabled(issues.disconnecting.contains(system))
      } else {
        Button("Change Token…") {
          sheet = SheetRequest(system: system, address: server.address.url, trusted: server.trustedCertificate)
        }
        .accessibilityLabel("Change \(system.name) Token…")
        .disabled(issues.disconnecting.contains(system))
      }
      Button("Disconnect…") { disconnecting = server }
        .accessibilityLabel("Disconnect \(system.name)…")
        .disabled(issues.disconnecting.contains(system))
    }
    if let trusted = server.trustedCertificate, !changed {
      TrustedCertificateRow(system: system, certificate: trusted, error: issues.stopTrustingErrors[system]) {
        stopTrusting = server
      }
      .disabled(issues.disconnecting.contains(system))
    }
    if let host = system.pullHost, issues.cannotReadPulls(system) {
      HStack(alignment: .firstTextBaseline, spacing: 10) {
        Image(systemName: "exclamationmark.triangle")
          .foregroundStyle(Theme.needsYou)
          .frame(width: 18)
          .accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 2) {
          Text(host.noPermission.problem)
          Text(host.noPermission.remedy).issueServerLine(.secondary)
        }
      }
      .accessibilityElement(children: .combine)
    }
    if let linked = issues.linkedTasks(system) {
      LabeledContent("Linked tasks") { Text("\(linked)") }
        .id(SettingsRowID.linkedTasks(system))
    }
  }
}

private struct IssueServerRow<Lines: View, Buttons: View>: View {
  let system: ServerSystem
  let title: String
  var help = ""
  @ViewBuilder let lines: Lines
  @ViewBuilder let buttons: Buttons

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 10) {
      Group {
        if let issues = system.issueSystem {
          Image(systemName: issues.symbol)
        } else {
          PullRequestGlyph(size: 13)
        }
      }
      .foregroundStyle(.secondary)
      .frame(width: 18)
      .accessibilityHidden(true)
      ViewThatFits(in: .horizontal) {
        VStack(alignment: .leading, spacing: 2) {
          HStack(alignment: .firstTextBaseline, spacing: 10) {
            titleText.frame(maxWidth: .infinity, alignment: .leading)
            buttonRow
          }
          wrappedLines
        }
        VStack(alignment: .leading, spacing: 2) {
          titleText
          wrappedLines
          buttonRow
            .padding(.top, 6)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
      }
    }
    .id(SettingsRowID.issueServer(system))
  }

  private var titleText: some View {
    Text(title).lineLimit(1).truncationMode(.middle).help(help)
  }

  /// Without an ideal width of their own, the lines leave the choice of the layout to the title.
  private var wrappedLines: some View {
    VStack(alignment: .leading, spacing: 2) { lines }
      .frame(minWidth: 0, idealWidth: 0, maxWidth: .infinity, alignment: .leading)
  }

  private var buttonRow: some View {
    HStack(spacing: 8) { buttons }
      .fixedSize()
  }
}

private struct TrustedCertificateRow: View {
  let system: ServerSystem
  let certificate: TrustedCertificate
  let error: String?
  let stopTrusting: () -> Void

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 10) {
      VStack(alignment: .leading, spacing: 2) {
        Text("Trusted certificate")
        Text("Valid until \(certificate.lastDay) · SHA-256 \(certificate.shortFingerprint)")
          .issueServerLine(.secondary)
          .help(certificate.fingerprint)
          .accessibilityLabel("Valid until \(certificate.lastDay), SHA-256 \(certificate.fingerprint)")
        if let error {
          Text(error).issueServerLine(Theme.blockedText)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Button("Stop Trusting…", action: stopTrusting)
        .accessibilityLabel("Stop Trusting \(system.name) Certificate…")
        .fixedSize()
    }
  }
}

private struct IssueServerState: View {
  let server: IssueServer
  let check: IssueServersModel.Check?

  var body: some View {
    if let check {
      if let problem = check.problem {
        Text(problem).issueServerLine(Theme.needsYou)
      }
      TimelineView(.everyMinute) { context in
        let now = context.date.ms
        Text(line(check, RelativeTime.ago(check.atMs, now: now)))
          .issueServerLine(.secondary)
          .accessibilityLabel(line(check, RelativeTime.spoken(check.atMs, now: now)))
      }
    } else {
      Text("Checking…").issueServerLine(.secondary)
    }
  }

  private func line(_ check: IssueServersModel.Check, _ age: String) -> String {
    guard check.problem == nil else { return "Checked \(age)" }
    let connected = server.address.isExposed ? "Connected without encryption" : "Connected"
    let trusted = server.trustedCertificate == nil ? "" : " · certificate trusted in Kanban only"
    return "\(connected)\(trusted) · checked \(age)"
  }
}

extension ServerSystem {
  fileprivate var keptOnDisconnect: String {
    switch self {
    case .jira, .gitea: "The links and their last known values stay."
    case .github: "The pull requests stay with their last known values."
    }
  }

  fileprivate var offer: String {
    switch self {
    case .jira, .gitea: "Show issues from your \(name) server on their tasks"
    case .github: "Show pull requests and checks from github.com"
    }
  }
}

extension Text {
  fileprivate func issueServerLine(_ color: some ShapeStyle) -> some View {
    font(.subheadline).foregroundStyle(color).fixedSize(horizontal: false, vertical: true)
  }
}
